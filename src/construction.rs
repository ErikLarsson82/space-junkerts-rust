//! Placing a schematic as a construction site, and building the wide frame module it shows once enough raw materials
//! are brought to it

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use box2d_rs::b2_math::B2vec2;

use crate::{
    ControllerInput, FreeMode,
    interact::{self, DepositRequested},
    physics::{
        self, InWorld, PhysicsWorlds, RawMaterial, WIDE_FRAME_MODULE_PATH, WideFrameModule, WorldId, meters_to_world,
        prefab_sprite, spawn_prefab, to_vec2,
    }, player::{Equipment, Player},
    storage::RawStorage,
};

const SCHEMATIC_PATH: &str = "assets/schematic-construction-area.json";

// How far in front of the middle of the astronaut the middle of a schematic is placed, in meters.
// The construction area is 1 m wide, so this leaves a small gap to the astronaut.
const PLACE_DISTANCE: f32 = 0.9;
// How much of the preview of a schematic shows through
const PREVIEW_ALPHA: f32 = 0.4;
// Construction sites are drawn behind what is brought to them
const SITE_Z: f32 = 0.8;
// The preview is drawn in front of everything but the players
const PREVIEW_Z: f32 = 1.5;
// This many metal pieces have to be brought to a construction site before it is built
const METAL_NEEDED: u32 = 3;
// This many electronic circuits have to be brought to a construction site before it is built
const ELECTRONIC_CIRCUIT_NEEDED: u32 = 1;

/// A placed schematic. Its sensor takes in the raw materials that touch it, and it turns into a wide frame module once
/// it has enough of each.
#[derive(Component, Default)]
struct ConstructionSite {
    metal: u32,
    electronic_circuit: u32,
}

impl ConstructionSite {
    /// How many of a raw material the site has, and how many it needs. None for one it doesn't take.
    fn material(&mut self, material: RawMaterial) -> Option<(&mut u32, u32)> {
        match material {
            RawMaterial::Metal => Some((&mut self.metal, METAL_NEEDED)),
            RawMaterial::ElectronicCircuit => Some((&mut self.electronic_circuit, ELECTRONIC_CIRCUIT_NEEDED)),
            RawMaterial::Ice => None,
        }
    }

    fn is_complete(&self) -> bool {
        self.metal >= METAL_NEEDED && self.electronic_circuit >= ELECTRONIC_CIRCUIT_NEEDED
    }
}

/// Holding the right trigger with a schematic in the hands shows where it will be placed, and letting go places it.
/// East (B / circle) while holding cancels.
#[derive(Component)]
struct Placing {
    /// The preview of the schematic, in front of the player
    preview: Entity,
    /// The preview is showing, so letting go of the trigger places the schematic
    showing: bool,
    /// Cancelled while the trigger was held, so the preview stays hidden until it is let go
    cancelled: bool,
}

/// Every new player gets a preview of its own, hidden until it holds the trigger with a schematic in its hands
fn add_previews(mut commands: Commands, asset_server: Res<AssetServer>, players: Query<Entity, Added<Player>>) {
    for player in &players {
        let Some(mut sprite) = prefab_sprite(&asset_server, SCHEMATIC_PATH) else {
            warn!("{SCHEMATIC_PATH} needs an image");
            return;
        };
        sprite.color = sprite.color.with_alpha(PREVIEW_ALPHA);
        let preview = commands.spawn((
            sprite,
            Transform::from_xyz(0., 0., PREVIEW_Z),
            Visibility::Hidden,
            // Schematics are only placed in deep space
            WorldId::DEEP_SPACE.render_layers(),
        )).id();
        commands.entity(player).insert(Placing { preview, showing: false, cancelled: false });
    }
}

fn place_schematics(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut players: Query<(Entity, &mut Player, &InWorld, &ControllerInput, &mut Placing)>,
    mut previews: Query<(&mut Transform, &mut Visibility), Without<Player>>,
) {
    for (entity, mut player, in_world, controller_input, mut placing) in &mut players {
        let can_place = player.in_hands == Some(Equipment::Schematic) && in_world.0 == WorldId::DEEP_SPACE;

        // In front of the player, which faces right in its body, and turned the same way
        let place = worlds.get(in_world.0).bodies.get(&entity).map(|body| {
            let body = body.borrow();
            (body.get_world_point(B2vec2::new(PLACE_DISTANCE, 0.)), body.get_angle())
        });
        let Some((position, angle)) = place else {
            continue;
        };
        let transform = Transform::from_translation(meters_to_world(in_world.0, to_vec2(position)).extend(PREVIEW_Z))
            .with_rotation(Quat::from_rotation_z(angle));

        if controller_input.cancel {
            placing.cancelled = true;
        }
        if can_place && controller_input.use_held {
            placing.showing = !placing.cancelled;
        } else {
            // Let go of the trigger. Switching away from the schematic or leaving deep space places nothing.
            if can_place && placing.showing {
                let site = spawn_prefab(
                    &mut commands, &asset_server, &mut worlds, WorldId::DEEP_SPACE, SCHEMATIC_PATH, position, angle,
                    ConstructionSite::default(),
                );
                if let Some(site) = site {
                    // A body that sleeps is not told about what drifts into it
                    worlds.get(WorldId::DEEP_SPACE).bodies[&site].borrow_mut().set_sleeping_allowed(false);
                    // Drawn where it was placed from its first frame, as the bodies were synced before this
                    commands.entity(site).insert(transform.with_translation(transform.translation.with_z(SITE_Z)));
                    // The schematic is used up
                    player.put_down();
                }
            }
            placing.showing = false;
            placing.cancelled = false;
        }

        if let Ok((mut preview_transform, mut visibility)) = previews.get_mut(placing.preview) {
            *preview_transform = transform;
            *visibility = if placing.showing { Visibility::Inherited } else { Visibility::Hidden };
        }
    }
}

/// Interacting with the deposit of a construction site with the handheld claw in the hands moves what the astronaut carries
/// into the site, as much of each as it still needs. build_constructions builds it if that was enough.
fn deposit_raw_materials(
    mut deposits: MessageReader<DepositRequested>,
    mut players: Query<(&Player, &mut RawStorage)>,
    mut sites: Query<&mut ConstructionSite>,
) {
    for deposit in deposits.read() {
        let (Ok((player, mut storage)), Ok(mut site)) = (players.get_mut(deposit.player), sites.get_mut(deposit.site)) else {
            continue;
        };
        if player.in_hands != Some(Equipment::Claw) {
            continue;
        }

        let mut moved = 0;
        for material in RawMaterial::ALL {
            let Some((count, needed)) = site.material(material) else {
                continue;
            };
            let taken = storage.take(material, needed.saturating_sub(*count));
            *count += taken;
            moved += taken;
        }
        if moved > 0 {
            info!(
                "Player {} deposited {moved}, the construction site has {}/{METAL_NEEDED} metal and \
                 {}/{ELECTRONIC_CIRCUIT_NEEDED} electronic circuits",
                player.number + 1, site.metal, site.electronic_circuit,
            );
        }
    }
}

/// Takes in the raw materials that touch a construction site, as long as it still needs them, and builds the wide
/// frame module once it has enough of each. In free mode it is built right away. It is turned across the way the
/// site was placed, so its long sides face the astronaut who placed it and away, and it doesn't reach back into her.
/// After the step, as bodies can't be destroyed during it.
fn build_constructions(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut sites: Query<(Entity, &InWorld, &mut ConstructionSite)>,
    // A filter can only ask whether an entity has a component, not what is in it, so the value is matched below
    raw_materials: Query<&RawMaterial>,
    free: Res<FreeMode>,
) {
    for (site, in_world, mut construction) in &mut sites {
        let world = worlds.get_mut(in_world.0);
        let Some(body) = world.bodies.get(&site) else {
            continue;
        };

        // Each raw material that touches the site, with which one it is
        let touching: Vec<(Entity, RawMaterial)> = body.borrow().get_contact_list().iter().filter_map(|edge| {
            let edge = edge.borrow();
            if !edge.contact.upgrade()?.borrow().get_base().is_touching() {
                return None;
            }
            let entity = edge.other.upgrade()?.borrow().get_user_data()?.entity?;
            Some((entity, *raw_materials.get(entity).ok()?))
        }).collect();

        for (entity, material) in touching {
            let Some((count, needed)) = construction.material(material) else {
                continue;
            };
            // One touching with more than one fixture is only taken in once
            if *count >= needed || !world.bodies.contains_key(&entity) {
                continue;
            }
            *count += 1;
            world.remove(entity);
            commands.entity(entity).despawn();
            info!(
                "Construction site has {}/{METAL_NEEDED} metal and {}/{ELECTRONIC_CIRCUIT_NEEDED} electronic circuits",
                construction.metal, construction.electronic_circuit,
            );
        }

        if construction.is_complete() || free.0 {
            let (position, angle) = {
                let body = world.bodies[&site].borrow();
                (body.get_position(), body.get_angle())
            };
            world.remove(site);
            commands.entity(site).despawn();
            let angle = angle + FRAC_PI_2;
            spawn_prefab(&mut commands, &asset_server, &mut worlds, in_world.0, WIDE_FRAME_MODULE_PATH, position, angle, WideFrameModule);
        }
    }
}

pub struct ConstructionPlugin;

impl Plugin for ConstructionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedUpdate, build_constructions.after(physics::step_physics))
            // After the sync, so the preview is placed from where the player is in this frame
            .add_systems(Update, (add_previews, place_schematics.after(physics::sync_bodies), deposit_raw_materials.after(interact::interact)));
    }
}
