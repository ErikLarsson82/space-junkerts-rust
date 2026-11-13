//! What the use trigger does with what the player has in its hands

use std::rc::Rc;

use bevy::prelude::*;
use box2d_rs::{b2_body::{B2bodyType, BodyPtr}, b2_math::B2vec2};

use crate::{
    ControllerInput, FreePower,
    battery_indicator::BatteryEmpty,
    asteroids::{AsteroidKind, IMMUNE_SECONDS, Immune, break_asteroid, pulverize, spawn_asteroid, wear_away, wears_away},
    physics::{
        self, Asteroid, InWorld, LinkKind, PIXELS_PER_METER, PhysicsWorld, PhysicsWorlds, RawMaterial, UserData,
        WorldId, meters_to_world, spawn_prefab, to_b2, to_vec2,
    },
    claw::CLAW_YIELD,
    crafting::{Upgrade, Upgrades},
    effects::{Gain, Smoke, Twinkle},
    junk::{Junk, destroy_junk},
    particles::{Burst, DEBRIS, DRILL_BITE, DRILL_GLANCE},
    player::{Equipment, Player},
    storage::RawStorage,
    stun::{DRILL_STUN_SECONDS, Stun},
};

// The points below are relative to the player's body, which faces right, in meters

// Empty hands hold on to the first thing between the middle of the body and this point
const HANDS_REACH: Vec2 = Vec2::new(0.3, 0.);
// The drill works on the first thing between the middle of the body and this point
const DRILL_REACH: Vec2 = Vec2::new(0.45, 0.);
// How hard the drill pushes on what it is drilling, in newtons
const DRILL_FORCE: f32 = 2.;
// A running drill breaks every weld this close to it, anywhere from the astronaut to DRILL_REACH, in meters
const DRILL_WELD_RADIUS: f32 = 0.15;
// How long the drill has to work on the big asteroid to break off an asteroid-a
pub(crate) const DRILL_SECONDS_PER_CHUNK: f32 = 1.5;
// Where a chunk breaks off, from where the drill hits: back towards the astronaut and out to one side, in meters.
// To the side so it doesn't land on the astronaut, which is right behind the drill.
const CHUNK_BACK: f32 = 0.2;
const CHUNK_SIDE: f32 = 0.25;
// After one hit of the drill a cooldown is required to be enabled again
const DRILL_SECOND_COOLDOWN: f32 = 0.5;
const HITS_TO_BREAK_CHUNK: u8 = 1;
// What an asteroid-a broken up by a hard hit leaves behind, with the chance of each. Whatever is left over leaves
// nothing. Mostly ice, as ice is needed for fuel and the generators. Drilling one leaves nothing at all.
pub(crate) const CHUNK_YIELD: [(RawMaterial, f32); 2] = [(RawMaterial::Metal, 0.35), (RawMaterial::Ice, 0.65)];
// Speed a chunk drifts off with, back and to the side, in m/s. On top of the speed of the asteroid where it broke off.
const CHUNK_BACK_SPEED: f32 = 0.3;
const CHUNK_SIDE_SPEED: f32 = 0.5;

// A tether is tied to the first thing between the middle of the body and this point
const TETHER_REACH: Vec2 = Vec2::new(0.45, 0.);
// How long a tether is when it is stretched, in meters
const TETHER_LENGTH: f32 = 1.5;
// A tether holds this much pull for as long as it is asked to, in newtons. An astronaut towing pulls about 0.25 N.
const TETHER_STRENGTH: f32 = 1.;
// It snaps after being pulled harder than that for this long, in seconds. It recovers as fast when the pull lets up.
const TETHER_STRAIN_SECONDS: f32 = 0.5;
// How long the flash where a tether snapped is shown, and how big it gets in bevy world units
const SNAP_SECONDS: f32 = 0.3;
const SNAP_RADIUS: f32 = 16.;

// The EMP pushes away every body this close, in meters
const EMP_RADIUS: f32 = 2.;
// Speed it gives a body right next to it, in m/s. It gets weaker further out.
const EMP_SPEED: f32 = 3.;
// How long the ring of the EMP takes to reach its radius
const EMP_RING_SECONDS: f32 = 0.3;

// The handheld claw takes what is in this circle in front of the astronaut: its middle, relative to the body,
// which faces right, and its radius, in meters
const CLAW_JAWS: (Vec2, f32) = (Vec2::new(0.4, 0.), 0.2);
// Each upgrade of the claw makes its jaws this much bigger, in meters. They grow forward, away from the astronaut.
const CLAW_JAWS_PER_UPGRADE: f32 = 0.08;
// How much of the immunity of something new the handheld claw waits out before it takes it, in seconds: all of it
// without upgrades, and little of it once it is upgraded at all. See Immune::keeps_off.
const CLAW_IMMUNE_SECONDS: f32 = IMMUNE_SECONDS;
const UPGRADED_CLAW_IMMUNE_SECONDS: f32 = 0.15;
// Each upgrade of the drill makes the time it takes this much of what it was
const DRILL_TIME_PER_UPGRADE: f32 = 0.7;

const EFFECT_COLOR: Color = Color::srgb(0.4, 0.9, 1.);
const TETHER_COLOR: Color = Color::srgb(0.9, 0.9, 0.7);
// A tether turns this color as it strains towards snapping
const TETHER_STRAINED_COLOR: Color = Color::srgb(1., 0.15, 0.1);

// How much of the astronaut's battery the drill and the claw use each second they run. A full battery holds
// PERSONAL_CAPACITY, see player.rs.
const DRILL_POWER_PER_SECOND: f32 = 2.8;
const CLAW_POWER_PER_SECOND: f32 = 3.;

/// What draw_tool_effects shows for a player, in bevy world units
#[derive(Component, Default)]
pub(crate) struct ToolEffects {
    /// Where the EMP went off, and how many seconds ago
    blast: Option<(Vec2, f32)>,
}

/// How many times a drill has hit a small asteroid, see drill
#[derive(Component, Default)]
pub(crate) struct DrillHits(u8);

/// How long a player's drill has been working on the big asteroid it is on, see drill
#[derive(Component, Default)]
pub(crate) struct DrillProgress {
    target: Option<Entity>,
    seconds: f32,
    /// Seconds left before the drill can hit a small asteroid, or ice or metal, again
    cooldown: f32,
}

impl DrillProgress {
    /// The running drill is on the big asteroid, a small one, or ice or metal
    pub(crate) fn on_asteroid(&self) -> bool {
        self.target.is_some()
    }
}

/// The ends of the tethers that snapped lately, in bevy world units, with how many seconds ago
#[derive(Resource, Default)]
struct TetherSnaps(Vec<(Vec2, Vec2, f32)>);

/// How far a point is from the closest point on the line from `from` to `to`
fn distance_to_segment(point: Vec2, from: Vec2, to: Vec2) -> f32 {
    let along = to - from;
    let part = ((point - from).dot(along) / along.length_squared()).clamp(0., 1.);
    point.distance(from + along * part)
}

/// A point relative to a body -> the world of the body
fn from_body(body: &BodyPtr<UserData>, point: Vec2) -> B2vec2 {
    body.borrow().get_world_point(to_b2(point))
}

/// Right trigger uses what is in the player's hands: the drill runs while it is held, the EMP goes off and the
/// tether is tied when it is pressed, and empty hands hold on to what is in front of them while it is held.
/// The drill and the claw run on the astronaut's battery, and don't run while it is empty.
/// The welder is in welder.rs.
fn use_tools(
    time: Res<Time>,
    free: Res<FreePower>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut players: Query<(Entity, &mut Player, &InWorld, &Transform, &ControllerInput, &mut ToolEffects)>,
    mut tried_empty: MessageWriter<BatteryEmpty>,
) {
    for (entity, mut player, in_world, transform, controller_input, mut effects) in &mut players {
        let world = worlds.get_mut(in_world.0);
        let power = Power { seconds: time.delta_secs(), free: free.0 };
        if use_tool(world, entity, &mut player, transform, controller_input, &mut effects, power) {
            tried_empty.write(BatteryEmpty(entity));
        }
    }
}

/// How long this frame took, for the charge the tools use, and whether that is free
#[derive(Clone, Copy)]
struct Power {
    seconds: f32,
    free: bool,
}

/// Gives true when the player pressed the trigger for a tool that runs on its battery, and it is empty
fn use_tool(
    world: &mut PhysicsWorld,
    entity: Entity,
    player: &mut Player,
    transform: &Transform,
    controller_input: &ControllerInput,
    effects: &mut ToolEffects,
    power: Power,
) -> bool {
    let Some(body) = world.bodies.get(&entity).cloned() else {
        return false;
    };

    if player.in_hands == Some(Equipment::Tether) && controller_input.use_pressed {
        use_tether(world, entity, &body);
    }
    // East (B / circle) lets go of the tether the player is holding, whatever is in its hands
    if controller_input.cancel && let Some(index) = world.tether_to(&body) {
        world.unlink(index);
    }

    // Keeps trying for as long as the trigger is held, so the player can drift up to something and catch it
    let hold = player.in_hands.is_none() && controller_input.use_held;
    if hold && !world.is_holding(entity) {
        // Read before the call, because the body can't stay borrowed while a joint is added to it
        let from = body.borrow().get_position();
        world.grab(entity, from, from_body(&body, HANDS_REACH));
    } else if !hold && world.is_holding(entity) {
        world.release(entity);
    }

    let mut active = match player.in_hands {
        // Grabbing, see grab above
        None => controller_input.use_held,
        Some(Equipment::Battery | Equipment::Schematic | Equipment::Tether | Equipment::AutoRifle) => false,
        Some(Equipment::Drill | Equipment::Welder | Equipment::Claw) => controller_input.use_held,
        // Stays active until its animation has played, see animate_player
        Some(Equipment::Emp) => {
            if controller_input.use_pressed && !player.active {
                emp_blast(world, &body);
                effects.blast = Some((transform.translation.truncate(), 0.));
            }
            player.active || controller_input.use_pressed
        }
    };
    let power_per_second = match player.in_hands {
        Some(Equipment::Drill) => DRILL_POWER_PER_SECOND,
        Some(Equipment::Claw) => CLAW_POWER_PER_SECOND,
        _ => 0.,
    };
    let mut tried_empty = false;
    if active && power_per_second > 0. && !player.use_power(power_per_second * power.seconds, power.free) {
        active = false;
        tried_empty = controller_input.use_pressed;
    }
    if player.active != active {
        player.active = active;
    }
    tried_empty
}

/// Without a tether, ties one to what is in front of the player, with the other end on the player.
/// With one, ties its end to what is in front of the player instead, or lets go of it if nothing is there.
fn use_tether(world: &mut PhysicsWorld, entity: Entity, body: &BodyPtr<UserData>) {
    let from = body.borrow().get_position();
    let hit = world.ray_cast(entity, from, from_body(body, TETHER_REACH));
    match (world.tether_to(body), hit) {
        (None, Some((target, point))) => world.tether(target, body.clone(), point, from, TETHER_LENGTH),
        (Some(index), Some((target, point))) => {
            // Both ends on the same body would tie nothing together
            if Rc::ptr_eq(&world.links[index].a, &target) {
                return;
            }
            let link = world.unlink(index);
            let (at_a, _) = link.ends();
            world.tether(link.a, target, at_a, point, TETHER_LENGTH);
        }
        (Some(index), None) => {
            world.unlink(index);
        }
        (None, None) => {}
    }
}

/// Strains every tether that was pulled harder than TETHER_STRENGTH, and snaps it once it has been for
/// TETHER_STRAIN_SECONDS. After the step, so the pull is from the step just taken, and joints are not destroyed
/// during it.
fn strain_tethers(mut worlds: NonSendMut<PhysicsWorlds>, time: Res<Time>, mut snaps: ResMut<TetherSnaps>) {
    let dt = time.delta_secs();
    if dt == 0. {
        return;
    }
    for (id, world) in worlds.worlds.iter_mut() {
        let mut snapped = Vec::new();
        for (index, link) in world.links.iter_mut().enumerate() {
            if link.kind != LinkKind::Tether {
                continue;
            }
            link.strain = if link.pull(1. / dt) > TETHER_STRENGTH { link.strain + dt } else { (link.strain - dt).max(0.) };
            if link.strain >= TETHER_STRAIN_SECONDS {
                snapped.push(index);
            }
        }
        // From the back, so the indices of the ones left to snap stay the same
        for index in snapped.into_iter().rev() {
            let (a, b) = world.unlink(index).ends();
            snaps.0.push((meters_to_world(*id, to_vec2(a)), meters_to_world(*id, to_vec2(b)), 0.));
        }
    }
}

/// Pushes every dynamic body around `own` away from it
fn emp_blast(world: &PhysicsWorld, own: &BodyPtr<UserData>) {
    let center = to_vec2(own.borrow().get_world_center());
    let bodies: Vec<_> = world.world.borrow().get_body_list().iter().collect();
    for body in bodies {
        if Rc::ptr_eq(&body, own) {
            continue;
        }
        let mut body = body.borrow_mut();
        if body.get_type() != B2bodyType::B2DynamicBody {
            continue;
        }
        let offset = to_vec2(body.get_world_center()) - center;
        let distance = offset.length();
        if distance == 0. || distance >= EMP_RADIUS {
            continue;
        }
        // Scaled by mass so light and heavy bodies get the same speed
        let impulse = offset / distance * body.get_mass() * EMP_SPEED * (1. - distance / EMP_RADIUS);
        body.apply_linear_impulse_to_center(to_b2(impulse), true);
    }
}

/// While the handheld claw is in use, it takes in the raw materials in its jaws, right in front of the astronaut, into
/// what the player carries. What doesn't fit is left where it is. Upgraded it chomps the small asteroids there too,
/// see claw_level_for, and leaves what they break up into in front of it, for it to take in once it is no longer
/// immune to it. Without upgrades it waits out all of the immunity of something new, upgraded only a little of it, see
/// CLAW_IMMUNE_SECONDS.
/// Before the step, as bodies can't be destroyed during it.
fn use_claws(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut players: Query<(Entity, &Player, &InWorld, &mut RawStorage, &Upgrades)>,
    small_asteroids: Query<(&AsteroidKind, Option<&Immune>)>,
    materials: Query<(&RawMaterial, Option<&Immune>)>,
) {
    for (entity, player, in_world, mut storage, upgrades) in &mut players {
        if player.in_hands != Some(Equipment::Claw) || !player.active {
            continue;
        }
        let world = worlds.get(in_world.0);
        let Some(body) = world.bodies.get(&entity).cloned() else {
            continue;
        };
        let grown = CLAW_JAWS_PER_UPGRADE * upgrades.level(Upgrade::Claw) as f32;
        let (jaws, radius) = (CLAW_JAWS.0 + Vec2::X * grown, CLAW_JAWS.1 + grown);
        let in_jaws: Vec<Entity> = world.bodies_near(from_body(&body, jaws), radius, &[&body]).iter()
            .filter_map(|body| body.borrow().get_user_data()?.entity)
            .collect();

        let level = upgrades.level(Upgrade::Claw);
        let waits = if level == 0 { CLAW_IMMUNE_SECONDS } else { UPGRADED_CLAW_IMMUNE_SECONDS };
        for caught in in_jaws {
            if let Ok((&kind, immune)) = small_asteroids.get(caught) {
                if !Immune::keeps_off(immune, waits) && claw_level_for(kind).is_some_and(|needed| level >= needed) {
                    break_asteroid(&mut commands, &asset_server, &mut worlds, in_world.0, caught, kind, &CLAW_YIELD);
                }
            } else if let Ok((&material, immune)) = materials.get(caught) {
                if Immune::keeps_off(immune, waits) {
                    continue;
                }
                let world = worlds.get_mut(in_world.0);
                // Another player may have taken it already in this step
                if !world.bodies.contains_key(&caught) || !storage.add(material) {
                    continue;
                }
                let position = to_vec2(world.bodies[&caught].borrow().get_position());
                commands.trigger(Twinkle { world: in_world.0, position });
                commands.trigger(Gain { world: in_world.0, position, amount: 1, material: Some(material) });
                world.remove(caught);
                commands.entity(caught).despawn();
            }
        }
    }
}

/// The upgrade level of the handheld claw it takes to chomp a small asteroid of `kind`, if it can at all. Without
/// upgrades it only takes in raw materials, upgraded once it chomps asteroid-a, and twice asteroid-b too. Never
/// asteroid-c.
fn claw_level_for(kind: AsteroidKind) -> Option<u8> {
    match kind {
        AsteroidKind::A => Some(1),
        AsteroidKind::B => Some(2),
        AsteroidKind::C => None,
    }
}

/// Runs before each step, so the push of the drill is applied once per step.
/// Drilling the big asteroid breaks off an asteroid-a every now and then, drilling a small asteroid pulverizes it,
/// drilling ice or metal wears it away, drilling junk slowly destroys it, see junk.rs, and drilling a weld breaks it.
/// Drilling an astronaut stuns it. Small asteroids,
/// ice and metal that are still immune only get sparks, see asteroids.rs.
#[allow(clippy::too_many_arguments)]
fn drill(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    mut players: Query<(Entity, &Player, &InWorld, &mut DrillProgress, &Upgrades)>,
    asteroids: Query<(), With<Asteroid>>,
    mut small_asteroids: Query<&mut DrillHits, With<AsteroidKind>>,
    materials: Query<&RawMaterial>,
    mut junk: Query<&mut Junk>,
    immune: Query<(), With<Immune>>,
    astronauts: Query<(), With<Player>>,
    mut stuns: MessageWriter<Stun>,
) {
    // A running drill breaks the welds it reaches
    for (entity, player, in_world, ..) in &players {
        if player.in_hands != Some(Equipment::Drill) || !player.active {
            continue;
        }
        let world = worlds.get_mut(in_world.0);
        let Some(body) = world.bodies.get(&entity) else {
            continue;
        };
        let (from, to) = (to_vec2(body.borrow().get_position()), to_vec2(from_body(body, DRILL_REACH)));
        let drilled: Vec<usize> = world.links.iter().enumerate()
            .filter(|(_, link)| {
                link.kind == LinkKind::Weld && distance_to_segment(to_vec2(link.mark_place().0), from, to) < DRILL_WELD_RADIUS
            })
            .map(|(index, _)| index)
            .collect();
        // From the back, so the indices of the ones left to break stay the same
        for index in drilled.into_iter().rev() {
            world.unlink(index);
        }
    }

    // The world, position and velocity of each chunk to break off, spawned once the worlds are no longer borrowed
    let mut chunks: Vec<(WorldId, Vec2, Vec2)> = Vec::new();
    // The world and entity of each small asteroid that was hit enough to be pulverized
    let mut pulverized: Vec<(WorldId, Entity)> = Vec::new();
    // The world, entity and material of the ice and metal worn away
    let mut worn: Vec<(WorldId, Entity, RawMaterial)> = Vec::new();
    // The world and entity of each piece of junk that was drilled through
    let mut wrecked: Vec<(WorldId, Entity)> = Vec::new();

    for (entity, player, in_world, mut progress, upgrades) in &mut players {
        // How much of the usual time it takes the drill to do its work
        let drill_time = DRILL_TIME_PER_UPGRADE.powi(upgrades.level(Upgrade::Drill) as i32);
        let drilled = drill_once(&worlds, entity, player, in_world.0);
        // Whatever it is on, as it is only an astronaut that the stun works on
        if let Some(astronaut) = drilled.as_ref().and_then(|(target, ..)| target.borrow().get_user_data()?.entity) {
            stuns.write(Stun { astronaut, seconds: Some(DRILL_STUN_SECONDS) });
        }
        let target_entity = drilled.as_ref().and_then(|(target, ..)| {
            let entity = target.borrow().get_user_data()?.entity?;
            let wearable = materials.get(entity).is_ok_and(|material| wears_away(*material));
            (asteroids.contains(entity) || small_asteroids.contains(entity) || wearable || junk.contains(entity)).then_some(entity)
        });
        // A spray back at the driller, a big one when the drill does something to what it is on
        if let Some((target, point, direction)) = &drilled {
            let hit = target.borrow().get_user_data().and_then(|data| data.entity);
            let works = target_entity.is_some_and(|entity| !immune.contains(entity))
                || hit.is_some_and(|hit| astronauts.contains(hit));
            let velocity = to_vec2(target.borrow().get_linear_velocity_from_world_point(*point));
            let style = if works { DRILL_BITE } else { DRILL_GLANCE };
            commands.trigger(Burst { world: in_world.0, position: to_vec2(*point), velocity, direction: -*direction, style });
        }
        // Counts down whatever the drill is on, so letting go of the trigger doesn't skip it
        progress.cooldown = (progress.cooldown - time.delta_secs()).max(0.);
        if target_entity.is_none() || progress.target != target_entity {
            progress.target = target_entity;
            progress.seconds = 0.;
        }
        let (Some((target, point, direction)), Some(target_entity)) = (drilled, target_entity) else {
            continue;
        };

        if immune.contains(target_entity) {
            continue;
        }
        // Worn down for as long as the drill is on it, by every drill on it
        if let Ok(mut junk) = junk.get_mut(target_entity) {
            if junk.drill(time.delta_secs() / drill_time) {
                wrecked.push((in_world.0, target_entity));
            }
            continue;
        }
        if let Ok(mut hits) = small_asteroids.get_mut(target_entity) {
            // A hit lands as soon as the drill is on it, and the next one once the cooldown is over
            if progress.cooldown == 0. {
                progress.cooldown = DRILL_SECOND_COOLDOWN * drill_time;
                hits.0 += 1;
                if hits.0 >= HITS_TO_BREAK_CHUNK {
                    pulverized.push((in_world.0, target_entity));
                }
            }
            continue;
        }
        if let Ok(&material) = materials.get(target_entity) {
            if progress.cooldown == 0. {
                progress.cooldown = DRILL_SECOND_COOLDOWN * drill_time;
                worn.push((in_world.0, target_entity, material));
            }
            continue;
        }

        progress.seconds += time.delta_secs();
        if progress.seconds >= DRILL_SECONDS_PER_CHUNK * drill_time {
            progress.seconds -= DRILL_SECONDS_PER_CHUNK * drill_time;
            let side = direction.perp() * if fastrand::bool() { 1. } else { -1. };
            let position = to_vec2(point) - direction * CHUNK_BACK + side * CHUNK_SIDE;
            let velocity = to_vec2(target.borrow().get_linear_velocity_from_world_point(point))
                - direction * CHUNK_BACK_SPEED + side * CHUNK_SIDE_SPEED;
            chunks.push((in_world.0, position, velocity));
        }
    }

    // The handheld drill only breaks off asteroid-a
    for (id, position, velocity) in chunks {
        spawn_asteroid(&mut commands, &asset_server, &mut worlds, id, AsteroidKind::A, position, velocity);
    }
    for (id, asteroid) in pulverized {
        pulverize(&mut commands, &mut worlds, id, asteroid);
    }
    for (id, entity, material) in worn {
        wear_away(&mut commands, &mut worlds, id, entity, material);
    }
    for (id, entity) in wrecked {
        destroy_junk(&mut commands, &asset_server, &mut worlds, id, entity);
    }
}

/// Destroys an asteroid-a, and leaves one raw material where it was, picked by the chances in `yields`, immune for a
/// moment, see asteroids.rs. Whatever chance is left over leaves nothing. Must not be called during a step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn break_asteroid_a(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    chunk: Entity,
    yields: &[(RawMaterial, f32)],
) {
    // Two drills can break the same one in the same step
    let Some(body) = worlds.get(id).bodies.get(&chunk) else {
        return;
    };
    let (position, angle, velocity) = {
        let body = body.borrow();
        (body.get_position(), body.get_angle(), body.get_linear_velocity())
    };
    worlds.get_mut(id).remove(chunk);
    commands.entity(chunk).despawn();
    commands.trigger(Burst { world: id, position: to_vec2(position), velocity: to_vec2(velocity), direction: Vec2::X, style: DEBRIS });

    let Some(material) = roll_yield(yields) else {
        return;
    };
    let spawned = spawn_prefab(commands, asset_server, worlds, id, material.path(), position, angle, material);
    if let Some(spawned) = spawned {
        worlds.get(id).bodies[&spawned].borrow_mut().set_linear_velocity(velocity);
        if matches!(material, RawMaterial::Metal | RawMaterial::Ice) {
            commands.trigger(Smoke { world: id, entity: spawned });
        }
    }
}

fn roll_yield(yields: &[(RawMaterial, f32)]) -> Option<RawMaterial> {
    let mut roll = fastrand::f32();
    for &(material, chance) in yields {
        if roll < chance {
            return Some(material);
        }
        roll -= chance;
    }
    None
}

/// Pushes on what the player's drill is on, if it is running. Gives what it hit, where, and the direction it drills in.
fn drill_once(
    worlds: &PhysicsWorlds,
    entity: Entity,
    player: &Player,
    id: WorldId,
) -> Option<(BodyPtr<UserData>, B2vec2, Vec2)> {
    if player.in_hands != Some(Equipment::Drill) || !player.active {
        return None;
    }
    let world = worlds.get(id);
    let body = world.bodies.get(&entity)?;

    let from = body.borrow().get_position();
    let to = from_body(body, DRILL_REACH);
    let (target, point) = world.ray_cast(entity, from, to)?;
    let direction = (to_vec2(to) - to_vec2(from)).normalize();
    target.borrow_mut().apply_force(to_b2(direction * DRILL_FORCE), point, true);
    Some((target, point, direction))
}

/// Placeholders until there is art: a ring where the EMP went off, and a line for every tether. Welds have art, see
/// welder.rs, and the drill sprays particles, see drill.
fn draw_tool_effects(
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    mut players: Query<&mut ToolEffects>,
    mut snaps: ResMut<TetherSnaps>,
    mut gizmos: Gizmos,
) {
    for (id, world) in &worlds.worlds {
        for link in &world.links {
            if link.kind != LinkKind::Tether {
                continue;
            }
            let (a, b) = link.ends();
            let (a, b) = (meters_to_world(*id, to_vec2(a)), meters_to_world(*id, to_vec2(b)));
            let strain = (link.strain / TETHER_STRAIN_SECONDS).min(1.);
            gizmos.line_2d(a, b, TETHER_COLOR.mix(&TETHER_STRAINED_COLOR, strain));
        }
    }

    snaps.0.retain_mut(|(a, b, seconds)| {
        *seconds += time.delta_secs();
        let progress = *seconds / SNAP_SECONDS;
        let color = TETHER_STRAINED_COLOR.with_alpha(1. - progress);
        gizmos.circle_2d(*a, SNAP_RADIUS * progress, color);
        gizmos.circle_2d(*b, SNAP_RADIUS * progress, color);
        progress < 1.
    });

    for mut effects in &mut players {
        if let Some((position, seconds)) = &mut effects.blast {
            *seconds += time.delta_secs();
            let progress = *seconds / EMP_RING_SECONDS;
            if progress < 1. {
                gizmos.circle_2d(*position, EMP_RADIUS * PIXELS_PER_METER * progress, EFFECT_COLOR.with_alpha(1. - progress));
            } else {
                effects.blast = None;
            }
        }
    }
}

pub struct ToolsPlugin;

impl Plugin for ToolsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TetherSnaps>()
            .add_systems(FixedUpdate, (
                drill.before(physics::step_physics),
                use_claws.before(physics::step_physics),
                strain_tethers.after(physics::step_physics),
            ))
            .add_systems(Update, (use_tools, draw_tool_effects));
    }
}
