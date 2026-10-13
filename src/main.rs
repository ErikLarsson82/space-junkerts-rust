use bevy::{camera::{ScalingMode, Viewport, visibility::RenderLayers}, prelude::*, sprite::Anchor, window::{PrimaryWindow, WindowMode, WindowResized, WindowResolution}};

mod physics;

#[derive(Resource)]
struct ControllerInput {
    movement: Vec2,
    rotation: f32,
    zoom: f32
}
#[derive(Resource)]
struct ZoomEnabled {
    enabled: bool
}

const STICK_DEADZONE: f32 = 0.2;
const ZOOM_SPEED: f32 = 1.4;
const ZOOM_MIN: f32 = 0.01;
const ZOOM_MAX: f32 = 8.;

const NATIVE: Vec2 = Vec2::new(2560., 1440.);

// Angle from "right" to the direction the astronaut faces in the sprite art (0 = drawn facing right)
// const MINIMAP_FACING_OFFSET: f32 = 0.; // TODO: decide

#[derive(Clone, Copy, PartialEq)]
enum Equipment {
    Drill,
    Emp,
}

/// Its sprite is chosen by update_player_sprite
#[derive(Component)]
#[require(Sprite)]
struct Player {
    in_hands: Option<Equipment>
}
#[derive(Component)] struct CameraMarker;
#[derive(Component)] struct MiniCam;

#[derive(Resource)]
struct PlayerSprites {
    idle: Handle<Image>,
    drill: Handle<Image>,
    emp: Handle<Image>,
}

fn main() {
    App::new()
        .insert_resource(ControllerInput { movement: Vec2 { x: 0.1, y: 0. }, rotation: 0., zoom: 0. })
        .insert_resource(ZoomEnabled { enabled: false })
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
            minimap_follow_player.after(physics::sync_bodies),
            handle_zoom,
            toggle_fullscreen,
            toggle_equipment,
            toggle_zoom,
            update_player_sprite.after(toggle_equipment),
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

    commands.insert_resource(PlayerSprites {
        idle: asset_server.load("4x/astronaut-idle.png"),
        drill: asset_server.load("4x/astronaut-drill-idle.png"),
        emp: asset_server.load("4x/astronaut-emp-idle.png"),
    });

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

fn read_gamepad(gamepads: Query<&Gamepad>, mut controller_input: ResMut<ControllerInput>, zoom: Res<ZoomEnabled>) {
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
        if zoom.enabled {
            controller_input.zoom = right_stick.y;
        }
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
        let scale = (ortho.scale * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        ortho.scale = scale;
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

fn toggle_zoom(
    keys: Res<ButtonInput<KeyCode>>,
    mut zoom: ResMut<ZoomEnabled>,
) {
    if !keys.just_pressed(KeyCode::KeyZ) {
        return;
    }
    zoom.enabled = !zoom.enabled
}

fn toggle_equipment(keys: Res<ButtonInput<KeyCode>>, mut player: Single<&mut Player>) {
    if !keys.just_pressed(KeyCode::KeyE) {
        return;
    }
    player.in_hands = match player.in_hands {
        None => Some(Equipment::Drill),
        Some(Equipment::Drill) => Some(Equipment::Emp),
        Some(Equipment::Emp) => None,
    };
}

/// Runs when the player is spawned and whenever it is changed, so the sprite always shows what is in its hands
fn update_player_sprite(sprites: Res<PlayerSprites>, mut players: Query<(&Player, &mut Sprite), Changed<Player>>) {
    for (player, mut sprite) in &mut players {
        sprite.image = match player.in_hands {
            None => sprites.idle.clone(),
            Some(Equipment::Drill) => sprites.drill.clone(),
            Some(Equipment::Emp) => sprites.emp.clone(),
        };
    }
}

/// Pixel on the 4x Aseprite canvas (top-left origin, Y down) -> world translation
fn native_to_world(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x - NATIVE.x / 2., NATIVE.y / 2. - y, z)
}