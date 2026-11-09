//! A derelict module is one the players find rather than build. It is drawn with its derelict art and starts without
//! power, as its on-board battery, if it has one, is empty. The first time something powers it, it becomes the
//! players' own and is drawn as usual. See power.rs for what powers a module.

use bevy::prelude::*;

use crate::{
    interact::{BatteryCharge, Interactable},
    physics::InWorld,
    power::{self, Powered},
};

/// A module the players found. Set by the custom property `derelict` on its spawn point in the world file.
#[derive(Component)]
pub(crate) struct Derelict;

/// The two looks of a module whose RUBE file has derelict art: the image with "derelict" in its file name
#[derive(Component)]
pub(crate) struct ModuleArt {
    pub(crate) normal: Handle<Image>,
    pub(crate) derelict: Handle<Image>,
}

/// Empties the on-board batteries inside a module as it becomes derelict. Before power is handed out, so a derelict
/// never runs on the charge its battery would otherwise start with.
pub(crate) fn empty_derelict_batteries(
    derelicts: Query<&Children, Added<Derelict>>,
    portals: Query<&Interactable>,
    mut batteries: Query<(&InWorld, &mut BatteryCharge)>,
) {
    for children in &derelicts {
        // The batteries are in the world the module's portal leads into
        let inside: Vec<_> = children.iter().filter_map(|child| portals.get(child).ok()?.leads_to()).collect();
        for (in_world, mut charge) in &mut batteries {
            if inside.contains(&in_world.0) {
                charge.0 = 0;
            }
        }
    }
}

/// A derelict that has power is the players' own from then on
fn restore_derelicts(mut commands: Commands, restored: Query<Entity, (With<Derelict>, With<Powered>)>) {
    for module in &restored {
        commands.entity(module).remove::<Derelict>();
        info!("A derelict module has power again");
    }
}

/// Draws each module with the art for whether it is derelict
fn show_module_art(mut modules: Query<(&ModuleArt, &mut Sprite, Has<Derelict>)>) {
    for (art, mut sprite, derelict) in &mut modules {
        let image = if derelict { &art.derelict } else { &art.normal };
        if sprite.image != *image {
            sprite.image = image.clone();
        }
    }
}

pub struct DerelictPlugin;

impl Plugin for DerelictPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (
            empty_derelict_batteries.before(power::distribute_power),
            restore_derelicts,
            show_module_art,
        ));
    }
}
