use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{NATIVE, interact, native_to_world};

mod debug;
mod hits;
mod rube;
mod spawn;
mod world;

pub(crate) use debug::PhysicsDebug;
pub(crate) use rube::{asteroid_chutes, circle_with, drill_tips, extension_ports, load_json, prefab_mass, turret_nozzles};
pub(crate) use spawn::{
    Asteroid, CARGO_MODULE_PATH, CargoModule, DRILL_STATION_PATH, RawMaterial, ShipAlpha,
    FLYABLE_SHIP, MINING_SHIP, SHIP_HALF_SIZE, WIDE_FRAME_MODULE_PATH, WideFrameModule, free_spot, plain_cargo_module, prefab_sprite,
    spawn_player,
    spawn_prefab, spawn_prefab_scaled, spawn_role_module, spawn_ship,
};
pub(crate) use world::{InWorld, InteractableDef, LinkKind, PhysicsWorld, PhysicsWorlds, UserData, WorldId};

/// Screen pixels (on the 4x canvas) per box2d meter, so 20 px of 1x art is 1 m.
/// A RUBE image has to be scaled to its 1x pixel height / 20 to be drawn at its own size.
pub(crate) const PIXELS_PER_METER: f32 = 80.;
/// Pixels of 1x art per box2d meter
pub(crate) const ART_PIXELS_PER_METER: f32 = 20.;
const STEPS_PER_SECOND: f64 = 60.;
/// The space cloud slows everything down until it stops, so nothing floats around forever.
/// The damping it adds to the speed and the turning of every body, per second. 0 turns it off.
/// At 0.5 a body loses about 40% of its speed each second, and an astronaut's top speed is 10 m/s.
pub(crate) const SPACE_DRAG: f32 = 0.5;

pub(crate) fn to_vec2(v: B2vec2) -> Vec2 {
    Vec2::new(v.x, v.y)
}

pub(crate) fn to_b2(v: Vec2) -> B2vec2 {
    B2vec2::new(v.x, v.y)
}

/// Meters in the world `id` (Y up, origin at the top-left of the canvas) -> bevy world translation
pub(crate) fn meters_to_world(id: WorldId, p: Vec2) -> Vec2 {
    native_to_world(p.x * PIXELS_PER_METER, -p.y * PIXELS_PER_METER, 0.).truncate() + id.origin()
}

/// Bevy world translation -> meters in the world `id`, the reverse of meters_to_world
pub(crate) fn world_to_meters(id: WorldId, p: Vec2) -> Vec2 {
    let p = p - id.origin();
    Vec2::new(p.x + NATIVE.x / 2., p.y - NATIVE.y / 2.) / PIXELS_PER_METER
}

pub(crate) fn step_physics(worlds: NonSend<PhysicsWorlds>, time: Res<Time>) {
    for world in worlds.worlds.values() {
        world.step(time.delta_secs());
    }
}

/// Moves every entity that has a body to where its body is
pub(crate) fn sync_bodies(worlds: NonSend<PhysicsWorlds>, mut entities: Query<(Entity, &InWorld, &mut Transform)>) {
    for (entity, in_world, mut transform) in &mut entities {
        let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
            continue;
        };
        let body = body.borrow();
        transform.translation = meters_to_world(in_world.0, to_vec2(body.get_position())).extend(transform.translation.z);
        transform.rotation = Quat::from_rotation_z(body.get_angle());
    }
}

pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_non_send(PhysicsWorlds::load())
            .insert_resource(Time::<Fixed>::from_hz(STEPS_PER_SECOND))
            .add_plugins((spawn::SpawnPlugin, debug::DebugPlugin))
            .add_systems(FixedUpdate, step_physics)
            // After interacting, so a player that went through a portal is drawn where it arrived
            .add_systems(Update, sync_bodies.after(interact::interact));
    }
}
