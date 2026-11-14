//! The cargo spots in modules hold equipment. Interacting with one shows what it holds on the player's minimap,
//! where the player swaps what is in its hands with what is in a slot. The cargo spot of a module that is still broken
//! holds loot, which can be looked at but not taken until the module is repaired.

use bevy::prelude::*;

use crate::{
    ControllerInput, Sandbox,
    camera::MINIMAP_SIZE,
    interact,
    derelict::Derelict,
    module_roles::NeedsRepair,
    effects::Gain,
    physics::{CargoModule, InWorld, RawMaterial, WorldId, world_to_meters},
    player::{Equipment, Player, PlayerParts},
    storage::RawStorage,
};

// The loot in the cargo spot of a broken module, see roll_loot: how many electronic circuits, and how many pieces of
// equipment, of these kinds. The circuits are enough for the difficult modules' repairs, which have no cargo spots.
const LOOT_CIRCUITS: std::ops::RangeInclusive<usize> = 2..=4;
const LOOT_EQUIPMENT: std::ops::RangeInclusive<usize> = 1..=3;
const LOOT_KINDS: [Equipment; 3] = [Equipment::AutoRifle, Equipment::Drill, Equipment::Claw];
// How much more charge it takes to repair a module for each item of loot in it, see NeedsRepair
const LOOT_POWER: u32 = 5;
// Shown when something is taken from or put into the cargo spot of a module that is still broken
const LOCKED: &str = "Locked until the module is repaired";

const GRID_SPRITE: &str = "4x/inventory-ui.png";
const SELECTED_SPRITE: &str = "4x/inventory-ui-selected.png";

const COLUMNS: usize = 4;
const ROWS: usize = 2;
const SLOTS: usize = COLUMNS * ROWS;

// The grid art in pixels: a border round the squares and between them
const GRID_SIZE: Vec2 = Vec2::new(308., 156.);
const GRID_BORDER: f32 = 4.;
const SQUARE_SIZE: f32 = 72.;
// From the top of the minimap, in pixels
const HELP_TEXT_TOP: f32 = 62.;
const GRID_TOP: f32 = 114.;

const HELP_TEXT_SIZE: f32 = 28.;
const HELP_TEXT_COLOR: Color = Color::srgb(0.6, 0.8, 0.2);
// Why an electronic circuit can't be taken, shown in place of its name
const NEEDS_CLAW: &str = "Need storage (handheld claw)";
const STORAGE_FULL: &str = "No room for more circuits";
// Covers the minimap while the inventory is open
const BACKGROUND_COLOR: Color = Color::srgba(0.03, 0.08, 0.03, 0.9);

/// Something a cargo spot can hold
#[derive(Clone, Copy, PartialEq)]
enum Item {
    /// Can be taken into the hands
    Equipment(Equipment),
    /// Materials for crafting. They stay in the cargo spot.
    ElectronicCircuit,
    AsteroidChunk,
}

/// What a cargo spot holds, slot by slot from the top left, row by row
#[derive(Component, Default)]
pub(crate) struct CargoInventory([Option<Item>; SLOTS]);

impl CargoInventory {
    /// Puts equipment in the first free slot, if there is one
    pub(crate) fn put(&mut self, equipment: Equipment) -> bool {
        self.put_item(Item::Equipment(equipment))
    }

    /// Puts an electronic circuit in the first free slot, if there is one
    pub(crate) fn put_electronic_circuit(&mut self) -> bool {
        self.put_item(Item::ElectronicCircuit)
    }

    fn put_item(&mut self, item: Item) -> bool {
        let Some(slot) = self.0.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = Some(item);
        true
    }
}

/// A player took equipment from a cargo spot into its hands
#[derive(Message)]
pub(crate) struct PickedUp;

/// A player's view of the inventory of a cargo spot, over its minimap.
/// While it is open the controller works it instead of the player.
#[derive(Component, Default)]
pub(crate) struct InventoryScreen {
    /// The cargo interactable whose inventory is open, with a CargoInventory
    cargo: Option<Entity>,
    /// Index in the slots
    selected: usize,
    /// Why what was chosen didn't happen, shown in place of the name of what is selected until the selection moves
    message: Option<&'static str>,
}

impl InventoryScreen {
    /// Opens the inventory of a cargo spot, with the top left square selected
    pub(crate) fn open(&mut self, cargo: Entity) {
        *self = Self { cargo: Some(cargo), ..default() };
    }

    pub(crate) fn is_open(&self) -> bool {
        self.cargo.is_some()
    }

    pub(crate) fn close(&mut self) {
        *self = Self::default();
    }
}

/// The ui of a player's inventory screen, hidden while it is closed
#[derive(Component)]
struct InventoryUi {
    root: Entity,
    /// The name of what is in the selected slot, above the grid
    help_text: Entity,
    /// The art of what is in each slot
    items: [Entity; SLOTS],
    /// The frame round the selected square
    selection: Entity,
}

#[derive(Resource)]
struct ItemSprites {
    drill: Handle<Image>,
    schematic: Handle<Image>,
    welder: Handle<Image>,
    tether: Handle<Image>,
    claw: Handle<Image>,
    auto_rifle: Handle<Image>,
    emp: Handle<Image>,
    battery: Handle<Image>,
    electronic_circuit: Handle<Image>,
    asteroid_chunk: Handle<Image>,
}

impl ItemSprites {
    /// The art of an item in a slot
    fn of(&self, item: Item) -> &Handle<Image> {
        match item {
            Item::Equipment(Equipment::Drill) => &self.drill,
            Item::Equipment(Equipment::Schematic) => &self.schematic,
            Item::Equipment(Equipment::Welder) => &self.welder,
            Item::Equipment(Equipment::Tether) => &self.tether,
            Item::Equipment(Equipment::Claw) => &self.claw,
            Item::Equipment(Equipment::AutoRifle) => &self.auto_rifle,
            Item::Equipment(Equipment::Emp) => &self.emp,
            Item::Equipment(Equipment::Battery) => &self.battery,
            Item::ElectronicCircuit => &self.electronic_circuit,
            Item::AsteroidChunk => &self.asteroid_chunk,
        }
    }
}

/// The name of an item in the help text
fn item_name(item: Item) -> &'static str {
    match item {
        Item::Equipment(equipment) => equipment_name(equipment),
        Item::ElectronicCircuit => "Electronic circuit",
        Item::AsteroidChunk => "Asteroid chunk",
    }
}

pub(crate) fn equipment_name(equipment: Equipment) -> &'static str {
    match equipment {
        Equipment::Drill => "Handheld drill",
        Equipment::Schematic => "Wide frame module schematic",
        Equipment::Emp => "EMP",
        Equipment::Battery => "Battery",
        Equipment::Welder => "Welder",
        Equipment::Tether => "Tether",
        Equipment::Claw => "Handheld claw",
        Equipment::AutoRifle => "Auto rifle",
    }
}

fn load_item_sprites(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(ItemSprites {
        drill: asset_server.load("4x/inventory/handheld-drill.png"),
        schematic: asset_server.load("4x/inventory/schematic-cargo-module.png"),
        welder: asset_server.load("4x/inventory/handheld-welder.png"),
        tether: asset_server.load("4x/inventory/handheld-tether.png"),
        claw: asset_server.load("4x/inventory/handheld-claw.png"),
        auto_rifle: asset_server.load("4x/inventory/handheld-auto-rifle.png"),
        emp: asset_server.load("4x/inventory/handheld-emp.png"),
        battery: asset_server.load("4x/inventory/handheld-battery.png"),
        electronic_circuit: asset_server.load("4x/inventory/electronic-circuit.png"),
        asteroid_chunk: asset_server.load("4x/inventory/asteroid-a.png"),
    });
}

/// The loot of a broken module: LOOT_CIRCUITS electronic circuits, and LOOT_EQUIPMENT pieces of equipment, each
/// one of LOOT_KINDS, all at random
fn roll_loot() -> Vec<Item> {
    let circuits = fastrand::usize(LOOT_CIRCUITS);
    let equipment = fastrand::usize(LOOT_EQUIPMENT);
    std::iter::repeat_n(Item::ElectronicCircuit, circuits)
        .chain((0..equipment).map(|_| Item::Equipment(LOOT_KINDS[fastrand::usize(..LOOT_KINDS.len())])))
        .collect()
}

/// The starting cargo module, the lifeboat, has two drills, two handheld claws and two auto rifles in one of its cargo
/// spots. Each broken module with a cargo spot inside has loot there, see roll_loot, locked until it is repaired, see
/// use_inventories. The more loot it has, the more power it takes to repair it, LOOT_POWER for each.
/// In sandbox mode the starting cargo module has the equipment in one, and an electronic circuit and an asteroid chunk
/// in the next.
/// Modules built later start out empty. After Startup, so the cargo spots of the modules spawned with deep space
/// are there.
fn stock_starting_cargo(
    sandbox: Res<Sandbox>,
    mut modules: Query<(&Children, Has<Derelict>, Option<&mut NeedsRepair>), With<CargoModule>>,
    portals: Query<&interact::Interactable>,
    mut cargos: Query<(Entity, &InWorld, &mut CargoInventory)>,
) {
    let mut cargos: Vec<_> = cargos.iter_mut().collect();
    cargos.sort_by_key(|(entity, ..)| *entity);
    // The insides of the cargo modules that aren't derelict
    let mut insides = Vec::new();
    for (children, derelict, needs_repair) in &mut modules {
        let inside: Vec<_> = children.iter().filter_map(|child| portals.get(child).ok()?.leads_to()).collect();
        if !derelict {
            insides.extend(inside.iter().copied());
        }
        // The loot of a broken one goes into the first cargo spot inside it, if it has one
        let Some(mut needs_repair) = needs_repair else {
            continue;
        };
        let Some((.., hold)) = cargos.iter_mut().find(|(_, in_world, _)| inside.contains(&in_world.0)) else {
            continue;
        };
        let loot = roll_loot();
        for (slot, item) in hold.0.iter_mut().zip(&loot) {
            *slot = Some(*item);
        }
        needs_repair.power += LOOT_POWER * loot.len() as u32;
    }

    let mut starting = Vec::new();
    for (_, in_world, inventory) in cargos {
        if insides.contains(&in_world.0) {
            starting.push(inventory);
        }
    }

    let mut cargos = starting.into_iter();
    let Some(mut equipment) = cargos.next() else {
        warn!("There is no cargo spot to put the starting equipment in");
        return;
    };
    if !sandbox.0 {
        let (drill, claw) = (Item::Equipment(Equipment::Drill), Item::Equipment(Equipment::Claw));
        let rifle = Item::Equipment(Equipment::AutoRifle);
        for (slot, item) in equipment.0.iter_mut().zip([drill, drill, claw, claw, rifle, rifle]) {
            *slot = Some(item);
        }
        return;
    }
    equipment.0[0] = Some(Item::Equipment(Equipment::Drill));
    equipment.0[1] = Some(Item::Equipment(Equipment::Schematic));
    equipment.0[2] = Some(Item::Equipment(Equipment::Welder));
    equipment.0[3] = Some(Item::Equipment(Equipment::Tether));
    equipment.0[4] = Some(Item::Equipment(Equipment::Claw));
    equipment.0[5] = Some(Item::Equipment(Equipment::Claw));
    equipment.0[6] = Some(Item::Equipment(Equipment::AutoRifle));
    equipment.0[7] = Some(Item::Equipment(Equipment::AutoRifle));

    // In the same cargo spot if there is only one
    let mut materials = cargos.next().unwrap_or(equipment);
    let mut free = materials.0.iter_mut().filter(|slot| slot.is_none());
    for item in [Item::ElectronicCircuit, Item::AsteroidChunk] {
        let Some(slot) = free.next() else {
            warn!("There is no room for the starting materials");
            return;
        };
        *slot = Some(item);
    }
}

/// Part of the whole, as a percentage. The ui is laid out in percentages so it follows the size of the minimap.
fn percent(part: f32, whole: f32) -> Val {
    Val::Percent(part / whole * 100.)
}

/// The node of a square in the grid
fn square_node(slot: usize) -> Node {
    let column = (slot % COLUMNS) as f32;
    let row = (slot / COLUMNS) as f32;
    Node {
        position_type: PositionType::Absolute,
        left: percent(GRID_BORDER + column * (SQUARE_SIZE + GRID_BORDER), GRID_SIZE.x),
        top: percent(GRID_BORDER + row * (SQUARE_SIZE + GRID_BORDER), GRID_SIZE.y),
        width: percent(SQUARE_SIZE, GRID_SIZE.x),
        height: percent(SQUARE_SIZE, GRID_SIZE.y),
        ..default()
    }
}

/// Every new player gets an inventory screen on its minimap, hidden until it opens a cargo spot
fn add_inventory_uis(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    players: Query<(Entity, &PlayerParts), Added<PlayerParts>>,
) {
    let screen = MINIMAP_SIZE.as_vec2();
    for (player, parts) in &players {
        let help_text = commands.spawn((
            Text::default(),
            TextFont { font_size: FontSize::Px(HELP_TEXT_SIZE), ..default() },
            TextColor(HELP_TEXT_COLOR),
            TextLayout::justify(Justify::Center),
            Node {
                position_type: PositionType::Absolute,
                top: percent(HELP_TEXT_TOP, screen.y),
                width: Val::Percent(100.),
                ..default()
            },
        )).id();

        let items = std::array::from_fn(|slot| {
            commands.spawn((ImageNode::default(), square_node(slot), Visibility::Hidden)).id()
        });
        let selection = commands.spawn((ImageNode::new(asset_server.load(SELECTED_SPRITE)), square_node(0))).id();
        let grid = commands.spawn((
            ImageNode::new(asset_server.load(GRID_SPRITE)),
            Node {
                position_type: PositionType::Absolute,
                left: percent((screen.x - GRID_SIZE.x) / 2., screen.x),
                top: percent(GRID_TOP, screen.y),
                width: percent(GRID_SIZE.x, screen.x),
                height: percent(GRID_SIZE.y, screen.y),
                ..default()
            },
        )).add_children(&items).add_child(selection).id();

        let root = commands.spawn((
            Node { width: Val::Percent(100.), height: Val::Percent(100.), ..default() },
            BackgroundColor(BACKGROUND_COLOR),
            // Ui for this camera is laid out in its viewport, and drawn on top of what the camera shows
            UiTargetCamera(parts.minimap),
            Visibility::Hidden,
        )).add_children(&[help_text, grid]).id();

        commands.entity(player).insert(InventoryUi { root, help_text, items, selection });
    }
}

/// The cargo spot in the world `inside` is in a module that is still broken, so it can be looked into, but nothing can
/// be taken from it or put into it, see NeedsRepair
fn locked(inside: WorldId, hatches: &Query<(&interact::Interactable, &ChildOf)>, broken: &Query<(), With<NeedsRepair>>) -> bool {
    hatches.iter().any(|(hatch, parent)| hatch.leads_to() == Some(inside) && broken.contains(parent.parent()))
}

/// The D-pad moves the selection, wrapping round at the edges of the grid. South (A / cross) picks up the equipment
/// in the selected slot, or puts down what is in the player's hands in an empty slot, and East (B / circle) closes
/// the inventory. In a module that is still broken South only says it is locked.
fn use_inventories(
    mut commands: Commands,
    mut players: Query<(&ControllerInput, &mut InventoryScreen, &InWorld, &Transform, &mut Player, &mut RawStorage)>,
    mut cargos: Query<(&mut CargoInventory, &InWorld), Without<InventoryScreen>>,
    hatches: Query<(&interact::Interactable, &ChildOf)>,
    broken: Query<(), With<NeedsRepair>>,
    mut picked_up: MessageWriter<PickedUp>,
) {
    for (controller_input, mut screen, in_world, transform, mut player, mut carried) in &mut players {
        let Some(cargo) = screen.cargo else {
            continue;
        };
        let Ok((mut inventory, cargo_world)) = cargos.get_mut(cargo) else {
            screen.cargo = None;
            continue;
        };
        let locked = locked(cargo_world.0, &hatches, &broken);

        if controller_input.menu_move != IVec2::ZERO {
            let column = (screen.selected % COLUMNS) as i32 + controller_input.menu_move.x;
            let row = (screen.selected / COLUMNS) as i32 + controller_input.menu_move.y;
            screen.selected = row.rem_euclid(ROWS as i32) as usize * COLUMNS + column.rem_euclid(COLUMNS as i32) as usize;
            screen.message = None;
        }

        let slot = &mut inventory.0[screen.selected];
        // Only equipment can be held, other items stay where they are
        let holdable = matches!(slot, None | Some(Item::Equipment(_)));
        if controller_input.menu_select && locked {
            screen.message = Some(LOCKED);
        // With the claw in the hands, an electronic circuit goes into what the player carries, if there is room.
        // The panel stays open, so the player can take the next one. Otherwise it says why it can't be taken.
        } else if controller_input.menu_select && *slot == Some(Item::ElectronicCircuit) {
            screen.message = if player.in_hands != Some(Equipment::Claw) {
                Some(NEEDS_CLAW)
            } else if carried.add(RawMaterial::ElectronicCircuit) {
                *slot = None;
                let position = world_to_meters(in_world.0, transform.translation.truncate());
                commands.trigger(Gain { world: in_world.0, position, amount: 1, material: Some(RawMaterial::ElectronicCircuit) });
                None
            } else {
                Some(STORAGE_FULL)
            };
        } else if controller_input.menu_select && holdable {
            match *slot {
                // Picked up into a free equipment slot, or swapped with what is in the hands when there is none.
                // Picking something up is what the player came for, so the panel closes.
                Some(Item::Equipment(equipment)) => {
                    if player.pick_up(equipment) {
                        *slot = None;
                        screen.cargo = None;
                        picked_up.write(PickedUp);
                    } else if let Some(put_down) = player.swap(equipment) {
                        *slot = Some(Item::Equipment(put_down));
                        screen.cargo = None;
                        picked_up.write(PickedUp);
                    }
                }
                // Putting down keeps the panel open
                _ => *slot = player.put_down().map(Item::Equipment),
            }
        } else if controller_input.menu_back {
            screen.cargo = None;
        }
    }
}

fn shown(show: bool) -> Visibility {
    if show { Visibility::Inherited } else { Visibility::Hidden }
}

/// Only written when they differ, so the ui is not laid out again every frame
#[allow(clippy::too_many_arguments)]
fn draw_inventories(
    players: Query<(&InventoryScreen, &InventoryUi, &Player)>,
    cargos: Query<(&CargoInventory, &InWorld)>,
    hatches: Query<(&interact::Interactable, &ChildOf)>,
    broken: Query<(), With<NeedsRepair>>,
    sprites: Res<ItemSprites>,
    mut visibilities: Query<&mut Visibility>,
    mut images: Query<&mut ImageNode>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
) {
    for (screen, ui, player) in &players {
        let inventory = screen.cargo.and_then(|cargo| cargos.get(cargo).ok());
        if let Ok(mut visibility) = visibilities.get_mut(ui.root) {
            visibility.set_if_neq(shown(inventory.is_some()));
        }
        let Some((inventory, cargo_world)) = inventory else {
            continue;
        };
        let locked = locked(cargo_world.0, &hatches, &broken);

        for (item, slot) in ui.items.iter().zip(inventory.0) {
            let sprite = slot.map(|item| sprites.of(item));
            if let Ok(mut visibility) = visibilities.get_mut(*item) {
                visibility.set_if_neq(shown(sprite.is_some()));
            }
            if let (Some(sprite), Ok(mut image)) = (sprite, images.get_mut(*item))
                && image.image != *sprite
            {
                image.image = sprite.clone();
            }
        }

        let square = square_node(screen.selected);
        if let Ok(mut node) = nodes.get_mut(ui.selection)
            && (node.left != square.left || node.top != square.top)
        {
            node.left = square.left;
            node.top = square.top;
        }

        // An empty slot tells what swapping would put in it, and anything in a broken module that it is locked
        let name = match (inventory.0[screen.selected], player.in_hands) {
            _ if let Some(message) = screen.message => message.to_owned(),
            (Some(item), _) if locked => format!("{} (locked)", item_name(item)),
            (_, _) if locked => "Empty (locked)".to_owned(),
            (Some(item), _) => item_name(item).to_owned(),
            (None, Some(in_hands)) => format!("Empty (place {})", equipment_name(in_hands)),
            (None, None) => "Empty".to_owned(),
        };
        if let Ok(mut text) = texts.get_mut(ui.help_text)
            && text.0 != name
        {
            text.0 = name;
        }
    }
}

pub struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PickedUp>()
            .add_systems(Startup, load_item_sprites)
            .add_systems(PostStartup, stock_starting_cargo)
            .add_systems(Update, (
                add_inventory_uis,
                // Before interacting, so the buttons of the frame an inventory opens in don't work it yet
                use_inventories.before(interact::interact),
                draw_inventories.after(use_inventories),
            ));
    }
}
