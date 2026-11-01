//! Smashing: a boulder only gives way to a hard enough hit. Every hit on it is measured in astronaut pushes, logged,
//! and flashes the color of the tier it reached. A test of whether smashing is fun, in sandbox mode only: for now the
//! lower tiers only flash, and the top tier shatters the boulder into asteroid-a.
//! The space drag caps how fast anything goes, so one astronaut can't build up more than one push however long it
//! pushes. The higher tiers take several astronauts pushing, or holding on, together.
//! Not here: how hard bodies hit each other is collected from box2d in physics/hits.rs.

use std::collections::HashMap;

use bevy::{color::Mix, prelude::*};

use crate::{
    Sandbox,
    physics::{
        self, ASTEROID_A_PATH, AsteroidA, PhysicsWorlds, SPACE_DRAG, WorldId, prefab_mass, spawn_prefab,
        spawn_prefab_scaled, to_b2,
    },
    player::{ASTRONAUT_PATH, PLAYER_THRUST},
};

// The boulder is an asteroid-a this many times as big, until it has art of its own
const BOULDER_SCALE: f32 = 4.;
// How heavy a boulder is, in astronauts
const BOULDER_MASS: f32 = 4.;
// Where the boulder is at the start, and where B drops a new one, from the player spawn point, in meters
const START_BOULDER_OFFSET: Vec2 = Vec2::new(4.5, -1.5);
// A shattered boulder leaves an asteroid-a at each of these, from its middle, in meters
const PIECE_OFFSETS: [Vec2; 4] = [Vec2::new(-0.3, -0.3), Vec2::new(0.3, -0.3), Vec2::new(-0.3, 0.3), Vec2::new(0.3, 0.3)];
// How fast the pieces fly apart, on top of how fast the boulder was going, in m/s
const PIECE_SPEED: f32 = 2.;
// Softer than this, in astronaut pushes, is touching rather than hitting, like pushing it along. Not shown or logged.
const HIT_FLOOR: f32 = 0.05;
// How long a hit flashes
const FLASH_SECONDS: f32 = 0.6;
// The flash of a hit that reached no tier, so the players see it was too soft
const SOFT_COLOR: Color = Color::srgb(0.5, 0.5, 0.5);

/// How hard a hit has to be to do something, and the color it flashes
struct Tier {
    name: &'static str,
    /// In astronaut pushes, see AstronautMass::push. One astronaut alone tops out at 0.8 against a boulder of
    /// BOULDER_MASS 4, two at 1.33 and three at 1.71, and less with a short run-up.
    pushes: f32,
    color: Color,
}

/// From the softest. The last one shatters the boulder.
const TIERS: [Tier; 3] = [
    Tier { name: "crack", pushes: 0.3, color: Color::srgb(1., 0.9, 0.3) },
    Tier { name: "break", pushes: 0.85, color: Color::srgb(1., 0.5, 0.1) },
    Tier { name: "shatter", pushes: 1.3, color: Color::srgb(1., 0.15, 0.1) },
];

/// A big asteroid that only breaks when hit hard enough
#[derive(Component)]
#[require(Flash)]
pub(crate) struct Boulder;

/// The color of the last hit, fading out over FLASH_SECONDS
#[derive(Component, Default)]
struct Flash {
    color: Color,
    seconds: f32,
}

/// The mass of an astronaut, in kg. Hits are measured against what one astronaut can do.
#[derive(Resource)]
struct AstronautMass(f32);

impl AstronautMass {
    /// The momentum of an astronaut at its top speed, in kg·m/s, which is where the space drag takes away as much
    /// speed as its thrust adds. A hit this hard is one astronaut push.
    fn push(&self) -> f32 {
        self.0 * PLAYER_THRUST / SPACE_DRAG
    }
}

fn spawn_boulder(commands: &mut Commands, asset_server: &AssetServer, worlds: &mut PhysicsWorlds, astronaut: &AstronautMass) {
    let Some((position, _)) = worlds.get(WorldId::DEEP_SPACE).player_spawn else {
        return;
    };
    let at = position + to_b2(START_BOULDER_OFFSET);
    let id = WorldId::DEEP_SPACE;
    if let Some(boulder) = spawn_prefab_scaled(commands, asset_server, worlds, id, ASTEROID_A_PATH, at, 0., BOULDER_SCALE, Boulder) {
        worlds.get(id).set_mass(boulder, BOULDER_MASS * astronaut.0);
    }
}

/// After Startup, so deep space has its player spawn point
fn spawn_start_boulder(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    astronaut: Res<AstronautMass>,
) {
    spawn_boulder(&mut commands, &asset_server, &mut worlds, &astronaut);
}

/// B drops a new boulder where the first one was
fn drop_boulder(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    keys: Res<ButtonInput<KeyCode>>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    astronaut: Res<AstronautMass>,
) {
    if keys.just_pressed(KeyCode::KeyB) {
        spawn_boulder(&mut commands, &asset_server, &mut worlds, &astronaut);
    }
}

/// Finds the hardest hit on each boulder in the last step, flashes its tier and logs it, and shatters the boulders
/// that were hit hard enough
fn judge_hits(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    astronaut: Res<AstronautMass>,
    mut boulders: Query<&mut Flash, With<Boulder>>,
) {
    let mut shattered = Vec::new();
    for (id, world) in &worlds.worlds {
        let mut hardest: HashMap<Entity, f32> = HashMap::new();
        for hit in &world.hits.borrow().0 {
            for entity in [hit.a, hit.b].into_iter().flatten().filter(|entity| boulders.contains(*entity)) {
                let impulse = hardest.entry(entity).or_default();
                *impulse = impulse.max(hit.impulse);
            }
        }

        for (boulder, impulse) in hardest {
            let pushes = impulse / astronaut.push();
            if pushes < HIT_FLOOR {
                continue;
            }
            let tier = TIERS.iter().rposition(|tier| pushes >= tier.pushes);
            let name = tier.map_or("too soft", |tier| TIERS[tier].name);
            info!("Boulder hit: {impulse:.2} N·s, {pushes:.2} astronaut pushes, {name}");
            if let Ok(mut flash) = boulders.get_mut(boulder) {
                *flash = Flash { color: tier.map_or(SOFT_COLOR, |tier| TIERS[tier].color), seconds: FLASH_SECONDS };
            }
            if tier == Some(TIERS.len() - 1) {
                shattered.push((*id, boulder));
            }
        }
    }

    for (id, boulder) in shattered {
        let Some(body) = worlds.get(id).bodies.get(&boulder) else {
            continue;
        };
        let (position, velocity) = {
            let body = body.borrow();
            (body.get_position(), body.get_linear_velocity())
        };
        worlds.get_mut(id).remove(boulder);
        commands.entity(boulder).despawn();

        for offset in PIECE_OFFSETS {
            let at = position + to_b2(offset);
            if let Some(piece) = spawn_prefab(&mut commands, &asset_server, &mut worlds, id, ASTEROID_A_PATH, at, 0., AsteroidA) {
                let outward = to_b2(offset.normalize() * PIECE_SPEED);
                worlds.get(id).bodies[&piece].borrow_mut().set_linear_velocity(velocity + outward);
            }
        }
    }
}

fn fade_flashes(time: Res<Time>, mut boulders: Query<(&mut Flash, &mut Sprite)>) {
    for (mut flash, mut sprite) in &mut boulders {
        flash.seconds = (flash.seconds - time.delta_secs()).max(0.);
        let tint = LinearRgba::WHITE.mix(&flash.color.into(), flash.seconds / FLASH_SECONDS);
        sprite.color = tint.into();
    }
}

pub struct SmashPlugin;

impl Plugin for SmashPlugin {
    fn build(&self, app: &mut App) {
        let sandbox = || resource_equals(Sandbox(true));
        app.insert_resource(AstronautMass(prefab_mass(ASTRONAUT_PATH)))
            .add_systems(PostStartup, spawn_start_boulder.run_if(sandbox()))
            // Right after the step, while its hits are there
            .add_systems(FixedUpdate, judge_hits.after(physics::step_physics))
            .add_systems(Update, (
                // Before the sync, so a new boulder is drawn where its body is from its first frame
                drop_boulder.before(physics::sync_bodies).run_if(sandbox()),
                fade_flashes,
            ));
    }
}
