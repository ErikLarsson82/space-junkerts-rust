//! Raw materials are stored as counts, so astronauts and ship modules can carry the large amounts of them that
//! things are built from. The box collects them, see tools.rs.

use bevy::prelude::*;

use crate::physics::RawMaterial;

pub(crate) const ASTRONAUT_CAPACITY: u32 = 6;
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

    pub(crate) fn is_full(&self) -> bool {
        self.total() >= self.capacity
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
