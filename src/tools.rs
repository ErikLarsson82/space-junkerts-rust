//! What the use trigger does with what the player has in its hands

use std::rc::Rc;

use bevy::prelude::*;
use box2d_rs::{b2_body::{B2bodyType, BodyPtr}, b2_math::B2vec2};

use crate::{
    ControllerInput,
    physics::{
        self, ASTEROID_A_PATH, Asteroid, AsteroidA, InWorld, LinkKind, PIXELS_PER_METER, PhysicsWorld, PhysicsWorlds,
        RawMaterial, UserData, WorldId, meters_to_world, spawn_prefab, to_b2, to_vec2,
    },
    player::{Equipment, Player},
    storage::RawStorage,
};

// The points below are relative to the player's body, which faces right, in meters

// Empty hands hold on to the first thing between the middle of the body and this point
const HANDS_REACH: Vec2 = Vec2::new(0.3, 0.);
// The drill works on the first thing between the middle of the body and this point
const DRILL_REACH: Vec2 = Vec2::new(0.45, 0.);
// How hard the drill pushes on what it is drilling, in newtons
const DRILL_FORCE: f32 = 2.;
// How long the drill has to work on the big asteroid to break off an asteroid-a
const DRILL_SECONDS_PER_CHUNK: f32 = 1.5;
// Where a chunk breaks off, from where the drill hits: back towards the astronaut and out to one side, in meters.
// To the side so it doesn't land on the astronaut, which is right behind the drill.
const CHUNK_BACK: f32 = 0.2;
const CHUNK_SIDE: f32 = 0.25;
// After one hit of the drill a cooldown is required to be enabled again
const DRILL_SECOND_COOLDOWN: f32 = 0.5;
const HITS_TO_BREAK_CHUNK: u8 = 3;
// What a broken asteroid-a leaves behind, with the chance of each. Whatever is left over leaves nothing.
const CHUNK_YIELD: [(RawMaterial, f32); 2] = [(RawMaterial::Metal, 0.2), (RawMaterial::Ice, 0.2)];
// Speed a chunk drifts off with, back and to the side, in m/s. On top of the speed of the asteroid where it broke off.
const CHUNK_BACK_SPEED: f32 = 0.3;
const CHUNK_SIDE_SPEED: f32 = 0.5;

// The welder works on the first thing between the middle of the body and this point
const WELDER_REACH: Vec2 = Vec2::new(0.45, 0.);
// It welds that to another body this close to where it works, in meters
const WELD_GAP: f32 = 0.45;
// How long the welder has to work on the same seam to weld it
const WELD_SECONDS: f32 = 1.;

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

// The box pulls every raw material this close towards the astronaut, in meters
const BOX_FIELD_RADIUS: f32 = 3.;
// How fast it speeds them up, in m/s^2. The space drag keeps them from going much faster than this / SPACE_DRAG.
const BOX_PULL_ACCELERATION: f32 = 4.;
// How long each ring of the field takes to close in on the astronaut
const BOX_FIELD_PULSE_SECONDS: f32 = 0.6;

const EFFECT_COLOR: Color = Color::srgb(0.4, 0.9, 1.);
const WELD_COLOR: Color = Color::srgb(1., 0.6, 0.2);
const TETHER_COLOR: Color = Color::srgb(0.9, 0.9, 0.7);
// A tether turns this color as it strains towards snapping
const TETHER_STRAINED_COLOR: Color = Color::srgb(1., 0.15, 0.1);
// Size of the mark a weld leaves, in bevy world units
const WELD_MARK_RADIUS: f32 = 5.;

/// What draw_tool_effects shows for a player, in bevy world units
#[derive(Component, Default)]
pub(crate) struct ToolEffects {
    /// Where the drill is drilling
    drill_hit: Option<Vec2>,
    /// Where the welder is welding
    weld_hit: Option<Vec2>,
    /// Where the EMP went off, and how many seconds ago
    blast: Option<(Vec2, f32)>,
    /// Where the field of the box is pulling raw materials in to
    field: Option<Vec2>,
}

/// How many times the drill has hit an asteroid-a, see drill
#[derive(Component, Default)]
pub(crate) struct DrillHits(u8);

/// How long a player's drill has been working on the big asteroid it is on, see drill
#[derive(Component, Default)]
pub(crate) struct DrillProgress {
    target: Option<Entity>,
    seconds: f32,
    /// Seconds left before the drill can hit an asteroid-a again
    cooldown: f32,
}

/// The ends of the tethers that snapped lately, in bevy world units, with how many seconds ago
#[derive(Resource, Default)]
struct TetherSnaps(Vec<(Vec2, Vec2, f32)>);

/// How long a player's welder has been working on the seam it is on, see weld
#[derive(Component, Default)]
pub(crate) struct WeldProgress(f32);

/// A point relative to a body -> the world of the body
fn from_body(body: &BodyPtr<UserData>, point: Vec2) -> B2vec2 {
    body.borrow().get_world_point(to_b2(point))
}

/// Right trigger uses what is in the player's hands: the drill and the welder run while it is held, the EMP
/// goes off and the tether is tied when it is pressed, and empty hands hold on to what is in front of them while
/// it is held
fn use_tools(
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    mut players: Query<(
        Entity, &mut Player, &InWorld, &Transform, &ControllerInput, &mut ToolEffects, &mut WeldProgress,
    )>,
) {
    // Players are not welded to anything
    let player_entities: Vec<Entity> = players.iter().map(|(entity, ..)| entity).collect();
    for (entity, mut player, in_world, transform, controller_input, mut effects, mut weld_progress) in &mut players {
        let world = worlds.get_mut(in_world.0);
        let player_bodies: Vec<BodyPtr<UserData>> =
            player_entities.iter().filter_map(|player| world.bodies.get(player).cloned()).collect();
        use_tool(
            world, entity, &mut player, in_world.0, transform, controller_input, &mut effects, &mut weld_progress,
            &player_bodies, time.delta_secs(),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn use_tool(
    world: &mut PhysicsWorld,
    entity: Entity,
    player: &mut Player,
    id: WorldId,
    transform: &Transform,
    controller_input: &ControllerInput,
    effects: &mut ToolEffects,
    weld_progress: &mut WeldProgress,
    player_bodies: &[BodyPtr<UserData>],
    dt: f32,
) {
    let Some(body) = world.bodies.get(&entity).cloned() else {
        return;
    };

    effects.weld_hit = None;
    if player.in_hands == Some(Equipment::Welder) && controller_input.use_held {
        weld(world, entity, &body, id, player_bodies, dt, weld_progress, effects);
    } else {
        weld_progress.0 = 0.;
    }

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

    let active = match player.in_hands {
        // Grabbing, see grab above
        None => controller_input.use_held,
        Some(Equipment::Battery | Equipment::Schematic | Equipment::Tether) => false,
        Some(Equipment::Drill | Equipment::Welder | Equipment::Box) => controller_input.use_held,
        // Stays active until its animation has played, see animate_player
        Some(Equipment::Emp) => {
            if controller_input.use_pressed && !player.active {
                emp_blast(world, &body);
                effects.blast = Some((transform.translation.truncate(), 0.));
            }
            player.active || controller_input.use_pressed
        }
    };
    if player.active != active {
        player.active = active;
    }
}

/// Works on where the thing in front of the player meets another body, and welds the two together once it has
/// worked there for WELD_SECONDS.
#[allow(clippy::too_many_arguments)]
fn weld(
    world: &mut PhysicsWorld,
    entity: Entity,
    body: &BodyPtr<UserData>,
    id: WorldId,
    player_bodies: &[BodyPtr<UserData>],
    dt: f32,
    progress: &mut WeldProgress,
    effects: &mut ToolEffects,
) {
    let from = body.borrow().get_position();
    //let is_player = |body: &BodyPtr<UserData>| player_bodies.iter().any(|player| Rc::ptr_eq(player, body));
    // .filter(|(target, _)| !is_player(target))
    // players can be welded LOL
    let seam = world.ray_cast(entity, from, from_body(body, WELDER_REACH))
        .and_then(|(target, point)| {
            let except: Vec<&BodyPtr<UserData>> = player_bodies.iter().chain([&target]).collect();
            let other = world.body_near(point, WELD_GAP, &except)?;
            (!world.is_welded(&target, &other)).then_some((target, other, point))
        });
    let Some((target, other, point)) = seam else {
        progress.0 = 0.;
        return;
    };

    effects.weld_hit = Some(meters_to_world(id, to_vec2(point)));
    progress.0 += dt;
    if progress.0 >= WELD_SECONDS {
        progress.0 = 0.;
        world.weld(target, other, point);
    }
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

/// Runs before each step, so the pull is applied once per step.
/// While the box is in use it stores every raw material that touched the astronaut in the last step, and pulls the
/// ones around her in. It stops once she is full.
fn collect_raw_materials(
    mut commands: Commands,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut players: Query<(Entity, &Player, &InWorld, &mut RawStorage, &mut ToolEffects)>,
    materials: Query<&RawMaterial>,
) {
    for (entity, player, in_world, mut storage, mut effects) in &mut players {
        effects.field = None;
        if player.in_hands != Some(Equipment::Box) || !player.active {
            continue;
        }
        let world = worlds.get_mut(in_world.0);
        let Some(body) = world.bodies.get(&entity).cloned() else {
            continue;
        };

        for touched in touching(&body) {
            // Another player may have stored it already in this step
            let Ok(&material) = materials.get(touched) else { continue };
            if !world.bodies.contains_key(&touched) || !storage.add(material) {
                continue;
            }
            world.remove(touched);
            commands.entity(touched).despawn();
            info!("Player {} stored {material:?}, {}/{} full", player.number + 1, storage.total(), storage.capacity());
        }
        if storage.is_full() {
            continue;
        }

        let center = to_vec2(body.borrow().get_world_center());
        effects.field = Some(meters_to_world(in_world.0, center));
        for (other, other_body) in &world.bodies {
            if !materials.contains(*other) {
                continue;
            }
            let mut other_body = other_body.borrow_mut();
            let offset = center - to_vec2(other_body.get_world_center());
            let distance = offset.length();
            if distance == 0. || distance >= BOX_FIELD_RADIUS {
                continue;
            }
            // Scaled by mass so light and heavy materials come in as fast
            let force = offset / distance * other_body.get_mass() * BOX_PULL_ACCELERATION;
            other_body.apply_force_to_center(to_b2(force), true);
        }
    }
}

/// The entities whose bodies are touching `body`, solid fixture to solid fixture
fn touching(body: &BodyPtr<UserData>) -> Vec<Entity> {
    let mut entities = Vec::new();
    for edge in body.borrow().get_contact_list().iter() {
        let edge = edge.borrow();
        let Some(contact) = edge.contact.upgrade() else { continue };
        let contact = contact.borrow();
        let contact = contact.get_base();
        let sensor = contact.get_fixture_a().borrow().is_sensor() || contact.get_fixture_b().borrow().is_sensor();
        if !contact.is_touching() || sensor {
            continue;
        }
        if let Some(entity) = edge.other.upgrade().and_then(|other| other.borrow().get_user_data()?.entity) {
            entities.push(entity);
        }
    }
    entities
}

/// Runs before each step, so the push of the drill is applied once per step.
/// Drilling the big asteroid breaks off an asteroid-a every now and then, and drilling an asteroid-a breaks it up.
#[allow(clippy::too_many_arguments)]
fn drill(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    mut players: Query<(Entity, &Player, &InWorld, &mut ToolEffects, &mut DrillProgress)>,
    asteroids: Query<(), With<Asteroid>>,
    mut asteroid_as: Query<&mut DrillHits, With<AsteroidA>>,
) {
    // The world, position and velocity of each chunk to break off, spawned once the worlds are no longer borrowed
    let mut chunks: Vec<(WorldId, Vec2, Vec2)> = Vec::new();
    // The world and entity of each asteroid-a that was hit enough to break up
    let mut broken: Vec<(WorldId, Entity)> = Vec::new();

    for (entity, player, in_world, mut effects, mut progress) in &mut players {
        effects.drill_hit = None;
        let drilled = drill_once(&worlds, entity, player, in_world.0, &mut effects);
        let target_entity = drilled.as_ref().and_then(|(target, ..)| {
            let entity = target.borrow().get_user_data()?.entity?;
            (asteroids.contains(entity) || asteroid_as.contains(entity)).then_some(entity)
        });
        // Counts down whatever the drill is on, so letting go of the trigger doesn't skip it
        progress.cooldown = (progress.cooldown - time.delta_secs()).max(0.);
        if target_entity.is_none() || progress.target != target_entity {
            progress.target = target_entity;
            progress.seconds = 0.;
        }
        let (Some((target, point, direction)), Some(target_entity)) = (drilled, target_entity) else {
            continue;
        };

        if let Ok(mut hits) = asteroid_as.get_mut(target_entity) {
            // A hit lands as soon as the drill is on it, and the next one once the cooldown is over
            if progress.cooldown == 0. {
                progress.cooldown = DRILL_SECOND_COOLDOWN;
                hits.0 += 1;
                if hits.0 >= HITS_TO_BREAK_CHUNK {
                    broken.push((in_world.0, target_entity));
                }
            }
            continue;
        }

        progress.seconds += time.delta_secs();
        if progress.seconds >= DRILL_SECONDS_PER_CHUNK {
            progress.seconds -= DRILL_SECONDS_PER_CHUNK;
            let side = direction.perp() * if fastrand::bool() { 1. } else { -1. };
            let position = to_vec2(point) - direction * CHUNK_BACK + side * CHUNK_SIDE;
            let velocity = to_vec2(target.borrow().get_linear_velocity_from_world_point(point))
                - direction * CHUNK_BACK_SPEED + side * CHUNK_SIDE_SPEED;
            chunks.push((in_world.0, position, velocity));
        }
    }

    for (id, position, velocity) in chunks {
        let angle = fastrand::f32() * std::f32::consts::TAU;
        let chunk = spawn_prefab(&mut commands, &asset_server, &mut worlds, id, ASTEROID_A_PATH, to_b2(position), angle, AsteroidA);
        if let Some(chunk) = chunk {
            worlds.get(id).bodies[&chunk].borrow_mut().set_linear_velocity(to_b2(velocity));
        }
    }

    for (id, chunk) in broken {
        break_asteroid_a(&mut commands, &asset_server, &mut worlds, id, chunk, &CHUNK_YIELD, None);
    }
}

/// Destroys an asteroid-a, and leaves one raw material where it was, picked by the chances in `yields`.
/// Whatever chance is left over leaves nothing. The material goes straight into `storage` instead, if there is one
/// with room. Must not be called during a step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn break_asteroid_a(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    chunk: Entity,
    yields: &[(RawMaterial, f32)],
    storage: Option<&mut RawStorage>,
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

    let Some(material) = roll_yield(yields) else {
        return;
    };
    if storage.is_some_and(|storage| storage.add(material)) {
        return;
    }
    let spawned = spawn_prefab(commands, asset_server, worlds, id, material.path(), position, angle, material);
    if let Some(spawned) = spawned {
        worlds.get(id).bodies[&spawned].borrow_mut().set_linear_velocity(velocity);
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
    effects: &mut ToolEffects,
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
    effects.drill_hit = Some(meters_to_world(id, to_vec2(point)));
    Some((target, point, direction))
}

/// Placeholders until there is art: sparks where the drill and the welder hit, a ring where the EMP went off,
/// a mark on every weld and a line for every tether
fn draw_tool_effects(
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    mut players: Query<&mut ToolEffects>,
    mut snaps: ResMut<TetherSnaps>,
    mut gizmos: Gizmos,
) {
    for (id, world) in &worlds.worlds {
        for link in &world.links {
            let (a, b) = link.ends();
            let (a, b) = (meters_to_world(*id, to_vec2(a)), meters_to_world(*id, to_vec2(b)));
            match link.kind {
                LinkKind::Weld => {
                    gizmos.circle_2d(a, WELD_MARK_RADIUS, WELD_COLOR);
                }
                LinkKind::Tether => {
                    let strain = (link.strain / TETHER_STRAIN_SECONDS).min(1.);
                    gizmos.line_2d(a, b, TETHER_COLOR.mix(&TETHER_STRAINED_COLOR, strain));
                }
            }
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
        if let Some(position) = effects.drill_hit {
            // A new size every frame makes it flicker
            gizmos.circle_2d(position, 4. + fastrand::f32() * 8., EFFECT_COLOR);
        }
        if let Some(position) = effects.weld_hit {
            gizmos.circle_2d(position, 2. + fastrand::f32() * 6., WELD_COLOR);
        }

        if let Some(position) = effects.field {
            // Rings that close in on the astronaut, fading in as they get there
            let progress = (time.elapsed_secs() / BOX_FIELD_PULSE_SECONDS).fract();
            let radius = BOX_FIELD_RADIUS * PIXELS_PER_METER * (1. - progress);
            gizmos.circle_2d(position, radius, EFFECT_COLOR.with_alpha(progress * 0.5));
        }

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
                collect_raw_materials.before(physics::step_physics),
                strain_tethers.after(physics::step_physics),
            ))
            .add_systems(Update, (use_tools, draw_tool_effects));
    }
}
