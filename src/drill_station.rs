//! The drill station, which drills the asteroid it is on while it is switched on and has power. It breaks off an
//! asteroid-a every DRILL_SECONDS_PER_CHUNK, just like an astronaut's drill, out of each of its asteroid chutes and
//! away from the middle of the station, and plays its drilling animation over its drill.
//! Not here: it is switched on and off in its terminal, see terminal.rs, and there are never more than MAX_ASTEROID_A
//! asteroid-a, see physics/spawn.rs.

use bevy::prelude::*;

use crate::{
    physics::{
        self, ASTEROID_A_PATH, AsteroidA, DRILL_STATION_PATH, InWorld, PhysicsWorlds, asteroid_chutes, spawn_prefab,
        to_b2, to_vec2,
    },
    power::Powered,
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
// How fast a new asteroid-a leaves its chute, away from the middle of the station, in m/s
const CHUTE_SPEED: f32 = 0.5;

/// A drill station, which drills while it is `on` and Powered
#[derive(Component, Default)]
pub(crate) struct DrillStation {
    pub(crate) on: bool,
    /// How long it has drilled since it last broke off an asteroid-a
    seconds: f32,
    /// The drilling animation, a child of the station, while it drills
    animation: Option<Entity>,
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
    /// Where asteroid-a come out, in meters from the station's body, unturned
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

/// Breaks off asteroid-a out of the chutes of the stations that drill, and starts and stops their animation.
/// Before the sync, so a new asteroid-a is drawn where its body is from its first frame.
fn drill_with_stations(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    assets: Res<DrillStationAssets>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut stations: Query<(Entity, &InWorld, &mut DrillStation, Has<Powered>)>,
) {
    for (entity, in_world, mut station, powered) in &mut stations {
        let drilling = station.on && powered;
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
            let angle = fastrand::f32() * std::f32::consts::TAU;
            let chunk = spawn_prefab(&mut commands, &asset_server, &mut worlds, in_world.0, ASTEROID_A_PATH, to_b2(position), angle, AsteroidA);
            if let Some(chunk) = chunk {
                worlds.get(in_world.0).bodies[&chunk].borrow_mut().set_linear_velocity(to_b2(velocity));
            }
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
