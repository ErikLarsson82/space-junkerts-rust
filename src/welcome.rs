//! The welcome text shown at the start, in the style of the victory text in spacecraft.rs, until any key or gamepad
//! button is pressed.

use bevy::prelude::*;

const TITLE_TEXT: &str = "Your ship crashed...";
const TITLE_SIZE: f32 = 96.;
const SUBTITLE_TEXT: &str = "Explore junk, mine asteroids and fix a space worthy ship";
const SUBTITLE_SIZE: f32 = 40.;
const PROMPT_TEXT: &str = "Press any key to join...";
const PROMPT_SIZE: f32 = 20.;
const WELCOME_COLOR: Color = Color::WHITE;
// The prompt fades out and back in over this many seconds
const PROMPT_FLASH_SECONDS: f32 = 3.;

/// The welcome text, gone at the first key or button pressed
#[derive(Component)]
struct WelcomeText;

/// The flashing "Press any key" line of the welcome text
#[derive(Component)]
struct WelcomePrompt;

fn show_welcome(mut commands: Commands) {
    commands.spawn((
        WelcomeText,
        Node {
            width: Val::Percent(100.),
            height: Val::Percent(100.),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            row_gap: Val::Px(24.),
            ..default()
        },
        // In front of the rest of the ui
        GlobalZIndex(20),
        children![
            (
                Text::new(TITLE_TEXT),
                TextFont { font_size: FontSize::Px(TITLE_SIZE), ..default() },
                TextColor(WELCOME_COLOR),
            ),
            (
                Text::new(SUBTITLE_TEXT),
                TextFont { font_size: FontSize::Px(SUBTITLE_SIZE), ..default() },
                TextColor(WELCOME_COLOR),
            ),
            (
                WelcomePrompt,
                Text::new(PROMPT_TEXT),
                TextFont { font_size: FontSize::Px(PROMPT_SIZE), ..default() },
                TextColor(WELCOME_COLOR),
            ),
        ],
    ));
}

fn flash_prompt(time: Res<Time>, mut prompts: Query<&mut TextColor, With<WelcomePrompt>>) {
    let phase = time.elapsed_secs() / PROMPT_FLASH_SECONDS * std::f32::consts::TAU;
    // Fully shown at the start, then fading to nothing and back
    let alpha = 0.5 + 0.5 * phase.cos();
    for mut color in &mut prompts {
        color.0 = WELCOME_COLOR.with_alpha(alpha);
    }
}

fn hide_welcome(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    shown: Query<Entity, With<WelcomeText>>,
) {
    // Not modifier keys: Windows sends a press of one, such as AltRight, as the window gets focus at the start
    let pressed = keys.get_just_pressed().any(|key| !is_modifier(*key))
        || gamepads.iter().any(|gamepad| gamepad.get_just_pressed().next().is_some());
    if !pressed {
        return;
    }
    for entity in &shown {
        commands.entity(entity).despawn();
    }
}

fn is_modifier(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    )
}

pub(crate) struct WelcomePlugin;

impl Plugin for WelcomePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, show_welcome).add_systems(Update, (flash_prompt, hide_welcome));
    }
}
