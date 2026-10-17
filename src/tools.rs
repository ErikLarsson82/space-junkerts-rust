//! What the use trigger does with what the player has in its hands

use std::rc::Rc;

use bevy::prelude::*;
use box2d_rs::{b2_body::{B2bodyType, BodyPtr}, b2_math::B2vec2};

use crate::{
    ControllerInput,
    physics::{
        self, ASTEROID_A_PATH, Asteroid, AsteroidA, InWorld, PIXELS_PER_METER, PhysicsWorld, PhysicsWorlds, UserData,
        WorldId, meters_to_world, spawn_prefab, to_b2, to_vec2,
    },
    player::{Equipment, Player},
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
// Speed a chunk drifts off with, back and to the side, in m/s. On top of the speed of the asteroid where it broke off.
const CHUNK_BACK_SPEED: f32 = 0.3;
const CHUNK_SIDE_SPEED: f32 = 0.5;

// The EMP pushes away every body this close, in meters
const EMP_RADIUS: f32 = 2.;
// Speed it gives a body right next to it, in m/s. It gets weaker further out.
const EMP_SPEED: f32 = 3.;
// How long the ring of the EMP takes to reach its radius
const EMP_RING_SECONDS: f32 = 0.3;

const EFFECT_COLOR: Color = Color::srgb(0.4, 0.9, 1.);

/// What draw_tool_effects shows for a player, in bevy world units
#[derive(Component, Default)]
pub(crate) struct ToolEffects {
    /// Where the drill is drilling
    drill_hit: Option<Vec2>,
    /// Where the EMP went off, and how many seconds ago
    blast: Option<(Vec2, f32)>,
}

/// How long a player's drill has been working on the big asteroid it is on, see drill
#[derive(Component, Default)]
pub(crate) struct DrillProgress {
    target: Option<Entity>,
    seconds: f32,
}

/// A point relative to a body -> the world of the body
fn from_body(body: &BodyPtr<UserData>, point: Vec2) -> B2vec2 {
    body.borrow().get_world_point(to_b2(point))
}

/// Right trigger uses what is in the player's hands: the drill runs while it is held, the EMP goes off
/// when it is pressed, and empty hands hold on to what is in front of them while it is held
fn use_tools(
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut players: Query<(Entity, &mut Player, &InWorld, &Transform, &ControllerInput, &mut ToolEffects)>,
) {
    for (entity, mut player, in_world, transform, controller_input, mut effects) in &mut players {
        use_tool(&mut worlds, entity, &mut player, in_world, transform, controller_input, &mut effects);
    }
}

fn use_tool(
    worlds: &mut PhysicsWorlds,
    entity: Entity,
    player: &mut Player,
    in_world: &InWorld,
    transform: &Transform,
    controller_input: &ControllerInput,
    effects: &mut ToolEffects,
) {
    let world = worlds.get_mut(in_world.0);
    let Some(body) = world.bodies.get(&entity).cloned() else {
        return;
    };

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
        None => false,
        Some(Equipment::Battery | Equipment::Schematic) => false,
        Some(Equipment::Drill) => controller_input.use_held,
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

/// Runs before each step, so the push of the drill is applied once per step.
/// Drilling the big asteroid breaks off an asteroid-a every now and then.
fn drill(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    mut players: Query<(Entity, &Player, &InWorld, &mut ToolEffects, &mut DrillProgress)>,
    asteroids: Query<(), With<Asteroid>>,
) {
    // The world, position and velocity of each chunk to break off, spawned once the worlds are no longer borrowed
    let mut chunks: Vec<(WorldId, Vec2, Vec2)> = Vec::new();

    for (entity, player, in_world, mut effects, mut progress) in &mut players {
        effects.drill_hit = None;
        let drilled = drill_once(&worlds, entity, player, in_world.0, &mut effects);
        let asteroid = drilled.as_ref().and_then(|(target, ..)| {
            let entity = target.borrow().get_user_data()?.entity?;
            asteroids.contains(entity).then_some(entity)
        });
        if asteroid.is_none() || progress.target != asteroid {
            *progress = DrillProgress { target: asteroid, seconds: 0. };
        }
        let Some((target, point, direction)) = drilled.filter(|_| asteroid.is_some()) else {
            continue;
        };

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

/// Placeholders until there is art: sparks where the drill hits and a ring where the EMP went off
fn draw_tool_effects(time: Res<Time>, mut players: Query<&mut ToolEffects>, mut gizmos: Gizmos) {
    for mut effects in &mut players {
        if let Some(position) = effects.drill_hit {
            // A new size every frame makes it flicker
            gizmos.circle_2d(position, 4. + fastrand::f32() * 8., EFFECT_COLOR);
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
        app.add_systems(FixedUpdate, drill.before(physics::step_physics))
            .add_systems(Update, (use_tools, draw_tool_effects));
    }
}
