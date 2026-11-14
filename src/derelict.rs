//! A derelict module is one the players find rather than build. It is drawn with its derelict art and starts without
//! power, as its on-board battery, if it has one, is empty. Its lights and its power indicator stay off for as long as
//! it is derelict, see lights.rs and power.rs.
//! The first time something powers it, it becomes the players' own and is drawn as usual. One that is broken too, see
//! NeedsRepair, only wakes its terminal with that power, so it can be repaired there, and becomes theirs once it is:
//! its art changes, its lights flicker on and its terminal comes online. See power.rs for what powers a module.
//! What a derelict is stays unknown, its role's art hidden and its name "unknown module", until someone looks at its
//! terminal, see Identified.

use bevy::prelude::*;

use crate::{
    interact::{BatteryCharge, Interactable},
    module_roles::NeedsRepair,
    physics::InWorld,
    power::{self, Powered},
};

/// The art of a cargo module's role over its hull, a child of the module, see module_roles.rs. Hidden while the module
/// is derelict, so its hull doesn't give away what it is.
#[derive(Component)]
pub(crate) struct RoleArt;

/// A derelict whose terminal the players have looked at, powered or not, so they know what it is. Until then it is
/// an unknown module wherever it is named, see terminal.rs.
#[derive(Component)]
pub(crate) struct Identified;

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

/// A derelict that has power, and isn't broken, is the players' own from then on. One that is broken stays derelict
/// until it is repaired at its terminal, which takes the power it has.
fn restore_derelicts(mut commands: Commands, restored: Query<Entity, (With<Derelict>, With<Powered>, Without<NeedsRepair>)>) {
    for module in &restored {
        commands.entity(module).remove::<Derelict>();
        info!("A derelict module has power again");
    }
}

/// Draws each module with the art for whether it is derelict, and the art of its role only once it isn't
fn show_module_art(
    mut modules: Query<(&ModuleArt, &mut Sprite, Has<Derelict>)>,
    mut role_art: Query<(&ChildOf, &mut Visibility), With<RoleArt>>,
    derelicts: Query<(), With<Derelict>>,
) {
    for (art, mut sprite, derelict) in &mut modules {
        let image = if derelict { &art.derelict } else { &art.normal };
        if sprite.image != *image {
            sprite.image = image.clone();
        }
    }
    for (parent, mut visibility) in &mut role_art {
        visibility.set_if_neq(if derelicts.contains(parent.parent()) { Visibility::Hidden } else { Visibility::Inherited });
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
