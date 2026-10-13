use std::{cell::RefCell, collections::HashMap, rc::Rc};

use bevy::{camera::visibility::RenderLayers, prelude::*};
use box2d_rs::{
    b2_body::{B2body, B2bodyDef, B2bodyType, BodyPtr},
    b2_contact::B2contactDynTrait,
    b2_draw::{B2color, B2draw, B2drawShapeFlags, B2drawTrait},
    b2_fixture::{B2fixtureDef, FixturePtr},
    b2_math::{B2Transform, B2vec2},
    b2_world::{B2world, B2worldPtr},
    b2_world_callbacks::B2contactListener,
    b2rs_common::UserDataType,
    shapes::{b2_circle_shape::B2circleShape, b2_polygon_shape::B2polygonShape},
};
use serde_json::Value;

use crate::{CameraMarker, ControllerInput, MiniCam, NATIVE, Player, Equipment, native_to_world};

const ASTEROID_PATH: &str = "assets/asteroid.json";
const SHIP_ALPHA_PATH: &str = "assets/ship-alpha.json";
const CARGO_MODULE_PATH: &str = "assets/cargo-module.json";
/// Name of the world file the game starts in. Other worlds are named by the portals that lead into them.
const DEEP_SPACE_NAME: &str = "deep-space";
const ASTRONAUT_PATH: &str = "assets/astronaut.json";

/// Screen pixels (on the 4x canvas) per box2d meter, so 20 px of 1x art is 1 m.
/// A RUBE image has to be scaled to its 1x pixel height / 20 to be drawn at its own size.
const PIXELS_PER_METER: f32 = 80.;
// How far a RUBE image's size can be from the size of its art before it is reported, 0.01 = 1%
const IMAGE_SIZE_TOLERANCE: f32 = 0.01;
const STEPS_PER_SECOND: f64 = 60.;

// Length of the axes drawn for a body's center of mass, in meters
const DEBUG_AXIS_LENGTH: f32 = 0.5;

// How far outside a portal the player can use it from, in meters. Half the astronaut's height.
const PLAYER_REACH: f32 = 0.275;
// Acceleration at full stick while floating, in m/s^2
const PLAYER_THRUST: f32 = 5.;
// In rad/s
const PLAYER_TURN_SPEED: f32 = 1.;

// Closest a new cargo module is placed to the edge of deep space, in meters
const SPAWN_MARGIN: f32 = 1.;

// The HUD covers this much of the right side of the 4x canvas
const HUD_WIDTH: f32 = 640.;
// Zoom of the main camera the first time a world is viewed
const DEEP_SPACE_SCALE: f32 = 1.;
const INTERIOR_SCALE: f32 = 0.75;

/// Every world is simulated all the time, but only one of them is shown.
/// Worlds are created while the game runs, and several can come from the same RUBE file.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct WorldId(usize);

impl WorldId {
    const DEEP_SPACE: WorldId = WorldId(0);
    /// 1 is skipped, see render_layers
    const FIRST_CREATED: usize = 2;

    /// Each world renders on its own layer, so a camera picks a world by picking a layer.
    /// The id is the layer, and layer 1 is the HUD.
    fn render_layers(self) -> RenderLayers {
        RenderLayers::layer(self.0)
    }
}

/// The world the main view and the minimap are showing
#[derive(Resource)]
struct ViewedWorld(WorldId);

/// Which world an entity's body lives in. The body itself is in that world's `bodies`.
#[derive(Component)]
pub(crate) struct InWorld(WorldId);

#[derive(Component)]
struct ShipAlpha;

#[derive(Component)]
struct Asteroid;

/// RUBE custom properties of a body
#[derive(Default, Clone, Debug)]
struct BodyData {
    test_value: bool,
}

#[derive(Default, Clone)]
struct UserData;
impl UserDataType for UserData {
    type Fixture = ();
    type Body = BodyData;
    type Joint = ();
}

/// Notes when two bodies that both have test_value set start touching
#[derive(Default)]
struct TestValueContactListener {
    collided: bool,
}

impl B2contactListener<UserData> for TestValueContactListener {
    fn begin_contact(&mut self, contact: &mut dyn B2contactDynTrait<UserData>) {
        let contact = contact.get_base();
        let has_test_value = |fixture: FixturePtr<UserData>| {
            // Portal sensors stick out of their body and should not count as touching it
            if fixture.borrow().is_sensor() {
                return false;
            }
            let body = fixture.borrow().get_body();
            let data = body.borrow().get_user_data();
            data.is_some_and(|data| data.test_value)
        };
        if has_test_value(contact.get_fixture_a()) && has_test_value(contact.get_fixture_b()) {
            self.collided = true;
        }
    }
}

// Speed given to a body by the impulse button, in m/s
const IMPULSE_SPEED: f32 = 20.;

/// Draws the viewed world's box2d shapes, toggled with D
#[derive(Resource, Default, PartialEq)]
struct PhysicsDebug(bool);

enum DrawCommand {
    Polygon(Vec<B2vec2>, B2color),
    Circle(B2vec2, f32, B2color),
    Segment(B2vec2, B2vec2, B2color),
}

/// Collects what box2d wants drawn, so it can be replayed with gizmos afterwards
#[derive(Default)]
struct DebugDrawBuffer {
    base: B2draw,
    commands: Vec<DrawCommand>,
}

impl B2drawTrait for DebugDrawBuffer {
    fn get_base(&self) -> &B2draw {
        &self.base
    }
    fn get_base_mut(&mut self) -> &mut B2draw {
        &mut self.base
    }
    fn draw_polygon(&mut self, vertices: &[B2vec2], color: B2color) {
        self.commands.push(DrawCommand::Polygon(vertices.to_vec(), color));
    }
    fn draw_solid_polygon(&mut self, vertices: &[B2vec2], color: B2color) {
        self.draw_polygon(vertices, color);
    }
    fn draw_circle(&mut self, center: B2vec2, radius: f32, color: B2color) {
        self.commands.push(DrawCommand::Circle(center, radius, color));
    }
    fn draw_solid_circle(&mut self, center: B2vec2, radius: f32, axis: B2vec2, color: B2color) {
        self.draw_circle(center, radius, color);
        self.draw_segment(center, center + radius * axis, color);
    }
    fn draw_segment(&mut self, p1: B2vec2, p2: B2vec2, color: B2color) {
        self.commands.push(DrawCommand::Segment(p1, p2, color));
    }
    fn draw_transform(&mut self, xf: B2Transform) {
        let x_axis = xf.p + DEBUG_AXIS_LENGTH * xf.q.get_xaxis();
        let y_axis = xf.p + DEBUG_AXIS_LENGTH * xf.q.get_yaxis();
        self.draw_segment(xf.p, x_axis, B2color::new(1., 0., 0.));
        self.draw_segment(xf.p, y_axis, B2color::new(0., 1., 0.));
    }
    fn draw_point(&mut self, p: B2vec2, size: f32, color: B2color) {
        // size is in pixels
        self.draw_circle(p, size / 2. / PIXELS_PER_METER, color);
    }
}

/// A body named spawn_* in a world file. It marks a place and is not created as a body.
struct Spawn {
    name: String,
    position: B2vec2,
    angle: f32,
}

/// A RUBE image, in meters
struct RubeImage {
    file: String,
    center: Vec2,
    size: Vec2,
}

/// A circle the player can stand in to travel to another world.
/// Authored in RUBE as a circle sensor with a portal_to custom property, on the fixture or on its body.
struct Portal {
    body: BodyPtr<UserData>,
    /// Relative to `body`, so the portal follows it around
    local_center: B2vec2,
    radius: f32,
    to: WorldId,
}

impl Portal {
    fn new(body: &BodyPtr<UserData>, circle: &Value, to: WorldId) -> Self {
        Self {
            body: body.clone(),
            local_center: json_vec2(&circle["center"]),
            radius: json_f32(&circle["radius"]),
            to,
        }
    }

    fn center(&self) -> B2vec2 {
        self.body.borrow().get_world_point(self.local_center)
    }
}

/// The circle and the portal_to name of the portal among the fixtures of a json body, if it has one
fn portal_json(json: &Value) -> Option<(&Value, &str)> {
    json["fixture"].as_array()?.iter().find_map(|fixture| {
        let name = json_custom_str(fixture, "portal_to").or_else(|| json_custom_str(json, "portal_to"))?;
        Some((fixture.get("circle")?, name))
    })
}

/// Where the main camera looks, in bevy world units
#[derive(Clone, Copy)]
struct CameraView {
    center: Vec2,
    scale: f32,
}

struct PhysicsWorld {
    /// The RUBE file it was made from, without folder and extension
    name: String,
    world: B2worldPtr<UserData>,
    /// Bodies that drive an entity. BodyPtr is an Rc, so it can't be stored in a component.
    bodies: HashMap<Entity, BodyPtr<UserData>>,
    portals: Vec<Portal>,
    /// Emptied by spawn_world
    spawns: Vec<Spawn>,
    /// Box around the positions of the bodies in the world file, in meters
    area: Rect,
    /// The image in the world file, drawn behind everything in this world
    backdrop: Option<RubeImage>,
    debug_draw: Rc<RefCell<DebugDrawBuffer>>,
    velocity_iterations: i32,
    position_iterations: i32,
}

impl PhysicsWorld {
    /// Builds a world from a RUBE json export.
    /// `outside` is the name and id of the world this one is entered from, which is where its portals lead.
    fn load(name: &str, outside: Option<(&str, WorldId)>) -> Self {
        let json = load_json(&format!("assets/{name}.json"));

        let world = B2world::<UserData>::new(json_vec2(&json["gravity"]));
        {
            let mut world = world.borrow_mut();
            world.set_allow_sleeping(json["allowSleep"].as_bool().unwrap_or(true));
            world.set_auto_clear_forces(json["autoClearForces"].as_bool().unwrap_or(true));
            world.set_warm_starting(json["warmStarting"].as_bool().unwrap_or(true));
            world.set_continuous_physics(json["continuousPhysics"].as_bool().unwrap_or(true));
            world.set_sub_stepping(json["subStepping"].as_bool().unwrap_or(false));
        }

        let mut portals = Vec::new();
        let mut spawns = Vec::new();
        let mut area = Rect::EMPTY;
        for body_json in json["body"].as_array().into_iter().flatten() {
            let body_name = body_json["name"].as_str().unwrap_or_default();
            if body_name.starts_with("spawn_") {
                spawns.push(Spawn {
                    name: body_name.to_owned(),
                    position: json_vec2(&body_json["position"]),
                    angle: json_f32(&body_json["angle"]),
                });
                continue;
            }
            let body = create_body(&world, body_json);
            area = area.union_point(to_vec2(body.borrow().get_position()));
            if let Some((circle, to_name)) = portal_json(body_json) {
                match outside {
                    Some((outside_name, outside)) if outside_name == to_name => {
                        portals.push(Portal::new(&body, circle, outside));
                    }
                    _ => warn!("{name} has a portal to {to_name}, which is not the world outside it"),
                }
            }
        }

        let debug_draw = Rc::new(RefCell::new(DebugDrawBuffer::default()));
        debug_draw.borrow_mut().base.set_flags(
            B2drawShapeFlags::SHAPE_BIT | B2drawShapeFlags::JOINT_BIT | B2drawShapeFlags::CENTER_OF_MASS_BIT,
        );
        world.borrow_mut().set_debug_draw(debug_draw.clone());

        Self {
            name: name.to_owned(),
            world,
            bodies: HashMap::new(),
            portals,
            spawns,
            area,
            backdrop: rube_image(&json),
            debug_draw,
            velocity_iterations: json["velocityIterations"].as_i64().unwrap_or(8) as i32,
            position_iterations: json["positionIterations"].as_i64().unwrap_or(3) as i32,
        }
    }

    /// Destroys the body of an entity, and the portals on it. Must not be called during a step.
    fn remove(&mut self, entity: Entity) {
        let Some(body) = self.bodies.remove(&entity) else {
            return;
        };
        self.portals.retain(|portal| !Rc::ptr_eq(&portal.body, &body));
        self.world.borrow_mut().destroy_body(body);
    }

    /// The world the portal under an entity leads to, if it is standing in one
    fn portal_at(&self, entity: Entity) -> Option<WorldId> {
        let position = to_vec2(self.bodies.get(&entity)?.borrow().get_position());
        self.portals.iter()
            .find(|portal| to_vec2(portal.center()).distance(position) < portal.radius + PLAYER_REACH)
            .map(|portal| portal.to)
    }

    /// Centers the backdrop on the screen, or in the part the HUD leaves free if it fits there
    fn default_view(&self) -> CameraView {
        let scale = if self.name == DEEP_SPACE_NAME { DEEP_SPACE_SCALE } else { INTERIOR_SCALE };
        let Some(backdrop) = &self.backdrop else {
            return CameraView { center: Vec2::ZERO, scale };
        };
        let mut center = meters_to_world(backdrop.center);
        if backdrop.size.x * PIXELS_PER_METER < (NATIVE.x - HUD_WIDTH) * scale {
            // The free part of the screen is centered half a HUD to the left of the camera
            center += Vec2::X * HUD_WIDTH / 2. * scale;
        }
        CameraView { center, scale }
    }

    fn step(&self, dt: f32) {
        self.world.borrow_mut().step(dt, self.velocity_iterations, self.position_iterations);
    }

    fn draw(&self, gizmos: &mut Gizmos) {
        self.world.borrow().debug_draw();

        let to_world = |p: B2vec2| meters_to_world(to_vec2(p));
        for command in self.debug_draw.borrow_mut().commands.drain(..) {
            match command {
                DrawCommand::Polygon(vertices, color) => {
                    let first = vertices.first().copied();
                    gizmos.linestrip_2d(vertices.into_iter().chain(first).map(to_world), to_color(color));
                }
                DrawCommand::Circle(center, radius, color) => {
                    gizmos.circle_2d(to_world(center), radius * PIXELS_PER_METER, to_color(color));
                }
                DrawCommand::Segment(p1, p2, color) => {
                    gizmos.line_2d(to_world(p1), to_world(p2), to_color(color));
                }
            }
        }
    }
}

/// All box2d worlds. box2d-rs is built on Rc<RefCell>, so this has to be a non-send resource.
pub(crate) struct PhysicsWorlds {
    worlds: HashMap<WorldId, PhysicsWorld>,
    next_id: usize,
    test_value_contacts: Rc<RefCell<TestValueContactListener>>,
}

impl PhysicsWorlds {
    /// Only deep space exists at the start, the other worlds are created by the things spawned in it
    fn load() -> Self {
        let deep_space = PhysicsWorld::load(DEEP_SPACE_NAME, None);

        let test_value_contacts = Rc::new(RefCell::new(TestValueContactListener::default()));
        deep_space.world.borrow_mut().set_contact_listener(test_value_contacts.clone());

        Self {
            worlds: HashMap::from([(WorldId::DEEP_SPACE, deep_space)]),
            next_id: WorldId::FIRST_CREATED,
            test_value_contacts,
        }
    }

    fn get(&self, id: WorldId) -> &PhysicsWorld {
        &self.worlds[&id]
    }

    fn get_mut(&mut self, id: WorldId) -> &mut PhysicsWorld {
        self.worlds.get_mut(&id).expect("worlds are never removed")
    }

    /// Creates a new world from the RUBE file with this name, entered from the world `outside`
    fn create_inside(&mut self, name: &str, outside: WorldId) -> WorldId {
        let world = PhysicsWorld::load(name, Some((&self.get(outside).name, outside)));
        let id = WorldId(self.next_id);
        self.next_id += 1;
        self.worlds.insert(id, world);
        id
    }

    /// Adds the body of a RUBE file to a world, as the body of `entity`. Prefabs are authored around the origin.
    /// A portal on the body gets a new world of its own to lead into, made from the file it names.
    /// Returns the image to draw the body with, if it has one, and the world inside it.
    fn load_prefab(
        &mut self,
        id: WorldId,
        entity: Entity,
        path: &str,
        position: B2vec2,
        angle: f32,
    ) -> Option<(Option<RubeImage>, Option<WorldId>)> {
        let json = load_json(path);
        let image = rube_image(&json);
        let body_json = json["body"].get(0)?;
        let portal = portal_json(body_json).map(|(circle, name)| (circle, self.create_inside(name, id)));

        let world = self.get_mut(id);
        let body = create_body(&world.world, body_json);
        body.borrow_mut().set_transform(position, angle);
        let inside = portal.map(|(circle, inside)| {
            world.portals.push(Portal::new(&body, circle, inside));
            inside
        });

        world.bodies.insert(entity, body);
        Some((image, inside))
    }
}

fn create_body(world: &B2worldPtr<UserData>, json: &Value) -> BodyPtr<UserData> {
    let body_def = B2bodyDef {
        body_type: match json["type"].as_i64() {
            Some(1) => B2bodyType::B2KinematicBody,
            Some(2) => B2bodyType::B2DynamicBody,
            _ => B2bodyType::B2StaticBody,
        },
        position: json_vec2(&json["position"]),
        angle: json_f32(&json["angle"]),
        linear_velocity: json_vec2(&json["linearVelocity"]),
        angular_velocity: json_f32(&json["angularVelocity"]),
        linear_damping: json_f32(&json["linearDamping"]),
        angular_damping: json_f32(&json["angularDamping"]),
        awake: json["awake"].as_bool().unwrap_or(true),
        fixed_rotation: json["fixedRotation"].as_bool().unwrap_or(false),
        bullet: json["bullet"].as_bool().unwrap_or(false),
        user_data: Some(BodyData {
            test_value: json_custom_bool(json, "test_value"),
        }),
        ..default()
    };
    let body = B2world::create_body(world.clone(), &body_def);

    for fixture in json["fixture"].as_array().into_iter().flatten() {
        let is_sensor = fixture["sensor"].as_bool().unwrap_or(false);
        let mut fixture_def = B2fixtureDef {
            // A sensor only detects, it should not make its body heavier or shift its center of mass
            density: if is_sensor { 0. } else { json_f32(&fixture["density"]) },
            friction: json_f32(&fixture["friction"]),
            restitution: json_f32(&fixture["restitution"]),
            is_sensor,
            ..default()
        };

        if let Some(circle) = fixture.get("circle") {
            let mut shape = B2circleShape::default();
            shape.m_p = json_vec2(&circle["center"]);
            shape.base.m_radius = json_f32(&circle["radius"]);
            fixture_def.shape = Some(Rc::new(RefCell::new(shape)));
        } else if let Some(polygon) = fixture.get("polygon") {
            let xs = polygon["vertices"]["x"].as_array().into_iter().flatten();
            let ys = polygon["vertices"]["y"].as_array().into_iter().flatten();
            let points: Vec<B2vec2> = xs.zip(ys).map(|(x, y)| B2vec2::new(json_f32(x), json_f32(y))).collect();
            let mut shape = B2polygonShape::default();
            shape.set(&points);
            fixture_def.shape = Some(Rc::new(RefCell::new(shape)));
        } else {
            warn!("Skipping fixture {} with unsupported shape", fixture["name"]);
            continue;
        }

        B2body::create_fixture(body.clone(), &fixture_def);
    }

    body
}

fn load_json(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The first image of a RUBE file.
/// An image with the custom property `unused` is only a reference in RUBE, and is drawn some other way.
fn rube_image(json: &Value) -> Option<RubeImage> {
    let image = json["image"].get(0)?;
    if json_custom_bool(image, "unused") {
        return None;
    }
    let corners = &image["corners"];
    // RUBE is set up with the 1x art, the game draws the 4x art
    let file = image["file"].as_str()?.replace("1x/", "4x/");
    let size = Vec2::new(json_extent(&corners["x"]), json_extent(&corners["y"]));

    if let Some(pixels) = png_size(&format!("assets/{file}")) {
        let art_size = pixels / PIXELS_PER_METER;
        if (size - art_size).abs().max_element() > art_size.max_element() * IMAGE_SIZE_TOLERANCE {
            warn!("{file} is {size} m in RUBE, but its art is {art_size} m and will be drawn stretched");
        }
    }

    Some(RubeImage {
        file,
        center: to_vec2(json_vec2(&image["center"])),
        size,
    })
}

/// Width and height of a png in pixels, read from its header
fn png_size(path: &str) -> Option<Vec2> {
    let mut header = [0; 24];
    std::io::Read::read_exact(&mut std::fs::File::open(path).ok()?, &mut header).ok()?;
    let dimension = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    Some(Vec2::new(dimension(16) as f32, dimension(20) as f32))
}

/// Distance between the smallest and largest number in a json array
fn json_extent(values: &Value) -> f32 {
    let values = values.as_array().into_iter().flatten().map(json_f32);
    let (min, max) = values.fold((f32::MAX, f32::MIN), |(min, max), v| (min.min(v), max.max(v)));
    (max - min).max(0.)
}

fn json_custom_property<'a>(owner: &'a Value, name: &str) -> Option<&'a Value> {
    owner["customProperties"].as_array().into_iter().flatten().find(|property| property["name"] == name)
}

/// Value of a RUBE custom bool property, false if the body or image does not have it
fn json_custom_bool(owner: &Value, name: &str) -> bool {
    json_custom_property(owner, name).and_then(|property| property["bool"].as_bool()).unwrap_or(false)
}

/// Value of a RUBE custom string property of a body or fixture
fn json_custom_str<'a>(owner: &'a Value, name: &str) -> Option<&'a str> {
    json_custom_property(owner, name)?["string"].as_str()
}

fn json_f32(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.) as f32
}

/// RUBE writes a zero vector as a plain 0 instead of an object
fn json_vec2(value: &Value) -> B2vec2 {
    B2vec2::new(json_f32(&value["x"]), json_f32(&value["y"]))
}

fn to_vec2(v: B2vec2) -> Vec2 {
    Vec2::new(v.x, v.y)
}

fn to_b2(v: Vec2) -> B2vec2 {
    B2vec2::new(v.x, v.y)
}

fn to_color(color: B2color) -> Color {
    Color::srgba(color.r, color.g, color.b, color.a)
}

/// World meters (Y up, origin at the top-left of the canvas) -> world translation
fn meters_to_world(p: Vec2) -> Vec2 {
    native_to_world(p.x * PIXELS_PER_METER, -p.y * PIXELS_PER_METER, 0.).truncate()
}

/// Sized from the RUBE image so the art always lines up with its fixtures
fn image_sprite(asset_server: &AssetServer, image: &RubeImage) -> Sprite {
    Sprite {
        image: asset_server.load(image.file.clone()),
        custom_size: Some(image.size * PIXELS_PER_METER),
        ..default()
    }
}

fn spawn_deep_space(mut commands: Commands, asset_server: Res<AssetServer>, mut worlds: NonSendMut<PhysicsWorlds>) {
    spawn_world(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE);
}

/// Creates the entities of a world: a backdrop, and whatever its spawn points ask for
fn spawn_world(commands: &mut Commands, asset_server: &AssetServer, worlds: &mut PhysicsWorlds, id: WorldId) {
    let world = worlds.get_mut(id);

    if let Some(backdrop) = &world.backdrop {
        commands.spawn((
            image_sprite(asset_server, backdrop),
            Transform::from_translation(meters_to_world(backdrop.center).extend(0.)),
            id.render_layers(),
        ));
    }

    for spawn in std::mem::take(&mut world.spawns) {
        let Spawn { position, angle, .. } = spawn;
        match spawn.name.as_str() {
            "spawn_player" => {
                let player = spawn_prefab(commands, asset_server, worlds, id, ASTRONAUT_PATH, position, angle, Player { in_hands: Some(Equipment::Drill) });
                // Drawn in front of the other prefabs
                if let Some(player) = player {
                    commands.entity(player).insert(Transform::from_xyz(0., 0., 2.));
                }
            }
            "spawn_asteroid" => {
                spawn_prefab(commands, asset_server, worlds, id, ASTEROID_PATH, position, angle, Asteroid);
            }
            "spawn_ship_alpha" => {
                spawn_prefab(commands, asset_server, worlds, id, SHIP_ALPHA_PATH, position, angle, ShipAlpha);
            }
            "spawn_cargo_module" => {
                spawn_prefab(commands, asset_server, worlds, id, CARGO_MODULE_PATH, position, angle, ());
            }
            name => warn!("Nothing to spawn for {name}"),
        }
    }
}

/// Spawns an entity for a RUBE file's body, and the world inside it if it has a portal
fn spawn_prefab(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    path: &str,
    position: B2vec2,
    angle: f32,
    marker: impl Bundle,
) -> Option<Entity> {
    let entity = commands.spawn_empty().id();
    let Some((image, inside)) = worlds.load_prefab(id, entity, path, position, angle) else {
        warn!("{path} needs a body");
        commands.entity(entity).despawn();
        return None;
    };
    commands.entity(entity).insert((
        Transform::from_xyz(0., 0., 1.),
        InWorld(id),
        id.render_layers(),
        marker,
    ));
    if let Some(image) = image {
        commands.entity(entity).insert(image_sprite(asset_server, &image));
    }
    if let Some(inside) = inside {
        spawn_world(commands, asset_server, worlds, inside);
    }
    Some(entity)
}

/// I drops a new cargo module, with an interior of its own, at a random place in deep space
fn spawn_cargo_module(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    keys: Res<ButtonInput<KeyCode>>,
    mut worlds: NonSendMut<PhysicsWorlds>,
) {
    if !keys.just_pressed(KeyCode::KeyI) {
        return;
    }

    let area = worlds.get(WorldId::DEEP_SPACE).area.inflate(-SPAWN_MARGIN);
    let position = area.min + area.size() * Vec2::new(fastrand::f32(), fastrand::f32());
    spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, CARGO_MODULE_PATH, to_b2(position), 0., ());
}

/// Runs before each step, so the thrust is applied once per step
fn drive_player(
    worlds: NonSend<PhysicsWorlds>,
    player: Single<(Entity, &InWorld), With<Player>>,
    controller_input: Res<ControllerInput>,
) {
    let (entity, in_world) = *player;
    let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
        return;
    };
    let mut body = body.borrow_mut();

    let force = controller_input.movement * body.get_mass() * PLAYER_THRUST;
    body.apply_force_to_center(to_b2(force), true);
    body.set_angular_velocity(-controller_input.rotation * PLAYER_TURN_SPEED);
}

fn step_physics(
    mut commands: Commands,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    ship_alphas: Query<(Entity, &InWorld), With<ShipAlpha>>,
) {
    for world in worlds.worlds.values() {
        world.step(time.delta_secs());
    }

    // Bodies can't be destroyed inside the contact callback, so it is done after the step
    let collided = std::mem::take(&mut worlds.test_value_contacts.borrow_mut().collided);
    if collided {
        for (entity, in_world) in &ship_alphas {
            worlds.get_mut(in_world.0).remove(entity);
            commands.entity(entity).despawn();
        }
    }
}

/// West button (X / square) moves the player through the portal it is standing in
fn use_portal(
    mut commands: Commands,
    gamepads: Query<&Gamepad>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    player: Single<(Entity, &mut InWorld), With<Player>>,
    mut viewed: ResMut<ViewedWorld>,
) {
    if !gamepads.iter().any(|gamepad| gamepad.just_pressed(GamepadButton::West)) {
        return;
    }

    let (entity, mut in_world) = player.into_inner();
    let from = in_world.0;
    let Some(to) = worlds.get(from).portal_at(entity) else {
        return;
    };
    // The player arrives at the portal that leads back, moving along with whatever that portal is on
    let Some(exit) = worlds.get(to).portals.iter().find(|portal| portal.to == from) else {
        warn!("{to:?} has no portal back to {from:?}");
        return;
    };
    let position = exit.center();
    let velocity = exit.body.borrow().get_linear_velocity_from_world_point(position);

    // A box2d body can't leave its world, so the player's is destroyed and built again in the other world
    let angle = worlds.get(from).bodies[&entity].borrow().get_angle();
    worlds.get_mut(from).remove(entity);
    if worlds.load_prefab(to, entity, ASTRONAUT_PATH, position, angle).is_none() {
        warn!("{ASTRONAUT_PATH} needs a body");
        return;
    }
    worlds.get(to).bodies[&entity].borrow_mut().set_linear_velocity(velocity);

    in_world.0 = to;
    commands.entity(entity).insert(to.render_layers());
    viewed.0 = to;
}

/// Points the main view, the minimap and the debug draw at the viewed world.
/// The main camera's position and zoom are remembered per world.
fn apply_viewed_world(
    viewed: Res<ViewedWorld>,
    worlds: NonSend<PhysicsWorlds>,
    mut camera_layers: Query<&mut RenderLayers, Or<(With<CameraMarker>, With<MiniCam>)>>,
    main_camera: Single<(&mut Transform, &mut Projection), With<CameraMarker>>,
    mut gizmo_config: ResMut<GizmoConfigStore>,
    mut views: Local<HashMap<WorldId, CameraView>>,
    mut previous: Local<Option<WorldId>>,
) {
    for mut layers in &mut camera_layers {
        *layers = viewed.0.render_layers();
    }
    gizmo_config.config_mut::<DefaultGizmoConfigGroup>().0.render_layers = viewed.0.render_layers();

    let (mut transform, mut projection) = main_camera.into_inner();
    let Projection::Orthographic(ortho) = &mut *projection else {
        return;
    };
    if let Some(previous) = previous.replace(viewed.0) {
        views.insert(previous, CameraView { center: transform.translation.truncate(), scale: ortho.scale });
    }
    let view = views.get(&viewed.0).copied().unwrap_or_else(|| worlds.get(viewed.0).default_view());
    transform.translation = view.center.extend(transform.translation.z);
    ortho.scale = view.scale;
}

/// Moves every entity that has a body to where its body is
pub(crate) fn sync_bodies(worlds: NonSend<PhysicsWorlds>, mut entities: Query<(Entity, &InWorld, &mut Transform)>) {
    for (entity, in_world, mut transform) in &mut entities {
        let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
            continue;
        };
        let body = body.borrow();
        transform.translation = meters_to_world(to_vec2(body.get_position())).extend(transform.translation.z);
        transform.rotation = Quat::from_rotation_z(body.get_angle());
    }
}

/// South button (A / cross) kicks a random dynamic body in the viewed world in a random direction
fn impulse_random_body(gamepads: Query<&Gamepad>, worlds: NonSend<PhysicsWorlds>, viewed: Res<ViewedWorld>) {
    if !gamepads.iter().any(|gamepad| gamepad.just_pressed(GamepadButton::South)) {
        return;
    }

    let bodies: Vec<_> = worlds.get(viewed.0).world.borrow().get_body_list().iter()
        .filter(|body| body.borrow().get_type() == B2bodyType::B2DynamicBody)
        .collect();
    if bodies.is_empty() {
        return;
    }

    let mut body = bodies[fastrand::usize(..bodies.len())].borrow_mut();
    let direction = Vec2::from_angle(fastrand::f32() * std::f32::consts::TAU);
    // Scaled by mass so light and heavy bodies get the same speed
    let impulse = direction * body.get_mass() * IMPULSE_SPEED;
    body.apply_linear_impulse_to_center(to_b2(impulse), true);
}

fn toggle_physics_debug(keys: Res<ButtonInput<KeyCode>>, mut debug: ResMut<PhysicsDebug>) {
    if keys.just_pressed(KeyCode::KeyD) {
        debug.0 = !debug.0;
    }
}

fn draw_debug(worlds: NonSend<PhysicsWorlds>, viewed: Res<ViewedWorld>, mut gizmos: Gizmos) {
    worlds.get(viewed.0).draw(&mut gizmos);
}

pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_non_send(PhysicsWorlds::load())
            .insert_resource(ViewedWorld(WorldId::DEEP_SPACE))
            .init_resource::<PhysicsDebug>()
            .insert_resource(Time::<Fixed>::from_hz(STEPS_PER_SECOND))
            .add_systems(Startup, spawn_deep_space)
            .add_systems(FixedUpdate, (drive_player, step_physics).chain())
            .add_systems(Update, (
                (
                    use_portal,
                    spawn_cargo_module,
                    apply_viewed_world.run_if(resource_changed::<ViewedWorld>),
                    sync_bodies,
                ).chain(),
                impulse_random_body,
                toggle_physics_debug,
                draw_debug.run_if(resource_equals(PhysicsDebug(true))),
            ));
    }
}
