//! Enemy ships. A fake distress call sent from a terminal lures one into deep space. It is docile at first: it drifts
//! about slowly and looks around. Once it sees an astronaut in a cone in front of it, it turns hostile for good. It
//! hunts the closest astronaut, and shoots bursts of BURST_BULLETS at it, from one gun and then the next. Shooting a
//! docile one makes it hostile too. After HITS_TO_WRECK bullets it is a wreck: a derelict cargo module, with
//! WRECK_ELECTRONIC_CIRCUITS in its cargo spot.
//! Not here: the terminal entry is in terminal.rs, the bullets are in bullets.rs, and the sounds are in audio.rs.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;
use box2d_rs::b2_body::B2body;

use crate::{
    bullets::{BulletHit, spawn_bullet},
    derelict::Derelict,
    interact::Interactable,
    inventory::CargoInventory,
    particles::{Burst, EXHAUST, WRECKAGE, exhaust},
    physics::{
        self, CARGO_MODULE_PATH, InWorld, PhysicsWorlds, UserData, WorldId, plain_cargo_module, spawn_prefab, to_b2, to_vec2,
        turret_nozzles,
    },
    player::Player,
    stun::Stunned,
};

const ENEMY_SHIP_PATH: &str = "assets/enemy-ship-alpha.json";
const DOCILE_ART: &str = "4x/enemy-ship-alpha-docile.png";
const HOSTILE_ART: &str = "4x/enemy-ship-alpha-hostile.png";

// This many bullets wreck it
const HITS_TO_WRECK: u32 = 12;
// What is left in the cargo spot of a wreck
const WRECK_ELECTRONIC_CIRCUITS: usize = 2;

// A new enemy ship arrives this far inside the edge of deep space, and at least ARRIVAL_DISTANCE from every astronaut
// in it if it finds such a place in ARRIVAL_TRIES, in meters
const ARRIVAL_MARGIN: f32 = 2.;
const ARRIVAL_DISTANCE: f32 = 8.;
const ARRIVAL_TRIES: usize = 20;

// While docile it looks somewhere new every WANDER_SECONDS to twice that, at most WANDER_TURN radians to either side
// of where it looks now, and drifts forward half of the time
const WANDER_SECONDS: f32 = 3.;
const WANDER_TURN: f32 = 1.2;
// In m/s^2, and rad/s
const DOCILE_THRUST: f32 = 0.3;
const DOCILE_TURN_SPEED: f32 = 0.4;

// It sees astronauts this close in front of it, in meters, and this many radians to either side of straight ahead
const SIGHT_RANGE: f32 = 6.;
const SIGHT_HALF_ANGLE: f32 = 0.5;

// While hostile, in m/s^2 and rad/s. With the space drag it tops out at 2.4 m/s, so an astronaut can outrun it.
const HUNT_THRUST: f32 = 1.2;
const HUNT_TURN_SPEED: f32 = 1.5;
// It stops closing in on the astronaut it hunts this close, in meters
const HUNT_DISTANCE: f32 = 3.;
// How fast a turn picks up and stops, in rad/s^2, and the turn speed per radian left to turn
const TURN_ACCELERATION: f32 = 3.;
const TURN_GAIN: f32 = 3.;

// It fires at the astronaut it hunts when it is this close, in meters, and this many radians off straight ahead
const FIRE_RANGE: f32 = 9.;
const FIRE_HALF_ANGLE: f32 = 0.25;
const BURST_BULLETS: u32 = 3;
const BURST_GAP_SECONDS: f32 = 0.12;
const BURST_COOLDOWN_SECONDS: f32 = 2.;
// A bullet starts this far in front of its nozzle, in meters, so it doesn't start inside the ship
const MUZZLE_OFFSET: f32 = 0.15;
// In m/s, on top of the speed of the ship
const BULLET_SPEED: f32 = 10.;

/// A player sent a fake distress call from a terminal
#[derive(Message)]
pub(crate) struct DistressCall;

/// An enemy ship started a burst, for the sound of it
#[derive(Message)]
pub(crate) struct BurstFired;

/// A ship that turns hostile once it sees an astronaut
#[derive(Component, Default)]
pub(crate) struct EnemyShip {
    /// Where it is turning to look while docile, in radians
    heading: f32,
    /// Until it looks somewhere new
    wander_seconds: f32,
    /// It drifts forward while it looks
    drifting: bool,
    /// Bullets that have hit it
    hits: u32,
}

/// An enemy ship that has seen an astronaut. It stays hostile.
#[derive(Component, Default)]
pub(crate) struct Hostile {
    /// The index in EnemyAssets::nozzles of the gun the next burst comes from
    next_gun: usize,
    /// Bullets of the burst left to fire
    burst_left: u32,
    /// Until the next bullet of the burst
    gap_seconds: f32,
    /// Until the next burst can start
    cooldown_seconds: f32,
}

/// A wreck whose cargo spot isn't stocked yet. Its cargo spot is spawned with it, so it is there from the next frame.
#[derive(Component)]
struct Wreck;

#[derive(Resource)]
struct EnemyAssets {
    docile: Handle<Image>,
    hostile: Handle<Image>,
    /// Where the guns of the ship shoot from, relative to its body, in meters
    nozzles: Vec<Vec2>,
}

fn load_enemy_assets(mut commands: Commands, asset_server: Res<AssetServer>) {
    let nozzles: Vec<Vec2> = turret_nozzles(ENEMY_SHIP_PATH).into_iter().map(to_vec2).collect();
    if nozzles.is_empty() {
        warn!("{ENEMY_SHIP_PATH} has no bodies with turret_nozzle, so it can't shoot");
    }
    commands.insert_resource(EnemyAssets {
        docile: asset_server.load(DOCILE_ART),
        hostile: asset_server.load(HOSTILE_ART),
        nozzles,
    });
}

/// Each distress call brings an enemy ship to a random place in deep space, away from the astronauts there
fn answer_distress_calls(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut calls: MessageReader<DistressCall>,
    players: Query<(Entity, &InWorld), With<Player>>,
) {
    for _ in calls.read() {
        let world = worlds.get(WorldId::DEEP_SPACE);
        let astronauts: Vec<Vec2> = players.iter()
            .filter(|(_, in_world)| in_world.0 == WorldId::DEEP_SPACE)
            .filter_map(|(player, _)| Some(to_vec2(world.bodies.get(&player)?.borrow().get_position())))
            .collect();
        let area = world.area.inflate(-ARRIVAL_MARGIN);
        let random_place = || area.min + area.size() * Vec2::new(fastrand::f32(), fastrand::f32());
        let far_enough = |place: &Vec2| astronauts.iter().all(|astronaut| astronaut.distance(*place) >= ARRIVAL_DISTANCE);
        let place = (0..ARRIVAL_TRIES).map(|_| random_place()).find(far_enough).unwrap_or_else(random_place);
        let angle = fastrand::f32() * TAU;
        spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, ENEMY_SHIP_PATH, to_b2(place), angle, EnemyShip::default());
    }
}

/// The angle a ship has when it faces `direction`. The art faces up.
fn facing(direction: Vec2) -> f32 {
    direction.to_angle() - FRAC_PI_2
}

/// Turns a body towards `angle`, at most `speed` rad/s
fn turn_towards(body: &mut B2body<UserData>, angle: f32, speed: f32, delta: f32) {
    // The shortest way round, between -PI and PI
    let left_to_turn = (angle - body.get_angle() + PI).rem_euclid(TAU) - PI;
    let wanted_turn = (left_to_turn * TURN_GAIN).clamp(-speed, speed);
    let turn = body.get_angular_velocity();
    let max_change = TURN_ACCELERATION * delta;
    body.set_angular_velocity(turn + (wanted_turn - turn).clamp(-max_change, max_change));
}

/// Runs before each step, so the thrust is applied once per step. A docile ship wanders and looks for astronauts,
/// a hostile one hunts and shoots them.
#[allow(clippy::too_many_arguments)]
fn fly_enemy_ships(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    assets: Res<EnemyAssets>,
    mut ships: Query<(Entity, &InWorld, &mut EnemyShip, Option<&mut Hostile>)>,
    players: Query<(Entity, &InWorld, Has<Stunned>), With<Player>>,
    mut bursts: MessageWriter<BurstFired>,
) {
    let delta = time.delta_secs();
    for (ship, in_world, mut enemy, hostile) in &mut ships {
        let world = worlds.get(in_world.0);
        let Some(body) = world.bodies.get(&ship) else {
            continue;
        };
        let position = to_vec2(body.borrow().get_position());
        // Where each astronaut in its world is from the ship, and whether it is stunned
        let astronauts: Vec<(Vec2, bool)> = players.iter()
            .filter(|(_, player_world, _)| player_world.0 == in_world.0)
            .filter_map(|(player, _, stunned)| {
                Some((to_vec2(world.bodies.get(&player)?.borrow().get_position()) - position, stunned))
            })
            .collect();

        let mut body = body.borrow_mut();
        let mass = body.get_mass();
        let forward = Vec2::from_angle(body.get_angle()).rotate(Vec2::Y);

        let Some(mut hostile) = hostile else {
            enemy.wander_seconds -= delta;
            if enemy.wander_seconds <= 0. {
                enemy.wander_seconds = WANDER_SECONDS * (1. + fastrand::f32());
                enemy.heading = body.get_angle() + (fastrand::f32() * 2. - 1.) * WANDER_TURN;
                enemy.drifting = fastrand::bool();
            }
            turn_towards(&mut body, enemy.heading, DOCILE_TURN_SPEED, delta);
            if enemy.drifting {
                body.apply_force_to_center(to_b2(forward * mass * DOCILE_THRUST), true);
                commands.trigger(exhaust(in_world.0, &body, forward, EXHAUST));
            }
            let sees = |offset: &Vec2| offset.length() < SIGHT_RANGE && forward.angle_to(*offset).abs() < SIGHT_HALF_ANGLE;
            if astronauts.iter().any(|(offset, _)| sees(offset)) {
                commands.entity(ship).insert(Hostile::default());
            }
            continue;
        };

        hostile.gap_seconds -= delta;
        hostile.cooldown_seconds -= delta;
        // The closest astronaut that isn't stunned already
        let target = astronauts.iter()
            .filter(|(_, stunned)| !stunned)
            .map(|(offset, _)| *offset)
            .min_by(|a, b| a.length().total_cmp(&b.length()));
        if let Some(offset) = target {
            turn_towards(&mut body, facing(offset), HUNT_TURN_SPEED, delta);
            if offset.length() > HUNT_DISTANCE {
                body.apply_force_to_center(to_b2(offset.normalize() * mass * HUNT_THRUST), true);
                commands.trigger(exhaust(in_world.0, &body, offset.normalize(), EXHAUST));
            }
            let in_sights = offset.length() < FIRE_RANGE && forward.angle_to(offset).abs() < FIRE_HALF_ANGLE;
            if in_sights && hostile.burst_left == 0 && hostile.cooldown_seconds <= 0. && !assets.nozzles.is_empty() {
                hostile.burst_left = BURST_BULLETS;
                hostile.gap_seconds = 0.;
                bursts.write(BurstFired);
            }
        }

        // A burst that has started is fired to the end
        if hostile.burst_left > 0 && hostile.gap_seconds <= 0. {
            let nozzle = assets.nozzles[hostile.next_gun % assets.nozzles.len()];
            let muzzle = position + Vec2::from_angle(body.get_angle()).rotate(nozzle) + forward * MUZZLE_OFFSET;
            let velocity = forward * BULLET_SPEED + to_vec2(body.get_linear_velocity());
            spawn_bullet(&mut commands, &asset_server, in_world.0, ship, muzzle, velocity);
            hostile.burst_left -= 1;
            hostile.gap_seconds = BURST_GAP_SECONDS;
            if hostile.burst_left == 0 {
                hostile.next_gun += 1;
                hostile.cooldown_seconds = BURST_COOLDOWN_SECONDS;
            }
        }
    }
}

/// Bullets that hit an enemy ship make it hostile, and enough of them wreck it. A wreck is replaced by a derelict
/// cargo module, moving the way the ship did.
fn damage_enemy_ships(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut hits: MessageReader<BulletHit>,
    mut ships: Query<(&InWorld, &mut EnemyShip, Has<Hostile>)>,
) {
    let mut wrecks = Vec::new();
    for hit in hits.read() {
        let Ok((in_world, mut enemy, hostile)) = ships.get_mut(hit.target) else {
            continue;
        };
        if !hostile {
            commands.entity(hit.target).insert(Hostile::default());
        }
        enemy.hits += 1;
        // Only once, however many more bullets hit it in the same frame
        if enemy.hits == HITS_TO_WRECK {
            wrecks.push((hit.target, in_world.0));
        }
    }

    for (ship, id) in wrecks {
        let Some(body) = worlds.get(id).bodies.get(&ship).cloned() else {
            continue;
        };
        let (position, angle, velocity) = {
            let body = body.borrow();
            (body.get_position(), body.get_angle(), body.get_linear_velocity())
        };
        worlds.get_mut(id).remove(ship);
        commands.entity(ship).despawn();
        let (position, velocity) = (to_vec2(position), to_vec2(velocity));
        commands.trigger(Burst { world: id, position, velocity, direction: Vec2::X, style: WRECKAGE });
        let (position, velocity) = (to_b2(position), to_b2(velocity));
        let wreck = spawn_prefab(&mut commands, &asset_server, &mut worlds, id, CARGO_MODULE_PATH, position, angle, plain_cargo_module());
        if let Some(wreck) = wreck {
            commands.entity(wreck).insert((Derelict, Wreck));
            worlds.get(id).bodies[&wreck].borrow_mut().set_linear_velocity(velocity);
        }
    }
}

/// Leaves WRECK_ELECTRONIC_CIRCUITS in the cargo spot inside each new wreck
fn stock_wrecks(
    mut commands: Commands,
    wrecks: Query<(Entity, &Children), With<Wreck>>,
    portals: Query<&Interactable>,
    mut cargos: Query<(&InWorld, &mut CargoInventory)>,
) {
    for (wreck, children) in &wrecks {
        let inside: Vec<WorldId> = children.iter().filter_map(|child| portals.get(child).ok()?.leads_to()).collect();
        let Some((_, mut cargo)) = cargos.iter_mut().find(|(in_world, _)| inside.contains(&in_world.0)) else {
            continue;
        };
        for _ in 0..WRECK_ELECTRONIC_CIRCUITS {
            cargo.put_electronic_circuit();
        }
        commands.entity(wreck).remove::<Wreck>();
    }
}

/// A docile ship is drawn docile, a hostile one hostile
fn show_enemy_art(assets: Res<EnemyAssets>, mut ships: Query<(&mut Sprite, Has<Hostile>), With<EnemyShip>>) {
    for (mut sprite, hostile) in &mut ships {
        let image = if hostile { &assets.hostile } else { &assets.docile };
        if sprite.image != *image {
            sprite.image = image.clone();
        }
    }
}

pub(crate) struct EnemyPlugin;

impl Plugin for EnemyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DistressCall>()
            .add_message::<BurstFired>()
            .add_systems(Startup, load_enemy_assets)
            .add_systems(FixedUpdate, fly_enemy_ships.before(physics::step_physics))
            .add_systems(Update, (
                // Before the sync, so a new ship or wreck is drawn where its body is from its first frame. The art is
                // set right after, so it is never drawn hostile before it is.
                (answer_distress_calls, damage_enemy_ships, show_enemy_art).chain().before(physics::sync_bodies),
                stock_wrecks,
            ));
    }
}
