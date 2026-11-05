//! Animations that play once and are gone. A twinkle where a claw took something in, a puff of smoke on a chunk of
//! metal or ice that was just broken out of an asteroid-a, following it as it flies, and speed lines where an
//! astronaut dashed off.
//! Others ask for them with commands.trigger(Twinkle { .. }), Smoke { .. } or DashLines { .. }.

use bevy::prelude::*;

use crate::physics::{WorldId, meters_to_world};

const TWINKLE_ART: &str = "4x/twinkle_animation.png";
const TWINKLE_FRAME: UVec2 = UVec2::new(20, 20);
const TWINKLE_FRAMES: u32 = 5;
const SMOKE_ART: &str = "4x/smoke_animation.png";
const SMOKE_FRAME: UVec2 = UVec2::new(24, 36);
const SMOKE_FRAMES: u32 = 7;
const DASH_ART: &str = "4x/dash-animation.png";
const DASH_FRAME: UVec2 = UVec2::new(80, 80);
const DASH_FRAMES: u32 = 5;
// How long each frame is shown
const FRAME_SECONDS: f32 = 0.08;

/// Twinkles where something was taken in, in meters in the world `world`
#[derive(Event)]
pub(crate) struct Twinkle {
    pub(crate) world: WorldId,
    pub(crate) position: Vec2,
}

/// A puff of smoke on top of `entity`, which is in the world `world`, following it
#[derive(Event)]
pub(crate) struct Smoke {
    pub(crate) world: WorldId,
    pub(crate) entity: Entity,
}

/// Speed lines where an astronaut dashed off `direction`, at `position` in meters in the world `world`
#[derive(Event)]
pub(crate) struct DashLines {
    pub(crate) world: WorldId,
    pub(crate) position: Vec2,
    pub(crate) direction: Vec2,
}

/// An animation that plays through its sheet once, and is despawned after its last frame
#[derive(Component)]
struct PlayOnce {
    frames: usize,
    timer: Timer,
}

#[derive(Resource)]
struct EffectSprites {
    twinkle: Handle<Image>,
    twinkle_layout: Handle<TextureAtlasLayout>,
    smoke: Handle<Image>,
    smoke_layout: Handle<TextureAtlasLayout>,
    dash: Handle<Image>,
    dash_layout: Handle<TextureAtlasLayout>,
}

fn load_effect_sprites(mut commands: Commands, asset_server: Res<AssetServer>, mut layouts: ResMut<Assets<TextureAtlasLayout>>) {
    commands.insert_resource(EffectSprites {
        twinkle: asset_server.load(TWINKLE_ART),
        twinkle_layout: layouts.add(TextureAtlasLayout::from_grid(TWINKLE_FRAME, TWINKLE_FRAMES, 1, None, None)),
        smoke: asset_server.load(SMOKE_ART),
        smoke_layout: layouts.add(TextureAtlasLayout::from_grid(SMOKE_FRAME, SMOKE_FRAMES, 1, None, None)),
        dash: asset_server.load(DASH_ART),
        dash_layout: layouts.add(TextureAtlasLayout::from_grid(DASH_FRAME, DASH_FRAMES, 1, None, None)),
    });
}

/// What a one-shot animation of `frames` frames is made of
fn play_once(image: &Handle<Image>, layout: &Handle<TextureAtlasLayout>, frames: u32) -> (Sprite, PlayOnce) {
    (
        Sprite::from_atlas_image(image.clone(), TextureAtlas { layout: layout.clone(), index: 0 }),
        PlayOnce { frames: frames as usize, timer: Timer::from_seconds(FRAME_SECONDS, TimerMode::Repeating) },
    )
}

fn spawn_twinkle(twinkle: On<Twinkle>, mut commands: Commands, sprites: Res<EffectSprites>) {
    commands.spawn((
        play_once(&sprites.twinkle, &sprites.twinkle_layout, TWINKLE_FRAMES),
        // In front of the bodies
        Transform::from_translation(meters_to_world(twinkle.world, twinkle.position).extend(1.5)),
        twinkle.world.render_layers(),
    ));
}

fn spawn_smoke(smoke: On<Smoke>, mut commands: Commands, sprites: Res<EffectSprites>) {
    let puff = commands.spawn((
        play_once(&sprites.smoke, &sprites.smoke_layout, SMOKE_FRAMES),
        // In front of what it is on
        Transform::from_xyz(0., 0., 0.5),
        smoke.world.render_layers(),
    )).id();
    // Its entity can be gone already, as when it was chomped in the same frame
    if let Ok(mut entity) = commands.get_entity(smoke.entity) {
        entity.add_child(puff);
    } else {
        commands.entity(puff).despawn();
    }
}

fn spawn_dash_lines(dash: On<DashLines>, mut commands: Commands, sprites: Res<EffectSprites>) {
    commands.spawn((
        play_once(&sprites.dash, &sprites.dash_layout, DASH_FRAMES),
        // The lines run along the way it dashes, in front of the bodies
        Transform::from_translation(meters_to_world(dash.world, dash.position).extend(1.5))
            .with_rotation(Quat::from_rotation_z(dash.direction.to_angle())),
        dash.world.render_layers(),
    ));
}

fn animate_play_once(mut commands: Commands, time: Res<Time>, mut animations: Query<(Entity, &mut PlayOnce, &mut Sprite)>) {
    for (entity, mut animation, mut sprite) in &mut animations {
        animation.timer.tick(time.delta());
        if !animation.timer.just_finished() {
            continue;
        }
        let Some(atlas) = &mut sprite.texture_atlas else {
            continue;
        };
        if atlas.index + 1 < animation.frames {
            atlas.index += 1;
        } else {
            commands.entity(entity).despawn();
        }
    }
}

pub(crate) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_effect_sprites)
            .add_observer(spawn_twinkle)
            .add_observer(spawn_smoke)
            .add_observer(spawn_dash_lines)
            .add_systems(Update, animate_play_once);
    }
}
