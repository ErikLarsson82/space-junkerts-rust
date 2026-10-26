//! Raw materials are stored as counts, so astronauts and ship modules can carry the large amounts of them that
//! things are built from. The handheld claw collects them, see tools.rs.

use bevy::prelude::*;

use crate::physics::RawMaterial;

pub(crate) const ASTRONAUT_CAPACITY: u32 = 6;
/// How much more an astronaut can carry with each upgrade, see crafting.rs
pub(crate) const ASTRONAUT_CAPACITY_PER_UPGRADE: u32 = 4;
pub(crate) const CARGO_MODULE_CAPACITY: u32 = 30;

/// How much of each raw material something carries. Every unit takes up the same room, and together they have to
/// fit in the capacity.
#[derive(Component, Debug)]
pub(crate) struct RawStorage {
    /// By RawMaterial
    counts: [u32; RawMaterial::ALL.len()],
    capacity: u32,
}

impl RawStorage {
    pub(crate) fn new(capacity: u32) -> Self {
        Self { counts: [0; RawMaterial::ALL.len()], capacity }
    }

    pub(crate) fn count(&self, material: RawMaterial) -> u32 {
        self.counts[material as usize]
    }

    pub(crate) fn total(&self) -> u32 {
        self.counts.iter().sum()
    }

    pub(crate) fn capacity(&self) -> u32 {
        self.capacity
    }

    pub(crate) fn grow(&mut self, by: u32) {
        self.capacity += by;
    }

    pub(crate) fn is_full(&self) -> bool {
        self.total() >= self.capacity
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
        if self.is_full() {
            return false;
        }
        self.counts[material as usize] += 1;
        true
    }
}
