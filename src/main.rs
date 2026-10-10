use log::{info};
use bevy::{prelude::*, window::{PrimaryWindow, WindowMode, WindowResolution, WindowResized}};

fn main() {

    WindowPlugin {
        primary_window: Some(Window {
            title: "Space Junkerts".into(),
            resolution: WindowResolution::new(320, 200),
            ..default()
        }),
        ..default()
    };

    let foo = "wat";
    info!("Init: {foo}");

    App::new()
        .add_plugins(DefaultPlugins)
        .add_systems(Startup, spawn_stuff)
        .add_systems(Update, (move_stuff, toggle_fullscreen, on_resize_system))
        .run();
}

fn spawn_stuff(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn(Camera2d);

    commands.spawn(
        Sprite::from_image(
            asset_server.load("background-1280x720.png")
        )
    );
    commands.spawn((
        Sprite::from_image(
            asset_server.load("astronaut.png"),
        ),
        Transform::from_xyz(0., 0., 1.),
    ));
}

fn move_stuff(mut sprite_position: Query<&mut Transform>) {
    for mut transform in &mut sprite_position {
        transform.translation.x += 1.0;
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