//! What an astronaut carries, in a row to the right of the battery indicator on its minimap: empty hands first, then
//! each piece of equipment it carries, then a blank for every equipment slot it has room for but nothing in. What is
//! in its hands has the selection frame round it. Hidden behind a terminal or an inventory, as the battery indicator
//! is. The art is that of the inventory, at its own size.
//! Not here: what is carried and held, see Player in player.rs, and switching between them with North.

use bevy::prelude::*;

use crate::{
    battery_indicator::{BATTERY_INDICATOR_RIGHT, BATTERY_INDICATOR_TOP},
    camera::MINIMAP_SIZE,
    inventory::InventoryScreen,
    player::{Equipment, Player, PlayerParts},
    terminal::TerminalScreen,
};

const HANDS_ART: &str = "4x/inventory/hands.png";
const SELECTED_ART: &str = "4x/inventory-ui-selected.png";
// The 4x art is drawn at its own size, as the battery indicator is
const ART_SCALE: f32 = 1.;
// How big a slot is, as the selection frame is drawn, how far apart the slots are, and how far right of the battery
// indicator the row is, all in pixels of the minimap
const SLOT: f32 = 72. * ART_SCALE;
const GAP: f32 = 4.;
const MARGIN: f32 = 4.;
// The row reaches from right of the battery indicator to the right edge of the minimap, and is a slot tall, in pixels
// of the minimap. The slots are laid out in parts of it, as a percentage is of the node a node is in.
const ROW_LEFT: f32 = BATTERY_INDICATOR_RIGHT + MARGIN;
const ROW_SIZE: Vec2 = Vec2::new(MINIMAP_SIZE.x as f32 - ROW_LEFT, SLOT);
const SLOT_COLOR: Color = Color::srgb(0x30 as f32 / 255., 0x62 as f32 / 255., 0x30 as f32 / 255.);

/// A slot of the row, from the left
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Hands,
    Carried(Equipment),
    /// Room for one more piece of equipment
    Free,
}

impl Slot {
    /// Its art, and how big the art is in pixels of the 4x art. None for a free slot.
    fn art(self) -> Option<(&'static str, Vec2)> {
        let equipment = match self {
            Slot::Hands => return Some((HANDS_ART, Vec2::new(40., 28.))),
            Slot::Carried(equipment) => equipment,
            Slot::Free => return None,
        };
        Some(match equipment {
            Equipment::Drill => ("4x/inventory/handheld-drill.png", Vec2::new(56., 28.)),
            Equipment::AutoRifle => ("4x/inventory/handheld-auto-rifle.png", Vec2::new(52., 28.)),
            Equipment::Schematic => ("4x/inventory/schematic-cargo-module.png", Vec2::splat(72.)),
            Equipment::Welder => ("4x/inventory/handheld-welder.png", Vec2::splat(72.)),
            Equipment::Tether => ("4x/inventory/handheld-tether.png", Vec2::splat(72.)),
            Equipment::Claw => ("4x/inventory/handheld-claw.png", Vec2::splat(72.)),
            Equipment::Emp => ("4x/inventory/handheld-emp.png", Vec2::splat(72.)),
            Equipment::Battery => ("4x/inventory/handheld-battery.png", Vec2::splat(72.)),
        })
    }
}

/// The slots of a player, and which of them is in its hands. In sandbox mode it can hold what it doesn't carry, and
/// then none of them is.
fn slots(player: &Player) -> (Vec<Slot>, Option<usize>) {
    let mut slots = vec![Slot::Hands];
    slots.extend(player.carried().iter().map(|equipment| Slot::Carried(*equipment)));
    slots.extend(std::iter::repeat_n(Slot::Free, player.equipment_slots.saturating_sub(player.carried().len())));
    let selected = match player.in_hands {
        None => Some(0),
        Some(held) => slots.iter().position(|slot| *slot == Slot::Carried(held)),
    };
    (slots, selected)
}

/// A player's row of equipment on its minimap, and what it shows now, so it is only made again when that changes
#[derive(Component)]
struct EquipmentBar {
    row: Entity,
    shown: Option<(Vec<Slot>, Option<usize>)>,
}

/// Every new player gets a row of equipment on its minimap, right of its battery indicator
fn add_equipment_bars(mut commands: Commands, players: Query<(Entity, &PlayerParts), Added<PlayerParts>>) {
    let screen = MINIMAP_SIZE.as_vec2();
    let percent = |part: f32, whole: f32| Val::Percent(part / whole * 100.);
    for (player, parts) in &players {
        let row = commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: percent(ROW_LEFT, screen.x),
                top: percent(BATTERY_INDICATOR_TOP, screen.y),
                width: percent(ROW_SIZE.x, screen.x),
                height: percent(ROW_SIZE.y, screen.y),
                column_gap: percent(GAP, ROW_SIZE.x),
                ..default()
            },
            UiTargetCamera(parts.minimap),
        )).id();
        commands.entity(player).insert(EquipmentBar { row, shown: None });
    }
}

/// Makes the row again when what the astronaut carries or holds changed. Hidden while a screen covers the map.
fn show_equipment(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut players: Query<(&Player, &TerminalScreen, &InventoryScreen, &mut EquipmentBar)>,
    mut visibilities: Query<&mut Visibility>,
) {
    let percent = |part: f32, whole: f32| Val::Percent(part / whole * 100.);
    for (player, terminal, inventory, mut bar) in &mut players {
        if let Ok(mut visibility) = visibilities.get_mut(bar.row) {
            let covered = terminal.open || inventory.is_open();
            visibility.set_if_neq(if covered { Visibility::Hidden } else { Visibility::Inherited });
        }
        let now = slots(player);
        if bar.shown.as_ref() == Some(&now) {
            continue;
        }
        commands.entity(bar.row).despawn_related::<Children>();
        let (slots, selected) = &now;
        for (index, slot) in slots.iter().enumerate() {
            let mut children = Vec::new();
            if let Some((art, size)) = slot.art() {
                let size = size * ART_SCALE;
                children.push(commands.spawn((
                    ImageNode::new(asset_server.load(art)),
                    Node { width: percent(size.x, SLOT), height: percent(size.y, SLOT), ..default() },
                )).id());
            }
            if *selected == Some(index) {
                children.push(commands.spawn((
                    ImageNode::new(asset_server.load(SELECTED_ART)),
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.),
                        height: Val::Percent(100.),
                        ..default()
                    },
                )).id());
            }
            let slot = commands.spawn((
                Node {
                    width: percent(SLOT, ROW_SIZE.x),
                    height: Val::Percent(100.),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(SLOT_COLOR),
            )).add_children(&children).id();
            commands.entity(bar.row).add_child(slot);
        }
        bar.shown = Some(now);
    }
}

pub(crate) struct EquipmentBarPlugin;

impl Plugin for EquipmentBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (add_equipment_bars, show_equipment).chain());
    }
}
