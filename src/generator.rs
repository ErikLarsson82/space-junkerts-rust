//! The generator in every cargo module, which turns ice into charge for the module's on-board battery. Once started it
//! takes one ice from the module's storage, or from a module tethered to it, and oxidizes it into fuel over
//! OXIDIZE_SECONDS. Then it burns the fuel over BURN_SECONDS, charging the on-board battery as it goes, and takes the
//! next ice. Stopping it pauses it where it is.
//! For trying it out, I loads one ice straight into every generator, and I again takes away all the ice, from the
//! generators and from the storage of every ship module, so the running ones stall.
//! Not here: it is started and stopped at the terminal, which shows how far along it is, see terminal.rs.

use bevy::prelude::*;

use crate::{
    interact::{BatteryCharge, Interactable, ON_BOARD_CAPACITY},
    physics::{InWorld, PhysicsWorlds, RawMaterial, WorldId},
    player::Player,
    spacecraft::tethered_to,
    storage::RawStorage,
};

// How long one ice takes to oxidize into fuel, and how long that fuel burns, in seconds
const OXIDIZE_SECONDS: f32 = 4.;
const BURN_SECONDS: f32 = 12.;
// How much charge the fuel of one ice gives the on-board battery, over BURN_SECONDS
const CHARGE_PER_ICE: f32 = 120.;

/// What a generator is doing with the ice it is on
#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) enum GeneratorPhase {
    /// It has no ice, and takes the next one as soon as it runs
    #[default]
    Empty,
    /// How far the ice has oxidized into fuel, from 0 to 1
    Oxidizing(f32),
    /// How much of the fuel is left to burn, from 1 to 0
    Burning(f32),
}

/// The generator of a cargo module
#[derive(Component, Default)]
pub(crate) struct Generator {
    pub(crate) running: bool,
    pub(crate) phase: GeneratorPhase,
    /// Charge burnt that is less than a whole unit yet
    charge_due: f32,
}

impl Generator {
    /// Whether it is started and has ice to work on, not stopped or stalled
    pub(crate) fn active(&self) -> bool {
        self.running && self.phase != GeneratorPhase::Empty
    }
}

/// Runs the generators that are started: takes ice, oxidizes it, and burns the fuel into the on-board battery
fn run_generators(
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    mut generators: Query<(Entity, &mut Generator, &Children)>,
    portals: Query<&Interactable>,
    mut storages: Query<&mut RawStorage, Without<Player>>,
    mut batteries: Query<(&InWorld, &mut BatteryCharge)>,
) {
    let seconds = time.delta_secs();
    for (module, mut generator, children) in &mut generators {
        if !generator.running {
            continue;
        }
        generator.phase = match generator.phase {
            GeneratorPhase::Empty => GeneratorPhase::Empty,
            GeneratorPhase::Oxidizing(done) => match done + seconds / OXIDIZE_SECONDS {
                done if done >= 1. => GeneratorPhase::Burning(1.),
                done => GeneratorPhase::Oxidizing(done),
            },
            GeneratorPhase::Burning(left) => {
                let burnt = (seconds / BURN_SECONDS).min(left);
                generator.charge_due += burnt * CHARGE_PER_ICE;
                let whole = generator.charge_due as u32;
                generator.charge_due -= whole as f32;
                // The on-board battery is in the world the module's portal leads into
                let inside: Vec<WorldId> = children.iter().filter_map(|child| portals.get(child).ok()?.leads_to()).collect();
                if let Some((_, mut battery)) = batteries.iter_mut().find(|(in_world, _)| inside.contains(&in_world.0)) {
                    battery.0 = (battery.0 + whole).min(ON_BOARD_CAPACITY);
                }
                if left - burnt <= 0. { GeneratorPhase::Empty } else { GeneratorPhase::Burning(left - burnt) }
            }
        };
        // The next ice in the same frame the fuel runs out, so a generator that has ice never shows as stalled. From
        // the module's own storage first, as it is the first one tethered_to gives.
        if generator.phase == GeneratorPhase::Empty {
            let took = tethered_to(&worlds, module).into_iter()
                .any(|entity| storages.get_mut(entity).is_ok_and(|mut storage| storage.take(RawMaterial::Ice, 1) == 1));
            if took {
                generator.phase = GeneratorPhase::Oxidizing(0.);
            }
        }
    }
}

/// I loads one ice into every generator, and the next I takes away all ice from the generators and the ship modules
fn debug_ice(
    keys: Res<ButtonInput<KeyCode>>,
    // Whether the last I loaded ice, so the next one takes it away
    mut loaded: Local<bool>,
    mut generators: Query<&mut Generator>,
    mut storages: Query<&mut RawStorage, Without<Player>>,
) {
    if !keys.just_pressed(KeyCode::KeyI) {
        return;
    }
    *loaded = !*loaded;
    for mut generator in &mut generators {
        generator.phase = if *loaded { GeneratorPhase::Oxidizing(0.) } else { GeneratorPhase::Empty };
    }
    if !*loaded {
        for mut storage in &mut storages {
            storage.take(RawMaterial::Ice, u32::MAX);
        }
    }
    info!("{}", if *loaded { "Loaded one ice into every generator" } else { "Took away all ice" });
}

pub(crate) struct GeneratorPlugin;

impl Plugin for GeneratorPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (debug_ice, run_generators).chain());
    }
}
