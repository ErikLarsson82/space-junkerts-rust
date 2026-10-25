//! The screen of a terminal, drawn with ratatui on top of the minimap

use std::sync::Arc;

use bevy::{prelude::*, ui::widget::NodeImageMode};
use bevy_tui_texture::{
    Font as TerminalFont, Fonts,
    prelude::{TerminalPlugin, TerminalSystemSet, Tui, TuiRequest},
};
use font_kit::{family_name::FamilyName, properties::Properties, source::SystemSource};
use ratatui::{
    layout::{Constraint, Layout},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Gauge, LineGauge, Paragraph},
};

use crate::{
    ControllerInput,
    interact::{BatteryCharge, ON_BOARD_CAPACITY},
    physics::RawMaterial,
    player::{Player, PlayerParts},
    storage::RawStorage,
};

// Height of a character on the screen, in pixels
const FONT_PX: u32 = 24;

// The battery an astronaut carries is full at this charge
const PERSONAL_CAPACITY: u8 = 100;
// How fast charge moves from one battery to the other, in charge per second
const CHARGE_RATE: f32 = 10.;

/// A list of choices on the screen
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Root,
    Folder,
    /// The screen of an on-board battery, see TerminalScreen::battery
    Battery,
    /// What the player carries. Has no entries, back returns from it.
    AstronautInventory,
    /// What the ship module the terminal is in stores, see TerminalScreen::module
    ModuleInventory,
}

/// Which battery is being charged, from the other one
#[derive(Clone, Copy, PartialEq)]
enum Charge {
    /// The player's, from the on-board battery
    Personal,
    /// The on-board battery, from the player's
    OnBoard,
}

/// What choosing an entry in a menu does
#[derive(Clone, Copy)]
enum Command {
    /// Shows another menu. Back returns from it.
    Open(Menu),
    /// Writes the entry's name to the log
    Log,
    /// Starts charging a battery, or stops if it is already charging
    Charge(Charge),
}

impl Menu {
    /// The entries from the top, with what each one does
    fn entries(self) -> &'static [(&'static str, Command)] {
        match self {
            Menu::Root => &[
                ("Open folder", Command::Open(Menu::Folder)),
                ("Log 4", Command::Log),
                ("Astronaut inventory", Command::Open(Menu::AstronautInventory)),
                ("Ship module inventory", Command::Open(Menu::ModuleInventory)),
            ],
            Menu::Folder => &[
                ("Log 1", Command::Log),
                ("Log 2", Command::Log),
                ("Log 3", Command::Log),
            ],
            Menu::Battery => &[
                ("Charge personal battery", Command::Charge(Charge::Personal)),
                ("Charge on-board battery", Command::Charge(Charge::OnBoard)),
            ],
            Menu::AstronautInventory | Menu::ModuleInventory => &[],
        }
    }
}

/// A player's terminal screen, over its minimap. While it is open the controller works its menu instead of the player.
#[derive(Component)]
pub(crate) struct TerminalScreen {
    pub(crate) open: bool,
    menu: Menu,
    /// Index in the entries of `menu`
    selected: usize,
    /// The menus that were opened to get to `menu`, with what was selected in each, so back can return to them
    parents: Vec<(Menu, usize)>,
    /// The interactable of the on-board battery the screen belongs to, with a BatteryCharge
    battery: Option<Entity>,
    /// The ship module the terminal is in, with a RawStorage
    module: Option<Entity>,
    charging: Option<Charge>,
    /// Charge that is due to move but is less than a whole unit yet
    charge_due: f32,
}

impl Default for TerminalScreen {
    fn default() -> Self {
        Self { open: false, menu: Menu::Root, selected: 0, parents: Vec::new(), battery: None, module: None, charging: None, charge_due: 0. }
    }
}

impl TerminalScreen {
    /// Opens a terminal at the top of the root menu, in the ship module `module` if it is in one
    pub(crate) fn open_terminal(&mut self, module: Option<Entity>) {
        *self = Self { open: true, module, ..default() };
    }

    /// Opens the screen of an on-board battery
    pub(crate) fn open_battery(&mut self, battery: Entity) {
        *self = Self { open: true, menu: Menu::Battery, battery: Some(battery), ..default() };
    }
}

#[derive(Resource)]
struct TerminalFonts(Arc<Fonts>);

/// The ui node that shows a player's screen, see PlayerParts
#[derive(Component)]
struct TerminalUi;

fn load_terminal_font(mut commands: Commands) {
    let data = SystemSource::new()
        .select_best_match(&[FamilyName::Monospace], &Properties::new())
        .expect("no monospace font found")
        .load()
        .expect("failed to load font")
        .copy_font_data()
        .expect("failed to copy font data");
    // Font::new wants &'static [u8]; leaking once at startup is fine here.
    let data: &'static [u8] = Box::leak(data.to_vec().into_boxed_slice());
    let font = TerminalFont::new(data).expect("failed to parse font");
    commands.insert_resource(TerminalFonts(Arc::new(Fonts::new(font, FONT_PX))));
}

/// Spawns a player's screen the first time it opens a terminal, then shows and hides it.
/// It is never despawned: bevy_tui_texture drops a font's glyphs from the GPU when its last terminal
/// goes, but keeps believing they are there, so a new terminal with the same font draws without them.
fn show_terminals(
    mut commands: Commands,
    mut players: Query<(&TerminalScreen, &mut PlayerParts), Changed<TerminalScreen>>,
    fonts: Res<TerminalFonts>,
    mut terminal_uis: Query<&mut Visibility, With<TerminalUi>>,
    cameras: Query<&Camera>,
) {
    for (screen, mut parts) in &mut players {
        if let Some(mut visibility) = parts.terminal.and_then(|terminal| terminal_uis.get_mut(terminal).ok()) {
            visibility.set_if_neq(if screen.open { Visibility::Inherited } else { Visibility::Hidden });
            continue;
        }
        if !screen.open {
            continue;
        }

        let Some(size) = cameras.get(parts.minimap).ok().and_then(Camera::physical_viewport_size) else {
            continue;
        };
        // As many characters as fit on the minimap
        let cols = (size.x / fonts.0.min_width_px()) as u16;
        let rows = (size.y / fonts.0.height_px()) as u16;
        let terminal = commands.spawn((
            TuiRequest::ui(cols, rows, fonts.0.clone()),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
            // Ui for this camera is laid out in its viewport, and drawn on top of what the camera shows
            UiTargetCamera(parts.minimap),
            TerminalUi,
        )).id();
        parts.terminal = Some(terminal);
    }
}

/// The screen is a whole number of characters, so it is not quite the shape of the minimap.
/// By default the image keeps its shape and leaves a gap, so it is stretched to cover the minimap instead.
fn stretch_terminal(mut images: Query<&mut ImageNode, (With<TerminalUi>, Added<ImageNode>)>) {
    for mut image in &mut images {
        image.image_mode = NodeImageMode::Stretch;
    }
}

/// D-pad up and down move through the menu, South (A / cross) chooses, and East (B / circle) goes back.
/// Back from the root menu closes the terminal.
fn choose_in_terminals(mut players: Query<(&ControllerInput, &mut TerminalScreen)>) {
    for (controller_input, mut screen) in &mut players {
        if screen.open {
            choose_in_terminal(controller_input, &mut screen);
        }
    }
}

fn choose_in_terminal(controller_input: &ControllerInput, screen: &mut TerminalScreen) {
    let entries = screen.menu.entries();

    if controller_input.menu_move.y != 0 && !entries.is_empty() {
        let moved = screen.selected as i32 + controller_input.menu_move.y;
        screen.selected = moved.rem_euclid(entries.len() as i32) as usize;
    }

    if controller_input.menu_select && !entries.is_empty() {
        let (name, command) = entries[screen.selected];
        match command {
            Command::Open(menu) => {
                let parent = (screen.menu, screen.selected);
                screen.parents.push(parent);
                screen.menu = menu;
                screen.selected = 0;
            }
            Command::Log => info!("{name} was chosen in the terminal"),
            Command::Charge(charge) => {
                screen.charging = if screen.charging == Some(charge) { None } else { Some(charge) };
            }
        }
    } else if controller_input.menu_back {
        match screen.parents.pop() {
            Some((menu, selected)) => {
                screen.menu = menu;
                screen.selected = selected;
            }
            None => screen.open = false,
        }
    }
}

/// Moves charge from one battery to the other while charging, and stops when there is nothing more to move
fn charge_batteries(
    time: Res<Time>,
    mut players: Query<(&mut TerminalScreen, &mut Player)>,
    mut batteries: Query<&mut BatteryCharge>,
) {
    for (mut screen, mut player) in &mut players {
        let Some(charge) = screen.charging.filter(|_| screen.open) else {
            // Only written when it differs, since writing marks the screen as changed, see show_terminals
            if screen.charging.is_some() || screen.charge_due != 0. {
                screen.charging = None;
                screen.charge_due = 0.;
            }
            continue;
        };
        let Some(mut on_board) = screen.battery.and_then(|battery| batteries.get_mut(battery).ok()) else {
            continue;
        };
        // The charge in the battery it comes from, and the charge and capacity of the one it goes to
        let (from, to, capacity) = match charge {
            Charge::Personal => (on_board.0, player.power as u32, PERSONAL_CAPACITY as u32),
            Charge::OnBoard => (player.power as u32, on_board.0, ON_BOARD_CAPACITY),
        };
        if from == 0 || to >= capacity {
            screen.charging = None;
            continue;
        }

        screen.charge_due += CHARGE_RATE * time.delta_secs();
        let moved = (screen.charge_due as u32).min(from).min(capacity - to);
        screen.charge_due -= moved as f32;
        // Never more than the personal battery has, or has room for, so it fits in its u8
        match charge {
            Charge::Personal => {
                on_board.0 -= moved;
                player.power += moved as u8;
            }
            Charge::OnBoard => {
                player.power -= moved as u8;
                on_board.0 += moved;
            }
        }
    }
}

fn draw_terminals(
    players: Query<(&TerminalScreen, &Player, &RawStorage, &PlayerParts)>,
    mut terminals: Query<&mut Tui, With<TerminalUi>>,
    batteries: Query<&BatteryCharge>,
    storages: Query<&RawStorage>,
) {
    for (screen, player, carried, parts) in &players {
        let Some(tui) = parts.terminal.and_then(|terminal| terminals.get_mut(terminal).ok()) else {
            continue;
        };
        if !screen.open {
            continue;
        }
        match screen.menu {
            Menu::AstronautInventory => draw_inventory(tui, "Astronaut inventory", Some(carried)),
            Menu::ModuleInventory => {
                let stored = screen.module.and_then(|module| storages.get(module).ok());
                draw_inventory(tui, "Ship module inventory", stored);
            }
            _ => draw_terminal(screen, tui, player, &batteries),
        }
    }
}

/// A bar for each raw material, and one for how full the storage is. `storage` is None when there is nothing to show.
fn draw_inventory(mut tui: Mut<Tui>, title: &str, storage: Option<&RawStorage>) {
    tui.draw(|frame| {
        let block = Block::bordered().title(title);
        let inside = block.inner(frame.area());
        frame.render_widget(block, frame.area());
        let Some(storage) = storage else {
            frame.render_widget(Paragraph::new("No ship module connected."), inside);
            return;
        };

        let [materials_area, _, total_area] = Layout::vertical([
            Constraint::Length(RawMaterial::ALL.len() as u16),
            Constraint::Length(1),
            Constraint::Length(3),
        ])
        .areas(inside);
        let rows = Layout::vertical([Constraint::Length(1); RawMaterial::ALL.len()]).split(materials_area);
        for (material, row) in RawMaterial::ALL.into_iter().zip(rows.iter()) {
            let count = storage.count(material);
            let gauge = LineGauge::default()
                .filled_style(Style::new().cyan())
                .ratio(count as f64 / storage.capacity() as f64)
                .label(format!("{:<20}{count:>4}", material_name(material)));
            frame.render_widget(gauge, *row);
        }

        let (total, capacity) = (storage.total(), storage.capacity());
        let gauge = Gauge::default()
            .block(Block::bordered().title(if storage.is_full() { "Storage (full)" } else { "Storage" }))
            .gauge_style(if storage.is_full() { Style::new().red() } else { Style::new().green() })
            .ratio(total as f64 / capacity as f64)
            .label(format!("{total} / {capacity}"));
        frame.render_widget(gauge, total_area);
    });
}

fn material_name(material: RawMaterial) -> &'static str {
    match material {
        RawMaterial::ElectronicCircuit => "Electronic circuits",
        RawMaterial::Metal => "Metal",
        RawMaterial::Ice => "Ice",
    }
}

fn draw_terminal(screen: &TerminalScreen, mut tui: Mut<Tui>, player: &Player, batteries: &Query<&BatteryCharge>) {
    let entries = screen.menu.entries();
    let lines: Vec<Line> = entries.iter().enumerate()
        .map(|(index, (name, command))| {
            let charging = matches!(command, Command::Charge(charge) if screen.charging == Some(*charge));
            let name = if charging { format!("{name} (charging)") } else { name.to_string() };
            if index == screen.selected {
                Line::from(format!("> {name}")).reversed()
            } else {
                Line::from(format!("  {name}"))
            }
        })
        .collect();
    let on_board = screen.battery.and_then(|battery| batteries.get(battery).ok());

    tui.draw(|frame| {
        let menu = Paragraph::new(lines).block(Block::bordered().title("Terminal"));
        let Some(on_board) = on_board else {
            frame.render_widget(menu, frame.area());
            return;
        };

        // The menu, then a gauge for each battery under it
        let [menu_area, personal_area, on_board_area] = Layout::vertical([
            Constraint::Length(entries.len() as u16 + 2),
            Constraint::Length(3),
            Constraint::Length(3),
        ])
        .areas(frame.area());
        frame.render_widget(menu, menu_area);
        frame.render_widget(battery_gauge("Personal battery", player.power as u32, PERSONAL_CAPACITY as u32), personal_area);
        frame.render_widget(battery_gauge("On-board battery", on_board.0, ON_BOARD_CAPACITY), on_board_area);
    });
}

fn battery_gauge(title: &str, charge: u32, capacity: u32) -> Gauge<'_> {
    Gauge::default()
        .block(Block::bordered().title(title))
        .gauge_style(Style::new().green())
        .ratio(charge as f64 / capacity as f64)
        .label(format!("{charge} / {capacity}"))
}

pub struct TerminalScreenPlugin;

impl Plugin for TerminalScreenPlugin {
    fn build(&self, app: &mut App) {
        // The menu is worked with the controller, so the plugin's own keyboard and mouse input is off
        app.add_plugins(TerminalPlugin::display_only())
            .add_systems(Startup, load_terminal_font)
            .add_systems(Update, (
                show_terminals,
                choose_in_terminals,
                charge_batteries.after(choose_in_terminals),
                stretch_terminal,
                draw_terminals.in_set(TerminalSystemSet::Render),
            ));
    }
}
