//! Bars for how much of each raw material something stores: metal, ice and electronic circuits side by side, each
//! filled from the bottom by how much of the room for its material is taken. Each player's minimap shows the astronaut's under its
//! battery indicator, over raw-material-indicator-background, and hides them behind a terminal or an inventory, as
//! the battery indicator does. Inside a module, the bars where its layout has a raw_material_indicator show what the
//! whole ship stores, see show_module_materials, and so do the smaller ones on the hull of the starting cargo module,
//! see module_hud.rs.
//! Where the bars go on their background is a BarLayout, in pixels of the 1x art, so the same bars can be drawn at
//! other sizes. As sprites they are spawned and filled with spawn_bar_sprites and fill_bar_sprites.
//! Not here: what is stored, see storage.rs.

use bevy::{camera::visibility::RenderLayers, prelude::*};

use crate::{
    battery_indicator::{BATTERY_INDICATOR_BOTTOM, BATTERY_INDICATOR_LEFT},
    camera::MINIMAP_SIZE,
    interact::Interactable,
    inventory::InventoryScreen,
    particles::material_color,
    physics::{ART_PIXELS_PER_METER, PIXELS_PER_METER, PhysicsWorlds, RawMaterial, WorldId, meters_to_world},
    player::{Player, PlayerParts},
    spacecraft::tethered_to,
    storage::RawStorage,
    terminal::TerminalScreen,
};

const BACKGROUND_ART: &str = "4x/raw-material-indicator-background.png";
/// The materials of the bars, from the left. Each is filled with the color of its material, see material_color.
pub(crate) const BARS: [RawMaterial; 3] = [RawMaterial::Metal, RawMaterial::Ice, RawMaterial::ElectronicCircuit];
/// The green of the art, for other bars, as the damage bar of junk
pub(crate) const BAR_COLOR: Color = Color::srgb(0x9b as f32 / 255., 0xbc as f32 / 255., 0x0f as f32 / 255.);
/// One pixel of the 1x art, in bevy world units
pub(crate) const ART_PIXEL: f32 = PIXELS_PER_METER / ART_PIXELS_PER_METER;

/// Where a row of bars is drawn on its background, in pixels of the 1x art
pub(crate) struct BarLayout {
    /// The column of pixels each of BARS has its left edge on, from the left of the background
    pub(crate) lefts: [f32; BARS.len()],
    /// How wide a bar is, and how tall when it is full
    pub(crate) size: Vec2,
    /// How far the bottom of the bars is above the bottom of the background
    pub(crate) bottom: f32,
    pub(crate) background: Vec2,
}

/// The bars on raw-material-indicator-background
const INDICATOR_LAYOUT: BarLayout =
    BarLayout { lefts: [2., 7., 12.], size: Vec2::new(2., 12.), bottom: 2., background: Vec2::new(16., 16.) };

// One pixel of the 1x art is this many pixels of the minimap, as the 4x art is drawn at its own size there
const MINIMAP_PIXELS_PER_ART_PIXEL: f32 = 4.;
// How far below the battery indicator the bars are, in pixels of the minimap
const GAP: f32 = 4.;
// In a module the bars are drawn in front of the panels round them, and behind the astronauts
const MODULE_Z: f32 = 0.6;

/// How many 1x pixels tall a bar `full` pixels tall at most is, with `count` of its material out of `capacity` for
/// it: its share of the capacity, and at least one pixel for any at all, so a little doesn't look like none
pub(crate) fn bar_pixels(count: u32, capacity: u32, full: f32) -> u32 {
    if count == 0 || capacity == 0 {
        return 0;
    }
    let share = count as f32 / capacity as f32;
    ((share * full).round() as u32).clamp(1, full as u32)
}

/// How much of each of BARS the ship `module` is part of stores, and has room for: the module, and every ship
/// module docked or tethered to it, together. Not what the astronauts tethered to it carry.
pub(crate) fn ship_materials(
    worlds: &PhysicsWorlds,
    module: Entity,
    storages: &Query<&RawStorage, Without<Player>>,
) -> [(u32, u32); BARS.len()] {
    let ship: Vec<&RawStorage> = tethered_to(worlds, module).into_iter().filter_map(|entity| storages.get(entity).ok()).collect();
    BARS.map(|material| {
        let count = ship.iter().map(|storage| storage.count(material)).sum();
        (count, ship.iter().map(|storage| storage.capacity(material)).sum())
    })
}

/// A bar drawn as a sprite, see BarSprites
#[derive(Component)]
pub(crate) struct Bar;

/// The sprites of a row of bars, in `layout`, with their bottom at `bottom` in their parent's bevy world units
pub(crate) struct BarSprites {
    layout: &'static BarLayout,
    pub(crate) bars: [Entity; BARS.len()],
    bottom: f32,
}

/// Spawns empty bar sprites in `layout`, for a background with its middle at `middle`, in front of it at `z`, all in
/// their parent's bevy world units. `middle` should be on a corner of the art's pixels.
pub(crate) fn spawn_bar_sprites(
    commands: &mut Commands,
    layout: &'static BarLayout,
    middle: Vec2,
    z: f32,
    layers: RenderLayers,
) -> BarSprites {
    let bottom = middle.y + (layout.bottom - layout.background.y / 2.) * ART_PIXEL;
    let bars = std::array::from_fn(|index| {
        let x = middle.x + (layout.lefts[index] + layout.size.x / 2. - layout.background.x / 2.) * ART_PIXEL;
        let sprite = Sprite::from_color(material_color(BARS[index]), Vec2::ZERO);
        commands.spawn((Bar, sprite, Transform::from_xyz(x, bottom, z), layers.clone())).id()
    });
    BarSprites { layout, bars, bottom }
}

/// Fills bar sprites by how much there is of each of BARS, out of how much room there is for it
pub(crate) fn fill_bar_sprites(
    bar_sprites: &BarSprites,
    amounts: [(u32, u32); BARS.len()],
    sprites: &mut Query<(&mut Sprite, &mut Transform), With<Bar>>,
) {
    let layout = bar_sprites.layout;
    for (&bar, (count, capacity)) in bar_sprites.bars.iter().zip(amounts) {
        let Ok((mut sprite, mut transform)) = sprites.get_mut(bar) else {
            continue;
        };
        let size = Vec2::new(layout.size.x, bar_pixels(count, capacity, layout.size.y) as f32) * ART_PIXEL;
        if sprite.custom_size != Some(size) {
            sprite.custom_size = Some(size);
            // Grows up from the bottom
            transform.translation.y = bar_sprites.bottom + size.y / 2.;
        }
    }
}

/// A player's raw material bars on its minimap: the background, and a bar for each of BARS as its children
#[derive(Component)]
struct MaterialIndicator {
    node: Entity,
    bars: [Entity; BARS.len()],
}

/// Every new player gets raw material bars on its minimap, under its battery indicator
fn add_material_indicators(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    players: Query<(Entity, &PlayerParts), Added<PlayerParts>>,
) {
    let screen = MINIMAP_SIZE.as_vec2();
    // The ui is laid out in the minimap's viewport, so it is placed in parts of it, and the bars in parts of the
    // background
    let percent = |part: f32, whole: f32| Val::Percent(part / whole * 100.);
    let layout = &INDICATOR_LAYOUT;
    let size = layout.background * MINIMAP_PIXELS_PER_ART_PIXEL;
    for (player, parts) in &players {
        let bars = std::array::from_fn(|index| {
            commands.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(layout.lefts[index], layout.background.x),
                    bottom: percent(layout.bottom, layout.background.y),
                    width: percent(layout.size.x, layout.background.x),
                    height: Val::Percent(0.),
                    ..default()
                },
                BackgroundColor(material_color(BARS[index])),
            )).id()
        });
        let node = commands.spawn((
            ImageNode::new(asset_server.load(BACKGROUND_ART)),
            Node {
                position_type: PositionType::Absolute,
                left: percent(BATTERY_INDICATOR_LEFT, screen.x),
                top: percent(BATTERY_INDICATOR_BOTTOM + GAP, screen.y),
                width: percent(size.x, screen.x),
                height: percent(size.y, screen.y),
                ..default()
            },
            UiTargetCamera(parts.minimap),
        )).add_children(&bars).id();
        commands.entity(player).insert(MaterialIndicator { node, bars });
    }
}

/// Fills each bar by how much the astronaut carries of its material. Hidden while a screen covers the map.
fn show_astronaut_materials(
    players: Query<(&RawStorage, &TerminalScreen, &InventoryScreen, &MaterialIndicator)>,
    mut visibilities: Query<&mut Visibility, With<ImageNode>>,
    mut nodes: Query<&mut Node, Without<ImageNode>>,
) {
    let layout = &INDICATOR_LAYOUT;
    for (storage, terminal, inventory, indicator) in &players {
        if let Ok(mut visibility) = visibilities.get_mut(indicator.node) {
            let covered = terminal.open || inventory.is_open();
            visibility.set_if_neq(if covered { Visibility::Hidden } else { Visibility::Inherited });
        }
        for (&bar, material) in indicator.bars.iter().zip(BARS) {
            let Ok(mut node) = nodes.get_mut(bar) else {
                continue;
            };
            let pixels = bar_pixels(storage.count(material), storage.capacity(material), layout.size.y);
            let height = Val::Percent(pixels as f32 / layout.background.y * 100.);
            if node.height != height {
                node.height = height;
            }
        }
    }
}

/// The raw material bars inside a module, for what the whole ship stores, see show_module_materials
#[derive(Component)]
struct ModuleMaterials {
    /// The inside of the module, the world it is in
    world: WorldId,
    bars: BarSprites,
}

/// Spawns the raw material bars of the module round the world `id`, with their middle at `center`, in world meters,
/// moved onto the nearest corner of the art's pixels so they line up with the art round them
pub(crate) fn spawn_module_materials(commands: &mut Commands, asset_server: &AssetServer, id: WorldId, center: Vec2) {
    let middle = (meters_to_world(id, center) / ART_PIXEL).round() * ART_PIXEL;
    let bars = spawn_bar_sprites(commands, &INDICATOR_LAYOUT, middle, MODULE_Z + 0.01, id.render_layers());
    commands.spawn((
        Sprite::from_image(asset_server.load(BACKGROUND_ART)),
        Transform::from_translation(middle.extend(MODULE_Z)),
        id.render_layers(),
        ModuleMaterials { world: id, bars },
    ));
}

/// Fills the bars inside each module by what its whole ship stores, see ship_materials
fn show_module_materials(
    worlds: NonSend<PhysicsWorlds>,
    indicators: Query<&ModuleMaterials>,
    portals: Query<(&Interactable, &ChildOf)>,
    storages: Query<&RawStorage, Without<Player>>,
    mut sprites: Query<(&mut Sprite, &mut Transform), With<Bar>>,
) {
    for indicator in &indicators {
        // The module whose portal leads into the world the bars are in
        let Some(module) = portals.iter()
            .find(|(portal, _)| portal.leads_to() == Some(indicator.world))
            .map(|(_, parent)| parent.parent())
        else {
            continue;
        };
        fill_bar_sprites(&indicator.bars, ship_materials(&worlds, module, &storages), &mut sprites);
    }
}

pub(crate) struct MaterialBarsPlugin;

impl Plugin for MaterialBarsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, ((add_material_indicators, show_astronaut_materials).chain(), show_module_materials));
    }
}
