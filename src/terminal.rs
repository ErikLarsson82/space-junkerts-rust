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
    widgets::{Block, Gauge, Paragraph},
};

use crate::{ControllerInput, camera::MiniCam, interact::BatteryCharge, player::Player};

// Height of a character on the screen, in pixels
const FONT_PX: u32 = 24;

// A battery is full at this charge
const BATTERY_CAPACITY: u8 = 100;
// How fast charge moves from one battery to the other, in charge per second
const CHARGE_RATE: f32 = 10.;

/// A list of choices on the screen
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Root,
    Folder,
    /// The screen of an on-board battery, see TerminalScreen::battery
    Battery,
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
        }
    }
}

/// The terminal screen. While it is open the controller works its menu instead of the player.
#[derive(Resource)]
pub(crate) struct TerminalScreen {
    pub(crate) open: bool,
    menu: Menu,
    /// Index in the entries of `menu`
    selected: usize,
    /// The menus that were opened to get to `menu`, with what was selected in each, so back can return to them
    parents: Vec<(Menu, usize)>,
    /// The interactable of the on-board battery the screen belongs to, with a BatteryCharge
    battery: Option<Entity>,
    charging: Option<Charge>,
}

impl Default for TerminalScreen {
    fn default() -> Self {
        Self { open: false, menu: Menu::Root, selected: 0, parents: Vec::new(), battery: None, charging: None }
    }
}

impl TerminalScreen {
    /// Opens a terminal at the top of the root menu
    pub(crate) fn open_terminal(&mut self) {
        *self = Self { open: true, ..default() };
    }

    /// Opens the screen of an on-board battery
    pub(crate) fn open_battery(&mut self, battery: Entity) {
        *self = Self { open: true, menu: Menu::Battery, battery: Some(battery), ..default() };
    }
}

#[derive(Resource)]
struct TerminalFonts(Arc<Fonts>);

/// The ui node that shows the screen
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

/// Spawns the screen the first time a terminal is opened, then shows and hides it.
/// It is never despawned: bevy_tui_texture drops a font's glyphs from the GPU when its last terminal
/// goes, but keeps believing they are there, so a new terminal with the same font draws without them.
fn show_terminal(
    mut commands: Commands,
    screen: Res<TerminalScreen>,
    fonts: Res<TerminalFonts>,
    mut terminal_ui: Query<&mut Visibility, With<TerminalUi>>,
    minimap: Single<(Entity, &Camera), With<MiniCam>>,
) {
    if let Ok(mut visibility) = terminal_ui.single_mut() {
        visibility.set_if_neq(if screen.open { Visibility::Inherited } else { Visibility::Hidden });
        return;
    }
    if !screen.open {
        return;
    }

    let (minimap_camera, camera) = *minimap;
    let Some(size) = camera.physical_viewport_size() else {
        return;
    };
    // As many characters as fit on the minimap
    let cols = (size.x / fonts.0.min_width_px()) as u16;
    let rows = (size.y / fonts.0.height_px()) as u16;
    commands.spawn((
        TuiRequest::ui(cols, rows, fonts.0.clone()),
        Node {
            width: Val::Percent(100.),
            height: Val::Percent(100.),
            ..default()
        },
        // Ui for this camera is laid out in its viewport, and drawn on top of what the camera shows
        UiTargetCamera(minimap_camera),
        TerminalUi,
    ));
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
fn choose_in_terminal(controller_input: Res<ControllerInput>, mut screen: ResMut<TerminalScreen>) {
    let entries = screen.menu.entries();

    if controller_input.menu_move != 0 {
        let moved = screen.selected as i32 + controller_input.menu_move;
        screen.selected = moved.rem_euclid(entries.len() as i32) as usize;
    }

    if controller_input.menu_select {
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
    mut screen: ResMut<TerminalScreen>,
    mut player: Single<&mut Player>,
    mut batteries: Query<&mut BatteryCharge>,
    // Charge that is due to move but is less than a whole unit yet
    mut due: Local<f32>,
) {
    let Some(charge) = screen.charging else {
        *due = 0.;
        return;
    };
    let Some(mut on_board) = screen.battery.and_then(|battery| batteries.get_mut(battery).ok()) else {
        return;
    };
    let (from, to) = match charge {
        Charge::Personal => (on_board.0, player.power),
        Charge::OnBoard => (player.power, on_board.0),
    };
    if from == 0 || to == BATTERY_CAPACITY {
        screen.charging = None;
        return;
    }

    *due += CHARGE_RATE * time.delta_secs();
    let moved = (*due as u8).min(from).min(BATTERY_CAPACITY - to);
    *due -= moved as f32;
    match charge {
        Charge::Personal => {
            on_board.0 -= moved;
            player.power += moved;
        }
        Charge::OnBoard => {
            player.power -= moved;
            on_board.0 += moved;
        }
    }
}

fn draw_terminal(
    screen: Res<TerminalScreen>,
    mut terminals: Query<&mut Tui, With<TerminalUi>>,
    player: Single<&Player>,
    batteries: Query<&BatteryCharge>,
) {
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

    for mut tui in &mut terminals {
        tui.draw(|frame| {
            let menu = Paragraph::new(lines.clone()).block(Block::bordered().title("Terminal"));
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
            frame.render_widget(battery_gauge("Personal battery", player.power), personal_area);
            frame.render_widget(battery_gauge("On-board battery", on_board.0), on_board_area);
        });
    }
}

fn battery_gauge(title: &str, charge: u8) -> Gauge<'_> {
    Gauge::default()
        .block(Block::bordered().title(title))
        .gauge_style(Style::new().green())
        .ratio(charge as f64 / BATTERY_CAPACITY as f64)
        .label(format!("{charge} / {BATTERY_CAPACITY}"))
}

pub(crate) fn terminal_is_open(screen: Res<TerminalScreen>) -> bool {
    screen.open
}

pub struct TerminalScreenPlugin;

impl Plugin for TerminalScreenPlugin {
    fn build(&self, app: &mut App) {
        // The menu is worked with the controller, so the plugin's own keyboard and mouse input is off
        app.add_plugins(TerminalPlugin::display_only())
            .init_resource::<TerminalScreen>()
            .add_systems(Startup, load_terminal_font)
            .add_systems(Update, (
                show_terminal.run_if(resource_changed::<TerminalScreen>),
                choose_in_terminal.run_if(terminal_is_open),
                charge_batteries.after(choose_in_terminal).run_if(terminal_is_open),
                stretch_terminal,
                draw_terminal.run_if(terminal_is_open).in_set(TerminalSystemSet::Render),
            ));
    }
}
