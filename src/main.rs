use bevy::{camera::visibility::RenderLayers, input::InputSystems, prelude::*, sprite::Anchor, window::{PrimaryWindow, WindowMode, WindowResized, WindowResolution}};

mod camera;
mod interact;
mod physics;
mod player;
mod terminal;
mod tools;

#[derive(Resource)]
struct ControllerInput {
    movement: Vec2,
    /// Right stick. Zero while the player is not aiming.
    aim: Vec2,
    /// True for the one frame Right bumper was pressed
    interact: bool,
    /// True while Right trigger is held
    use_held: bool,
    /// True for the one frame Right trigger was pressed
    use_pressed: bool,
    /// 1 for the one frame D-pad down was pressed, -1 for D-pad up
    menu_move: i32,
    /// True for the one frame South (A / cross) was pressed
    menu_select: bool,
    /// True for the one frame East (B / circle) was pressed
    menu_back: bool,
    zoom: f32
}

const STICK_DEADZONE: f32 = 0.2;

const NATIVE: Vec2 = Vec2::new(2560., 1440.);
// The HUD covers this much of the right side of the 4x canvas
const HUD_WIDTH: f32 = 640.;

fn main() {
    App::new()
        .insert_resource(ControllerInput { movement: Vec2 { x: 0.1, y: 0. }, aim: Vec2::ZERO, interact: false, use_held: false, use_pressed: false, menu_move: 0, menu_select: false, menu_back: false, zoom: 0. })
        .add_plugins(DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Space Junkerts".into(),
                        resolution: WindowResolution::new(1280, 720),
                        mode: WindowMode::BorderlessFullscreen(MonitorSelection::Primary),
                        ..default()
                    }),
                    ..default()
                }),)
        .add_plugins((physics::PhysicsPlugin, player::PlayerPlugin, camera::CameraPlugin, interact::InteractPlugin, tools::ToolsPlugin, terminal::TerminalScreenPlugin))
        .add_systems(Startup, spawn_hud)
        // Before Update, so every system in Update sees the buttons pressed in this frame, and only in this frame
        .add_systems(PreUpdate, read_gamepad.after(InputSystems))
        .add_systems(Update, (
            toggle_fullscreen,
            on_resize_system,
        ))
        .run();
}

fn spawn_hud(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((
        Sprite::from_image(
            asset_server.load("4x/hud.png")
        ),
        Anchor::TOP_LEFT,
        Transform::from_translation(
            native_to_world(1920., 0., 2.)
        ),
        RenderLayers::layer(1)
    ));
}

fn read_gamepad(
    gamepads: Query<&Gamepad>,
    mut controller_input: ResMut<ControllerInput>,
    zoom: Res<camera::ZoomEnabled>,
    terminal: Res<terminal::TerminalScreen>,
) {
    let just_pressed = |button| gamepads.iter().any(|gamepad| gamepad.just_pressed(button));
    controller_input.menu_move = just_pressed(GamepadButton::DPadDown) as i32 - just_pressed(GamepadButton::DPadUp) as i32;
    controller_input.menu_select = just_pressed(GamepadButton::South);
    controller_input.menu_back = just_pressed(GamepadButton::East);

    // While the terminal is open the controller works its menu, and the player gets no input
    if terminal.open {
        controller_input.movement = Vec2::ZERO;
        controller_input.aim = Vec2::ZERO;
        controller_input.interact = false;
        controller_input.use_held = false;
        controller_input.use_pressed = false;
        return;
    }

    controller_input.interact = gamepads.iter().any(|gamepad| gamepad.just_pressed(GamepadButton::RightTrigger));
    controller_input.use_held = gamepads.iter().any(|gamepad| gamepad.pressed(GamepadButton::RightTrigger2));
    controller_input.use_pressed = gamepads.iter().any(|gamepad| gamepad.just_pressed(GamepadButton::RightTrigger2));

    for gamepad in &gamepads {
        let mut left_stick = gamepad.left_stick();
        if left_stick.length() < STICK_DEADZONE {
            left_stick = Vec2::ZERO;
        }
        let dpad = gamepad.dpad();
        let movement = if dpad != Vec2::ZERO { dpad } else { left_stick };

        controller_input.movement = movement;

        let mut right_stick = gamepad.right_stick();
        if right_stick.length() < STICK_DEADZONE {
            right_stick = Vec2::ZERO;
        }
        // The right stick either zooms or aims
        if zoom.enabled {
            controller_input.aim = Vec2::ZERO;
            controller_input.zoom = right_stick.y;
        } else {
            controller_input.aim = right_stick;
            controller_input.zoom = 0.;
        }
    }
}

fn on_resize_system(
    mut resize_reader: MessageReader<WindowResized>,
) {
    for e in resize_reader.read() {
        // When resolution is being changed
        info!("{:.1} x {:.1}", e.width, e.height);
    }
}

fn toggle_fullscreen(
    keys: Res<ButtonInput<KeyCode>>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
) {
    if !keys.just_pressed(KeyCode::KeyF) {
        return;
    }
    window.mode = match window.mode {
        WindowMode::Windowed => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
        _ => WindowMode::Windowed,
    };
}

/// Pixel on the 4x Aseprite canvas (top-left origin, Y down) -> world translation
fn native_to_world(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x - NATIVE.x / 2., NATIVE.y / 2. - y, z)
}
