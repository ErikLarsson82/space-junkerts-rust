//! The roles of the cargo modules in the world: the lifeboat the players start in, and the modules they find. They all
//! have the body and the inside of a cargo module, with the art of their role over the middle of the hull. Each role
//! gives the ship it is part of some of what a terminal can do, see Capability. A terminal offers what every working
//! module tethered or docked to its own gives, see terminal.rs, so no module can do much alone.
//! Every role but the lifeboat starts out broken, see NeedsRepair, and gives nothing until it is repaired at its own
//! terminal. The ones the world file marks derelict are derelict too: the players power one up to reach its terminal,
//! repair it, and only then is it theirs, with its lights on and its terminal online, see derelict.rs.
//! The ones with a cargo spot inside start with loot there, locked until they are repaired, see inventory.rs.
//! The world file has three kinds of spawn points for them: spawn_cargo_module_lifeboat, and
//! spawn_cargo_module_easy and spawn_cargo_module_difficult, which each get a role picked at random from EASY or
//! DIFFICULT, never the same role twice, see assign_roles.
//! A cargo module without a role, as the ones built into the sandbox ships, can do everything, as before.
//! Of the modules found in the world, only the lifeboat and the workshop are sure to have both their docking ports.
//! Every role can also be built at the workshop, at a cost, see build_cost. A built one is the players' own, working
//! and docked, with both its ports.

use bevy::prelude::*;

use crate::{physics::RawMaterial, storage::CARGO_MODULE_CAPACITY};

use RawMaterial::{ElectronicCircuit, Ice, Metal};

/// The chance that a module found in the world is missing its north port, and on its own the same for its south port,
/// unless it keeps its ports, see ModuleRole::keeps_ports
pub(crate) const PORT_MISSING_CHANCE: f32 = 0.4;

/// What a working module of each role gives the ship it is part of
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ModuleRole {
    Lifeboat,
    Generator,
    Workshop,
    Comms,
    Silo,
    NavCore,
    /// An extra on-board battery, which can be handcranked like the lifeboat's
    Battery,
}

impl ModuleRole {
    /// Every role, in the order the workshop lists them to build, see build_cost
    pub(crate) const ALL: [ModuleRole; 7] = [
        ModuleRole::Lifeboat,
        ModuleRole::Generator,
        ModuleRole::Workshop,
        ModuleRole::Comms,
        ModuleRole::Silo,
        ModuleRole::NavCore,
        ModuleRole::Battery,
    ];

    /// What spawn_cargo_module_easy and spawn_cargo_module_difficult pick from
    pub(crate) const EASY: [ModuleRole; 4] =
        [ModuleRole::Comms, ModuleRole::Generator, ModuleRole::Workshop, ModuleRole::Battery];
    pub(crate) const DIFFICULT: [ModuleRole; 3] = [ModuleRole::Silo, ModuleRole::Comms, ModuleRole::NavCore];

    /// The role a spawn point of the world file stands for, or picks from
    pub(crate) fn pool(spawn: &str) -> Option<&'static [ModuleRole]> {
        match spawn {
            "spawn_cargo_module_lifeboat" => Some(&[ModuleRole::Lifeboat]),
            "spawn_cargo_module_easy" => Some(&ModuleRole::EASY),
            "spawn_cargo_module_difficult" => Some(&ModuleRole::DIFFICULT),
            _ => None,
        }
    }

    /// As in a sentence, "the generator module". Capitalized for a title.
    pub(crate) fn name(self) -> &'static str {
        match self {
            ModuleRole::Lifeboat => "lifeboat",
            ModuleRole::Generator => "generator module",
            ModuleRole::Workshop => "workshop module",
            ModuleRole::Comms => "comms module",
            ModuleRole::Silo => "silo",
            ModuleRole::NavCore => "nav core",
            ModuleRole::Battery => "battery module",
        }
    }

    /// As in a title or a menu, "Generator module"
    pub(crate) fn title(self) -> &'static str {
        match self {
            ModuleRole::Lifeboat => "Lifeboat",
            ModuleRole::Generator => "Generator module",
            ModuleRole::Workshop => "Workshop module",
            ModuleRole::Comms => "Comms module",
            ModuleRole::Silo => "Silo",
            ModuleRole::NavCore => "Nav core",
            ModuleRole::Battery => "Battery module",
        }
    }

    /// What its blueprint takes to build it at the workshop, see ship_modules.rs. Far more than repairing one that is
    /// found, and electronic circuits above all, as they are scarce.
    pub(crate) fn build_cost(self) -> &'static [(RawMaterial, u32)] {
        match self {
            ModuleRole::Lifeboat => &[(Metal, 12), (Ice, 6), (ElectronicCircuit, 2)],
            ModuleRole::Generator => &[(Metal, 15), (Ice, 6), (ElectronicCircuit, 2)],
            ModuleRole::Workshop => &[(Metal, 18), (Ice, 6), (ElectronicCircuit, 3)],
            ModuleRole::Comms => &[(Metal, 16), (Ice, 6), (ElectronicCircuit, 3)],
            ModuleRole::Silo => &[(Metal, 20), (Ice, 8), (ElectronicCircuit, 3)],
            ModuleRole::NavCore => &[(Metal, 22), (Ice, 8), (ElectronicCircuit, 4)],
            ModuleRole::Battery => &[(Metal, 14), (Ice, 4), (ElectronicCircuit, 2)],
        }
    }

    /// Whether one found in the world always has both its docking ports. The others may be missing either of them,
    /// see PORT_MISSING_CHANCE, and have to be tethered by the missing side instead.
    pub(crate) fn keeps_ports(self) -> bool {
        matches!(self, ModuleRole::Lifeboat | ModuleRole::Workshop)
    }

    /// Its art, drawn over the middle of the cargo module's hull. The lifeboat has the hull HUD there instead, and the
    /// battery module the battery animation, showing its charge, see module_hud.rs.
    pub(crate) fn art(self) -> Option<&'static str> {
        match self {
            ModuleRole::Lifeboat | ModuleRole::Battery => None,
            ModuleRole::Generator => Some("4x/generator-module.png"),
            ModuleRole::Workshop => Some("4x/workshop-module.png"),
            ModuleRole::Comms => Some("4x/comms-module.png"),
            ModuleRole::Silo => Some("4x/silo.png"),
            ModuleRole::NavCore => Some("4x/nav-core-module.png"),
        }
    }

    pub(crate) fn capabilities(self) -> Capabilities {
        use Capability::*;
        Capabilities::of(match self {
            // Its handcrank and its battery are on panels of their own
            ModuleRole::Lifeboat => &[],
            ModuleRole::Generator => &[Generator, Recharge],
            ModuleRole::Workshop => &[Inventory, Craft, Upgrade, BuildShipModule],
            ModuleRole::Comms => &[DistressCall, Camera],
            ModuleRole::Silo => &[Inventory],
            ModuleRole::NavCore => &[Pilot, SpaceTravel],
            ModuleRole::Battery => &[Recharge],
        })
    }

    /// What it takes to repair it, from what the astronaut carries. Rolled at random once, to be tuned in playtests.
    pub(crate) fn repair_cost(self) -> Option<&'static [(RawMaterial, u32)]> {
        match self {
            ModuleRole::Lifeboat => None,
            ModuleRole::Generator => Some(&[(Metal, 5), (Ice, 2)]),
            ModuleRole::Workshop => Some(&[(Metal, 3), (Ice, 1)]),
            ModuleRole::Comms => Some(&[(Metal, 8), (Ice, 3), (ElectronicCircuit, 1)]),
            ModuleRole::Silo => Some(&[(Metal, 11), (Ice, 3), (ElectronicCircuit, 2)]),
            ModuleRole::NavCore => Some(&[(Metal, 9), (Ice, 2), (ElectronicCircuit, 1)]),
            ModuleRole::Battery => Some(&[(Metal, 7), (Ice, 2)]),
        }
    }

    /// What it takes to repair it, if it starts out broken: the raw materials of repair_cost, and the charge its ship
    /// has to have altogether, more for the difficult ones
    pub(crate) fn needs_repair(self) -> Option<NeedsRepair> {
        let power = match self {
            ModuleRole::Lifeboat => 0,
            ModuleRole::Generator | ModuleRole::Workshop | ModuleRole::Battery => 40,
            ModuleRole::Comms => 60,
            ModuleRole::Silo => 80,
            ModuleRole::NavCore => 100,
        };
        self.repair_cost().map(|cost| NeedsRepair { cost, power })
    }

    /// How much of each raw material it stores. Only the workshop and the silo store anything, the silo a lot.
    pub(crate) fn storage_capacity(self) -> u32 {
        match self {
            ModuleRole::Workshop => CARGO_MODULE_CAPACITY,
            ModuleRole::Silo => 4 * CARGO_MODULE_CAPACITY,
            _ => 0,
        }
    }

    /// The world file of its inside. Every role has the cargo module's body, so this is what tells them apart inside,
    /// in place of the portal_to of cargo-module.json. Only the lifeboat's and the battery module's have an on-board
    /// battery, and only the lifeboat's and the workshop's a cargo spot.
    pub(crate) fn inside(self) -> &'static str {
        match self {
            ModuleRole::Lifeboat => "lifeboat-layout",
            ModuleRole::Generator => "generator-module-layout",
            ModuleRole::Workshop => "workshop-module-layout",
            ModuleRole::Comms => "comms-module-layout",
            ModuleRole::Silo => "silo-module-layout",
            ModuleRole::NavCore => "nav-core-module-layout",
            ModuleRole::Battery => "battery-module-layout",
        }
    }
}

/// Something a terminal can do, given by a working module of the ship it is on, see ModuleRole::capabilities.
/// Docking isn't one: every terminal in a module with docking ports has it, see terminal.rs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Capability {
    Generator,
    Recharge,
    Inventory,
    Craft,
    Upgrade,
    BuildShipModule,
    DistressCall,
    Camera,
    Pilot,
    SpaceTravel,
}

/// A set of capabilities
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Capabilities(u16);

impl Capabilities {
    /// What a cargo module without a role can do
    pub(crate) const ALL: Capabilities = Capabilities(u16::MAX);

    pub(crate) fn of(capabilities: &[Capability]) -> Self {
        Self(capabilities.iter().fold(0, |set, capability| set | 1 << *capability as u16))
    }

    pub(crate) fn has(self, capability: Capability) -> bool {
        self.0 & 1 << capability as u16 != 0
    }

    pub(crate) fn union(self, other: Capabilities) -> Self {
        Self(self.0 | other.0)
    }
}

/// A module that is broken, and what it takes to repair it at its terminal: the raw materials, taken from what the
/// astronaut carries, and `power`, the charge its ship has to have altogether to bring it back to life, which is only
/// measured, not used up, see ShipCharge. It gives the ship nothing meanwhile.
/// While it is derelict too, power only wakes its terminal, for the repair: it stays derelict until it is repaired,
/// see derelict.rs.
#[derive(Component)]
pub(crate) struct NeedsRepair {
    pub(crate) cost: &'static [(RawMaterial, u32)],
    pub(crate) power: u32,
}

/// A role for each of `spawns`, the names of the spawn points of a world, for the ones that are a cargo module with a
/// role: the lifeboat for its spawn point, and a role at random from its pool for an easy or a difficult one, never one
/// another spawn point has. If the pools are too small for that, the ones left over get no role.
pub(crate) fn assign_roles(spawns: &[&str]) -> Vec<Option<ModuleRole>> {
    const TRIES: usize = 100;
    let pools: Vec<Option<&[ModuleRole]>> = spawns.iter().map(|spawn| ModuleRole::pool(spawn)).collect();
    let mut best: Vec<Option<ModuleRole>> = vec![None; spawns.len()];
    for _ in 0..TRIES {
        let mut order: Vec<usize> = (0..spawns.len()).filter(|index| pools[*index].is_some()).collect();
        fastrand::shuffle(&mut order);
        let mut roles: Vec<Option<ModuleRole>> = vec![None; spawns.len()];
        let mut complete = true;
        for index in order {
            let free: Vec<ModuleRole> = pools[index].into_iter().flatten()
                .filter(|role| !roles.contains(&Some(**role)))
                .copied()
                .collect();
            match fastrand::choice(&free) {
                Some(role) => roles[index] = Some(*role),
                None => complete = false,
            }
        }
        if complete {
            return roles;
        }
        if roles.iter().flatten().count() > best.iter().flatten().count() {
            best = roles;
        }
    }
    warn!("The cargo module spawn points need more roles than their pools have without repeating one");
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_role_twice() {
        // As in the world file
        let spawns = [
            "spawn_cargo_module_lifeboat",
            "spawn_cargo_module_easy",
            "spawn_cargo_module_easy",
            "spawn_cargo_module_easy",
            "spawn_cargo_module_difficult",
            "spawn_cargo_module_difficult",
            "spawn_cargo_module_difficult",
            "spawn_player",
        ];
        for _ in 0..50 {
            let roles = assign_roles(&spawns);
            assert_eq!(roles[0], Some(ModuleRole::Lifeboat));
            assert_eq!(roles[7], None);
            let given: Vec<ModuleRole> = roles.iter().flatten().copied().collect();
            assert_eq!(given.len(), 7);
            for (index, role) in given.iter().enumerate() {
                assert!(!given[index + 1..].contains(role), "{role:?} given twice");
            }
            for index in 1..4 {
                assert!(ModuleRole::EASY.contains(&roles[index].unwrap()));
            }
            for index in 4..7 {
                assert!(ModuleRole::DIFFICULT.contains(&roles[index].unwrap()));
            }
        }
    }

    #[test]
    fn capabilities() {
        let ship = ModuleRole::Workshop.capabilities().union(ModuleRole::Generator.capabilities());
        assert!(ship.has(Capability::Craft) && ship.has(Capability::Generator));
        assert!(!ModuleRole::Lifeboat.capabilities().has(Capability::Generator));
        assert!(!ship.has(Capability::SpaceTravel));
        assert!(Capabilities::ALL.has(Capability::SpaceTravel));
    }
}
