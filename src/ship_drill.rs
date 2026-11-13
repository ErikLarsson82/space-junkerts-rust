//! The drill module of a ship drills what is in front of its drill tip while it is switched on at a terminal of the
//! ship and has power, and drains the battery the ship runs on for as long as it is on, see DRAIN_PER_SECOND.
//! Like the handheld drill it breaks a small asteroid off the big asteroid every DRILL_SECONDS_PER_CHUNK, mostly
//! asteroid-c, see SHIP_DRILL_ODDS, pulverizes small asteroids, and wears away ice and metal, once they are no longer
//! immune. Nothing is left of what it pulverizes or wears away. It tears through junk far faster than the handheld
//! drill, see junk.rs. It sprays particles at its tip while it runs.
//! Not here: it is switched on and off in a terminal, see terminal.rs, and the drill tip is marked in its RUBE file,
//! see drill_tips.

use bevy::prelude::*;

use crate::{
    FreePower,
    asteroids::{AsteroidKind, Immune, SHIP_DRILL_ODDS, pulverize, roll_kind, spawn_asteroid, wear_away, wears_away},
    interact::BatteryCharge,
    junk::{Junk, SHIP_DRILL_SPEED, destroy_junk},
    particles::{Burst, DRILL_BITE, DRILL_GLANCE},
    physics::{self, Asteroid, InWorld, PhysicsWorlds, RawMaterial, drill_tips, to_b2, to_vec2},
    player::Player,
    power::{Powered, RunsOn, drain_for_use},
    ship_modules::{DRILL_MODULE_PATH, DrillModule},
    tools::DRILL_SECONDS_PER_CHUNK,
};

// The drill works on the first thing this far past its tip, away from the middle of the module, in meters
const DRILL_REACH: f32 = 0.2;
/// How much charge a running drill takes from the battery the ship runs on, per second. A drill station takes as much.
pub(crate) const DRAIN_PER_SECOND: f32 = 1.;
// After it hits a small asteroid, or ice or metal, it hits again this much later, in seconds, like the handheld drill
const HIT_COOLDOWN: f32 = 0.5;
// How fast a new asteroid drifts off to the side of the drill, in m/s, on top of the speed of what it came off
const CHUNK_SPEED: f32 = 0.4;

/// Where the drill tips of the drill module are, in meters from its body, unturned
#[derive(Resource)]
struct DrillTips(Vec<Vec2>);

fn load_drill_tips(mut commands: Commands) {
    let tips: Vec<Vec2> = drill_tips(DRILL_MODULE_PATH).into_iter().map(to_vec2).collect();
    if tips.is_empty() {
        warn!("{DRILL_MODULE_PATH} has no fixture with drill_tip, so it can't drill");
    }
    commands.insert_resource(DrillTips(tips));
}

/// What a drill does to what it is on, worked out while the worlds are borrowed and done after
enum Work {
    /// Breaks a new asteroid of a kind off the big one, at a place, moving at a velocity
    BreakOff(AsteroidKind, Vec2, Vec2),
    Pulverize(Entity),
    WearAway(Entity, RawMaterial),
    /// Junk it has drilled through
    Wreck(Entity),
}

/// Drills with every drill module that is on and has power, and drains its battery. Before the sync, so a new
/// asteroid is drawn where its body is from its first frame.
#[allow(clippy::too_many_arguments)]
fn drill_with_modules(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    tips: Res<DrillTips>,
    free: Res<FreePower>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut drills: Query<(Entity, &InWorld, &mut DrillModule, Option<&RunsOn>), With<Powered>>,
    asteroids: Query<(), With<Asteroid>>,
    small_asteroids: Query<&AsteroidKind>,
    materials: Query<&RawMaterial>,
    mut junk: Query<&mut Junk>,
    immune: Query<(), With<Immune>>,
    mut batteries: Query<&mut BatteryCharge>,
    mut players: Query<&mut Player>,
) {
    let delta = time.delta_secs();
    for (drill, in_world, mut module, runs_on) in &mut drills {
        if !module.on {
            continue;
        }
        let id = in_world.0;

        drain_for_use(runs_on, DRAIN_PER_SECOND, delta, &mut module.drain_due, free.0, &mut batteries, &mut players);
        module.cooldown = (module.cooldown - delta).max(0.);

        let mut work = Vec::new();
        let mut on_big_asteroid = false;
        {
            let world = worlds.get(id);
            let Some(body) = world.bodies.get(&drill) else {
                continue;
            };
            let (center, tip_points, velocity_at) = {
                let body = body.borrow();
                let center = to_vec2(body.get_world_center());
                let points: Vec<Vec2> = tips.0.iter().map(|tip| to_vec2(body.get_world_point(to_b2(*tip)))).collect();
                (center, points, to_vec2(body.get_linear_velocity()))
            };
            for tip in tip_points {
                let out = (tip - center).normalize_or_zero();
                let reach = tip + out * DRILL_REACH;
                let Some((target, point)) = world.ray_cast(drill, to_b2(tip), to_b2(reach)) else {
                    // Running free, a spark now and then, right at the tip
                    commands.trigger(Burst { world: id, position: tip, velocity: velocity_at, direction: out, style: DRILL_GLANCE });
                    continue;
                };
                let point = to_vec2(point);
                let entity = target.borrow().get_user_data().and_then(|data| data.entity);
                let velocity = to_vec2(target.borrow().get_linear_velocity_from_world_point(to_b2(point)));
                let workable = entity.filter(|entity| {
                    !immune.contains(*entity)
                        && (asteroids.contains(*entity)
                            || small_asteroids.contains(*entity)
                            || materials.get(*entity).is_ok_and(|material| wears_away(*material))
                            || junk.contains(*entity))
                });
                let style = if workable.is_some() { DRILL_BITE } else { DRILL_GLANCE };
                commands.trigger(Burst { world: id, position: point, velocity, direction: -out, style });
                let Some(entity) = workable else {
                    continue;
                };

                if let Ok(mut junk) = junk.get_mut(entity) {
                    // Worn down for as long as the drill is on it, no cooldown
                    if junk.drill(delta * SHIP_DRILL_SPEED) {
                        work.push(Work::Wreck(entity));
                    }
                } else if asteroids.contains(entity) {
                    on_big_asteroid = true;
                    if module.seconds + delta >= DRILL_SECONDS_PER_CHUNK {
                        // Off to one side of the drill, clear of it, as an asteroid-c is wider than the drill
                        let kind = roll_kind(&SHIP_DRILL_ODDS);
                        let side = out.perp() * if fastrand::bool() { 1. } else { -1. };
                        let clear = kind.radius() + 0.1;
                        let position = point - out * clear + side * (clear + DRILL_REACH);
                        work.push(Work::BreakOff(kind, position, velocity + side * CHUNK_SPEED));
                    }
                } else if module.cooldown == 0. {
                    if small_asteroids.contains(entity) {
                        work.push(Work::Pulverize(entity));
                    } else if let Ok(&material) = materials.get(entity) {
                        work.push(Work::WearAway(entity, material));
                    }
                }
            }
        }

        // The big asteroid is worked on for as long as the drill stays on it
        module.seconds = if on_big_asteroid { module.seconds + delta } else { 0. };
        if module.seconds >= DRILL_SECONDS_PER_CHUNK {
            module.seconds -= DRILL_SECONDS_PER_CHUNK;
        }
        for job in work {
            match job {
                Work::BreakOff(kind, position, velocity) => {
                    spawn_asteroid(&mut commands, &asset_server, &mut worlds, id, kind, position, velocity);
                }
                Work::Pulverize(entity) => {
                    module.cooldown = HIT_COOLDOWN;
                    pulverize(&mut commands, &mut worlds, id, entity);
                }
                Work::WearAway(entity, material) => {
                    module.cooldown = HIT_COOLDOWN;
                    wear_away(&mut commands, &mut worlds, id, entity, material);
                }
                Work::Wreck(entity) => destroy_junk(&mut commands, &asset_server, &mut worlds, id, entity),
            }
        }
    }
}

pub(crate) struct ShipDrillPlugin;

impl Plugin for ShipDrillPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_drill_tips)
            .add_systems(Update, drill_with_modules.before(physics::sync_bodies));
    }
}
