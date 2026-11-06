//! What can be crafted at a terminal, and the raw materials each takes from the ship module's storage

use bevy::prelude::*;

use crate::{
    physics::RawMaterial,
    player::{Equipment, STARTING_EQUIPMENT_SLOTS},
    storage::RawStorage,
};

/// Something a terminal can craft. Each makes a piece of equipment, which goes into the cargo hold.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Recipe {
    Tether,
    Welder,
    Drill,
    Emp,
    Battery,
    Claw,
    WideFrameModuleSchematic,
}

impl Recipe {
    pub(crate) fn equipment(self) -> Equipment {
        match self {
            Recipe::Tether => Equipment::Tether,
            Recipe::Welder => Equipment::Welder,
            Recipe::Drill => Equipment::Drill,
            Recipe::Emp => Equipment::Emp,
            Recipe::Battery => Equipment::Battery,
            Recipe::Claw => Equipment::Claw,
            Recipe::WideFrameModuleSchematic => Equipment::Schematic,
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
            Recipe::Claw => &[(Metal, 2)],
            // The construction site it places then takes the materials for the module itself, see construction.rs
            Recipe::WideFrameModuleSchematic => &[(ElectronicCircuit, 1)],
        }
    }

    pub(crate) fn can_afford(self, storage: &RawStorage) -> bool {
        can_afford(self.cost(), storage)
    }

    /// Takes the cost out of `storage`. Only call it when it can afford it.
    pub(crate) fn pay(self, storage: &mut RawStorage) {
        pay(self.cost(), storage);
    }
}

/// Something a terminal can upgrade for the player using it. Each goes up a level at a time, each level costing
/// more than the one before.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Upgrade {
    /// One more piece of equipment the player can carry
    EquipmentSlot,
    /// The handheld drill works faster, see tools.rs
    Drill,
    /// The handheld claw has bigger jaws, see tools.rs
    Claw,
    /// The player can carry more raw materials, see storage.rs
    Storage,
}

impl Upgrade {
    pub(crate) const ALL: [Upgrade; 4] = [Upgrade::EquipmentSlot, Upgrade::Drill, Upgrade::Claw, Upgrade::Storage];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Upgrade::EquipmentSlot => "Equipment slot",
            Upgrade::Drill => "Handheld drill",
            Upgrade::Claw => "Handheld claw",
            Upgrade::Storage => "Raw material storage",
        }
    }

    /// How many times it can be upgraded
    pub(crate) fn max_level(self) -> u8 {
        match self {
            // Until the player can carry every piece of equipment
            Upgrade::EquipmentSlot => (Equipment::ALL.len() - STARTING_EQUIPMENT_SLOTS) as u8,
            Upgrade::Drill | Upgrade::Claw | Upgrade::Storage => 3,
        }
    }

    /// The raw materials it takes to reach `level`, from 1, and how many of each. Only metal and ice, as electronic
    /// circuits are rare.
    pub(crate) fn cost(self, level: u8) -> Vec<(RawMaterial, u32)> {
        use RawMaterial::{Ice, Metal};
        let level = level as u32;
        match self {
            Upgrade::EquipmentSlot => vec![(Metal, 2 * level), (Ice, level)],
            Upgrade::Drill => vec![(Metal, 2 * level + 1), (Ice, level)],
            Upgrade::Claw => vec![(Metal, 2 * level), (Ice, level + 1)],
            Upgrade::Storage => vec![(Metal, 3 * level), (Ice, level)],
        }
    }
}

/// How far a player has upgraded each Upgrade, from 0
#[derive(Component, Default)]
pub(crate) struct Upgrades([u8; Upgrade::ALL.len()]);

impl Upgrades {
    pub(crate) fn level(&self, upgrade: Upgrade) -> u8 {
        self.0[upgrade as usize]
    }

    pub(crate) fn raise(&mut self, upgrade: Upgrade) {
        self.0[upgrade as usize] += 1;
    }
}

/// `storage` has all of `cost`
pub(crate) fn can_afford(cost: &[(RawMaterial, u32)], storage: &RawStorage) -> bool {
    cost.iter().all(|&(material, amount)| storage.count(material) >= amount)
}

/// Takes `cost` out of `storage`. Only call it when it can afford it.
pub(crate) fn pay(cost: &[(RawMaterial, u32)], storage: &mut RawStorage) {
    for &(material, amount) in cost {
        storage.take(material, amount);
    }
}
