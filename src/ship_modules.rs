//! Ship modules built onto the docking ports of another: the cockpit and the engine of the spacecraft, the claw
//! module, which chomps what drifts into it while the ship powers it, see claw.rs, the drill module, see
//! ship_drill.rs, and every cargo module with a role, at a far higher cost, see module_roles.rs. A port gets a
//! blueprint at a
//! terminal, drawn where the module will be. While autobuild is on, the blueprint takes the raw
//! materials it needs from the storage of the ship, one every AUTOBUILD_SECONDS. Once it has them all, or right away in
//! free mode, the module is built in its place and docked to the ship, see LinkKind::Dock.
//! Two modules dock port to port: the port of the new one on the port of the ship, facing each other, so the two
//! overlap and only one of them is drawn.
//! Two ships dock the same way: the docking sensors of a ship look for a free port of another ship close to a free
//! port of its own, and once the two face each other closely enough the ships can be docked at a terminal. The other
//! ship is moved the last bit, so the ports line up exactly.
//! A docking port picked at a terminal flashes, so the players can see which one it is.
//! Not here: the docking ports are added to the bodies in physics, see extension_ports. The terminal menus are in
//! terminal.rs, and what the parts make up is in spacecraft.rs.

use std::{
    collections::{HashMap, HashSet},
    f32::consts::FRAC_PI_2,
};

use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{
    FreeMode,
    claw::{CLAW_MODULE_PATH, ClawModule},
    effects::Gain,
    module_roles::ModuleRole,
    physics::{
        self, CARGO_MODULE_PATH, InWorld, PhysicsWorld, PhysicsWorlds, RawMaterial, WorldId, extension_ports, load_json,
        meters_to_world, prefab_sprite, spawn_prefab, spawn_role_module, to_b2, to_vec2,
    },
    player::Player,
    power::UsesPower,
    spacecraft::{SpacecraftPart, tethered_to},
    storage::RawStorage,
};

pub(crate) const COCKPIT_MODULE_PATH: &str = "assets/cockpit-module.json";
const ENGINE_MODULE_PATH: &str = "assets/engine-module.json";
pub(crate) const DRILL_MODULE_PATH: &str = "assets/drill-module.json";
// A blueprint is drawn with the art of a placed schematic, stretched to the size of the part
const BLUEPRINT_IMAGE: &str = "4x/schematic-construction-area.png";
// Behind the ship modules, like a construction site
const BLUEPRINT_Z: f32 = 0.8;
// While autobuild is on, a blueprint takes one raw material from the ship's storage this often, in seconds
const AUTOBUILD_SECONDS: f32 = 0.5;
// The docking sensors see a free port of another ship this close to a free port of their own, in meters
const SENSOR_RANGE: f32 = 3.;
// A docking port picked at a terminal blinks this many times a second
const FLASHES_PER_SECOND: f32 = 4.;
// Two ports are aligned when they are this close, in meters, and face each other this closely, in degrees
const ALIGNED_DISTANCE: f32 = 0.25;
const ALIGNED_DEGREES: f32 = 15.;

/// Which side of a ship module a docking port is on, from the name RUBE gives its extension port
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Side {
    North,
    South,
    East,
    West,
}

impl Side {
    pub(crate) fn from_rube(name: &str) -> Option<Self> {
        match name {
            "north" => Some(Side::North),
            "south" => Some(Side::South),
            "east" => Some(Side::East),
            "west" => Some(Side::West),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Side::North => "North",
            Side::South => "South",
            Side::East => "East",
            Side::West => "West",
        }
    }

    /// The way out of the module through the port, relative to the module
    fn normal(self) -> Vec2 {
        match self {
            Side::North => Vec2::Y,
            Side::South => Vec2::NEG_Y,
            Side::East => Vec2::X,
            Side::West => Vec2::NEG_X,
        }
    }

    /// How a docking port on this side is turned from lying along the north side, in radians
    pub(crate) fn turn(self) -> f32 {
        self.normal().to_angle() - FRAC_PI_2
    }
}

/// The name RUBE gives an extension port: the side it is on, and which of the ports on that side it is when there are
/// more than one, as in "north" or "south_alpha"
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PortName {
    pub(crate) side: Side,
    label: Option<String>,
}

impl PortName {
    pub(crate) fn from_rube(name: &str) -> Option<Self> {
        let (side, label) = match name.split_once('_') {
            Some((side, label)) => (side, Some(label.to_owned())),
            None => (name, None),
        };
        Some(Self { side: Side::from_rube(side)?, label })
    }

    /// As in "North" or "South alpha"
    pub(crate) fn title(&self) -> String {
        match &self.label {
            Some(label) => format!("{} {label}", self.side.name()),
            None => self.side.name().to_owned(),
        }
    }
}

/// The ship modules that can be built on a docking port: the small ones, and the cargo modules with a role, see
/// module_roles.rs
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum ShipModuleType {
    Cockpit,
    Engine,
    Claw,
    Drill,
    Role(ModuleRole),
}

impl ShipModuleType {
    /// The small ones. The cargo modules are ModuleRole::ALL.
    pub(crate) const ALL: [ShipModuleType; 4] =
        [ShipModuleType::Cockpit, ShipModuleType::Engine, ShipModuleType::Claw, ShipModuleType::Drill];

    /// The part of the spacecraft it is, if it is one
    fn part(self) -> Option<SpacecraftPart> {
        match self {
            ShipModuleType::Cockpit => Some(SpacecraftPart::Cockpit),
            ShipModuleType::Engine => Some(SpacecraftPart::Engine),
            ShipModuleType::Claw | ShipModuleType::Drill | ShipModuleType::Role(_) => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match (self, self.part()) {
            (_, Some(part)) => part.name(),
            (ShipModuleType::Role(role), _) => role.title(),
            (ShipModuleType::Drill, None) => "Drill",
            (_, None) => "Claw",
        }
    }

    /// The raw materials its blueprint takes, and how many of each
    pub(crate) fn cost(self) -> &'static [(RawMaterial, u32)] {
        match (self, self.part()) {
            (_, Some(part)) => part.cost(),
            (ShipModuleType::Role(role), _) => role.build_cost(),
            (ShipModuleType::Drill, None) => &[(RawMaterial::Metal, 5), (RawMaterial::ElectronicCircuit, 1)],
            (_, None) => &[(RawMaterial::Metal, 4), (RawMaterial::ElectronicCircuit, 1)],
        }
    }

    /// The prefab it is built as, which docks by its first extension port, or a cargo module by its south one, see
    /// DockingPorts
    fn path(self) -> &'static str {
        match self {
            ShipModuleType::Cockpit => COCKPIT_MODULE_PATH,
            ShipModuleType::Engine => ENGINE_MODULE_PATH,
            ShipModuleType::Claw => CLAW_MODULE_PATH,
            ShipModuleType::Drill => DRILL_MODULE_PATH,
            ShipModuleType::Role(_) => CARGO_MODULE_PATH,
        }
    }
}

/// What is on a docking port
pub(crate) enum PortState {
    Free,
    /// A blueprint of `module`, with how many it has been given of each raw material in its cost, in that order.
    /// `blueprint` is its sprite, once it is drawn.
    Building { module: ShipModuleType, delivered: Vec<u32>, blueprint: Option<Entity> },
    /// Docked to `module`
    Docked { module: Entity },
}

/// Where a ship module can dock to another
pub(crate) struct Port {
    pub(crate) name: PortName,
    pub(crate) side: Side,
    /// Relative to the body of the ship module it is on, in meters
    at: B2vec2,
    /// Its art, hidden while the port of the other module is drawn on top of it
    sprite: Entity,
    pub(crate) state: PortState,
}

impl Port {
    /// The first raw material the blueprint on the port still needs, if it is building
    fn missing(&self) -> Option<RawMaterial> {
        let PortState::Building { module, delivered, .. } = &self.state else {
            return None;
        };
        module.cost().iter().zip(delivered).find(|((_, needed), delivered)| *delivered < needed).map(|((material, _), _)| *material)
    }

    /// Each raw material the blueprint on the port takes, with how many it has and how many it needs
    pub(crate) fn progress(&self) -> Vec<(RawMaterial, u32, u32)> {
        let PortState::Building { module, delivered, .. } = &self.state else {
            return Vec::new();
        };
        module.cost().iter().zip(delivered).map(|(&(material, needed), &delivered)| (material, delivered, needed)).collect()
    }
}

/// A docking port of a ship module: the module, and the index of the port in its ExtensionPorts
pub(crate) type PortRef = (Entity, usize);

/// The docking ports picked at the terminals this frame, which flash, see flash_ports
#[derive(Resource, Default)]
pub(crate) struct FlashedPorts(pub(crate) Vec<PortRef>);

/// What the docking sensors of a ship see, see scan_docking_ports
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DockingSensor {
    Nothing,
    /// A free port of another ship is in range, but not aligned with the free port of this ship closest to it. How
    /// far apart they are in meters, and how far from facing each other in degrees.
    InRange { distance: f32, degrees: f32 },
    /// A free port of this ship and one of another ship are aligned, and can be docked
    Aligned { own: PortRef, other: PortRef },
}

/// The docking ports of a ship module, from the extension ports in its RUBE file, see spawn_prefab
#[derive(Component)]
pub(crate) struct ExtensionPorts {
    pub(crate) ports: Vec<Port>,
    /// The blueprints on the ports of the ship the module is part of take what they need from the ship's storage, while
    /// this is on for any module of the ship
    pub(crate) autobuild: bool,
    /// Since autobuild last took a raw material
    seconds: f32,
    /// What the docking sensors of the ship the module is part of see
    pub(crate) sensor: DockingSensor,
    /// Docks to the other ship if the sensor still shows aligned ports, see dock_ships
    pub(crate) dock: bool,
}

impl ExtensionPorts {
    /// The ports by name, where they are relative to the body of the ship module, and their art
    pub(crate) fn new(ports: Vec<(PortName, B2vec2, Entity)>) -> Self {
        let ports = ports.into_iter()
            .map(|(name, at, sprite)| Port { side: name.side, name, at, sprite, state: PortState::Free })
            .collect();
        Self { ports, autobuild: false, seconds: 0., sensor: DockingSensor::Nothing, dock: false }
    }

    /// Puts a blueprint of `module` on the port with this index, if it is free
    pub(crate) fn start(&mut self, index: usize, module: ShipModuleType) -> bool {
        let Some(port) = self.ports.get_mut(index).filter(|port| matches!(port.state, PortState::Free)) else {
            return false;
        };
        port.state = PortState::Building { module, delivered: vec![0; module.cost().len()], blueprint: None };
        true
    }

    /// Puts a blueprint of `module` that has all it needs on the port on `side`, so it is built right away
    fn start_built(&mut self, side: Side, module: ShipModuleType) -> bool {
        let Some(index) = self.ports.iter().position(|port| port.side == side) else {
            return false;
        };
        if !self.start(index, module) {
            return false;
        }
        if let PortState::Building { delivered, .. } = &mut self.ports[index].state {
            *delivered = module.cost().iter().map(|(_, needed)| *needed).collect();
        }
        true
    }
}

/// Ship modules to build on the ports of a new module right away, by the side of the port, as for the ships sandbox
/// mode starts with. Gone once they are started.
#[derive(Component)]
pub(crate) struct Prebuilt(pub(crate) Vec<(Side, ShipModuleType)>);

/// Starts the prebuilt modules of every new module, as blueprints with all they need, so build_ship_modules builds
/// them in the same frame
fn start_prebuilt(mut commands: Commands, mut ships: Query<(Entity, &Prebuilt, &mut ExtensionPorts)>) {
    for (ship, prebuilt, mut ports) in &mut ships {
        for &(side, module) in &prebuilt.0 {
            if !ports.start_built(side, module) {
                warn!("No free {} port to build a {} on", side.name().to_lowercase(), module.name().to_lowercase());
            }
        }
        commands.entity(ship).remove::<Prebuilt>();
    }
}

/// A drill module, docked to a ship module. It drills while it is `on` and has power, see ship_drill.rs.
#[derive(Component, Default)]
#[require(UsesPower)]
pub(crate) struct DrillModule {
    pub(crate) on: bool,
    /// How long it has drilled the big asteroid since it last broke off an asteroid
    pub(crate) seconds: f32,
    /// Seconds left before it can hit a small asteroid, or ice or metal, again
    pub(crate) cooldown: f32,
    /// Charge it has used that is less than a whole unit yet
    pub(crate) drain_due: f32,
}

/// A built part of the spacecraft, docked to a ship module
#[derive(Component)]
pub(crate) struct ShipPart(pub(crate) SpacecraftPart);

/// The port each ship module type docks by: its side and where it is on the module, by the module's prefab. None when
/// the prefab has no extension port. A cargo module with a role docks by its south port, as it has none on its east and
/// west sides, see spawn_role_module.
#[derive(Resource)]
struct DockingPorts {
    by_path: HashMap<&'static str, Option<(Side, B2vec2)>>,
    cargo_module: Option<(Side, B2vec2)>,
}

impl DockingPorts {
    fn of(&self, module: ShipModuleType) -> Option<(Side, B2vec2)> {
        match module {
            ShipModuleType::Role(_) => self.cargo_module,
            _ => self.by_path.get(module.path()).copied().flatten(),
        }
    }
}

fn load_docking_ports(mut commands: Commands) {
    // The first port of `path`, or its first on `side`
    let port = |path: &str, side: Option<Side>| {
        let port = extension_ports(path, &load_json(path)).into_iter()
            .filter_map(|(name, at)| Some((PortName::from_rube(&name)?.side, at)))
            .find(|(port_side, _)| side.is_none_or(|side| *port_side == side));
        if port.is_none() {
            warn!("{path} needs an extension port to be docked by");
        }
        port
    };
    let mut by_path = HashMap::new();
    for path in ShipModuleType::ALL.map(ShipModuleType::path) {
        by_path.entry(path).or_insert_with(|| port(path, None));
    }
    commands.insert_resource(DockingPorts { by_path, cargo_module: port(CARGO_MODULE_PATH, Some(Side::South)) });
}

/// Where a module docks to a port of another, relative to the other one, and how it is turned: with its own port on
/// the same spot, facing the other way. `port` is the other one's port, and `own` the docking module's.
fn placement(port: (Side, B2vec2), own: (Side, B2vec2)) -> (B2vec2, f32) {
    let turn = (-port.0.normal()).to_angle() - own.0.normal().to_angle();
    (to_b2(to_vec2(port.1) - Vec2::from_angle(turn).rotate(to_vec2(own.1))), turn)
}

/// Feeds the blueprints from the ship's storage while autobuild is on, and builds the ones that have all they need,
/// or every one in free mode. A port whose module is gone is free again.
/// Before the sync, so a new part is drawn where its body is from its first frame.
#[allow(clippy::too_many_arguments)]
fn build_ship_modules(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    free: Res<FreeMode>,
    docking_ports: Res<DockingPorts>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut ships: Query<(Entity, &InWorld, &mut ExtensionPorts)>,
    mut storages: Query<&mut RawStorage, Without<Player>>,
    modules: Query<(), With<InWorld>>,
    mut visibilities: Query<&mut Visibility>,
) {
    let autobuilding: HashSet<Entity> = ships.iter().filter(|(.., ports)| ports.autobuild).map(|(ship, ..)| ship).collect();
    for (ship, in_world, mut ports) in &mut ships {
        let id = in_world.0;
        let Some(body) = worlds.get(id).bodies.get(&ship).cloned() else {
            continue;
        };
        // On for any module docked or tethered to it, as they are one ship
        let autobuild = tethered_to(&worlds, ship).iter().any(|module| autobuilding.contains(module));
        let ports = &mut *ports;
        for port in &mut ports.ports {
            if let PortState::Docked { module, .. } = port.state
                && !modules.contains(module)
            {
                port.state = PortState::Free;
                if let Ok(mut visibility) = visibilities.get_mut(port.sprite) {
                    *visibility = Visibility::Inherited;
                }
            }
        }

        // One raw material at a time, to the first blueprint that needs one the ship has. From the module's own
        // storage first, as it is the first one tethered_to gives.
        let needs_any = ports.ports.iter().any(|port| port.missing().is_some());
        ports.seconds = if autobuild && needs_any { ports.seconds + time.delta_secs() } else { 0. };
        if ports.seconds >= AUTOBUILD_SECONDS {
            ports.seconds -= AUTOBUILD_SECONDS;
            let ship_storages = tethered_to(&worlds, ship);
            for port in &mut ports.ports {
                let (Some(material), PortState::Building { module, .. }) = (port.missing(), &port.state) else {
                    continue;
                };
                let Some(own) = docking_ports.of(*module) else {
                    continue;
                };
                let took = ship_storages.iter()
                    .any(|entity| storages.get_mut(*entity).is_ok_and(|mut storage| storage.take(material, 1) == 1));
                if !took {
                    continue;
                }
                if let PortState::Building { module, delivered, .. } = &mut port.state {
                    let index = module.cost().iter().position(|(cost, _)| *cost == material).expect("missing is in the cost");
                    delivered[index] += 1;
                }
                let (local, _) = placement((port.side, port.at), own);
                let position = to_vec2(body.borrow().get_world_point(local));
                commands.trigger(Gain { world: id, position, amount: 1, material: Some(material) });
                break;
            }
        }

        for port in &mut ports.ports {
            let PortState::Building { module: built, blueprint, .. } = port.state else {
                continue;
            };
            let Some(own) = docking_ports.of(built) else {
                continue;
            };
            if port.missing().is_some() && !free.0 {
                continue;
            }
            if let Some(blueprint) = blueprint {
                commands.entity(blueprint).despawn();
            }
            // Moving along with the ship, so the dock doesn't jolt it
            let (local, turn) = placement((port.side, port.at), own);
            let (position, angle, velocity, spin, dock_at) = {
                let body = body.borrow();
                let position = body.get_world_point(local);
                let velocity = body.get_linear_velocity_from_world_point(position);
                (position, body.get_angle() + turn, velocity, body.get_angular_velocity(), body.get_world_point(port.at))
            };
            let path = built.path();
            let module = match (built, built.part()) {
                // Working and the players' own, with both its ports
                (ShipModuleType::Role(role), _) => {
                    spawn_role_module(&mut commands, &asset_server, &mut worlds, id, position, angle, role, false)
                }
                (_, Some(part)) => spawn_prefab(&mut commands, &asset_server, &mut worlds, id, path, position, angle, ShipPart(part)),
                (ShipModuleType::Drill, None) => spawn_prefab(&mut commands, &asset_server, &mut worlds, id, path, position, angle, DrillModule::default()),
                (_, None) => spawn_prefab(&mut commands, &asset_server, &mut worlds, id, path, position, angle, ClawModule::default()),
            };
            let Some(module) = module else {
                port.state = PortState::Free;
                continue;
            };
            let world = worlds.get_mut(id);
            let part_body = world.bodies[&module].clone();
            part_body.borrow_mut().set_linear_velocity(velocity);
            part_body.borrow_mut().set_angular_velocity(spin);
            world.dock(body.clone(), part_body, dock_at);
            port.state = PortState::Docked { module };
            // The new module's ports are only there once its commands have run, so its own port is docked after them.
            // Its art is the one hidden, as the ship's was there first.
            commands.queue(move |world: &mut World| {
                let Some(mut ports) = world.get_mut::<ExtensionPorts>(module) else {
                    return;
                };
                let Some(port) = ports.ports.iter_mut().find(|port| port.side == own.0) else {
                    return;
                };
                port.state = PortState::Docked { module: ship };
                let sprite = port.sprite;
                if let Some(mut visibility) = world.get_mut::<Visibility>(sprite) {
                    *visibility = Visibility::Hidden;
                }
            });
            info!("{} built on the {} port", built.name(), port.name.title().to_lowercase());
        }
    }
}

/// Where a docking port is, in world meters, and the way out through it
fn port_in_world(world: &PhysicsWorld, module: Entity, port: &Port) -> Option<(Vec2, Vec2)> {
    let body = world.bodies.get(&module)?.borrow();
    let out = Vec2::from_angle(body.get_angle()).rotate(port.side.normal());
    Some((to_vec2(body.get_world_point(port.at)), out))
}

/// The docking sensors of every ship module look for the free port of another ship closest to a free port of the
/// module's own ship, which is the module and the modules docked to it
fn scan_docking_ports(worlds: NonSend<PhysicsWorlds>, mut ships: Query<(Entity, &InWorld, &mut ExtensionPorts)>) {
    // Every free port, with where it is, the way out through it, and its world
    let free: Vec<(PortRef, Vec2, Vec2, WorldId)> = ships.iter()
        .flat_map(|(module, in_world, ports)| {
            let world = worlds.get(in_world.0);
            ports.ports.iter().enumerate()
                .filter(|(_, port)| matches!(port.state, PortState::Free))
                .filter_map(move |(index, port)| {
                    let (at, out) = port_in_world(world, module, port)?;
                    Some(((module, index), at, out, in_world.0))
                })
                .collect::<Vec<_>>()
        })
        .collect();

    for (module, in_world, mut ports) in &mut ships {
        let mut ship = worlds.get(in_world.0).docked(module);
        ship.push(module);
        // The closest pair, an aligned one before any that isn't: aligned, distance, degrees, own port, other port
        let mut best: Option<(bool, f32, f32, PortRef, PortRef)> = None;
        for (own, own_at, own_out, own_world) in free.iter().filter(|(port, ..)| ship.contains(&port.0)) {
            for (other, other_at, other_out, other_world) in &free {
                if ship.contains(&other.0) || other_world != own_world {
                    continue;
                }
                let distance = own_at.distance(*other_at);
                if distance > SENSOR_RANGE {
                    continue;
                }
                let degrees = own_out.angle_to(-*other_out).abs().to_degrees();
                let aligned = distance <= ALIGNED_DISTANCE && degrees <= ALIGNED_DEGREES;
                let better = best.is_none_or(|(best_aligned, best_distance, ..)| {
                    aligned && !best_aligned || aligned == best_aligned && distance < best_distance
                });
                if better {
                    best = Some((aligned, distance, degrees, *own, *other));
                }
            }
        }
        let sensor = match best {
            None => DockingSensor::Nothing,
            Some((true, .., own, other)) => DockingSensor::Aligned { own, other },
            Some((false, distance, degrees, ..)) => DockingSensor::InRange { distance, degrees },
        };
        if ports.sensor != sensor {
            ports.sensor = sensor;
        }
    }
}

/// Docks the ships whose terminal asked for it, if their ports are still aligned. The other ship is moved and turned
/// the last bit, all its modules together, so the two ports line up exactly, and given the speed and spin of this
/// one, so the dock doesn't jolt them.
fn dock_ships(
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut ships: Query<(Entity, &InWorld, &mut ExtensionPorts)>,
    mut visibilities: Query<&mut Visibility>,
) {
    let asked: Vec<(WorldId, DockingSensor)> = ships.iter_mut()
        .filter(|(.., ports)| ports.dock)
        .map(|(_, in_world, mut ports)| {
            ports.dock = false;
            (in_world.0, ports.sensor)
        })
        .collect();

    for (id, sensor) in asked {
        let DockingSensor::Aligned { own, other } = sensor else {
            continue;
        };
        let Ok([(.., mut own_ports), (.., mut other_ports)]) = ships.get_many_mut([own.0, other.0]) else {
            continue;
        };
        let (own_port, other_port) = (&mut own_ports.ports[own.1], &mut other_ports.ports[other.1]);
        if !matches!((&own_port.state, &other_port.state), (PortState::Free, PortState::Free)) {
            continue;
        }
        let world = worlds.get_mut(id);
        let (Some(own_body), Some(other_body)) = (world.bodies.get(&own.0).cloned(), world.bodies.get(&other.0).cloned()) else {
            continue;
        };

        // Where the other module goes, and how far it turns to get there
        let (local, turn) = placement((own_port.side, own_port.at), (other_port.side, other_port.at));
        let (target, target_angle, spin, dock_at) = {
            let body = own_body.borrow();
            (to_vec2(body.get_world_point(local)), body.get_angle() + turn, body.get_angular_velocity(), body.get_world_point(own_port.at))
        };
        let (from, from_angle) = {
            let body = other_body.borrow();
            (to_vec2(body.get_position()), body.get_angle())
        };
        let rotation = Vec2::from_angle(target_angle - from_angle);
        let mut other_ship = world.docked(other.0);
        other_ship.push(other.0);
        for module in other_ship {
            let Some(body) = world.bodies.get(&module) else {
                continue;
            };
            let (position, angle) = {
                let body = body.borrow();
                (to_vec2(body.get_position()), body.get_angle())
            };
            let position = to_b2(target + rotation.rotate(position - from));
            let velocity = own_body.borrow().get_linear_velocity_from_world_point(position);
            let mut body = body.borrow_mut();
            body.set_transform(position, angle + target_angle - from_angle);
            body.set_linear_velocity(velocity);
            body.set_angular_velocity(spin);
        }
        world.dock(own_body, other_body, dock_at);

        own_port.state = PortState::Docked { module: other.0 };
        other_port.state = PortState::Docked { module: own.0 };
        // Only one of the two ports is drawn, as when a module is built on one
        if let Ok(mut visibility) = visibilities.get_mut(other_port.sprite) {
            *visibility = Visibility::Hidden;
        }
        let (own_title, other_title) = (own_port.name.title().to_lowercase(), other_port.name.title().to_lowercase());
        info!("Docked the {own_title} port to the {other_title} port of another ship");
    }
}

/// Blinks the free docking ports picked at a terminal, and shows the other free ones
fn flash_ports(
    time: Res<Time>,
    flashed: Res<FlashedPorts>,
    ships: Query<(Entity, &ExtensionPorts)>,
    mut visibilities: Query<&mut Visibility>,
) {
    let off = (time.elapsed_secs() * FLASHES_PER_SECOND).fract() < 0.5;
    for (module, ports) in &ships {
        // A docked port is hidden or not by whether the other module's port is drawn, see build_ship_modules
        for (index, port) in ports.ports.iter().enumerate().filter(|(_, port)| matches!(port.state, PortState::Free)) {
            let hidden = off && flashed.0.contains(&(module, index));
            if let Ok(mut visibility) = visibilities.get_mut(port.sprite) {
                visibility.set_if_neq(if hidden { Visibility::Hidden } else { Visibility::Inherited });
            }
        }
    }
}

/// Draws a blueprint where its part will be built, and keeps it there as the ship moves
fn place_blueprints(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    docking_ports: Res<DockingPorts>,
    worlds: NonSend<PhysicsWorlds>,
    mut ships: Query<(Entity, &InWorld, &mut ExtensionPorts)>,
    mut transforms: Query<&mut Transform, Without<ExtensionPorts>>,
) {
    for (ship, in_world, mut ports) in &mut ships {
        let Some(body) = worlds.get(in_world.0).bodies.get(&ship) else {
            continue;
        };
        for port in &mut ports.ports {
            let (side, at) = (port.side, port.at);
            let PortState::Building { module, blueprint, .. } = &mut port.state else {
                continue;
            };
            let Some(own) = docking_ports.of(*module) else {
                continue;
            };
            let (local, turn) = placement((side, at), own);
            let (position, angle) = {
                let body = body.borrow();
                (to_vec2(body.get_world_point(local)), body.get_angle() + turn)
            };
            let transform = Transform::from_translation(meters_to_world(in_world.0, position).extend(BLUEPRINT_Z))
                .with_rotation(Quat::from_rotation_z(angle));
            match blueprint.and_then(|blueprint| transforms.get_mut(blueprint).ok()) {
                Some(mut placed) => *placed = transform,
                None => {
                    let Some(mut sprite) = prefab_sprite(&asset_server, module.path()) else {
                        continue;
                    };
                    sprite.image = asset_server.load(BLUEPRINT_IMAGE);
                    *blueprint = Some(commands.spawn((sprite, transform, in_world.0.render_layers())).id());
                }
            }
        }
    }
}

pub(crate) struct ShipModulesPlugin;

impl Plugin for ShipModulesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FlashedPorts>()
            .add_systems(Startup, load_docking_ports)
            .add_systems(
                Update,
                (start_prebuilt, build_ship_modules, scan_docking_ports, dock_ships, place_blueprints).chain().before(physics::sync_bodies),
            )
            .add_systems(Update, flash_ports.after(dock_ships));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A claw docked by its south port to the north port of a cargo module stands upright on it, its middle 16 art
    /// pixels above the cargo module's, and on the south port it hangs upside down below
    #[test]
    fn docks_port_to_port() {
        let claw = (Side::South, B2vec2::new(0., -0.35));
        let (at, turn) = placement((Side::North, B2vec2::new(0., 0.45)), claw);
        assert!(to_vec2(at).distance(Vec2::new(0., 0.8)) < 1e-5 && turn.abs() < 1e-5);
        let (at, turn) = placement((Side::South, B2vec2::new(0., -0.45)), claw);
        assert!(to_vec2(at).distance(Vec2::new(0., -0.8)) < 1e-5 && (turn.abs() - std::f32::consts::PI).abs() < 1e-5);
    }

    /// A port's name is its side, and which one on that side it is when it says
    #[test]
    fn reads_port_names() {
        let north = PortName::from_rube("north").unwrap();
        assert_eq!((north.side, north.title()), (Side::North, "North".to_owned()));
        let south_alpha = PortName::from_rube("south_alpha").unwrap();
        assert_eq!((south_alpha.side, south_alpha.title()), (Side::South, "South alpha".to_owned()));
        assert!(PortName::from_rube("up").is_none());
    }
}
