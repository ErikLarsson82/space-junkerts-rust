use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{NATIVE, interact, native_to_world};

mod debug;
mod rube;
mod spawn;
mod world;

pub(crate) use debug::PhysicsDebug;
pub(crate) use spawn::spawn_player;
pub(crate) use world::{InWorld, InteractableDef, PhysicsWorld, PhysicsWorlds, UserData, WorldId};

/// Screen pixels (on the 4x canvas) per box2d meter, so 20 px of 1x art is 1 m.
/// A RUBE image has to be scaled to its 1x pixel height / 20 to be drawn at its own size.
pub(crate) const PIXELS_PER_METER: f32 = 80.;
const STEPS_PER_SECOND: f64 = 60.;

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

pub(crate) fn step_physics(
    mut commands: Commands,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    ship_alphas: Query<(Entity, &InWorld), With<spawn::ShipAlpha>>,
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
