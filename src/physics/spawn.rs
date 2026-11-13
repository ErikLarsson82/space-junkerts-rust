//! Creates the entities that go with the bodies in a world

use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{
    derelict::{Derelict, ModuleArt},
    drill_station::DrillStation,
    generator::Generator,
    Sandbox,
    power::{UsesPower, spawn_power_indicator},
    ship_modules::{ExtensionPorts, Prebuilt, ShipModuleType, Side},
    claw::{CLAW_MODULE_PATH, ClawModule},
    interact::{self, Action},
    junk::{JUNK_A_PATH, Junk},
    lights, material_bars,
    module_hud::ModuleHud,
    player::ASTRONAUT_PATH,
    asteroids::{AsteroidKind, Immune},
    storage::{CARGO_MODULE_CAPACITY, RawStorage},
    terminal::Handcrank,
};

use super::{
    ART_PIXELS_PER_METER, PIXELS_PER_METER, meters_to_world,
    rube::{DOCKING_PORT_PATH, RubeImage, load_json, rube_image},
    sync_bodies, to_b2, to_vec2,
    world::{InWorld, PhysicsWorlds, Spawn, WorldId},
};

const ASTEROID_PATH: &str = "assets/asteroid.json";
const SHIP_ALPHA_PATH: &str = "assets/ship-alpha.json";
pub(crate) const CARGO_MODULE_PATH: &str = "assets/cargo-module.json";
// What a schematic builds, see construction.rs
pub(crate) const WIDE_FRAME_MODULE_PATH: &str = "assets/wide-frame-module.json";
// Bonded to the big asteroid, so it doesn't move
pub(crate) const DRILL_STATION_PATH: &str = "assets/drill-station-module.json";
const ELECTRONIC_CIRCUIT_PATH: &str = "assets/electronic-circuit.json";
const METAL_PATH: &str = "assets/metal.json";
const ICE_PATH: &str = "assets/ice.json";

// A docking port is drawn in front of the module it is on, as it is on the edge of its art
const DOCKING_PORT_Z: f32 = 0.1;
// Closest a new cargo module is placed to the edge of deep space, in meters
const SPAWN_MARGIN: f32 = 1.;
// Players spawn this far apart, side by side from the spawn point, in meters
const PLAYER_SPACING: f32 = 0.5;
// Where the metals are at the start, from the player spawn point, in meters. Below where the players spawn.
const START_METALS_OFFSETS: [Vec2; 3] = [Vec2::new(0.25, -1.3), Vec2::new(1.25, -1.3), Vec2::new(2.25, -1.3)];
// Where the asteroid-a are at the start, from the player spawn point, in meters. A row below the metals.
const START_ASTEROID_A_OFFSETS: [Vec2; 5] = [
    Vec2::new(-1.5, -2.3),
    Vec2::new(-0.5, -2.3),
    Vec2::new(0.5, -2.3),
    Vec2::new(1.5, -2.3),
    Vec2::new(2.5, -2.3),
];
// Where the claw module is at the start, from the player spawn point, in meters. To the left of the players.
const START_CLAW_MODULE_OFFSET: Vec2 = Vec2::new(-1.5, -0.3);
// In sandbox mode a second cargo module floats this far from the first, relative to it, in meters: north of it, with
// its south port a little off the first one's north port, so the two can be nudged together and docked
const SECOND_CARGO_MODULE_OFFSET: Vec2 = Vec2::new(0.1, 1.4);
// In sandbox mode three ships float in a row below the players, from the player spawn point, in meters, to try out how
// they fly: a cargo module alone, which can't be piloted, one with a cockpit, which creeps along, and one with a
// cockpit, an engine and ice for it, which is fast. With the modules built on its ports, and the ice it holds.
const SANDBOX_SHIPS: [(Vec2, ShipBuild); 3] = [
    (Vec2::new(-1.5, -5.7), (&[], 0)),
    (Vec2::new(1., -5.7), (&[(Side::North, ShipModuleType::Cockpit)], 0)),
    (Vec2::new(3.5, -5.7), FLYABLE_SHIP),
];

/// A ship built on a cargo module: the modules on its ports, by the side of the port, and the ice it holds
pub(crate) type ShipBuild = (&'static [(Side, ShipModuleType)], u32);

/// A ship that flies well: a cargo module with a cockpit, an engine and ice for it, see pilot.rs
pub(crate) const FLYABLE_SHIP: ShipBuild = (&[(Side::North, ShipModuleType::Cockpit), (Side::South, ShipModuleType::Engine)], 10);
/// The flyable ship with a drill on its east side and a claw on its west side, which puts what it chomps into the
/// cargo module's storage
pub(crate) const MINING_SHIP: ShipBuild = (
    &[
        (Side::North, ShipModuleType::Cockpit),
        (Side::South, ShipModuleType::Engine),
        (Side::East, ShipModuleType::Drill),
        (Side::West, ShipModuleType::Claw),
    ],
    10,
);
// The cargo modules of the world file, which the players start with and find, have no ports on these sides. Only the
// ones built or spawned later do.
const STARTING_CARGO_LEFT_OUT: [Side; 2] = [Side::East, Side::West];
// How far a ship built on a cargo module reaches from its middle each way, at most, in meters. With a cockpit and
// an engine it is about 4 m long.
pub(crate) const SHIP_HALF_SIZE: Vec2 = Vec2::new(1., 2.5);
// A free spot is looked for this many times before just any spot will do
const FREE_SPOT_TRIES: usize = 50;
// Where one of each raw material is at the start, from the player spawn point, in meters. Above where the players spawn.
const START_RAW_MATERIAL_OFFSETS: [(RawMaterial, Vec2); 2] = [
    (RawMaterial::Metal, Vec2::new(0.5, 1.)),
    (RawMaterial::Ice, Vec2::new(1.1, 1.)),
];

/// The big asteroid, which the drill breaks asteroid-a off of
#[derive(Component)]
pub(crate) struct Asteroid;

/// The ship that can be piloted, and nothing else, from its terminal
#[derive(Component)]
#[require(UsesPower)]
pub(crate) struct ShipAlpha;

/// A ship module that stores raw materials
#[derive(Component)]
#[require(RawStorage = RawStorage::new(CARGO_MODULE_CAPACITY), UsesPower, Generator)]
pub(crate) struct CargoModule;

/// A bare frame with docking ports for other ship modules on both its long sides. It has no inside, storage or power
/// of its own.
#[derive(Component)]
pub(crate) struct WideFrameModule;

/// The smallest unit things are made of, floating about as a body of its own. Immune to drills for a moment after it is
/// spawned, see asteroids.rs.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
#[require(Immune)]
pub(crate) enum RawMaterial {
    ElectronicCircuit,
    Metal,
    Ice,
}

impl RawMaterial {
    pub(crate) const ALL: [RawMaterial; 3] = [RawMaterial::ElectronicCircuit, RawMaterial::Metal, RawMaterial::Ice];

    /// As in "+1 ice"
    pub(crate) fn name(self) -> &'static str {
        match self {
            RawMaterial::ElectronicCircuit => "circuit",
            RawMaterial::Metal => "metal",
            RawMaterial::Ice => "ice",
        }
    }

    /// The RUBE file with its body and image
    pub(crate) fn path(self) -> &'static str {
        match self {
            RawMaterial::ElectronicCircuit => ELECTRONIC_CIRCUIT_PATH,
            RawMaterial::Metal => METAL_PATH,
            RawMaterial::Ice => ICE_PATH,
        }
    }
}

/// Sized from the RUBE image so the art always lines up with its fixtures
fn image_sprite(asset_server: &AssetServer, image: &RubeImage) -> Sprite {
    Sprite {
        image: asset_server.load(image.file.clone()),
        custom_size: Some(image.size * PIXELS_PER_METER),
        ..default()
    }
}

/// The middle of the pixel of an image's 1x art that a point is on, all in meters from the body
fn snap_to_art_pixel(image: &RubeImage, point: Vec2) -> Vec2 {
    // The art's pixels count from its top left, with Y down
    let top_left = image.center + Vec2::new(-image.size.x, image.size.y) / 2.;
    let flip = Vec2::new(1., -1.);
    let pixel = ((point - top_left) * flip * ART_PIXELS_PER_METER).floor();
    top_left + (pixel + 0.5) / ART_PIXELS_PER_METER * flip
}

/// The sprite spawn_prefab draws the body of a RUBE file with, for drawing it where it has no body
pub(crate) fn prefab_sprite(asset_server: &AssetServer, path: &str) -> Option<Sprite> {
    rube_image(&load_json(path)).map(|image| image_sprite(asset_server, &image))
}

fn spawn_deep_space(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    sandbox: Res<Sandbox>,
) {
    // The one that isn't derelict, looked up before spawn_world takes the spawns
    let first_cargo_module = worlds.get(WorldId::DEEP_SPACE).spawns.iter()
        .find(|spawn| spawn.name == "spawn_cargo_module" && !spawn.derelict)
        .map(|spawn| (spawn.position, spawn.angle));
    spawn_world(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE);

    // A second cargo module to dock to the first, see ship_modules.rs
    if sandbox.0 && let Some((position, angle)) = first_cargo_module {
        let at = position + to_b2(Vec2::from_angle(angle).rotate(SECOND_CARGO_MODULE_OFFSET));
        spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, CARGO_MODULE_PATH, at, angle, CargoModule);
    }
    // In sandbox mode, one of everything to try out around the players
    if sandbox.0 && let Some((position, _)) = worlds.get(WorldId::DEEP_SPACE).player_spawn {
        for offset in START_METALS_OFFSETS {
            let at = position + to_b2(offset);
            spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, METAL_PATH, at, 0., RawMaterial::Metal);
        }
        for (material, offset) in START_RAW_MATERIAL_OFFSETS {
            let at = position + to_b2(offset);
            spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, material.path(), at, 0., material);
        }
        for offset in START_ASTEROID_A_OFFSETS {
            let at = position + to_b2(offset);
            spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, AsteroidKind::A.path(), at, 0., AsteroidKind::A);
        }
        for (offset, build) in SANDBOX_SHIPS {
            spawn_ship(&mut commands, &asset_server, &mut worlds, position + to_b2(offset), build);
        }
    }
    // The claw module is there in every mode
    if let Some((position, _)) = worlds.get(WorldId::DEEP_SPACE).player_spawn {
        let at = position + to_b2(START_CLAW_MODULE_OFFSET);
        spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, CLAW_MODULE_PATH, at, 0., ClawModule::default());
    }
}

/// Spawns a ship in deep space at `at`, upright: a cargo module with the modules of `build` built on its ports right
/// away, see Prebuilt, and the ice of `build` in its storage
pub(crate) fn spawn_ship(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    at: B2vec2,
    (modules, ice): ShipBuild,
) -> Option<Entity> {
    let mut storage = RawStorage::new(CARGO_MODULE_CAPACITY);
    for _ in 0..ice {
        storage.add(RawMaterial::Ice);
    }
    let ship = (CargoModule, storage, Prebuilt(modules.to_vec()));
    spawn_prefab(commands, asset_server, worlds, WorldId::DEEP_SPACE, CARGO_MODULE_PATH, at, 0., ship)
}

/// A random place in deep space, away from its edge, with nothing solid within `half_size` of it each way, in meters.
/// Just a random place if no free one turns up.
pub(crate) fn free_spot(worlds: &PhysicsWorlds, half_size: Vec2) -> B2vec2 {
    let world = worlds.get(WorldId::DEEP_SPACE);
    let area = world.area.inflate(-SPAWN_MARGIN);
    let random_place = || area.min + area.size() * Vec2::new(fastrand::f32(), fastrand::f32());
    let place = (0..FREE_SPOT_TRIES).map(|_| random_place()).find(|place| world.is_clear(*place, half_size));
    to_b2(place.unwrap_or_else(random_place))
}

/// Creates the entities of a world: a backdrop, and whatever its spawn points ask for
fn spawn_world(commands: &mut Commands, asset_server: &AssetServer, worlds: &mut PhysicsWorlds, id: WorldId) {
    let world = worlds.get_mut(id);

    if let Some(backdrop) = &world.backdrop {
        commands.spawn((
            image_sprite(asset_server, backdrop),
            Transform::from_translation(meters_to_world(id, backdrop.center).extend(0.)),
            id.render_layers(),
        ));
        // The inside of a module goes dark without power
        if id != WorldId::DEEP_SPACE {
            lights::spawn_darkness(commands, id, backdrop.center, backdrop.size);
        }
    }

    for center in std::mem::take(&mut world.material_indicators) {
        material_bars::spawn_module_materials(commands, asset_server, id, center);
    }
    for interactable in std::mem::take(&mut world.interactables) {
        let translation = meters_to_world(id, to_vec2(interactable.center)).extend(0.5);
        interact::spawn_interactable(commands, asset_server, id, translation, &interactable);
    }

    for spawn in std::mem::take(&mut world.spawns) {
        let Spawn { position, angle, derelict, .. } = spawn;
        let spawned = match spawn.name.as_str() {
            // The players spawn when they join, see spawn_player
            "spawn_player" => {
                worlds.get_mut(id).player_spawn = Some((position, angle));
                None
            }
            "spawn_asteroid" => spawn_prefab(commands, asset_server, worlds, id, ASTEROID_PATH, position, angle, Asteroid),
            // It has no battery of its own, so it runs on what it is tethered to
            "spawn_ship_alpha" => spawn_prefab(commands, asset_server, worlds, id, SHIP_ALPHA_PATH, position, angle, ShipAlpha),
            // The one the players start in has a handcrank, the derelict one doesn't
            "spawn_cargo_module" if derelict => {
                let left_out = &STARTING_CARGO_LEFT_OUT;
                spawn_prefab_without_ports(commands, asset_server, worlds, id, CARGO_MODULE_PATH, position, angle, left_out, CargoModule)
            }
            "spawn_cargo_module" => {
                let left_out = &STARTING_CARGO_LEFT_OUT;
                let marker = (CargoModule, Handcrank, ModuleHud);
                spawn_prefab_without_ports(commands, asset_server, worlds, id, CARGO_MODULE_PATH, position, angle, left_out, marker)
            }
            // Static in the RUBE file, so it stays where it is
            "spawn_junk_a" => spawn_prefab(commands, asset_server, worlds, id, JUNK_A_PATH, position, angle, Junk::default()),
            "spawn_drill_station" => {
                // In front of the asteroid it is on
                let in_front = Transform::from_xyz(0., 0., 1.1);
                spawn_prefab(commands, asset_server, worlds, id, DRILL_STATION_PATH, position, angle, (UsesPower, DrillStation::default()))
                    .inspect(|station| { commands.entity(*station).insert(in_front); })
            }
            name => {
                warn!("Nothing to spawn for {name}");
                None
            }
        };
        if derelict && let Some(entity) = spawned {
            commands.entity(entity).insert(Derelict);
        }
    }
}

/// Spawns an entity for a RUBE file's body, and the world inside it if it has a portal
pub(crate) fn spawn_prefab(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    path: &str,
    position: B2vec2,
    angle: f32,
    marker: impl Bundle,
) -> Option<Entity> {
    spawn_prefab_scaled(commands, asset_server, worlds, id, path, position, angle, 1., marker)
}

/// spawn_prefab, with the RUBE file drawn and simulated `scale` times as big. The art is stretched, so it is for
/// trying something out before it has art of its own.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_prefab_scaled(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    path: &str,
    position: B2vec2,
    angle: f32,
    scale: f32,
    marker: impl Bundle,
) -> Option<Entity> {
    spawn_prefab_with(commands, asset_server, worlds, id, path, position, angle, scale, &[], marker)
}

/// spawn_prefab, without the extension ports on the sides in `left_out`
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_prefab_without_ports(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    path: &str,
    position: B2vec2,
    angle: f32,
    left_out: &[Side],
    marker: impl Bundle,
) -> Option<Entity> {
    spawn_prefab_with(commands, asset_server, worlds, id, path, position, angle, 1., left_out, marker)
}

#[allow(clippy::too_many_arguments)]
fn spawn_prefab_with(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    path: &str,
    position: B2vec2,
    angle: f32,
    scale: f32,
    left_out: &[Side],
    marker: impl Bundle,
) -> Option<Entity> {
    let entity = commands.spawn_empty().id();
    let Some(prefab) = worlds.load_prefab(id, entity, path, position, angle, scale, left_out) else {
        warn!("{path} needs a body");
        commands.entity(entity).despawn();
        return None;
    };
    commands.entity(entity).insert((
        Transform::from_xyz(0., 0., 1.),
        InWorld(id),
        id.render_layers(),
        marker,
    ));
    if let Some(image) = &prefab.image {
        commands.entity(entity).insert(image_sprite(asset_server, image));
        if let Some(derelict) = &prefab.derelict_image {
            let art = ModuleArt { normal: asset_server.load(image.file.clone()), derelict: asset_server.load(derelict.file.clone()) };
            commands.entity(entity).insert(art);
        }
    }
    for center in prefab.power_indicators {
        // An indicator is one pixel of the art, so it is moved onto the pixel it is on
        let center = match &prefab.image {
            Some(image) => snap_to_art_pixel(image, to_vec2(center)),
            None => to_vec2(center),
        };
        let indicator = spawn_power_indicator(commands, id, center);
        commands.entity(entity).add_child(indicator);
    }
    if !prefab.extension_ports.is_empty() {
        let ports = prefab.extension_ports.into_iter()
            .map(|(name, at)| {
                let mut port = commands.spawn((
                    Transform::from_translation((to_vec2(at) * PIXELS_PER_METER).extend(DOCKING_PORT_Z))
                        .with_rotation(Quat::from_rotation_z(name.side.turn())),
                    id.render_layers(),
                ));
                if let Some(sprite) = prefab_sprite(asset_server, DOCKING_PORT_PATH) {
                    port.insert(sprite);
                }
                (name, at, port.id())
            })
            .collect::<Vec<_>>();
        commands.entity(entity).add_children(&ports.iter().map(|(.., port)| *port).collect::<Vec<_>>());
        commands.entity(entity).insert(ExtensionPorts::new(ports));
    }
    for interactable in prefab.interactables {
        // A child of the prefab, so it follows the body around
        let translation = (to_vec2(interactable.center) * PIXELS_PER_METER).extend(0.5);
        let child = interact::spawn_interactable(commands, asset_server, id, translation, &interactable);
        commands.entity(entity).add_child(child);
        if let Action::Portal(inside) = interactable.action {
            spawn_world(commands, asset_server, worlds, inside);
        }
    }
    Some(entity)
}

/// Spawns the astronaut of player `number` close to the player spawn point, with `bundle` on it
pub(crate) fn spawn_player(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    number: usize,
    bundle: impl Bundle,
) -> Option<Entity> {
    let Some((id, (position, angle))) = worlds.worlds.iter().find_map(|(id, world)| Some((*id, world.player_spawn?))) else {
        warn!("No world has a spawn_player");
        return None;
    };
    let position = position + B2vec2::new(number as f32 * PLAYER_SPACING, 0.);
    let player = spawn_prefab(commands, asset_server, worlds, id, ASTRONAUT_PATH, position, angle, bundle)?;
    // Drawn in front of the other prefabs
    commands.entity(player).insert(Transform::from_xyz(0., 0., 2.));
    Some(player)
}

/// In sandbox mode, M drops a new cargo module, with an interior of its own, at a random place in deep space
fn spawn_cargo_module(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    keys: Res<ButtonInput<KeyCode>>,
    mut worlds: NonSendMut<PhysicsWorlds>,
) {
    if !keys.just_pressed(KeyCode::KeyM) {
        return;
    }

    let area = worlds.get(WorldId::DEEP_SPACE).area.inflate(-SPAWN_MARGIN);
    let position = area.min + area.size() * Vec2::new(fastrand::f32(), fastrand::f32());
    spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, CARGO_MODULE_PATH, to_b2(position), 0., CargoModule);
}

pub(crate) struct SpawnPlugin;

impl Plugin for SpawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_deep_space)
            // Before the sync, so a new module is drawn where its body is from its first frame
            .add_systems(Update, (
                spawn_cargo_module.before(sync_bodies).run_if(resource_equals(Sandbox(true))),
            ));
    }
}
