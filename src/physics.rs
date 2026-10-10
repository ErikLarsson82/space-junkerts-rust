use std::{cell::RefCell, rc::Rc};

use bevy::prelude::*;
use box2d_rs::{
    b2_body::{B2body, B2bodyDef, B2bodyType, BodyPtr},
    b2_draw::{B2color, B2draw, B2drawShapeFlags, B2drawTrait},
    b2_fixture::B2fixtureDef,
    b2_math::{B2Transform, B2vec2},
    b2_world::{B2world, B2worldPtr},
    b2rs_common::UserDataType,
    shapes::{b2_circle_shape::B2circleShape, b2_polygon_shape::B2polygonShape},
};
use serde_json::Value;

use crate::native_to_world;

const SCENE_PATH: &str = "assets/scene.json";
const SHIP_PATH: &str = "assets/ship.json";
const SHIP_ALPHA_PATH: &str = "assets/ship-alpha.json";
const SHIP_ALPHA_SPRITE: &str = "4x/ship-alpha.png";

/// Screen pixels (on the 4x canvas) per box2d meter; ship-alpha is 1 m tall in RUBE and 196 px tall at 4x
const PIXELS_PER_METER: f32 = 196.;
const STEPS_PER_SECOND: f64 = 60.;

// Length of the axes drawn for a body's center of mass, in meters
const DEBUG_AXIS_LENGTH: f32 = 0.2;

#[derive(Default, Clone)]
struct NoUserData;
impl UserDataType for NoUserData {
    type Fixture = ();
    type Body = ();
    type Joint = ();
}

// Speed given to a body by the impulse button, in m/s
const IMPULSE_SPEED: f32 = 8.;

/// Cycled with D
#[derive(Resource, Default, Clone, Copy, PartialEq)]
enum PhysicsDebug {
    #[default]
    NoDebug,
    DebugScene,
    DebugShip,
}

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

struct PhysicsWorld {
    world: B2worldPtr<NoUserData>,
    debug_draw: Rc<RefCell<DebugDrawBuffer>>,
    velocity_iterations: i32,
    position_iterations: i32,
}

impl PhysicsWorld {
    /// Builds a world from a RUBE json export
    fn load(path: &str) -> (Self, Value) {
        let json = load_json(path);

        let world = B2world::<NoUserData>::new(json_vec2(&json["gravity"]));
        {
            let mut world = world.borrow_mut();
            world.set_allow_sleeping(json["allowSleep"].as_bool().unwrap_or(true));
            world.set_auto_clear_forces(json["autoClearForces"].as_bool().unwrap_or(true));
            world.set_warm_starting(json["warmStarting"].as_bool().unwrap_or(true));
            world.set_continuous_physics(json["continuousPhysics"].as_bool().unwrap_or(true));
            world.set_sub_stepping(json["subStepping"].as_bool().unwrap_or(false));
        }

        for body in json["body"].as_array().into_iter().flatten() {
            create_body(&world, body);
        }

        let debug_draw = Rc::new(RefCell::new(DebugDrawBuffer::default()));
        debug_draw.borrow_mut().base.set_flags(
            B2drawShapeFlags::SHAPE_BIT | B2drawShapeFlags::JOINT_BIT | B2drawShapeFlags::CENTER_OF_MASS_BIT,
        );
        world.borrow_mut().set_debug_draw(debug_draw.clone());

        let physics_world = Self {
            world,
            debug_draw,
            velocity_iterations: json["velocityIterations"].as_i64().unwrap_or(8) as i32,
            position_iterations: json["positionIterations"].as_i64().unwrap_or(3) as i32,
        };
        (physics_world, json)
    }

    fn step(&self, dt: f32) {
        self.world.borrow_mut().step(dt, self.velocity_iterations, self.position_iterations);
    }

    /// `placement` is where this world's origin sits in the scene, in meters
    fn draw(&self, gizmos: &mut Gizmos, placement: Isometry2d) {
        self.world.borrow().debug_draw();

        let to_world = |p: B2vec2| meters_to_world(placement * Vec2::new(p.x, p.y));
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

/// The two box2d worlds. box2d-rs is built on Rc<RefCell>, so this has to be a non-send resource.
struct PhysicsWorlds {
    scene: PhysicsWorld,
    ship: PhysicsWorld,
    /// ship-alpha's body in the scene, which the ship world is drawn on top of
    derelict_ship: Option<BodyPtr<NoUserData>>,
    /// Size of the ship-alpha image in meters
    derelict_ship_size: Vec2,
}

/// Sprite that follows the derelict ship's body
#[derive(Component)]
struct DerelictShipSprite;

impl PhysicsWorlds {
    fn load() -> Self {
        let (scene, scene_json) = PhysicsWorld::load(SCENE_PATH);
        let (ship, _) = PhysicsWorld::load(SHIP_PATH);
        let ship_alpha_json = load_json(SHIP_ALPHA_PATH);

        // Example: drop a dynamic rectangle at each spawn point in the scene
        let mut derelict_ship = None;
        for body in scene_json["body"].as_array().into_iter().flatten() {
            let position = json_vec2(&body["position"]);
            match body["name"].as_str() {
                Some("spawn_player") => {
                    spawn_box(&scene.world, position, B2vec2::new(0.15, 0.23), B2vec2::zero());
                }
                Some("spawn_asteroid") => {
                    spawn_box(&scene.world, position, B2vec2::new(1.5, 1.2), B2vec2::zero());
                }
                Some("spawn_derelict_ship") => {
                    // ship-alpha is authored around the origin, so its body is moved to the spawn point
                    derelict_ship = ship_alpha_json["body"].get(0).map(|ship_body| {
                        let ship_body = create_body(&scene.world, ship_body);
                        ship_body.borrow_mut().set_transform(position, json_f32(&body["angle"]));
                        ship_body
                    });
                }
                _ => {}
            }
        }

        let corners = &ship_alpha_json["image"][0]["corners"];
        let derelict_ship_size = Vec2::new(json_extent(&corners["x"]), json_extent(&corners["y"]));

        Self { scene, ship, derelict_ship, derelict_ship_size }
    }
}

fn create_body(world: &B2worldPtr<NoUserData>, json: &Value) -> BodyPtr<NoUserData> {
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
        ..default()
    };
    let body = B2world::create_body(world.clone(), &body_def);

    for fixture in json["fixture"].as_array().into_iter().flatten() {
        let mut fixture_def = B2fixtureDef {
            density: json_f32(&fixture["density"]),
            friction: json_f32(&fixture["friction"]),
            restitution: json_f32(&fixture["restitution"]),
            is_sensor: fixture["sensor"].as_bool().unwrap_or(false),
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

fn spawn_box(world: &B2worldPtr<NoUserData>, position: B2vec2, half_size: B2vec2, center: B2vec2) -> BodyPtr<NoUserData> {
    let body_def = B2bodyDef {
        body_type: B2bodyType::B2DynamicBody,
        position,
        ..default()
    };
    let body = B2world::create_body(world.clone(), &body_def);

    let mut shape = B2polygonShape::default();
    shape.set_as_box_angle(half_size.x, half_size.y, center, 0.);
    B2body::create_fixture_by_shape(body.clone(), Rc::new(RefCell::new(shape)), 1.);

    body
}

fn load_json(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Distance between the smallest and largest number in a json array
fn json_extent(values: &Value) -> f32 {
    let values = values.as_array().into_iter().flatten().map(json_f32);
    let (min, max) = values.fold((f32::MAX, f32::MIN), |(min, max), v| (min.min(v), max.max(v)));
    (max - min).max(0.)
}

fn json_f32(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.) as f32
}

/// RUBE writes a zero vector as a plain 0 instead of an object
fn json_vec2(value: &Value) -> B2vec2 {
    B2vec2::new(json_f32(&value["x"]), json_f32(&value["y"]))
}

fn to_color(color: B2color) -> Color {
    Color::srgba(color.r, color.g, color.b, color.a)
}

/// Scene meters (Y up, origin at the top-left of the canvas) -> world translation
fn meters_to_world(p: Vec2) -> Vec2 {
    native_to_world(p.x * PIXELS_PER_METER, -p.y * PIXELS_PER_METER, 0.).truncate()
}

fn step_physics(worlds: NonSend<PhysicsWorlds>, time: Res<Time>) {
    worlds.scene.step(time.delta_secs());
    worlds.ship.step(time.delta_secs());
}

fn spawn_derelict_ship_sprite(mut commands: Commands, asset_server: Res<AssetServer>, worlds: NonSend<PhysicsWorlds>) {
    commands.spawn((
        Sprite {
            image: asset_server.load(SHIP_ALPHA_SPRITE),
            // Sized from the RUBE image so the art always lines up with its fixtures
            custom_size: Some(worlds.derelict_ship_size * PIXELS_PER_METER),
            ..default()
        },
        Transform::from_xyz(0., 0., 1.),
        DerelictShipSprite,
    ));
}

fn sync_derelict_ship_sprite(worlds: NonSend<PhysicsWorlds>, mut sprite: Single<&mut Transform, With<DerelictShipSprite>>) {
    let Some(body) = &worlds.derelict_ship else {
        return;
    };
    let body = body.borrow();
    let position = body.get_position();
    sprite.translation = meters_to_world(Vec2::new(position.x, position.y)).extend(sprite.translation.z);
    sprite.rotation = Quat::from_rotation_z(body.get_angle());
}

/// South button (A / cross) kicks a random dynamic body in the scene world in a random direction
fn impulse_random_body(gamepads: Query<&Gamepad>, worlds: NonSend<PhysicsWorlds>) {
    if !gamepads.iter().any(|gamepad| gamepad.just_pressed(GamepadButton::South)) {
        return;
    }

    let bodies: Vec<_> = worlds.scene.world.borrow().get_body_list().iter()
        .filter(|body| body.borrow().get_type() == B2bodyType::B2DynamicBody)
        .collect();
    if bodies.is_empty() {
        return;
    }

    let mut body = bodies[fastrand::usize(..bodies.len())].borrow_mut();
    let direction = Vec2::from_angle(fastrand::f32() * std::f32::consts::TAU);
    // Scaled by mass so light and heavy bodies get the same speed
    let impulse = direction * body.get_mass() * IMPULSE_SPEED;
    body.apply_linear_impulse_to_center(B2vec2::new(impulse.x, impulse.y), true);
}

fn toggle_physics_debug(keys: Res<ButtonInput<KeyCode>>, mut debug: ResMut<PhysicsDebug>) {
    if keys.just_pressed(KeyCode::KeyD) {
        *debug = match *debug {
            PhysicsDebug::NoDebug => PhysicsDebug::DebugScene,
            PhysicsDebug::DebugScene => PhysicsDebug::DebugShip,
            PhysicsDebug::DebugShip => PhysicsDebug::NoDebug,
        };
    }
}

fn draw_scene_debug(worlds: NonSend<PhysicsWorlds>, mut gizmos: Gizmos) {
    worlds.scene.draw(&mut gizmos, Isometry2d::IDENTITY);
}

fn draw_ship_debug(worlds: NonSend<PhysicsWorlds>, mut gizmos: Gizmos) {

    // The ship world follows the derelict ship's body in the scene
    let ship_placement = worlds.derelict_ship.as_ref().map_or(Isometry2d::IDENTITY, |body| {
        let body = body.borrow();
        let position = body.get_position();
        Isometry2d::new(Vec2::new(position.x, position.y), Rot2::radians(body.get_angle()))
    });
    worlds.ship.draw(&mut gizmos, ship_placement);
}

pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_non_send(PhysicsWorlds::load())
            .init_resource::<PhysicsDebug>()
            .insert_resource(Time::<Fixed>::from_hz(STEPS_PER_SECOND))
            .add_systems(Startup, spawn_derelict_ship_sprite)
            .add_systems(FixedUpdate, step_physics)
            .add_systems(Update, (
                sync_derelict_ship_sprite,
                impulse_random_body,
                toggle_physics_debug,
                draw_scene_debug.run_if(resource_equals(PhysicsDebug::DebugScene)),
                draw_ship_debug.run_if(resource_equals(PhysicsDebug::DebugShip)),
            ));
    }
}

