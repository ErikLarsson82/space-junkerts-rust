//! Bullets, and the auto rifle. Enemy ships fire bullets too, see enemy.rs. A bullet has no body: it looks along its
//! way for what it hits. It stuns an astronaut it hits, pushes whatever it hits, and tells what it hit, so an enemy
//! ship can take damage from it.
//! The auto rifle fires while Right trigger is held.
//! Not here: the sounds are in audio.rs.

use std::{collections::HashMap, f32::consts::FRAC_PI_2};

use bevy::prelude::*;

use crate::{
    ControllerInput, FreePower,
    battery_indicator::BatteryEmpty,
    enemy::EnemyShip,
    particles::{BULLET_GLANCE, BULLET_HIT, Burst},
    physics::{self, InWorld, PhysicsWorlds, WorldId, meters_to_world, prefab_mass, to_b2, to_vec2},
    player::{ASTRONAUT_PATH, Equipment, Player},
    stun::Stun,
};

const BULLET_ART: &str = "4x/bullet.png";
const BULLET_SECONDS: f32 = 2.;
const BULLET_STUN_SECONDS: f32 = 10.;
// A bullet changes the speed of an astronaut it hits by this much, in m/s, and pushes anything else as hard
const BULLET_PUSH_SPEED: f32 = 1.5;

// The auto rifle fires a bullet this often while the trigger is held, in seconds
const RIFLE_FIRE_SECONDS: f32 = 0.2;
// In m/s, on top of the speed of the astronaut
const RIFLE_BULLET_SPEED: f32 = 10.;
// How much of the astronaut's battery each bullet of the auto rifle uses
const RIFLE_POWER_PER_BULLET: f32 = 2.;
// A bullet starts this far in front of the middle of the astronaut, in meters, past the end of the rifle
const RIFLE_MUZZLE: f32 = 0.4;

/// A bullet flying through a world, see fly_bullets
#[derive(Component)]
struct Bullet {
    world: WorldId,
    /// In meters
    position: Vec2,
    /// In m/s
    velocity: Vec2,
    /// What fired it, which it flies through
    shooter: Entity,
    seconds_left: f32,
}

/// A bullet hit the body of `target`
#[derive(Message)]
pub(crate) struct BulletHit {
    pub(crate) target: Entity,
}

/// An astronaut fired the auto rifle, for the sound of it
#[derive(Message)]
pub(crate) struct RifleFired;

#[derive(Resource)]
struct BulletAssets {
    /// How hard a bullet pushes what it hits, in N·s
    impulse: f32,
}

fn load_bullet_assets(mut commands: Commands) {
    commands.insert_resource(BulletAssets {
        impulse: prefab_mass(ASTRONAUT_PATH) * BULLET_PUSH_SPEED,
    });
}

/// Fires a bullet from `position` in the world `id`, both in meters. It flies through the body of `shooter`.
pub(crate) fn spawn_bullet(
    commands: &mut Commands,
    asset_server: &AssetServer,
    id: WorldId,
    shooter: Entity,
    position: Vec2,
    velocity: Vec2,
) {
    // The art faces up
    let rotation = Quat::from_rotation_z(velocity.to_angle() - FRAC_PI_2);
    commands.spawn((
        Bullet { world: id, position, velocity, shooter, seconds_left: BULLET_SECONDS },
        Sprite::from_image(asset_server.load(BULLET_ART)),
        // In front of the bodies
        Transform::from_translation(meters_to_world(id, position).extend(1.5)).with_rotation(rotation),
        id.render_layers(),
    ));
}

/// Runs after each step. Moves the bullets on, and the ones that hit something push it, stun it if it is an
/// astronaut, and are gone.
#[allow(clippy::too_many_arguments)]
fn fly_bullets(
    mut commands: Commands,
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    assets: Res<BulletAssets>,
    mut bullets: Query<(Entity, &mut Bullet, &mut Transform)>,
    players: Query<(), With<Player>>,
    enemy_ships: Query<(), With<EnemyShip>>,
    mut stuns: MessageWriter<Stun>,
    mut hits: MessageWriter<BulletHit>,
) {
    for (entity, mut bullet, mut transform) in &mut bullets {
        bullet.seconds_left -= time.delta_secs();
        let to = bullet.position + bullet.velocity * time.delta_secs();
        let world = worlds.get(bullet.world);
        if let Some((body, point)) = world.ray_cast(bullet.shooter, to_b2(bullet.position), to_b2(to)) {
            let target = body.borrow().get_user_data().and_then(|data| data.entity);
            if let Some(target) = target {
                if players.contains(target) {
                    stuns.write(Stun { astronaut: target, seconds: Some(BULLET_STUN_SECONDS) });
                }
                hits.write(BulletHit { target });
            }
            // A spray back the way it came, a big one when it stunned or damaged what it hit
            let impact = target.is_some_and(|target| players.contains(target) || enemy_ships.contains(target));
            commands.trigger(Burst {
                world: bullet.world,
                position: to_vec2(point),
                velocity: to_vec2(body.borrow().get_linear_velocity_from_world_point(point)),
                direction: -bullet.velocity,
                style: if impact { BULLET_HIT } else { BULLET_GLANCE },
            });
            let impulse = bullet.velocity.normalize_or_zero() * assets.impulse;
            body.borrow_mut().apply_linear_impulse(to_b2(impulse), point, true);
            commands.entity(entity).despawn();
        } else if bullet.seconds_left <= 0. {
            commands.entity(entity).despawn();
        } else {
            bullet.position = to;
            transform.translation = meters_to_world(bullet.world, to).extend(transform.translation.z);
        }
    }
}

/// Right trigger fires the auto rifle, one bullet every RIFLE_FIRE_SECONDS for as long as it is held, straight ahead
fn fire_rifles(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    // When each astronaut can fire again, in seconds since the start
    mut ready_at: Local<HashMap<Entity, f32>>,
    mut players: Query<(Entity, &mut Player, &InWorld, &ControllerInput)>,
    mut fired: MessageWriter<RifleFired>,
    mut tried_empty: MessageWriter<BatteryEmpty>,
    free: Res<FreePower>,
) {
    let now = time.elapsed_secs();
    for (entity, mut player, in_world, controller_input) in &mut players {
        if player.in_hands != Some(Equipment::AutoRifle) || !controller_input.use_held {
            continue;
        }
        if ready_at.get(&entity).is_some_and(|ready| now < *ready) {
            continue;
        }
        // Each bullet takes its charge from the astronaut's battery
        if !player.use_power(RIFLE_POWER_PER_BULLET, free.0) {
            if controller_input.use_pressed {
                tried_empty.write(BatteryEmpty(entity));
            }
            continue;
        }
        let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
            continue;
        };
        let body = body.borrow();
        // The astronaut faces right in its art
        let forward = Vec2::from_angle(body.get_angle());
        let muzzle = to_vec2(body.get_position()) + forward * RIFLE_MUZZLE;
        let velocity = forward * RIFLE_BULLET_SPEED + to_vec2(body.get_linear_velocity());
        spawn_bullet(&mut commands, &asset_server, in_world.0, entity, muzzle, velocity);
        ready_at.insert(entity, now + RIFLE_FIRE_SECONDS);
        fired.write(RifleFired);
    }
}

pub(crate) struct BulletsPlugin;

impl Plugin for BulletsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BulletHit>()
            .add_message::<RifleFired>()
            .add_systems(Startup, load_bullet_assets)
            .add_systems(FixedUpdate, fly_bullets.after(physics::step_physics))
            .add_systems(Update, fire_rifles);
    }
}
