//! The lights inside a module. While the module has no power its interior is dark: a see-through black rect over its
//! layout and everyone in it. When the power comes back the lights flicker on like fluorescent tubes, see
//! PowerRestored.

use bevy::prelude::*;

use crate::{
    derelict::Derelict,
    interact::Interactable,
    physics::{PIXELS_PER_METER, WorldId, meters_to_world},
    power::{self, Powered, UsesPower},
};

const DARK: Color = Color::srgba(0., 0., 0., 0.6);
// In front of the astronauts at 2, and behind the crosshair and help text at 3
const DARK_Z: f32 = 2.5;
// When the power comes back the lights go on and off for these many seconds each, starting with on, and then stay on
const FLICKER: [f32; 7] = [0.02, 0.04, 0.02, 0.08, 0.03, 0.03, 0.03];

/// The power came back to a module, and the lights in it flicker on
#[derive(Message)]
pub(crate) struct PowerRestored;

/// The dark over the interior `world`, shown while the module round it has no power
#[derive(Component)]
struct Darkness {
    world: WorldId,
    /// Whether the module had power the last frame. None before the first frame, so an interior that has power from
    /// the start doesn't flicker on.
    powered: Option<bool>,
    /// How long ago its power went on or off
    seconds: f32,
}

impl Darkness {
    fn lit(&self) -> bool {
        if self.powered == Some(false) {
            return false;
        }
        let mut left = self.seconds;
        for (step, seconds) in FLICKER.into_iter().enumerate() {
            if left < seconds {
                return step % 2 == 0;
            }
            left -= seconds;
        }
        true
    }
}

/// Spawns the dark over the interior `id`, whose layout art has its middle at `center` and is `size` big, in meters
pub(crate) fn spawn_darkness(commands: &mut Commands, id: WorldId, center: Vec2, size: Vec2) {
    commands.spawn((
        // Lit, without a flicker, until the module is found to have no power
        Darkness { world: id, powered: None, seconds: FLICKER.iter().sum() },
        Sprite::from_color(DARK, size * PIXELS_PER_METER),
        Transform::from_translation(meters_to_world(id, center).extend(DARK_Z)),
        Visibility::Hidden,
        id.render_layers(),
    ));
}

/// Darkens each interior while the module round it has no power, and flickers its lights on when the power comes back.
/// A derelict stays dark even with power, until it is the players' own, see derelict.rs.
fn switch_lights(
    time: Res<Time>,
    mut restored: MessageWriter<PowerRestored>,
    mut darknesses: Query<(&mut Darkness, &mut Visibility)>,
    portals: Query<(&Interactable, &ChildOf)>,
    modules: Query<(Has<Powered>, Has<Derelict>), With<UsesPower>>,
) {
    for (mut darkness, mut visibility) in &mut darknesses {
        // The module whose portal leads into the interior. An interior of something that doesn't use power stays lit.
        let powered = portals.iter()
            .filter(|(portal, _)| portal.leads_to() == Some(darkness.world))
            .find_map(|(_, parent)| modules.get(parent.parent()).ok())
            .is_none_or(|(powered, derelict)| powered && !derelict);
        match darkness.powered {
            None => darkness.powered = Some(powered),
            Some(was) if was != powered => {
                darkness.powered = Some(powered);
                darkness.seconds = 0.;
                if powered {
                    restored.write(PowerRestored);
                }
            }
            _ => {}
        }
        darkness.seconds += time.delta_secs();
        visibility.set_if_neq(if darkness.lit() { Visibility::Hidden } else { Visibility::Inherited });
    }
}

pub(crate) struct LightsPlugin;

impl Plugin for LightsPlugin {
    fn build(&self, app: &mut App) {
        // After the power is worked out, so the first frame sees which modules have it from the start
        app.add_message::<PowerRestored>()
            .add_systems(Update, switch_lights.after(power::distribute_power));
    }
}
