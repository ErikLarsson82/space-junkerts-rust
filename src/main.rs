use bevy::{audio::Volume, camera::visibility::RenderLayers, input::InputSystems, prelude::*, sprite::Anchor, window::{PrimaryWindow, WindowMode, WindowResized, WindowResolution}};

mod asteroids;
mod audio;
mod backdrop;
mod battery_indicator;
mod bullets;
mod camera;
mod claw;
mod construction;
mod crafting;
mod dash;
mod debug_menu;
mod derelict;
mod drill_station;
mod effects;
mod equipment_bar;
mod generator;
mod enemy;
mod interact;
mod inventory;
mod drops;
mod junk;
mod module_roles;
mod lights;
mod nicknames;
mod module_hud;
mod material_bars;
mod particles;
mod physics;
mod pilot;
mod player;
mod power;
mod smash;
mod ship_drill;
mod ship_modules;
mod spacecraft;
mod storage;
mod stun;
mod terminal;
mod tools;
mod welder;
mod welcome;

/// What a player's controller asks for in this frame. Filled in by read_gamepad.
#[derive(Component, Default)]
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
    /// 1 while Left bumper is held, -1 while Right bumper is held: which way to turn what is being placed, such
    /// as the weld piece, counterclockwise first. Right bumper also interacts, except while welding.
    turn: f32,
    /// True for the one frame North (Y / triangle) was pressed
    switch_equipment: bool,
    /// True for the one frame South (A / cross) was pressed, outside the terminal. A debug tool.
    kick: bool,
    /// True for the one frame East (B / circle) was pressed, outside the terminal
    cancel: bool,
    /// True while Left trigger is held, outside the terminal, see dash.rs
    dash_held: bool,
    /// For the one frame a D-pad button was pressed: x is 1 for right and -1 for left, y is 1 for down and -1 for up
    menu_move: IVec2,
    /// True for the one frame South (A / cross) was pressed
    menu_select: bool,
    /// True for the one frame East (B / circle) was pressed
    menu_back: bool,
    zoom: f32,
    /// True for the one frame West (X / square) was pressed, in menus too: the player's minimap goes to its next zoom
    /// level, see camera.rs
    minimap_zoom: bool,
    /// While piloting a ship, see pilot.rs: left stick, which way to move it
    ship_movement: Vec2,
    /// While piloting a ship: right stick sideways, 1 to turn it all the way counterclockwise, -1 clockwise
    ship_turn: f32,
    /// While piloting a ship: right stick up, 0 to 1, how hard to fire its thrusters
    ship_thrust: f32,
    /// While handcranking, see terminal.rs: the left and right sticks, which turn its handles round
    crank_left: Vec2,
    crank_right: Vec2,
}

/// The gamepad entity that controls a player. It stays on the player while the controller is disconnected,
/// so the same controller takes over again when it reconnects.
#[derive(Component)]
struct Controller(Entity);

/// Sandbox mode, for trying things out. Everything is spawned around the players at the start, they can switch to any
/// equipment with North and start with a full battery, and the debug buttons work.
/// Without it the players start with nothing but what is in the cargo hold.
/// Turned on with `cargo run -- --sandbox`.
#[derive(Resource, PartialEq)]
struct Sandbox(bool);

/// Free mode, for getting things without playing for them: crafting and upgrades cost nothing, and a construction site
/// is built as soon as it is placed. Works in every mode, toggled with P or in the debug menu, see debug_menu.rs.
#[derive(Resource, Default)]
struct FreeMode(bool);

/// Free power: batteries don't drain, so tools, modules and sharing use up nothing. Works in every mode, toggled with O
/// or in the debug menu.
#[derive(Resource, Default)]
struct FreePower(bool);

/// For trying out several players with fewer controllers: every player is there from the start, standing still until a
/// controller takes it over. Turned on with `cargo run -- --all-players`.
#[derive(Resource, PartialEq)]
struct AllPlayers(bool);

const STICK_DEADZONE: f32 = 0.2;

const NATIVE: Vec2 = Vec2::new(2560., 1440.);
// The HUD covers this much of the right side of the 4x canvas
const HUD_WIDTH: f32 = 640.;


fn main() {
    let sandbox = std::env::args().any(|arg| arg == "--sandbox");
    // No music or sound effects, turned on with `cargo run -- --mute`
    let volume = if std::env::args().any(|arg| arg == "--mute") { Volume::SILENT } else { Volume::Linear(1.) };

    App::new()
        // Before the plugins, so their Startup systems can tell
        .insert_resource(Sandbox(sandbox))
        .insert_resource(AllPlayers(std::env::args().any(|arg| arg == "--all-players")))
        .init_resource::<FreeMode>()
        .init_resource::<FreePower>()
        .add_plugins(DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Space Junkerts".into(),
                        resolution: WindowResolution::new(1280, 720),
                        mode: WindowMode::BorderlessFullscreen(MonitorSelection::Primary),
                        ..default()
                    }),
                    ..default()
                })
                .set(bevy::audio::AudioPlugin { global_volume: GlobalVolume::new(volume), ..default() }),)
        .add_plugins(
            (
                physics::PhysicsPlugin,
                player::PlayerPlugin,
                camera::CameraPlugin,
                interact::InteractPlugin,
                tools::ToolsPlugin,
                terminal::TerminalScreenPlugin,
                construction::ConstructionPlugin,
                inventory::InventoryPlugin,
                claw::ClawPlugin,
                power::PowerPlugin,
                derelict::DerelictPlugin,
                welder::WelderPlugin,
                smash::SmashPlugin,
                pilot::PilotPlugin,
                asteroids::AsteroidsPlugin,
            ),
        )
        // Bevy takes at most 15 plugins at a time
        .add_plugins(
            (
                audio::AudioPlugin,
                stun::StunPlugin,
                enemy::EnemyPlugin,
                bullets::BulletsPlugin,
                effects::EffectsPlugin,
                backdrop::BackdropPlugin,
                dash::DashPlugin,
                drill_station::DrillStationPlugin,
                spacecraft::SpacecraftPlugin,
                particles::ParticlesPlugin,
                battery_indicator::BatteryIndicatorPlugin,
                generator::GeneratorPlugin,
                ship_modules::ShipModulesPlugin,
                lights::LightsPlugin,
                debug_menu::DebugMenuPlugin,
            )
        )
        .add_plugins((ship_drill::ShipDrillPlugin, material_bars::MaterialBarsPlugin, module_hud::ModuleHudPlugin, nicknames::NicknamesPlugin, equipment_bar::EquipmentBarPlugin, welcome::WelcomePlugin, junk::JunkPlugin))
        .add_systems(Startup, spawn_hud)
        // Before Update, so every system in Update sees the buttons pressed in this frame, and only in this frame
        .add_systems(PreUpdate, read_gamepads.after(InputSystems))
        .add_systems(Update, (
            toggle_fullscreen,
            toggle_free_mode,
            toggle_free_power,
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

/// Fills in the ControllerInput of every player from its own controller
fn read_gamepads(
    gamepads: Query<&Gamepad>,
    mut players: Query<(&Controller, &mut ControllerInput, &player::Player, &terminal::TerminalScreen, &inventory::InventoryScreen)>,
    zoom: Res<camera::ZoomEnabled>,
    debug_menu: Res<debug_menu::DebugMenu>,
) {
    for (controller, mut controller_input, player, terminal, inventory) in &mut players {
        // A disconnected controller leaves its player idle, and so does player 1's while it works the debug menu
        let Some(gamepad) = gamepads.get(controller.0).ok().filter(|_| !(debug_menu.open && player.number == 0)) else {
            *controller_input = ControllerInput::default();
            continue;
        };
        let menu_open = terminal.open || inventory.is_open();
        *controller_input = read_gamepad(gamepad, menu_open, terminal.piloted().is_some(), terminal.cranking(), zoom.enabled);
    }
}

/// A stick, or nothing while it is in the deadzone
fn stick(position: Vec2) -> Vec2 {
    if position.length() < STICK_DEADZONE { Vec2::ZERO } else { position }
}

/// `menu_open` is true while a terminal or an inventory is open, `piloting` while that terminal pilots a ship, and
/// `cranking` while it turns a handcrank
fn read_gamepad(gamepad: &Gamepad, menu_open: bool, piloting: bool, cranking: bool, zoom_enabled: bool) -> ControllerInput {
    let mut input = ControllerInput {
        menu_move: IVec2::new(
            gamepad.just_pressed(GamepadButton::DPadRight) as i32 - gamepad.just_pressed(GamepadButton::DPadLeft) as i32,
            gamepad.just_pressed(GamepadButton::DPadDown) as i32 - gamepad.just_pressed(GamepadButton::DPadUp) as i32,
        ),
        menu_select: gamepad.just_pressed(GamepadButton::South),
        menu_back: gamepad.just_pressed(GamepadButton::East),
        minimap_zoom: gamepad.just_pressed(GamepadButton::West),
        ..default()
    };

    // While a menu is open the controller works it, and the player gets no input.
    // Piloting is a terminal screen too, where the sticks fly the ship.
    if menu_open {
        if piloting {
            input.ship_movement = stick(gamepad.left_stick());
            let right_stick = stick(gamepad.right_stick());
            input.ship_turn = -right_stick.x;
            input.ship_thrust = right_stick.y.max(0.);
        }
        // Without the deadzone, the handcrank has a reach of its own
        if cranking {
            input.crank_left = gamepad.left_stick();
            input.crank_right = gamepad.right_stick();
        }
        return input;
    }

    input.interact = gamepad.just_pressed(GamepadButton::RightTrigger);
    input.turn = gamepad.pressed(GamepadButton::LeftTrigger) as i32 as f32 - gamepad.pressed(GamepadButton::RightTrigger) as i32 as f32;
    input.use_held = gamepad.pressed(GamepadButton::RightTrigger2);
    input.use_pressed = gamepad.just_pressed(GamepadButton::RightTrigger2);
    input.switch_equipment = gamepad.just_pressed(GamepadButton::North);
    input.kick = gamepad.just_pressed(GamepadButton::South);
    input.cancel = gamepad.just_pressed(GamepadButton::East);
    input.dash_held = gamepad.pressed(GamepadButton::LeftTrigger2);

    let dpad = gamepad.dpad();
    input.movement = if dpad != Vec2::ZERO { dpad } else { stick(gamepad.left_stick()) };

    let right_stick = stick(gamepad.right_stick());
    // The right stick either zooms or aims
    if zoom_enabled {
        input.zoom = right_stick.y;
    } else {
        input.aim = right_stick;
    }
    input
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

fn toggle_free_mode(keys: Res<ButtonInput<KeyCode>>, mut free: ResMut<FreeMode>) {
    if keys.just_pressed(KeyCode::KeyP) {
        free.0 = !free.0;
        info!("Free mode {}", if free.0 { "on: nothing costs anything" } else { "off" });
    }
}

fn toggle_free_power(keys: Res<ButtonInput<KeyCode>>, mut free: ResMut<FreePower>) {
    if keys.just_pressed(KeyCode::KeyO) {
        free.0 = !free.0;
        info!("Free power {}", if free.0 { "on: batteries don't drain" } else { "off" });
    }
}

/// Pixel on the 4x Aseprite canvas (top-left origin, Y down) -> world translation
fn native_to_world(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x - NATIVE.x / 2., NATIVE.y / 2. - y, z)
}
