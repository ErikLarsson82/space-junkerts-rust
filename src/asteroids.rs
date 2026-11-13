//! The small asteroids that float about: asteroid-a, asteroid-b and asteroid-c, from the smallest. They come off the
//! big asteroid where it is drilled: the handheld drill only breaks off asteroid-a, a drill station mostly asteroid-b
//! and the drill module of a ship mostly asteroid-c, see STATION_ODDS and SHIP_DRILL_ODDS.
//! Breaking one up, by chomping it or hitting it hard enough, splits an asteroid-c into asteroid-b and an asteroid-b
//! into asteroid-a, which fly apart. Only an asteroid-a leaves a raw material.
//! Every new asteroid, and every new raw material, is immune for IMMUNE_SECONDS: drills and hits do nothing to it
//! meanwhile, and it blinks. Claws wait out less of it the better they are, see Immune::keeps_off: the handheld claw
//! all of it without upgrades and little of it upgraded, and the claw module none of it.
//! After that a drill pulverizes a small asteroid, and wears away ice and metal, and
//! nothing at all is left of them.
//! Not here: the drills are in tools.rs, drill_station.rs and ship_drill.rs, and the claws in tools.rs and claw.rs.

use std::{collections::HashMap, f32::consts::TAU};

use bevy::prelude::*;

use crate::{
    particles::{Burst, DEBRIS, ICE_BURST, METAL_BURST, PULVERIZED, ParticleStyle},
    physics::{self, PhysicsWorlds, RawMaterial, WorldId, spawn_prefab, to_b2, to_vec2},
    tools::{CHUNK_YIELD, DrillHits, break_asteroid_a},
};

// How long a new asteroid or raw material is immune, and how often it blinks meanwhile, in seconds
pub(crate) const IMMUNE_SECONDS: f32 = 1.;
const IMMUNE_BLINK_SECONDS: f32 = 0.15;
// How see-through it is when it blinks
const IMMUNE_BLINK_ALPHA: f32 = 0.55;
// How fast the pieces of a broken up asteroid fly apart, on top of how fast it was going, in m/s
const PIECE_SPEED: f32 = 0.6;

/// The odds of each kind of asteroid a drill station breaks off
pub(crate) const STATION_ODDS: [(AsteroidKind, f32); 2] = [(AsteroidKind::A, 0.2), (AsteroidKind::B, 0.8)];
/// The odds of each kind of asteroid the drill module of a ship breaks off
pub(crate) const SHIP_DRILL_ODDS: [(AsteroidKind, f32); 3] =
    [(AsteroidKind::A, 0.05), (AsteroidKind::B, 0.1), (AsteroidKind::C, 0.85)];

/// A small asteroid, by its size
#[derive(Component, Clone, Copy, PartialEq, Debug)]
#[require(DrillHits, Immune)]
pub(crate) enum AsteroidKind {
    A,
    B,
    C,
}

impl AsteroidKind {
    /// The RUBE file with its body and image
    pub(crate) fn path(self) -> &'static str {
        match self {
            AsteroidKind::A => "assets/asteroid-a.json",
            AsteroidKind::B => "assets/asteroid-b.json",
            AsteroidKind::C => "assets/asteroid-c.json",
        }
    }

    /// How far it reaches from its middle, in meters, about. For placing it clear of what it comes off.
    pub(crate) fn radius(self) -> f32 {
        match self {
            AsteroidKind::A => 0.15,
            AsteroidKind::B => 0.2,
            AsteroidKind::C => 0.43,
        }
    }

    /// What it splits into when it is broken up, and how many. None for asteroid-a, which leaves a raw material.
    fn splits_into(self) -> Option<(AsteroidKind, usize)> {
        match self {
            AsteroidKind::A => None,
            AsteroidKind::B => Some((AsteroidKind::A, 2)),
            AsteroidKind::C => Some((AsteroidKind::B, 2)),
        }
    }

    /// How much its speed has to change in one hit for it to break up, in m/s. Ramming one into something does it,
    /// bumping into it doesn't. An astronaut at full speed breaks an asteroid-a, a ship an asteroid-c.
    fn breaking_speed(self) -> f32 {
        match self {
            AsteroidKind::A => 2.,
            AsteroidKind::B => 3.,
            AsteroidKind::C => 4.,
        }
    }
}

/// An asteroid or raw material that drills, claws and hits do nothing to yet, for as many seconds as it says. Gone
/// once they are up.
#[derive(Component)]
pub(crate) struct Immune(f32);

impl Default for Immune {
    fn default() -> Self {
        Self(IMMUNE_SECONDS)
    }
}

impl Immune {
    /// It still keeps off something that waits out only the first `seconds` of its immunity, as a claw does
    pub(crate) fn keeps_off(immune: Option<&Immune>, seconds: f32) -> bool {
        immune.is_some_and(|immune| IMMUNE_SECONDS - immune.0 < seconds)
    }
}

/// One of the kinds in `odds`, picked by its odds. The last one if they don't add up.
pub(crate) fn roll_kind(odds: &[(AsteroidKind, f32)]) -> AsteroidKind {
    let mut roll = fastrand::f32();
    for &(kind, chance) in odds {
        if roll < chance {
            return kind;
        }
        roll -= chance;
    }
    odds.last().map_or(AsteroidKind::A, |(kind, _)| *kind)
}

/// Spawns an asteroid at `position`, turned any way, moving at `velocity`, all in meters in the world `id`. Must not
/// be called during a step.
pub(crate) fn spawn_asteroid(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    kind: AsteroidKind,
    position: Vec2,
    velocity: Vec2,
) -> Option<Entity> {
    let angle = fastrand::f32() * TAU;
    let asteroid = spawn_prefab(commands, asset_server, worlds, id, kind.path(), to_b2(position), angle, kind)?;
    worlds.get(id).bodies[&asteroid].borrow_mut().set_linear_velocity(to_b2(velocity));
    Some(asteroid)
}

/// Breaks up an asteroid. An asteroid-a leaves a raw material picked by `yields`, see break_asteroid_a. A bigger one
/// splits into smaller ones that fly apart. What it leaves is immune for a moment. Must not be called during a step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn break_asteroid(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    asteroid: Entity,
    kind: AsteroidKind,
    yields: &[(RawMaterial, f32)],
) {
    let Some((into, count)) = kind.splits_into() else {
        break_asteroid_a(commands, asset_server, worlds, id, asteroid, yields);
        return;
    };
    // Two things can break the same one in the same step
    let Some(body) = worlds.get(id).bodies.get(&asteroid) else {
        return;
    };
    let (position, velocity) = {
        let body = body.borrow();
        (to_vec2(body.get_position()), to_vec2(body.get_linear_velocity()))
    };
    worlds.get_mut(id).remove(asteroid);
    commands.entity(asteroid).despawn();
    commands.trigger(Burst { world: id, position, velocity, direction: Vec2::X, style: DEBRIS });

    // Evenly round where it was, starting any way
    let turn = fastrand::f32() * TAU;
    for index in 0..count {
        let out = Vec2::from_angle(turn + index as f32 / count as f32 * TAU);
        let at = position + out * into.radius();
        spawn_asteroid(commands, asset_server, worlds, id, into, at, velocity + out * PIECE_SPEED);
    }
}

/// Destroys a small asteroid that a drill pulverized, in an explosion of rock. Nothing is left of it, no raw material
/// and no smaller asteroids. Must not be called during a step.
pub(crate) fn pulverize(commands: &mut Commands, worlds: &mut PhysicsWorlds, id: WorldId, asteroid: Entity) {
    destroy(commands, worlds, id, asteroid, PULVERIZED);
}

/// Destroys ice or metal that a drill wore away, in an explosion of its color. Nothing is left of it. Must not be
/// called during a step.
pub(crate) fn wear_away(commands: &mut Commands, worlds: &mut PhysicsWorlds, id: WorldId, entity: Entity, material: RawMaterial) {
    destroy(commands, worlds, id, entity, if material == RawMaterial::Ice { ICE_BURST } else { METAL_BURST });
}

/// A drill destroyed something, a small asteroid or ice or metal, for the sound of it, see audio.rs
#[derive(Event)]
pub(crate) struct DrillDestroyed;

/// Destroys the body of `entity` and the entity, in a burst of `style` all around
fn destroy(commands: &mut Commands, worlds: &mut PhysicsWorlds, id: WorldId, entity: Entity, style: ParticleStyle) {
    // Two drills can get the same one in the same step
    let Some(body) = worlds.get(id).bodies.get(&entity) else {
        return;
    };
    let (position, velocity) = {
        let body = body.borrow();
        (to_vec2(body.get_position()), to_vec2(body.get_linear_velocity()))
    };
    worlds.get_mut(id).remove(entity);
    commands.entity(entity).despawn();
    commands.trigger(Burst { world: id, position, velocity, direction: Vec2::X, style });
    commands.trigger(DrillDestroyed);
}

/// Ice and metal are what a drill wears away
pub(crate) fn wears_away(material: RawMaterial) -> bool {
    matches!(material, RawMaterial::Ice | RawMaterial::Metal)
}

/// Breaks up every asteroid that was hit hard enough in the last step, by how much the hardest hit changed its
/// speed. Not while it is immune. Right after the step, while its hits are there.
fn break_on_hits(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    asteroids: Query<&AsteroidKind, Without<Immune>>,
) {
    let mut broken = Vec::new();
    for (id, world) in &worlds.worlds {
        let mut hardest: HashMap<Entity, f32> = HashMap::new();
        for hit in &world.hits.borrow().0 {
            for entity in [hit.a, hit.b].into_iter().flatten().filter(|entity| asteroids.contains(*entity)) {
                let impulse = hardest.entry(entity).or_default();
                *impulse = impulse.max(hit.impulse);
            }
        }
        for (asteroid, impulse) in hardest {
            let (Ok(kind), Some(body)) = (asteroids.get(asteroid), world.bodies.get(&asteroid)) else {
                continue;
            };
            let mass = body.borrow().get_mass();
            if mass > 0. && impulse / mass >= kind.breaking_speed() {
                broken.push((*id, asteroid, *kind));
            }
        }
    }
    for (id, asteroid, kind) in broken {
        break_asteroid(&mut commands, &asset_server, &mut worlds, id, asteroid, kind, &CHUNK_YIELD);
    }
}

/// Counts down the immunity of every new asteroid and raw material, blinking it meanwhile
fn wear_off_immunity(mut commands: Commands, time: Res<Time>, mut immune: Query<(Entity, &mut Immune, Option<&mut Sprite>)>) {
    for (entity, mut immunity, sprite) in &mut immune {
        immunity.0 -= time.delta_secs();
        let over = immunity.0 <= 0.;
        if over {
            commands.entity(entity).remove::<Immune>();
        }
        if let Some(mut sprite) = sprite {
            let faint = !over && (immunity.0 / IMMUNE_BLINK_SECONDS) as u32 % 2 == 0;
            sprite.color.set_alpha(if faint { IMMUNE_BLINK_ALPHA } else { 1. });
        }
    }
}

pub(crate) struct AsteroidsPlugin;

impl Plugin for AsteroidsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedUpdate, break_on_hits.after(physics::step_physics))
            .add_systems(Update, wear_off_immunity);
    }
}
