//! The screen of a terminal, drawn with ratatui on top of the minimap

use std::sync::Arc;

use bevy::prelude::*;
use bevy_tui_texture::{
    Font as TerminalFont, Fonts,
    prelude::{TerminalPlugin, TerminalSystemSet, Tui, TuiRequest},
};
use font_kit::{family_name::FamilyName, properties::Properties, source::SystemSource};
use ratatui::{
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph},
};

use crate::{ControllerInput, camera::MiniCam};

// Height of a character on the screen, in pixels
const FONT_PX: u32 = 20;

/// The choices on the screen, from the top. choose_in_terminal says what each one does.
const MENU: [&str; 2] = ["Log", "Exit"];

/// The terminal screen. While it is open the controller works its menu instead of the player.
#[derive(Resource, Default)]
pub(crate) struct TerminalScreen {
    pub(crate) open: bool,
    /// Index in MENU
    selected: usize,
}

impl TerminalScreen {
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.selected = 0;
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

/// Spawns the screen when the terminal is opened and despawns it when it is closed
fn show_terminal(
    mut commands: Commands,
    screen: Res<TerminalScreen>,
    fonts: Res<TerminalFonts>,
    terminal_ui: Query<Entity, With<TerminalUi>>,
    minimap: Single<(Entity, &Camera), With<MiniCam>>,
) {
    if !screen.open {
        for entity in &terminal_ui {
            commands.entity(entity).despawn();
        }
        return;
    }
    if !terminal_ui.is_empty() {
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

/// D-pad up and down move through the menu, and West (X / square) chooses
fn choose_in_terminal(controller_input: Res<ControllerInput>, mut screen: ResMut<TerminalScreen>) {
    if controller_input.menu_move != 0 {
        let moved = screen.selected as i32 + controller_input.menu_move;
        screen.selected = moved.rem_euclid(MENU.len() as i32) as usize;
    }

    if controller_input.menu_select {
        match MENU[screen.selected] {
            "Log" => info!("Log was chosen in the terminal"),
            _ => screen.open = false,
        }
    }
}

fn draw_terminal(screen: Res<TerminalScreen>, mut terminals: Query<&mut Tui, With<TerminalUi>>) {
    for mut tui in &mut terminals {
        tui.draw(|frame| {
            let lines: Vec<Line> = MENU.iter().enumerate()
                .map(|(index, choice)| {
                    if index == screen.selected {
                        Line::from(format!("> {choice}")).reversed()
                    } else {
                        Line::from(format!("  {choice}"))
                    }
                })
                .collect();
            let menu = Paragraph::new(lines).block(Block::bordered().title("Terminal"));
            frame.render_widget(menu, frame.area());
        });
    }
}

fn terminal_is_open(screen: Res<TerminalScreen>) -> bool {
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
                draw_terminal.in_set(TerminalSystemSet::Render),
            ));
    }
}
