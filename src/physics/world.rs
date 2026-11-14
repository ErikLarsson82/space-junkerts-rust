use std::{cell::RefCell, collections::HashMap, rc::Rc};

use bevy::{camera::visibility::RenderLayers, prelude::*};
use box2d_rs::{
    b2_body::BodyPtr,
    b2_collision::{B2AABB, b2_test_overlap_shapes},
    b2_fixture::FixturePtr,
    b2_joint::{B2JointDefEnum, B2jointPtr},
    b2_math::B2vec2,
    b2_world::{B2world, B2worldPtr},
    b2rs_common::UserDataType,
    joints::{b2_distance_joint::B2distanceJointDef, b2_revolute_joint::B2revoluteJointDef, b2_weld_joint::B2weldJointDef},
};
use serde_json::Value;

use crate::{interact::Action, ship_modules::{PortName, Side}};

use super::{
    debug::{DebugDrawBuffer, attach_debug_draw},
    hits::{HitLog, attach_hit_log},
    rube::{
        RubeAction, RubeImage, add_docking_port, create_body, extension_ports, interactables_json, json_custom_bool,
        json_f32, json_vec2, load_json, marked_circles_json, power_indicators_json, prefab_body_json, rube_derelict_image, rube_image,
    },
    to_b2, to_vec2,
};

/// Name of the world file the game starts in. Other worlds are named by the portals that lead into them.
pub(crate) const DEEP_SPACE_NAME: &str = "deep-space";

// The worlds are this far apart in bevy world units, see WorldId::origin
const WORLD_SPACING: f32 = 10_000.;

// A body that is moved clear of what it overlaps, see move_clear, is tried on rings this far apart round where it was,
// out to this far away, in meters, with a spot this far apart on each ring
const CLEAR_RING_STEP: f32 = 0.1;
const CLEAR_SEARCH_RADIUS: f32 = 3.;
const CLEAR_SPOT_SPACING: f32 = 0.1;

/// Every world is simulated all the time. Deep space is in the main view, and each player's minimap shows its world.
/// Worlds are created while the game runs, and several can come from the same RUBE file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) struct WorldId(usize);

impl WorldId {
    pub(crate) const DEEP_SPACE: WorldId = WorldId(0);
    /// 1 is skipped, see render_layers
    const FIRST_CREATED: usize = 2;

    /// Each world renders on its own layer, so a camera picks a world by picking a layer.
    /// The id is the layer, and layer 1 is the HUD.
    pub(crate) fn render_layers(self) -> RenderLayers {
        RenderLayers::layer(self.0)
    }

    /// Where the world is drawn in bevy world units. Each world has its own place, so a camera looking at one
    /// world never sees another, and the gizmos drawn for one world only show up in that world.
    pub(crate) fn origin(self) -> Vec2 {
        Vec2::X * self.0 as f32 * WORLD_SPACING
    }
}

/// Which world an entity's body lives in. The body itself is in that world's `bodies`.
#[derive(Component)]
pub(crate) struct InWorld(pub(crate) WorldId);

/// What a body knows about the game
#[derive(Default, Clone, Debug)]
pub(crate) struct BodyData {
    /// The entity the body drives. Set by load_prefab, the bodies of a world file have no entity.
    pub(crate) entity: Option<Entity>,
}

/// What a fixture is for, from the custom properties set on it in RUBE
#[derive(Default, Clone, Debug)]
pub(crate) struct FixtureData {
    /// The jaws of a claw module, see claw.rs
    pub(crate) chomp_area: bool,
}

#[derive(Default, Clone)]
pub(crate) struct UserData;
impl UserDataType for UserData {
    type Fixture = FixtureData;
    type Body = BodyData;
    type Joint = ();
}

/// A body named spawn_* in a world file. It marks a place and is not created as a body.
pub(crate) struct Spawn {
    pub(crate) name: String,
    pub(crate) position: B2vec2,
    pub(crate) angle: f32,
    /// What it spawns is derelict, from the custom property `derelict`
    pub(crate) derelict: bool,
}

/// A circle the player can interact with.
/// Authored in RUBE as a circle sensor fixture with one of the custom properties in RubeAction.
pub(crate) struct InteractableDef {
    /// Relative to the body the sensor is on
    pub(crate) center: B2vec2,
    pub(crate) radius: f32,
    pub(crate) action: Action,
}

impl InteractableDef {
    /// `portal` gives the world a portal leads to, from the name of its world file
    fn new(circle: &Value, action: RubeAction, portal: impl FnOnce(&str) -> Option<WorldId>) -> Option<Self> {
        Some(Self {
            center: json_vec2(&circle["center"]),
            radius: json_f32(&circle["radius"]),
            action: match action {
                RubeAction::Portal(name) => Action::Portal(portal(name)?),
                RubeAction::Cargo => Action::Cargo,
                RubeAction::Battery(charge) => Action::Battery(charge),
                RubeAction::Terminal => Action::Terminal,
                RubeAction::Deposit => Action::Deposit,
            },
        })
    }
}

/// What load_prefab found in a RUBE file besides the body
pub(crate) struct Prefab {
    /// The image to draw the body with, if it has one
    pub(crate) image: Option<RubeImage>,
    /// A portal among them leads into a world of its own, which was created along with the body
    pub(crate) interactables: Vec<InteractableDef>,
    /// Where its power indicators are, relative to the body
    pub(crate) power_indicators: Vec<B2vec2>,
    /// The art to draw the body with while it is derelict, if it has some
    pub(crate) derelict_image: Option<RubeImage>,
    /// Its docking ports, by the side they are on, relative to the body. Each has a sensor on the body.
    pub(crate) extension_ports: Vec<(PortName, B2vec2)>,
}

/// A joint that keeps an entity's body holding on to another body
pub(crate) struct Grip {
    joint: B2jointPtr<UserData>,
    held: BodyPtr<UserData>,
}

/// What holds the two bodies of a link together
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum LinkKind {
    /// Rigid, they move as one. Carries no power.
    Weld,
    /// A rope, slack until it is stretched to its length. Carries power, see power.rs.
    Tether,
    /// Two ship modules made one ship: rigid as a weld, and carries power and shares storage as a tether. See
    /// ship_modules.rs.
    Dock,
}

impl LinkKind {
    /// Power goes along it, and what it joins counts as tethered together
    pub(crate) fn carries_power(self) -> bool {
        matches!(self, LinkKind::Tether | LinkKind::Dock)
    }
}

/// A joint the players made between two bodies
pub(crate) struct Link {
    pub(crate) kind: LinkKind,
    joint: B2jointPtr<UserData>,
    pub(crate) a: BodyPtr<UserData>,
    pub(crate) b: BodyPtr<UserData>,
    /// Where it is attached to each body, relative to the body
    local_a: B2vec2,
    local_b: B2vec2,
    /// Seconds a tether has been pulled harder than it holds, less the time since. See strain_tethers.
    pub(crate) strain: f32,
    /// How a weld is turned, relative to body a, in radians
    angle_a: f32,
    /// The sprite that shows a weld, see welder.rs
    pub(crate) mark: Option<Entity>,
}

impl Link {
    /// Where it is attached to each body, in world meters
    pub(crate) fn ends(&self) -> (B2vec2, B2vec2) {
        (self.a.borrow().get_world_point(self.local_a), self.b.borrow().get_world_point(self.local_b))
    }

    /// Where a weld's sprite goes: where it is attached to body a, in world meters, and how it is turned
    pub(crate) fn mark_place(&self) -> (B2vec2, f32) {
        let a = self.a.borrow();
        (a.get_world_point(self.local_a), a.get_angle() + self.angle_a)
    }

    /// How hard the joint pulled the bodies together in the last step, in newtons. `inv_dt` is 1 / the step.
    pub(crate) fn pull(&self, inv_dt: f32) -> f32 {
        self.joint.borrow().get_reaction_force(inv_dt).length()
    }

    fn joins(&self, a: &BodyPtr<UserData>, b: &BodyPtr<UserData>) -> bool {
        (Rc::ptr_eq(&self.a, a) && Rc::ptr_eq(&self.b, b)) || (Rc::ptr_eq(&self.a, b) && Rc::ptr_eq(&self.b, a))
    }
}

pub(crate) struct PhysicsWorld {
    /// The RUBE file it was made from, without folder and extension
    pub(crate) name: String,
    pub(crate) world: B2worldPtr<UserData>,
    /// Bodies that drive an entity. BodyPtr is an Rc, so it can't be stored in a component.
    pub(crate) bodies: HashMap<Entity, BodyPtr<UserData>>,
    /// By the entity that is holding on
    grips: HashMap<Entity, Grip>,
    pub(crate) links: Vec<Link>,
    /// The interactables in the world file, with their centers in world meters. Emptied by spawn_world.
    pub(crate) interactables: Vec<InteractableDef>,
    /// Emptied by spawn_world
    pub(crate) spawns: Vec<Spawn>,
    /// Where the raw material bars of the module round the world go, in world meters, see material_bars.rs. From the
    /// circle fixtures with the custom bool raw_material_indicator. Emptied by spawn_world.
    pub(crate) material_indicators: Vec<Vec2>,
    /// Where players spawn, if the world file has a spawn_player. Set by spawn_world.
    pub(crate) player_spawn: Option<(B2vec2, f32)>,
    /// Box around the positions of the bodies in the world file, in meters
    pub(crate) area: Rect,
    /// The image in the world file, drawn behind everything in this world
    pub(crate) backdrop: Option<RubeImage>,
    pub(crate) debug_draw: Rc<RefCell<DebugDrawBuffer>>,
    /// How hard bodies hit each other in the last step
    pub(crate) hits: Rc<RefCell<HitLog>>,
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

        let mut interactables = Vec::new();
        let mut spawns = Vec::new();
        let mut material_indicators = Vec::new();
        let mut area = Rect::EMPTY;
        for body_json in json["body"].as_array().into_iter().flatten() {
            let body_name = body_json["name"].as_str().unwrap_or_default();
            if body_name.starts_with("spawn_") {
                spawns.push(Spawn {
                    name: body_name.to_owned(),
                    position: json_vec2(&body_json["position"]),
                    angle: json_f32(&body_json["angle"]),
                    derelict: json_custom_bool(body_json, "derelict"),
                });
                continue;
            }
            let body = create_body(&world, body_json, 1.);
            area = area.union_point(to_vec2(body.borrow().get_position()));
            for (circle, action) in interactables_json(body_json) {
                // A portal in a world file leads back out
                let portal = |to_name: &str| match outside {
                    Some((outside_name, outside)) if outside_name == to_name => Some(outside),
                    _ => {
                        warn!("{name} has a portal to {to_name}, which is not the world outside it");
                        None
                    }
                };
                if let Some(mut interactable) = InteractableDef::new(circle, action, portal) {
                    // The bodies in a world file are assumed to stay where they are
                    interactable.center = body.borrow().get_world_point(interactable.center);
                    interactables.push(interactable);
                }
            }
            for center in marked_circles_json(body_json, "raw_material_indicator") {
                material_indicators.push(to_vec2(body.borrow().get_world_point(center)));
            }
        }

        let debug_draw = attach_debug_draw(&world);
        let hits = attach_hit_log(&world);

        Self {
            name: name.to_owned(),
            world,
            bodies: HashMap::new(),
            grips: HashMap::new(),
            links: Vec::new(),
            interactables,
            spawns,
            material_indicators,
            player_spawn: None,
            area,
            backdrop: rube_image(&json),
            debug_draw,
            hits,
            velocity_iterations: json["velocityIterations"].as_i64().unwrap_or(8) as i32,
            position_iterations: json["positionIterations"].as_i64().unwrap_or(3) as i32,
        }
    }

    /// Destroys the body of an entity. Must not be called during a step.
    pub(crate) fn remove(&mut self, entity: Entity) {
        if let Some(body) = self.bodies.remove(&entity) {
            // Box2d destroys the joints of a body along with it
            self.grips.retain(|holder, grip| *holder != entity && !Rc::ptr_eq(&grip.held, &body));
            self.links.retain(|link| !Rc::ptr_eq(&link.a, &body) && !Rc::ptr_eq(&link.b, &body));
            self.world.borrow_mut().destroy_body(body);
        }
    }

    /// The first solid fixture on the way from one point to another, and where it is hit.
    /// The body of `entity` is not in the way.
    pub(crate) fn ray_cast(&self, entity: Entity, from: B2vec2, to: B2vec2) -> Option<(BodyPtr<UserData>, B2vec2)> {
        let own = self.bodies.get(&entity);
        let mut closest = None;
        let callback = |fixture: FixturePtr<UserData>, point: B2vec2, _normal: B2vec2, fraction: f32| {
            let body = fixture.borrow().get_body();
            if fixture.borrow().is_sensor() || own.is_some_and(|own| Rc::ptr_eq(own, &body)) {
                // Not in the way
                return -1.;
            }
            closest = Some((body, point));
            // Shortens the ray to here, so only closer fixtures are reported from now on
            fraction
        };
        self.world.borrow().ray_cast(callback, from, to);
        closest
    }

    /// Whether nothing solid is in the box that reaches `half_size` out from `center` each way, in meters
    pub(crate) fn is_clear(&self, center: Vec2, half_size: Vec2) -> bool {
        let mut clear = true;
        let aabb = B2AABB { lower_bound: to_b2(center - half_size), upper_bound: to_b2(center + half_size) };
        let callback = |fixture: FixturePtr<UserData>| {
            if fixture.borrow().is_sensor() {
                return true;
            }
            clear = false;
            // Stops looking
            false
        };
        self.world.borrow().query_aabb(callback, aabb);
        clear
    }

    /// Moves the body of `entity` to the closest spot to where it is, without turning it, where none of its fixtures
    /// overlap anything solid of another body. Tried on rings further and further out, up to CLEAR_SEARCH_RADIUS, and
    /// left where it was if no spot is clear. Whether it ended up clear. Must not be called during a step.
    pub(crate) fn move_clear(&self, entity: Entity) -> bool {
        let Some(body) = self.bodies.get(&entity) else {
            return false;
        };
        let (start, angle) = {
            let body = body.borrow();
            (to_vec2(body.get_position()), body.get_angle())
        };
        if !self.overlaps(body) {
            return true;
        }
        let rings = (CLEAR_SEARCH_RADIUS / CLEAR_RING_STEP) as usize;
        for ring in 1..=rings {
            let radius = ring as f32 * CLEAR_RING_STEP;
            let spots = ((radius * std::f32::consts::TAU / CLEAR_SPOT_SPACING) as usize).max(8);
            for spot in 0..spots {
                let at = start + Vec2::from_angle(spot as f32 / spots as f32 * std::f32::consts::TAU) * radius;
                body.borrow_mut().set_transform(to_b2(at), angle);
                if !self.overlaps(body) {
                    return true;
                }
            }
        }
        body.borrow_mut().set_transform(to_b2(start), angle);
        false
    }

    /// Whether any solid fixture of `body` overlaps a solid fixture of another body, where they are now
    fn overlaps(&self, body: &BodyPtr<UserData>) -> bool {
        let (fixtures, transform) = {
            let body = body.borrow();
            (body.get_fixture_list().iter().collect::<Vec<_>>(), body.get_transform())
        };
        for fixture in fixtures {
            let (shape, aabb) = {
                let fixture = fixture.borrow();
                if fixture.is_sensor() {
                    continue;
                }
                (fixture.get_shape(), fixture.get_aabb(0))
            };
            let mut overlaps = false;
            let callback = |other: FixturePtr<UserData>| {
                let other = other.borrow();
                let other_body = other.get_body();
                if other.is_sensor() || Rc::ptr_eq(&other_body, body) {
                    return true;
                }
                let other_shape = other.get_shape();
                let other_transform = other_body.borrow().get_transform();
                for child in 0..other_shape.get_child_count() {
                    if b2_test_overlap_shapes(shape.clone(), 0, other_shape.clone(), child, transform, other_transform) {
                        overlaps = true;
                        // Stops looking
                        return false;
                    }
                }
                true
            };
            self.world.borrow().query_aabb(callback, aabb);
            if overlaps {
                return true;
            }
        }
        false
    }

    pub(crate) fn is_holding(&self, entity: Entity) -> bool {
        self.grips.contains_key(&entity)
    }

    /// The body `entity` holds on to, and how many hold on to it, `entity` too. None while it holds on to nothing.
    pub(crate) fn held_with(&self, entity: Entity) -> Option<(&BodyPtr<UserData>, usize)> {
        let held = &self.grips.get(&entity)?.held;
        Some((held, self.grips.values().filter(|grip| Rc::ptr_eq(&grip.held, held)).count()))
    }

    /// Makes the body of `entity` hold on to the first thing on the way from one point to another.
    /// It can still turn around the point it holds on to.
    pub(crate) fn grab(&mut self, entity: Entity, from: B2vec2, to: B2vec2) {
        let Some(body) = self.bodies.get(&entity).cloned() else {
            return;
        };
        let Some((held, point)) = self.ray_cast(entity, from, to) else {
            return;
        };
        let mut joint_def = B2revoluteJointDef::default();
        joint_def.initialize(body, held.clone(), point);
        // Without this the body could swing straight through what it holds on to
        joint_def.base.collide_connected = true;
        let joint = self.world.borrow_mut().create_joint(&B2JointDefEnum::RevoluteJoint(joint_def));
        self.grips.insert(entity, Grip { joint, held });
    }

    /// Must not be called during a step
    pub(crate) fn release(&mut self, entity: Entity) {
        if let Some(grip) = self.grips.remove(&entity) {
            self.world.borrow_mut().destroy_joint(grip.joint);
        }
    }

    /// A solid body other than the ones in `except` that is within `radius` of a point, all in meters
    pub(crate) fn body_near(&self, point: B2vec2, radius: f32, except: &[&BodyPtr<UserData>]) -> Option<BodyPtr<UserData>> {
        self.bodies_near(point, radius, except).into_iter().next()
    }

    /// Every solid body other than the ones in `except` that is within `radius` of a point, all in meters
    pub(crate) fn bodies_near(&self, point: B2vec2, radius: f32, except: &[&BodyPtr<UserData>]) -> Vec<BodyPtr<UserData>> {
        // Points on two rings round the point, and the point itself
        let samples: Vec<B2vec2> = std::iter::once(point)
            .chain((0..16).map(|i| {
                let ring = if i % 2 == 0 { radius } else { radius / 2. };
                point + to_b2(Vec2::from_angle(i as f32 / 16. * std::f32::consts::TAU) * ring)
            }))
            .collect();
        let aabb = B2AABB {
            lower_bound: point - B2vec2::new(radius, radius),
            upper_bound: point + B2vec2::new(radius, radius),
        };
        let mut found: Vec<BodyPtr<UserData>> = Vec::new();
        let callback = |fixture: FixturePtr<UserData>| {
            let fixture = fixture.borrow();
            let body = fixture.get_body();
            let skipped = fixture.is_sensor()
                || except.iter().any(|except| Rc::ptr_eq(except, &body))
                // A body with several fixtures there is only found once
                || found.iter().any(|found| Rc::ptr_eq(found, &body));
            if !skipped && samples.iter().any(|sample| fixture.test_point(*sample)) {
                found.push(body);
            }
            true
        };
        self.world.borrow().query_aabb(callback, aabb);
        found
    }

    pub(crate) fn is_welded(&self, a: &BodyPtr<UserData>, b: &BodyPtr<UserData>) -> bool {
        self.links.iter().any(|link| link.kind == LinkKind::Weld && link.joins(a, b))
    }

    /// Joins two bodies rigidly the way they are now, at a point in world meters. `angle` is how the weld is turned,
    /// and `mark` the sprite that shows it, which follows it about. Must not be called during a step.
    pub(crate) fn weld(&mut self, a: BodyPtr<UserData>, b: BodyPtr<UserData>, at: B2vec2, angle: f32, mark: Option<Entity>) {
        self.join_rigidly(LinkKind::Weld, a, b, at, angle, mark);
    }

    /// Docks two ship modules together the way they are now, at a point in world meters, see LinkKind::Dock.
    /// Must not be called during a step.
    pub(crate) fn dock(&mut self, a: BodyPtr<UserData>, b: BodyPtr<UserData>, at: B2vec2) {
        let angle = a.borrow().get_angle();
        self.join_rigidly(LinkKind::Dock, a, b, at, angle, None);
    }

    fn join_rigidly(&mut self, kind: LinkKind, a: BodyPtr<UserData>, b: BodyPtr<UserData>, at: B2vec2, angle: f32, mark: Option<Entity>) {
        let mut joint_def = B2weldJointDef::default();
        joint_def.initialize(a.clone(), b.clone(), at);
        let joint = self.world.borrow_mut().create_joint(&B2JointDefEnum::WeldJoint(joint_def));
        let (local_a, local_b) = (a.borrow().get_local_point(at), b.borrow().get_local_point(at));
        let angle_a = angle - a.borrow().get_angle();
        self.links.push(Link { kind, joint, a, b, local_a, local_b, strain: 0., angle_a, mark });
    }

    /// Ties two bodies together with a rope of `length` meters, from a point in world meters on each.
    /// Must not be called during a step.
    pub(crate) fn tether(&mut self, a: BodyPtr<UserData>, b: BodyPtr<UserData>, at_a: B2vec2, at_b: B2vec2, length: f32) {
        let mut joint_def = B2distanceJointDef::default();
        joint_def.initialize(a.clone(), b.clone(), at_a, at_b);
        // Any length up to the full rope, and no spring in between
        joint_def.length = length;
        joint_def.min_length = 0.;
        joint_def.max_length = length;
        joint_def.stiffness = 0.;
        joint_def.damping = 0.;
        // What is tied together still bumps into each other
        joint_def.base.collide_connected = true;
        let joint = self.world.borrow_mut().create_joint(&B2JointDefEnum::DistanceJoint(joint_def));
        let (local_a, local_b) = (a.borrow().get_local_point(at_a), b.borrow().get_local_point(at_b));
        self.links.push(Link { kind: LinkKind::Tether, joint, a, b, local_a, local_b, strain: 0., angle_a: 0., mark: None });
    }

    /// The entities tied to `entity` by tethers or docks, directly or through others in between. Not `entity` itself.
    pub(crate) fn tethered(&self, entity: Entity) -> Vec<Entity> {
        self.linked(entity, LinkKind::carries_power)
    }

    /// The ship modules docked to `entity`, directly or through others in between: the rest of its ship. Not `entity`
    /// itself.
    pub(crate) fn docked(&self, entity: Entity) -> Vec<Entity> {
        self.linked(entity, |kind| kind == LinkKind::Dock)
    }

    /// The entities joined to `entity` by the kinds of links `kinds` lets through, directly or through others in
    /// between. Not `entity` itself.
    fn linked(&self, entity: Entity, kinds: impl Fn(LinkKind) -> bool) -> Vec<Entity> {
        let body_entity = |body: &BodyPtr<UserData>| body.borrow().get_user_data().and_then(|data| data.entity);
        let ends: Vec<(Entity, Entity)> = self.links.iter()
            .filter(|link| kinds(link.kind))
            .filter_map(|link| Some((body_entity(&link.a)?, body_entity(&link.b)?)))
            .collect();

        let mut found = vec![entity];
        let mut next = 0;
        while let Some(&at) = found.get(next) {
            next += 1;
            for &(a, b) in &ends {
                let other = if a == at { b } else if b == at { a } else { continue };
                if !found.contains(&other) {
                    found.push(other);
                }
            }
        }
        found.remove(0);
        found
    }

    /// The index of the tether whose second end is on `body`
    pub(crate) fn tether_to(&self, body: &BodyPtr<UserData>) -> Option<usize> {
        self.links.iter().position(|link| link.kind == LinkKind::Tether && Rc::ptr_eq(&link.b, body))
    }

    /// Takes away a link, and gives it back. Must not be called during a step.
    pub(crate) fn unlink(&mut self, index: usize) -> Link {
        let link = self.links.remove(index);
        self.world.borrow_mut().destroy_joint(link.joint.clone());
        link
    }

    /// Makes the body of `entity` weigh `mass` kg, spread over its fixtures the way it was
    pub(crate) fn set_mass(&self, entity: Entity, mass: f32) {
        let Some(body) = self.bodies.get(&entity) else {
            return;
        };
        let mut body = body.borrow_mut();
        let factor = mass / body.get_mass();
        for fixture in body.get_fixture_list().iter() {
            let density = fixture.borrow().get_density();
            fixture.borrow_mut().set_density(density * factor);
        }
        body.reset_mass_data();
    }

    pub(crate) fn step(&self, dt: f32) {
        self.hits.borrow_mut().0.clear();
        self.world.borrow_mut().step(dt, self.velocity_iterations, self.position_iterations);
        // A body and what it holds on to touch, see grab, and push each other apart every step while they do. That is
        // no hit, so only what either of them hits besides each other is left.
        let grips: Vec<(&BodyPtr<UserData>, &BodyPtr<UserData>)> = self.grips.iter()
            .filter_map(|(holder, grip)| Some((self.bodies.get(holder)?, &grip.held)))
            .collect();
        self.hits.borrow_mut().0.retain(|hit| !grips.iter().any(|(holder, held)| hit.is_between(holder, held)));
    }
}

/// All box2d worlds. box2d-rs is built on Rc<RefCell>, so this has to be a non-send resource.
pub(crate) struct PhysicsWorlds {
    pub(crate) worlds: HashMap<WorldId, PhysicsWorld>,
    next_id: usize,
}

impl PhysicsWorlds {
    /// Only deep space exists at the start, the other worlds are created by the things spawned in it
    pub(crate) fn load() -> Self {
        let deep_space = PhysicsWorld::load(DEEP_SPACE_NAME, None);
        Self {
            worlds: HashMap::from([(WorldId::DEEP_SPACE, deep_space)]),
            next_id: WorldId::FIRST_CREATED,
        }
    }

    pub(crate) fn get(&self, id: WorldId) -> &PhysicsWorld {
        &self.worlds[&id]
    }

    pub(crate) fn get_mut(&mut self, id: WorldId) -> &mut PhysicsWorld {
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

    /// Adds the body of a RUBE file to a world, as the body of `entity`. Prefabs are authored around the origin,
    /// and `scale` makes everything in it that many times as big around the origin.
    /// A portal on the body gets a new world of its own to lead into, made from the file it names, or from the world
    /// file `inside` instead when there is one, for prefabs that share a body but not an inside.
    /// The extension ports on the sides in `left_out` are left off the body.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn load_prefab(
        &mut self,
        id: WorldId,
        entity: Entity,
        path: &str,
        position: B2vec2,
        angle: f32,
        scale: f32,
        left_out: &[Side],
        inside: Option<&str>,
    ) -> Option<Prefab> {
        let json = load_json(path);
        let image = rube_image(&json).map(|image| image.scaled(scale));
        let derelict_image = rube_derelict_image(&json).map(|image| image.scaled(scale));
        let body_json = prefab_body_json(&json)?;
        let interactables = interactables_json(body_json)
            .filter_map(|(circle, action)| {
                let portal = |name: &str| Some(self.create_inside(inside.unwrap_or(name), id));
                let mut interactable = InteractableDef::new(circle, action, portal)?;
                interactable.center = scale * interactable.center;
                interactable.radius *= scale;
                Some(interactable)
            })
            .collect();

        let power_indicators = power_indicators_json(body_json).map(|center| scale * center).collect();
        let extension_ports: Vec<(PortName, B2vec2)> = extension_ports(path, &json).into_iter()
            .filter_map(|(name, at)| match PortName::from_rube(&name) {
                Some(port) if left_out.contains(&port.side) => None,
                Some(port) => Some((port, scale * at)),
                None => {
                    warn!("{path}: extension port {name} is not on the north, south, east or west side");
                    None
                }
            })
            .collect();

        let world = self.get_mut(id);
        let body = create_body(&world.world, body_json, scale);
        for (port, at) in &extension_ports {
            add_docking_port(&body, *at, port.side.turn());
        }
        body.borrow_mut().set_transform(position, angle);
        // So whatever touches the body can tell which entity it touched
        let mut data = body.borrow().get_user_data().unwrap_or_default();
        data.entity = Some(entity);
        body.borrow_mut().set_user_data(&data);
        world.bodies.insert(entity, body);
        Some(Prefab { image, interactables, power_indicators, derelict_image, extension_ports })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An astronaut put right in the middle of a cargo module is moved out to a spot where it touches nothing, close by
    #[test]
    fn moves_a_body_clear_of_what_it_overlaps() {
        let mut worlds = PhysicsWorlds::load();
        let (module, astronaut) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let at = B2vec2::new(10., -10.);
        worlds.load_prefab(WorldId::DEEP_SPACE, module, "assets/cargo-module.json", at, 0., 1., &[], None).unwrap();
        worlds.load_prefab(WorldId::DEEP_SPACE, astronaut, "assets/astronaut.json", at, 0., 1., &[], None).unwrap();
        let world = worlds.get(WorldId::DEEP_SPACE);
        let body = world.bodies[&astronaut].clone();
        assert!(world.overlaps(&body));

        assert!(world.move_clear(astronaut));
        assert!(!world.overlaps(&body));
        assert!(to_vec2(body.borrow().get_position()).distance(to_vec2(at)) < 2.);
    }
}
