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

    pub(crate) fn can_afford(self, storages: &[&mut RawStorage]) -> bool {
        can_afford(self.cost(), storages)
    }

    /// Takes the cost out of `storages`. Only call it when they can afford it.
    pub(crate) fn pay(self, storages: &mut [&mut RawStorage]) {
        pay(self.cost(), storages);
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

/// `storages` together have all of `cost`, as the ship modules of a ship do
pub(crate) fn can_afford(cost: &[(RawMaterial, u32)], storages: &[&mut RawStorage]) -> bool {
    cost.iter().all(|&(material, amount)| storages.iter().map(|storage| storage.count(material)).sum::<u32>() >= amount)
}

/// Takes `cost` out of `storages`, as much as it can from the first one first. Only call it when they can afford it.
pub(crate) fn pay(cost: &[(RawMaterial, u32)], storages: &mut [&mut RawStorage]) {
    for &(material, amount) in cost {
        let mut left = amount;
        for storage in storages.iter_mut() {
            left -= storage.take(material, left);
            if left == 0 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cost two storages only have together is taken from the first one first, and then from the other
    #[test]
    fn pays_from_several_storages() {
        let (mut own, mut other) = (RawStorage::new(10), RawStorage::new(10));
        own.add(RawMaterial::Metal);
        for _ in 0..3 {
            other.add(RawMaterial::Metal);
        }
        let cost = [(RawMaterial::Metal, 3)];
        assert!(!can_afford(&cost, &[&mut own]));
        let mut storages = [&mut own, &mut other];
        assert!(can_afford(&cost, &storages));
        pay(&cost, &mut storages);
        assert_eq!((own.count(RawMaterial::Metal), other.count(RawMaterial::Metal)), (0, 1));
    }
}
