//! What can be crafted at a terminal, and the raw materials each takes from the ship module's storage

use crate::{physics::RawMaterial, player::Equipment, storage::RawStorage};

/// Something a terminal can craft. Each makes a piece of equipment, which goes into the cargo hold.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Recipe {
    Tether,
    Welder,
    Drill,
    Emp,
    Battery,
    Box,
    CargoModuleSchematic,
}

impl Recipe {
    pub(crate) fn equipment(self) -> Equipment {
        match self {
            Recipe::Tether => Equipment::Tether,
            Recipe::Welder => Equipment::Welder,
            Recipe::Drill => Equipment::Drill,
            Recipe::Emp => Equipment::Emp,
            Recipe::Battery => Equipment::Battery,
            Recipe::Box => Equipment::Box,
            Recipe::CargoModuleSchematic => Equipment::Schematic,
        }
    }

    /// The raw materials it takes, and how many of each
    pub(crate) fn cost(self) -> &'static [(RawMaterial, u32)] {
        use RawMaterial::{ElectronicCircuit, Ice, Metal};
        match self {
            Recipe::Tether => &[(Metal, 2)],
            Recipe::Welder => &[(Metal, 2), (ElectronicCircuit, 1)],
            Recipe::Drill => &[(Metal, 3), (ElectronicCircuit, 1)],
            Recipe::Emp => &[(Metal, 1), (ElectronicCircuit, 2)],
            Recipe::Battery => &[(Metal, 1), (ElectronicCircuit, 1), (Ice, 2)],
            Recipe::Box => &[(Metal, 2)],
            // The construction site it places then takes the materials for the module itself, see construction.rs
            Recipe::CargoModuleSchematic => &[(ElectronicCircuit, 1)],
        }
    }

    pub(crate) fn can_afford(self, storage: &RawStorage) -> bool {
        self.cost().iter().all(|&(material, amount)| storage.count(material) >= amount)
    }

    /// Takes the cost out of `storage`. Only call it when it can afford it.
    pub(crate) fn pay(self, storage: &mut RawStorage) {
        for &(material, amount) in self.cost() {
            storage.take(material, amount);
        }
    }
}
