//! Stars, nebulae and galaxies strewn over the backdrop of deep space, at random places and angles. Some of them spin,
//! very slowly. They are drawn right in front of the backdrop, which hides whatever is behind it, and behind
//! everything else.

use std::f32::consts::TAU;

use bevy::prelude::*;

use crate::{
    HUD_WIDTH,
    physics::{PIXELS_PER_METER, PhysicsWorlds, WorldId, meters_to_world},
};

/// What is strewn: its art, how many, and how far back it is drawn. All in front of the backdrop at 0, and behind the
/// interactables at 0.5. The biggest are the farthest back.
const SCENERY: [(&str, usize, f32); 3] = [
    ("4x/galaxy.png", 2, 0.1),
    ("4x/nebula.png", 5, 0.15),
    ("4x/star.png", 40, 0.2),
];
// Kept this far inside the edge of the backdrop, in meters, so the frame round it stays clear
const MARGIN: f32 = 1.;
// One in this many spins
const SPINNING_ONE_IN: usize = 3;
// The fastest a spinning one turns, in rad/s. At 0.02 it takes over 5 minutes to go round.
const MAX_SPIN: f32 = 0.02;

/// A piece of scenery that turns this many rad/s, counterclockwise for more than 0
#[derive(Component)]
struct Spin(f32);

/// After Startup, so deep space is loaded
fn strew_scenery(mut commands: Commands, asset_server: Res<AssetServer>, worlds: NonSend<PhysicsWorlds>) {
    let id = WorldId::DEEP_SPACE;
    let Some(backdrop) = &worlds.get(id).backdrop else {
        warn!("Deep space has no backdrop to strew scenery over");
        return;
    };
    // The part of the backdrop that isn't under the HUD on the right
    let min = backdrop.center - backdrop.size / 2. + MARGIN;
    let max = backdrop.center + backdrop.size / 2. - MARGIN - Vec2::X * HUD_WIDTH / PIXELS_PER_METER;

    for (art, count, z) in SCENERY {
        let image = asset_server.load(art);
        for _ in 0..count {
            let position = min + (max - min) * Vec2::new(fastrand::f32(), fastrand::f32());
            let transform = Transform::from_translation(meters_to_world(id, position).extend(z))
                .with_rotation(Quat::from_rotation_z(fastrand::f32() * TAU));
            let mut scenery = commands.spawn((Sprite::from_image(image.clone()), transform, id.render_layers()));
            if fastrand::usize(..SPINNING_ONE_IN) == 0 {
                scenery.insert(Spin((fastrand::f32() * 2. - 1.) * MAX_SPIN));
            }
        }
    }
}

fn spin_scenery(time: Res<Time>, mut spinning: Query<(&Spin, &mut Transform)>) {
    for (spin, mut transform) in &mut spinning {
        transform.rotate_z(spin.0 * time.delta_secs());
    }
}

pub(crate) struct BackdropPlugin;

impl Plugin for BackdropPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostStartup, strew_scenery)
            .add_systems(Update, spin_scenery);
    }
}
