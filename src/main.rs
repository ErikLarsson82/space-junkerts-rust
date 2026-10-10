use bevy::{camera::{ScalingMode, Viewport, visibility::RenderLayers}, prelude::*, sprite::Anchor, window::{PrimaryWindow, WindowMode, WindowResized, WindowResolution}};

mod physics;

#[derive(Resource)]
struct ControllerInput {
    movement: Vec2,
    rotation: f32,
    zoom: f32
}
const STICK_DEADZONE: f32 = 0.2;
const PLAYER_TRANSLATION_SPEED: f32 = 25.;
const PLAYER_ROTATION_SPEED: f32 = 1.;

const ZOOM_SPEED: f32 = 1.4;
const ZOOM_MIN: f32 = 0.01;
const ZOOM_MAX: f32 = 8.;

const NATIVE: Vec2 = Vec2::new(2560., 1440.);

// Angle from "right" to the direction the astronaut faces in the sprite art (0 = drawn facing right)
// const MINIMAP_FACING_OFFSET: f32 = 0.; // TODO: decide

#[derive(Component)] struct Player;
#[derive(Component)] struct CameraMarker;
#[derive(Component)] struct MiniCam;

fn main() {
    App::new()
        .insert_resource(ControllerInput { movement: Vec2 { x: 0.1, y: 0. }, rotation: 0., zoom: 0. })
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
        .add_plugins(physics::PhysicsPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, (
            move_stuff,
            minimap_follow_player.after(move_stuff),
            handle_zoom,
            toggle_fullscreen,
            on_resize_system,
            read_gamepad
        ))
        .run();
}

fn setup(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((
        Camera2d,
        Camera { order: 0, ..default() },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: 1440. },
            ..OrthographicProjection::default_2d()
        }),
        RenderLayers::from_layers(&[0]),
        CameraMarker,
    ));

    commands.spawn((
        Camera2d,
        Camera { order: 1, clear_color: ClearColorConfig::None, ..default() },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: 1440. },
            ..OrthographicProjection::default_2d()
        }),
        IsDefaultUiCamera,
        RenderLayers::from_layers(&[1]),
    ));

    commands.spawn((
        Camera2d,
        Camera {
            order: 2,
            viewport: Some(minimap_viewport()),
            clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.1, 0.15)),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scale: 0.5, // zoomed out, minimap-style
            ..OrthographicProjection::default_2d()
        }),
        RenderLayers::from_layers(&[0]),
        MiniCam,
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
        )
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
        ),
        RenderLayers::layer(1)
    ));
}

fn minimap_viewport() -> Viewport {
    let size = UVec2::new(608, 332);
    Viewport {
        physical_position: UVec2::new(
            1936,
            16,
        ),
        physical_size: size,
        ..default()
    }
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

        transform.rotate_z(controller_input.rotation * time.delta_secs() * -PLAYER_ROTATION_SPEED);
    }
}

fn minimap_follow_player(
    player: Single<&Transform, (With<Player>, Without<MiniCam>)>,
    mut minicam: Single<&mut Transform, With<MiniCam>>,
) {
    minicam.translation.x = player.translation.x;
    minicam.translation.y = player.translation.y;
    // Rotating the camera with the player cancels the player's rotation on the minimap
    //minicam.rotation = player.rotation * Quat::from_rotation_z(MINIMAP_FACING_OFFSET); // TODO: decide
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