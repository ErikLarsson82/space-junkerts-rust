//! Junk: old wreckage stuck in place in deep space. The handheld drill wears it down very slowly, the drill module of
//! a ship very fast, see SHIP_DRILL_SPEED. Once a piece has
//! taken damage, a tiny bar by it shows how far along it is. Once it is destroyed, it bursts into wreckage and leaves
//! two metal pieces.
//! Not here: the drills are in tools.rs and ship_drill.rs, the sound of junk being destroyed in audio.rs, and junk-a is spawned from the
//! deep space world file in physics/spawn.rs.

use bevy::prelude::*;

use crate::{
    effects::Smoke,
    material_bars::{ART_PIXEL, BAR_COLOR},
    particles::{Burst, METAL_BURST, WRECKAGE},
    physics::{InWorld, PIXELS_PER_METER, PhysicsWorlds, RawMaterial, WorldId, spawn_prefab, to_b2, to_vec2},
};

pub(crate) const JUNK_A_PATH: &str = "assets/junk-a.json";

// How long the handheld drill takes to destroy a junk-a without upgrades, in seconds
const DRILL_SECONDS: f32 = 20.;
/// The drill module of a ship wears junk down this many times as fast as the handheld drill, so in a second
pub(crate) const SHIP_DRILL_SPEED: f32 = 20.;
// A destroyed junk-a leaves a metal piece at each of these, from its middle, turned with it, in meters
const PIECE_OFFSETS: [Vec2; 2] = [Vec2::new(-0.25, 0.), Vec2::new(0.25, 0.)];
// How fast the metal pieces drift apart, in m/s
const PIECE_SPEED: f32 = 0.4;

// The damage bar is this far above the middle of the junk, whichever way the junk is turned, in meters
const BAR_OFFSET: f32 = 0.5;
// How long its fill is when full, and how tall, in pixels of the 1x art. Its background has a pixel around it.
const BAR_LENGTH: f32 = 12.;
const BAR_HEIGHT: f32 = 1.;
// In front of the junk, and the fill in front of its background
const BAR_Z: f32 = 0.6;
const FILL_Z: f32 = 0.01;
const BAR_BACKGROUND: Color = Color::srgb(0x0f as f32 / 255., 0x38 as f32 / 255., 0x0f as f32 / 255.);

/// A piece of junk, with how far the drill has worn it down, from 0 to 1
#[derive(Component, Default)]
pub(crate) struct Junk {
    damage: f32,
}

impl Junk {
    /// Drills it for `seconds` of drill time. Gives true once it is destroyed.
    pub(crate) fn drill(&mut self, seconds: f32) -> bool {
        self.damage = (self.damage + seconds / DRILL_SECONDS).min(1.);
        self.damage >= 1.
    }
}

/// On a piece of junk once it has its damage bar, which is a child of it with the fill as its own child
#[derive(Component)]
struct DamageBar {
    fill: Entity,
}

/// Junk was destroyed, for the sound of it, see audio.rs
#[derive(Event)]
pub(crate) struct JunkDestroyed;

/// Destroys a piece of junk in a burst of wreckage, and leaves two metal pieces where it was, immune for a moment, see
/// asteroids.rs. Must not be called during a step.
pub(crate) fn destroy_junk(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    junk: Entity,
) {
    // Two drills can finish the same one in the same step
    let Some(body) = worlds.get(id).bodies.get(&junk) else {
        return;
    };
    let (position, angle) = {
        let body = body.borrow();
        (to_vec2(body.get_position()), body.get_angle())
    };
    worlds.get_mut(id).remove(junk);
    // Its damage bar with it, as that is its child
    commands.entity(junk).despawn();
    for style in [WRECKAGE, METAL_BURST] {
        commands.trigger(Burst { world: id, position, velocity: Vec2::ZERO, direction: Vec2::X, style });
    }
    commands.trigger(JunkDestroyed);

    for offset in PIECE_OFFSETS.map(|offset| Vec2::from_angle(angle).rotate(offset)) {
        let at = to_b2(position + offset);
        let Some(metal) = spawn_prefab(commands, asset_server, worlds, id, RawMaterial::Metal.path(), at, angle, RawMaterial::Metal) else {
            continue;
        };
        worlds.get(id).bodies[&metal].borrow_mut().set_linear_velocity(to_b2(offset.normalize_or_zero() * PIECE_SPEED));
        commands.trigger(Smoke { world: id, entity: metal });
    }
}

/// Gives a piece of junk its damage bar once it has taken damage, and fills the bar by how much it has
fn show_damage(
    mut commands: Commands,
    junk: Query<(Entity, &Junk, &InWorld, &Transform, Option<&DamageBar>), Changed<Junk>>,
    mut fills: Query<(&mut Sprite, &mut Transform), Without<Junk>>,
) {
    for (entity, junk, in_world, transform, bar) in &junk {
        if junk.damage <= 0. {
            continue;
        }
        // Whole pixels of the art, from the left, with at least one as soon as it has taken damage
        let width = (junk.damage * BAR_LENGTH).ceil() * ART_PIXEL;
        let size = Vec2::new(width, BAR_HEIGHT * ART_PIXEL);
        let x = (width - BAR_LENGTH * ART_PIXEL) / 2.;
        match bar {
            Some(bar) => {
                if let Ok((mut sprite, mut transform)) = fills.get_mut(bar.fill) {
                    sprite.custom_size = Some(size);
                    transform.translation.x = x;
                }
            }
            None => {
                let layers = in_world.0.render_layers();
                let fill = commands.spawn((
                    Sprite::from_color(BAR_COLOR, size),
                    Transform::from_xyz(x, 0., FILL_Z),
                    layers.clone(),
                )).id();
                // Junk doesn't move, so turning the bar back once keeps it level above it
                let level = transform.rotation.inverse();
                let size = Vec2::new(BAR_LENGTH + 2., BAR_HEIGHT + 2.) * ART_PIXEL;
                let bar = commands.spawn((
                    Sprite::from_color(BAR_BACKGROUND, size),
                    Transform::from_translation(level * Vec3::Y * BAR_OFFSET * PIXELS_PER_METER + Vec3::Z * BAR_Z)
                        .with_rotation(level),
                    layers,
                )).add_child(fill).id();
                commands.entity(entity).add_child(bar).insert(DamageBar { fill });
            }
        }
    }
}

pub(crate) struct JunkPlugin;

impl Plugin for JunkPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show_damage);
    }
}
