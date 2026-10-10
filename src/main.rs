use bevy::{camera::ScalingMode, prelude::*, sprite::Anchor, window::{PrimaryWindow, WindowMode, WindowResized, WindowResolution}};

#[derive(Resource)]
struct ControllerInput {
    movement: Vec2,
    rotation: f32,
    zoom: f32
}
const STICK_DEADZONE: f32 = 0.2;
const PLAYER_TRANSLATION_SPEED: f32 = 25.;
const PLAYER_ROTATION_SPEED: f32 = 1.;

const ZOOM_SPEED: f32 = 1.5;
const ZOOM_MIN: f32 = 0.01;
const ZOOM_MAX: f32 = 8.;

const NATIVE: Vec2 = Vec2::new(2560., 1440.);

#[derive(Component)] struct Player;
#[derive(Component)] struct CameraMarker;

fn main() {
    App::new()
        .insert_resource(ControllerInput { movement: Vec2 { x: 0.1, y: 0. }, rotation: 0., zoom: 0. })
        .add_plugins(DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Space Junkerts".into(),
                        resolution: WindowResolution::new(1280, 720),
                        ..default()
                    }),
                    ..default()
                }),)
        .add_systems(Startup, spawn_stuff)
        .add_systems(Update, (move_stuff, handle_zoom, toggle_fullscreen, on_resize_system, read_gamepad))
        .run();
}

fn read_gamepad(gamepads: Query<&Gamepad>, mut controller_input: ResMut<ControllerInput>) {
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
        controller_input.rotation = right_stick.x;
        controller_input.zoom = right_stick.y;
    }
}

fn spawn_stuff(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: 1440. },
            ..OrthographicProjection::default_2d()
        }),
        CameraMarker,
    ));

    // Background
    commands.spawn((
        Sprite::from_image(
            asset_server.load("4x/background.png")
        ),
        Anchor::TOP_LEFT,
        Transform::from_translation(
            native_to_world(0., 0., 0.)
        )
    ));

    // Foreground
    commands.spawn((
        Sprite::from_image(
            asset_server.load("4x/asteroid-with-miner.png")
        ),
        Anchor::TOP_LEFT,
        Transform::from_translation(
            native_to_world(744., 476., 1.)
        ),
        Player
    ));
    commands.spawn((
        Sprite::from_image(
            asset_server.load("4x/astronaut.png"),
        ),
        Transform::from_translation(
            native_to_world(644., 332., 1.)
        ),
        Player
    ));

    // HUD
    commands.spawn((
        Sprite::from_image(
            asset_server.load("4x/hud.png")
        ),
        Anchor::TOP_LEFT,
        Transform::from_translation(
            native_to_world(1920., 0., 2.)
        )
    ));
}

fn handle_zoom(
    mut projection: Single<&mut Projection, With<CameraMarker>>,
    controller_input: Res<ControllerInput>,
    time: Res<Time>,
) {
    if let Projection::Orthographic(ortho) = &mut **projection {
        // stick up = zoom in (smaller scale)
        let factor = (-controller_input.zoom * ZOOM_SPEED * time.delta_secs()).exp();
        ortho.scale = (ortho.scale * factor).clamp(ZOOM_MIN, ZOOM_MAX);
    }
}

fn move_stuff(mut sprite_position: Query<&mut Transform, With<Player>>, time: Res<Time>, controller_input: Res<ControllerInput>) {
    for mut transform in &mut sprite_position {
        transform.translation.x += controller_input.movement.x * time.delta_secs() * PLAYER_TRANSLATION_SPEED;
        transform.translation.y += controller_input.movement.y * time.delta_secs() * PLAYER_TRANSLATION_SPEED;

        transform.rotate_z(controller_input.rotation * time.delta_secs() * PLAYER_ROTATION_SPEED);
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