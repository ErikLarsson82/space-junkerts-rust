//! Ship modules built onto the docking ports of another: the cockpit and the engine of the spacecraft, and the claw
//! module, which chomps what drifts into it while the ship powers it, see claw.rs. A port gets a blueprint at a
//! terminal, drawn where the module will be. While autobuild is on, the blueprint takes the raw
//! materials it needs from the storage of the ship, one every AUTOBUILD_SECONDS. Once it has them all, or right away in
//! free mode, the module is built in its place and docked to the ship, see LinkKind::Dock.
//! Two modules dock port to port: the port of the new one on the port of the ship, facing each other, so the two
//! overlap and only one of them is drawn.
//! The claw module stands in for the art and body of the cockpit and the engine for now, see ShipModuleType::path.
//! Not here: the docking ports are added to the bodies in physics, see extension_ports. The terminal menus are in
//! terminal.rs, and what the parts make up is in spacecraft.rs.

use std::{collections::HashMap, f32::consts::FRAC_PI_2};

use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{
    FreeMode,
    claw::{CLAW_MODULE_PATH, ClawModule},
    effects::Gain,
    physics::{
        self, InWorld, PhysicsWorlds, RawMaterial, extension_ports, load_json, meters_to_world, prefab_sprite,
        spawn_prefab, to_b2, to_vec2,
    },
    player::Player,
    spacecraft::{SpacecraftPart, tethered_to},
    storage::RawStorage,
};

// A blueprint is drawn with the art of a placed schematic, stretched to the size of the part
const BLUEPRINT_IMAGE: &str = "4x/schematic-construction-area.png";
// Behind the ship modules, like a construction site
const BLUEPRINT_Z: f32 = 0.8;
// While autobuild is on, a blueprint takes one raw material from the ship's storage this often, in seconds
const AUTOBUILD_SECONDS: f32 = 0.5;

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

/// The ship modules that can be built on a docking port
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum ShipModuleType {
    Cockpit,
    Engine,
    Claw,
}

impl ShipModuleType {
    pub(crate) const ALL: [ShipModuleType; 3] = [ShipModuleType::Cockpit, ShipModuleType::Engine, ShipModuleType::Claw];

    /// The part of the spacecraft it is, if it is one
    fn part(self) -> Option<SpacecraftPart> {
        match self {
            ShipModuleType::Cockpit => Some(SpacecraftPart::Cockpit),
            ShipModuleType::Engine => Some(SpacecraftPart::Engine),
            ShipModuleType::Claw => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self.part() {
            Some(part) => part.name(),
            None => "Claw",
        }
    }

    /// The raw materials its blueprint takes, and how many of each
    pub(crate) fn cost(self) -> &'static [(RawMaterial, u32)] {
        match self.part() {
            Some(part) => part.cost(),
            None => &[(RawMaterial::Metal, 4), (RawMaterial::ElectronicCircuit, 1)],
        }
    }

    /// The prefab it is built as, which docks by its first extension port. The parts of the spacecraft are claws
    /// until they have art and bodies of their own.
    fn path(self) -> &'static str {
        CLAW_MODULE_PATH
    }
}

/// What is on a docking port
pub(crate) enum PortState {
    Free,
    /// A blueprint of `module`, with how many it has been given of each raw material in its cost, in that order.
    /// `blueprint` is its sprite, once it is drawn.
    Building { module: ShipModuleType, delivered: Vec<u32>, blueprint: Option<Entity> },
    /// Docked to `module`, which is `built` when it was built on this port
    Docked { module: Entity, built: Option<ShipModuleType> },
}

/// Where a ship module can dock to another
pub(crate) struct Port {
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

/// The docking ports of a ship module, from the extension ports in its RUBE file, see spawn_prefab
#[derive(Component)]
pub(crate) struct ExtensionPorts {
    pub(crate) ports: Vec<Port>,
    /// The blueprints on the ports take what they need from the ship's storage
    pub(crate) autobuild: bool,
    /// Since autobuild last took a raw material
    seconds: f32,
}

impl ExtensionPorts {
    /// The ports by side, where they are relative to the body of the ship module, and their art
    pub(crate) fn new(ports: &[(Side, B2vec2, Entity)]) -> Self {
        let ports = ports.iter().map(|&(side, at, sprite)| Port { side, at, sprite, state: PortState::Free }).collect();
        Self { ports, autobuild: false, seconds: 0. }
    }

    /// Puts a blueprint of `module` on the port on `side`, if it is free
    pub(crate) fn start(&mut self, side: Side, module: ShipModuleType) -> bool {
        let Some(port) = self.ports.iter_mut().find(|port| port.side == side && matches!(port.state, PortState::Free)) else {
            return false;
        };
        port.state = PortState::Building { module, delivered: vec![0; module.cost().len()], blueprint: None };
        true
    }
}

/// A built part of the spacecraft, docked to a ship module
#[derive(Component)]
pub(crate) struct ShipPart(pub(crate) SpacecraftPart);

/// The port each ship module type docks by: its side and where it is on the module, by the module's prefab. None when
/// the prefab has no extension port.
#[derive(Resource)]
struct DockingPorts(HashMap<&'static str, Option<(Side, B2vec2)>>);

impl DockingPorts {
    fn of(&self, module: ShipModuleType) -> Option<(Side, B2vec2)> {
        self.0.get(module.path()).copied().flatten()
    }
}

fn load_docking_ports(mut commands: Commands) {
    let mut ports = HashMap::new();
    for path in ShipModuleType::ALL.map(ShipModuleType::path) {
        ports.entry(path).or_insert_with(|| {
            let port = extension_ports(path, &load_json(path)).into_iter()
                .find_map(|(name, at)| Some((Side::from_rube(&name)?, at)));
            if port.is_none() {
                warn!("{path} needs an extension port to be docked by");
            }
            port
        });
    }
    commands.insert_resource(DockingPorts(ports));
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
    for (ship, in_world, mut ports) in &mut ships {
        let id = in_world.0;
        let Some(body) = worlds.get(id).bodies.get(&ship).cloned() else {
            continue;
        };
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
        ports.seconds = if ports.autobuild && needs_any { ports.seconds + time.delta_secs() } else { 0. };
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
                commands.trigger(Gain { world: id, position, amount: 1 });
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
            let module = match built.part() {
                Some(part) => spawn_prefab(&mut commands, &asset_server, &mut worlds, id, path, position, angle, ShipPart(part)),
                None => spawn_prefab(&mut commands, &asset_server, &mut worlds, id, path, position, angle, ClawModule::default()),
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
            port.state = PortState::Docked { module, built: Some(built) };
            // The new module's ports are only there once its commands have run, so its own port is docked after them.
            // Its art is the one hidden, as the ship's was there first.
            commands.queue(move |world: &mut World| {
                let Some(mut ports) = world.get_mut::<ExtensionPorts>(module) else {
                    return;
                };
                let Some(port) = ports.ports.iter_mut().find(|port| port.side == own.0) else {
                    return;
                };
                port.state = PortState::Docked { module: ship, built: None };
                let sprite = port.sprite;
                if let Some(mut visibility) = world.get_mut::<Visibility>(sprite) {
                    *visibility = Visibility::Hidden;
                }
            });
            info!("{} built on the {} port", built.name(), port.side.name().to_lowercase());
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
        app.add_systems(Startup, load_docking_ports)
            .add_systems(Update, (build_ship_modules, place_blueprints).chain().before(physics::sync_bodies));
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
}
