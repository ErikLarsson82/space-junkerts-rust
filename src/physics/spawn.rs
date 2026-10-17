//! Creates the entities that go with the bodies in a world

use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{
    interact::{self, Action},
    player::ASTRONAUT_PATH,
};

use super::{
    PIXELS_PER_METER, meters_to_world,
    rube::RubeImage,
    sync_bodies, to_b2, to_vec2,
    world::{InWorld, PhysicsWorlds, Spawn, WorldId},
};

const ASTEROID_PATH: &str = "assets/asteroid.json";
const SHIP_ALPHA_PATH: &str = "assets/ship-alpha.json";
const CARGO_MODULE_PATH: &str = "assets/cargo-module.json";

// Closest a new cargo module is placed to the edge of deep space, in meters
const SPAWN_MARGIN: f32 = 1.;
// Players spawn this far apart, side by side from the spawn point, in meters
const PLAYER_SPACING: f32 = 0.5;

#[derive(Component)]
pub(crate) struct ShipAlpha;

#[derive(Component)]
struct Asteroid;

/// Sized from the RUBE image so the art always lines up with its fixtures
fn image_sprite(asset_server: &AssetServer, image: &RubeImage) -> Sprite {
    Sprite {
        image: asset_server.load(image.file.clone()),
        custom_size: Some(image.size * PIXELS_PER_METER),
        ..default()
    }
}

fn spawn_deep_space(mut commands: Commands, asset_server: Res<AssetServer>, mut worlds: NonSendMut<PhysicsWorlds>) {
    spawn_world(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE);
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
    }

    for interactable in std::mem::take(&mut world.interactables) {
        let translation = meters_to_world(id, to_vec2(interactable.center)).extend(0.5);
        interact::spawn_interactable(commands, asset_server, id, translation, &interactable);
    }

    for spawn in std::mem::take(&mut world.spawns) {
        let Spawn { position, angle, .. } = spawn;
        match spawn.name.as_str() {
            // The players spawn when they join, see spawn_player
            "spawn_player" => worlds.get_mut(id).player_spawn = Some((position, angle)),
            "spawn_asteroid" => {
                spawn_prefab(commands, asset_server, worlds, id, ASTEROID_PATH, position, angle, Asteroid);
            }
            "spawn_ship_alpha" => {
                spawn_prefab(commands, asset_server, worlds, id, SHIP_ALPHA_PATH, position, angle, ShipAlpha);
            }
            "spawn_cargo_module" => {
                spawn_prefab(commands, asset_server, worlds, id, CARGO_MODULE_PATH, position, angle, ());
            }
            name => warn!("Nothing to spawn for {name}"),
        }
    }
}

/// Spawns an entity for a RUBE file's body, and the world inside it if it has a portal
fn spawn_prefab(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    id: WorldId,
    path: &str,
    position: B2vec2,
    angle: f32,
    marker: impl Bundle,
) -> Option<Entity> {
    let entity = commands.spawn_empty().id();
    let Some(prefab) = worlds.load_prefab(id, entity, path, position, angle) else {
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
    if let Some(image) = prefab.image {
        commands.entity(entity).insert(image_sprite(asset_server, &image));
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

/// I drops a new cargo module, with an interior of its own, at a random place in deep space
fn spawn_cargo_module(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    keys: Res<ButtonInput<KeyCode>>,
    mut worlds: NonSendMut<PhysicsWorlds>,
) {
    if !keys.just_pressed(KeyCode::KeyI) {
        return;
    }

    let area = worlds.get(WorldId::DEEP_SPACE).area.inflate(-SPAWN_MARGIN);
    let position = area.min + area.size() * Vec2::new(fastrand::f32(), fastrand::f32());
    spawn_prefab(&mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, CARGO_MODULE_PATH, to_b2(position), 0., ());
}

pub(crate) struct SpawnPlugin;

impl Plugin for SpawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_deep_space)
            // Before the sync, so a new module is drawn where its body is from its first frame
            .add_systems(Update, spawn_cargo_module.before(sync_bodies));
    }
}
