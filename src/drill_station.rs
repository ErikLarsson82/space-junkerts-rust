//! The drill station, which drills the asteroid it is on while it is switched on and has power. It breaks off a small
//! asteroid every DRILL_SECONDS_PER_CHUNK, just like an astronaut's drill, out of each of its asteroid chutes and
//! away from the middle of the station, and plays its drilling animation over its drill. Mostly asteroid-b, see
//! STATION_ODDS. While it drills it drains the battery it runs on, as much as the drill module of a ship does.
//! It starts out broken, and has to be repaired with REPAIR_COST before it can be switched on.
//! Not here: it is repaired and switched on and off in its terminal, see terminal.rs.

use bevy::prelude::*;

use crate::{
    FreePower,
    asteroids::{STATION_ODDS, roll_kind, spawn_asteroid},
    interact::BatteryCharge,
    module_roles::NeedsRepair,
    physics::{self, DRILL_STATION_PATH, InWorld, PhysicsWorlds, RawMaterial, asteroid_chutes, to_b2, to_vec2},
    player::Player,
    power::{Powered, RunsOn, drain_for_use},
    ship_drill::DRAIN_PER_SECOND,
    tools::DRILL_SECONDS_PER_CHUNK,
};

const ANIMATION_ART: &str = "4x/drill-station-animation.png";
const ANIMATION_FRAME: UVec2 = UVec2::new(72, 68);
const ANIMATION_FRAMES: u32 = 16;
// How long each frame of the animation is shown
const ANIMATION_FRAME_SECONDS: f32 = 0.05;
// The animation covers the drill at the bottom of the station's 140 pixels tall art, so its middle is this far from
// the middle of the station, in pixels of the 4x art
const ANIMATION_OFFSET: Vec2 = Vec2::new(0., -36.);
// How fast a new asteroid leaves its chute, away from the middle of the station, in m/s
const CHUTE_SPEED: f32 = 0.5;

/// What it takes to repair a drill station, taken from what the astronaut carries, and the charge whatever powers it
/// has to have altogether, see NeedsRepair
pub(crate) const REPAIR_COST: [(RawMaterial, u32); 1] = [(RawMaterial::Metal, 5)];
pub(crate) const REPAIR_POWER: u32 = 40;

/// A drill station, which drills while it is `on` and Powered. It starts out broken, see NeedsRepair, and can only be
/// switched on once it is repaired, at its terminal.
#[derive(Component, Default)]
pub(crate) struct DrillStation {
    pub(crate) on: bool,
    /// How long it has drilled since it last broke off an asteroid
    seconds: f32,
    /// The drilling animation, a child of the station, while it drills
    animation: Option<Entity>,
    /// Charge it has used that is less than a whole unit yet
    drain_due: f32,
}

impl DrillStation {
    /// It is on and has power, so it drills
    pub(crate) fn drilling(&self) -> bool {
        self.animation.is_some()
    }
}

/// The drilling animation, looping for as long as it is there
#[derive(Component)]
struct Drilling(Timer);

#[derive(Resource)]
struct DrillStationAssets {
    image: Handle<Image>,
    layout: Handle<TextureAtlasLayout>,
    /// Where the asteroids come out, in meters from the station's body, unturned
    chutes: Vec<Vec2>,
}

fn load_drill_station_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    commands.insert_resource(DrillStationAssets {
        image: asset_server.load(ANIMATION_ART),
        layout: layouts.add(TextureAtlasLayout::from_grid(ANIMATION_FRAME, ANIMATION_FRAMES, 1, None, None)),
        chutes: asteroid_chutes(DRILL_STATION_PATH).into_iter().map(to_vec2).collect(),
    });
}

/// Breaks off asteroids out of the chutes of the stations that drill, drains the battery each runs on, and starts and
/// stops their animation. Before the sync, so a new asteroid is drawn where its body is from its first frame.
#[allow(clippy::too_many_arguments)]
fn drill_with_stations(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    assets: Res<DrillStationAssets>,
    free: Res<FreePower>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut stations: Query<(Entity, &InWorld, &mut DrillStation, Has<Powered>, Has<NeedsRepair>, Option<&RunsOn>)>,
    mut batteries: Query<&mut BatteryCharge>,
    mut players: Query<&mut Player>,
) {
    for (entity, in_world, mut station, powered, broken, runs_on) in &mut stations {
        let drilling = !broken && station.on && powered;
        match (drilling, station.animation) {
            (true, None) => {
                let animation = commands.spawn((
                    Sprite::from_atlas_image(assets.image.clone(), TextureAtlas { layout: assets.layout.clone(), index: 0 }),
                    Drilling(Timer::from_seconds(ANIMATION_FRAME_SECONDS, TimerMode::Repeating)),
                    // In front of the station's art, behind its power indicator
                    Transform::from_translation(ANIMATION_OFFSET.extend(0.05)),
                    in_world.0.render_layers(),
                )).id();
                commands.entity(entity).add_child(animation);
                station.animation = Some(animation);
            }
            (false, Some(animation)) => {
                commands.entity(animation).despawn();
                station.animation = None;
            }
            _ => {}
        }
        if !drilling {
            continue;
        }

        let station = &mut *station;
        drain_for_use(runs_on, DRAIN_PER_SECOND, time.delta_secs(), &mut station.drain_due, free.0, &mut batteries, &mut players);
        station.seconds += time.delta_secs();
        if station.seconds < DRILL_SECONDS_PER_CHUNK {
            continue;
        }
        station.seconds -= DRILL_SECONDS_PER_CHUNK;
        let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
            continue;
        };
        let chunks: Vec<(Vec2, Vec2)> = {
            let body = body.borrow();
            let center = to_vec2(body.get_world_center());
            assets.chutes.iter().map(|chute| {
                let position = body.get_world_point(to_b2(*chute));
                let away = (to_vec2(position) - center).normalize_or_zero();
                let velocity = to_vec2(body.get_linear_velocity_from_world_point(position)) + away * CHUTE_SPEED;
                (to_vec2(position), velocity)
            }).collect()
        };
        for (position, velocity) in chunks {
            let kind = roll_kind(&STATION_ODDS);
            spawn_asteroid(&mut commands, &asset_server, &mut worlds, in_world.0, kind, position, velocity);
        }
    }
}

fn animate_drilling(time: Res<Time>, mut animations: Query<(&mut Drilling, &mut Sprite)>) {
    for (mut drilling, mut sprite) in &mut animations {
        drilling.0.tick(time.delta());
        if drilling.0.just_finished() && let Some(atlas) = &mut sprite.texture_atlas {
            atlas.index = (atlas.index + 1) % ANIMATION_FRAMES as usize;
        }
    }
}

pub(crate) struct DrillStationPlugin;

impl Plugin for DrillStationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_drill_station_assets)
            .add_systems(Update, (drill_with_stations.before(physics::sync_bodies), animate_drilling));
    }
}
