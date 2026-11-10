//! A debug menu over the top right of the main view, for trying things out, in every mode. Z opens and closes it.
//! Player 1 works it with the D-pad, South (A / cross) chooses and East (B / circle) goes back, and its astronaut gets
//! no input while it is open, see read_gamepads. The arrow keys, Enter and Backspace work it too, for when player 1
//! has no controller.
//! Not here: what the toggles do. Free mode and free power are in main.rs, and zoom is in camera.rs.

use bevy::{prelude::*, ui::widget::NodeImageMode};
use bevy_tui_texture::prelude::{TerminalSystemSet, Tui, TuiRequest};
use ratatui::{
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph},
};

use crate::{
    Controller, FreeMode, FreePower, HUD_WIDTH, NATIVE,
    camera::ZoomEnabled,
    enemy::DistressCall,
    physics::{FLYABLE_SHIP, MINING_SHIP, PhysicsWorlds, SHIP_HALF_SIZE, free_spot, spawn_ship},
    player::Player,
    terminal::{TerminalFonts, highlighted},
};

// How many characters wide and tall the menu is
const COLUMNS: u16 = 48;
const ROWS: u16 = 9;
// The mining ship is wider than the flyable one, with its drill and claw out to the sides, in meters each way
const MINING_SHIP_HALF_SIZE: Vec2 = Vec2::new(2., 2.5);
// How far it is from the top of the screen and from the left edge of the HUD, in pixels of the 4x canvas
const MARGIN: f32 = 16.;

/// A page of the menu
#[derive(Clone, Copy, PartialEq, Default)]
enum Page {
    #[default]
    Main,
    Spawn,
}

/// What choosing an entry does
#[derive(Clone, Copy)]
enum Action {
    ToggleFreeMode,
    ToggleFreePower,
    ToggleZoom,
    Open(Page),
    SpawnEnemyShip,
    SpawnFlyableShip,
    SpawnMiningShip,
    /// Not there yet
    Disabled,
}

/// The debug menu, and the ui node it is drawn in once it has been opened
#[derive(Resource, Default)]
pub(crate) struct DebugMenu {
    pub(crate) open: bool,
    page: Page,
    /// Index in the entries of `page`
    selected: usize,
    /// What was selected on the main page, to go back to
    main_selected: usize,
    /// What the last choice did, shown under the entries until the next one
    message: Option<String>,
    ui: Option<Entity>,
}

/// The ui node the debug menu is drawn in
#[derive(Component)]
struct DebugMenuUi;

/// The toggles as they are now, for the names of their entries
struct Toggles {
    free_mode: bool,
    free_power: bool,
    zoom: bool,
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Main => "Debug",
            Page::Spawn => "Debug: spawn",
        }
    }

    fn entries(self, toggles: &Toggles) -> Vec<(String, Action)> {
        match self {
            Page::Main => vec![
                (format!("🔧 Everything free, builds at once: {}", on_off(toggles.free_mode)), Action::ToggleFreeMode),
                (format!("🔋 Free power: {}", on_off(toggles.free_power)), Action::ToggleFreePower),
                (format!("🔍 Zoom main view, right stick: {}", on_off(toggles.zoom)), Action::ToggleZoom),
                ("🚀 Spawn...".to_owned(), Action::Open(Page::Spawn)),
            ],
            Page::Spawn => vec![
                ("👾 Enemy ship".to_owned(), Action::SpawnEnemyShip),
                ("🚀 Flyable ship (cockpit, engine, ice)".to_owned(), Action::SpawnFlyableShip),
                ("🔩 Mining ship (+ drill, claw)".to_owned(), Action::SpawnMiningShip),
                ("   Ship beta (not yet)".to_owned(), Action::Disabled),
            ],
        }
    }
}

/// Z opens and closes the menu, and player 1 or the keyboard works it while it is open
#[allow(clippy::too_many_arguments)]
fn work_debug_menu(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    players: Query<(&Player, &Controller)>,
    fonts: Res<TerminalFonts>,
    mut menu: ResMut<DebugMenu>,
    mut free_mode: ResMut<FreeMode>,
    mut free_power: ResMut<FreePower>,
    mut zoom: ResMut<ZoomEnabled>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut distress_calls: MessageWriter<DistressCall>,
    mut visibilities: Query<&mut Visibility, With<DebugMenuUi>>,
) {
    if keys.just_pressed(KeyCode::KeyZ) {
        menu.open = !menu.open;
        if menu.open {
            *menu = DebugMenu { open: true, ui: menu.ui, ..default() };
        }
        match menu.ui.and_then(|ui| visibilities.get_mut(ui).ok()) {
            Some(mut visibility) => *visibility = if menu.open { Visibility::Inherited } else { Visibility::Hidden },
            None if menu.open => menu.ui = Some(spawn_debug_menu_ui(&mut commands, &fonts)),
            None => {}
        }
        return;
    }
    if !menu.open {
        return;
    }

    let gamepad = players.iter()
        .find(|(player, _)| player.number == 0)
        .and_then(|(_, controller)| gamepads.get(controller.0).ok());
    let pressed = |button: GamepadButton, key: KeyCode| {
        keys.just_pressed(key) || gamepad.is_some_and(|gamepad| gamepad.just_pressed(button))
    };
    let toggles = Toggles { free_mode: free_mode.0, free_power: free_power.0, zoom: zoom.enabled };
    let entries = menu.page.entries(&toggles);

    let step = pressed(GamepadButton::DPadDown, KeyCode::ArrowDown) as i32 - pressed(GamepadButton::DPadUp, KeyCode::ArrowUp) as i32;
    if step != 0 {
        menu.selected = (menu.selected as i32 + step).rem_euclid(entries.len() as i32) as usize;
        menu.message = None;
    }
    if pressed(GamepadButton::East, KeyCode::Backspace) {
        menu.message = None;
        match menu.page {
            Page::Main => {
                menu.open = false;
                if let Some(mut visibility) = menu.ui.and_then(|ui| visibilities.get_mut(ui).ok()) {
                    *visibility = Visibility::Hidden;
                }
            }
            Page::Spawn => {
                menu.page = Page::Main;
                menu.selected = menu.main_selected;
            }
        }
        return;
    }
    if !pressed(GamepadButton::South, KeyCode::Enter) {
        return;
    }
    let Some(&(_, action)) = entries.get(menu.selected) else {
        return;
    };
    menu.message = match action {
        Action::ToggleFreeMode => {
            free_mode.0 = !free_mode.0;
            None
        }
        Action::ToggleFreePower => {
            free_power.0 = !free_power.0;
            None
        }
        Action::ToggleZoom => {
            zoom.enabled = !zoom.enabled;
            None
        }
        Action::Open(page) => {
            menu.main_selected = menu.selected;
            menu.page = page;
            menu.selected = 0;
            None
        }
        Action::SpawnEnemyShip => {
            distress_calls.write(DistressCall);
            Some("An enemy ship is on its way.".to_owned())
        }
        Action::SpawnFlyableShip | Action::SpawnMiningShip => {
            let (build, name, half_size) = match action {
                Action::SpawnMiningShip => (MINING_SHIP, "mining ship", MINING_SHIP_HALF_SIZE),
                _ => (FLYABLE_SHIP, "flyable ship", SHIP_HALF_SIZE),
            };
            let at = free_spot(&worlds, half_size);
            match spawn_ship(&mut commands, &asset_server, &mut worlds, at, build) {
                Some(_) => Some(format!("Spawned a {name}.")),
                None => Some("The ship couldn't be spawned.".to_owned()),
            }
        }
        Action::Disabled => Some("Not there yet.".to_owned()),
    };
}

/// The ui node of the menu, at the top right of the main view, left of the HUD. Over the whole window, on the HUD's
/// camera, sized in parts of the 4x canvas.
fn spawn_debug_menu_ui(commands: &mut Commands, fonts: &TerminalFonts) -> Entity {
    let percent = |part: f32, whole: f32| Val::Percent(part / whole * 100.);
    let size = Vec2::new(
        (COLUMNS as u32 * fonts.0.min_width_px()) as f32,
        (ROWS as u32 * fonts.0.height_px()) as f32,
    );
    commands.spawn((
        TuiRequest::ui(COLUMNS, ROWS, fonts.0.clone()),
        Node {
            position_type: PositionType::Absolute,
            right: percent(HUD_WIDTH + MARGIN, NATIVE.x),
            top: percent(MARGIN, NATIVE.y),
            width: percent(size.x, NATIVE.x),
            height: percent(size.y, NATIVE.y),
            ..default()
        },
        GlobalZIndex(10),
        DebugMenuUi,
    )).id()
}

fn stretch_debug_menu(mut images: Query<&mut ImageNode, (With<DebugMenuUi>, Added<ImageNode>)>) {
    for mut image in &mut images {
        image.image_mode = NodeImageMode::Stretch;
    }
}

/// The entries of the page, the selected one highlighted and the ones not there yet greyed out, and what the last
/// choice did
fn draw_debug_menu(
    menu: Res<DebugMenu>,
    free_mode: Res<FreeMode>,
    free_power: Res<FreePower>,
    zoom: Res<ZoomEnabled>,
    mut tuis: Query<&mut Tui, With<DebugMenuUi>>,
) {
    if !menu.open {
        return;
    }
    let Some(mut tui) = menu.ui.and_then(|ui| tuis.get_mut(ui).ok()) else {
        return;
    };
    let toggles = Toggles { free_mode: free_mode.0, free_power: free_power.0, zoom: zoom.enabled };
    let entries = menu.page.entries(&toggles);
    tui.draw(|frame| {
        let block = Block::bordered().title(menu.page.title());
        let inside = block.inner(frame.area());
        frame.render_widget(block, frame.area());
        let mut lines: Vec<Line> = entries.iter().enumerate()
            .map(|(index, (name, action))| {
                let selected = index == menu.selected;
                let line = Line::from(format!("{} {name} ", if selected { "▶" } else { " " }));
                match (selected, action) {
                    (true, _) => highlighted(line),
                    (false, Action::Disabled) => line.dark_gray(),
                    (false, _) => line,
                }
            })
            .collect();
        lines.push(Line::from(""));
        let hint = if menu.page == Page::Main { "Z or B closes" } else { "B goes back" };
        lines.push(Line::from(menu.message.clone().unwrap_or_else(|| hint.to_owned())).dark_gray());
        frame.render_widget(Paragraph::new(lines), inside);
    });
}

pub(crate) struct DebugMenuPlugin;

impl Plugin for DebugMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DebugMenu>()
            .add_systems(Update, (
                work_debug_menu,
                stretch_debug_menu,
                draw_debug_menu.after(work_debug_menu).in_set(TerminalSystemSet::Render),
            ));
    }
}
