//! Raw materials are stored as counts, so astronauts and ship modules can carry the large amounts of them that
//! things are built from. The handheld claw collects them, see tools.rs. Each material has room of its own, so a full
//! hold of one doesn't keep out another.

use bevy::prelude::*;

use crate::physics::RawMaterial;

/// How much of each raw material an astronaut can carry at the start
pub(crate) const ASTRONAUT_CAPACITY: u32 = 6;
/// How much more of each raw material an astronaut can carry with each upgrade, see crafting.rs
pub(crate) const ASTRONAUT_CAPACITY_PER_UPGRADE: u32 = 4;
/// How much of each raw material a cargo module holds
pub(crate) const CARGO_MODULE_CAPACITY: u32 = 30;

/// How much of each raw material something carries, and how much of each it has room for
#[derive(Component, Debug)]
pub(crate) struct RawStorage {
    /// By RawMaterial
    counts: [u32; RawMaterial::ALL.len()],
    capacities: [u32; RawMaterial::ALL.len()],
}

impl RawStorage {
    /// With room for `capacity` of each raw material
    pub(crate) fn new(capacity: u32) -> Self {
        Self { counts: [0; RawMaterial::ALL.len()], capacities: [capacity; RawMaterial::ALL.len()] }
    }

    /// What `storages` store together, and have room for together
    pub(crate) fn pooled<'a>(storages: impl IntoIterator<Item = &'a RawStorage>) -> Self {
        let mut pooled = Self::new(0);
        for storage in storages {
            for material in RawMaterial::ALL {
                pooled.counts[material as usize] += storage.count(material);
                pooled.capacities[material as usize] += storage.capacity(material);
            }
        }
        pooled
    }

    pub(crate) fn count(&self, material: RawMaterial) -> u32 {
        self.counts[material as usize]
    }

    /// Of all the raw materials together
    pub(crate) fn total(&self) -> u32 {
        self.counts.iter().sum()
    }

    pub(crate) fn capacity(&self, material: RawMaterial) -> u32 {
        self.capacities[material as usize]
    }

    /// Makes room for `by` more of each raw material
    pub(crate) fn grow(&mut self, by: u32) {
        for capacity in &mut self.capacities {
            *capacity += by;
        }
    }

    pub(crate) fn is_full(&self, material: RawMaterial) -> bool {
        self.count(material) >= self.capacity(material)
    }

    /// Takes out up to `amount` units, and gives how many there were to take
    pub(crate) fn take(&mut self, material: RawMaterial, amount: u32) -> u32 {
        let taken = amount.min(self.counts[material as usize]);
        self.counts[material as usize] -= taken;
        taken
    }

    /// Moves as much as there is room for into `other`, and gives how many units it moved
    pub(crate) fn move_into(&mut self, other: &mut RawStorage) -> u32 {
        let mut moved = 0;
        for material in RawMaterial::ALL {
            while self.count(material) > 0 && other.add(material) {
                self.counts[material as usize] -= 1;
                moved += 1;
            }
        }
        moved
    }

    /// Stores one unit, if there is room for it
    pub(crate) fn add(&mut self, material: RawMaterial) -> bool {
        if self.is_full(material) {
            return false;
        }
        self.counts[material as usize] += 1;
        true
    }
}
