use std::collections::HashMap;

use bevy::{camera::{ScalingMode, Viewport, visibility::RenderLayers}, prelude::*};

use crate::{
    ControllerInput, HUD_WIDTH, NATIVE, interact,
    physics::{self, DEEP_SPACE_NAME, PIXELS_PER_METER, PhysicsWorld, PhysicsWorlds, WorldId, meters_to_world},
    player::Player,
};

const ZOOM_SPEED: f32 = 1.4;
const ZOOM_MIN: f32 = 0.01;
const ZOOM_MAX: f32 = 8.;

// Zoom of the main camera the first time a world is viewed
const DEEP_SPACE_SCALE: f32 = 1.;
const INTERIOR_SCALE: f32 = 0.75;

// Angle from "right" to the direction the astronaut faces in the sprite art (0 = drawn facing right)
// const MINIMAP_FACING_OFFSET: f32 = 0.; // TODO: decide

#[derive(Component)] pub(crate) struct CameraMarker;
#[derive(Component)] pub(crate) struct MiniCam;

#[derive(Resource)]
pub(crate) struct ZoomEnabled {
    pub(crate) enabled: bool
}

/// The world the main view and the minimap are showing
#[derive(Resource)]
pub(crate) struct ViewedWorld(pub(crate) WorldId);

/// Where the main camera looks, in bevy world units
#[derive(Clone, Copy)]
pub(crate) struct CameraView {
    center: Vec2,
    scale: f32,
}

fn spawn_cameras(mut commands: Commands) {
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

    // HUD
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

fn toggle_zoom(
    keys: Res<ButtonInput<KeyCode>>,
    mut zoom: ResMut<ZoomEnabled>,
) {
    if !keys.just_pressed(KeyCode::KeyZ) {
        return;
    }
    zoom.enabled = !zoom.enabled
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

/// Centers the backdrop on the screen, or in the part the HUD leaves free if it fits there
fn default_view(world: &PhysicsWorld) -> CameraView {
    let scale = if world.name == DEEP_SPACE_NAME { DEEP_SPACE_SCALE } else { INTERIOR_SCALE };
    let Some(backdrop) = &world.backdrop else {
        return CameraView { center: Vec2::ZERO, scale };
    };
    let mut center = meters_to_world(backdrop.center);
    if backdrop.size.x * PIXELS_PER_METER < (NATIVE.x - HUD_WIDTH) * scale {
        // The free part of the screen is centered half a HUD to the left of the camera
        center += Vec2::X * HUD_WIDTH / 2. * scale;
    }
    CameraView { center, scale }
}

/// Points the main view, the minimap and the debug draw at the viewed world.
/// The main camera's position and zoom are remembered per world.
pub(crate) fn apply_viewed_world(
    viewed: Res<ViewedWorld>,
    worlds: NonSend<PhysicsWorlds>,
    mut camera_layers: Query<&mut RenderLayers, Or<(With<CameraMarker>, With<MiniCam>)>>,
    main_camera: Single<(&mut Transform, &mut Projection), With<CameraMarker>>,
    mut gizmo_config: ResMut<GizmoConfigStore>,
    mut views: Local<HashMap<WorldId, CameraView>>,
    mut previous: Local<Option<WorldId>>,
) {
    for mut layers in &mut camera_layers {
        *layers = viewed.0.render_layers();
    }
    gizmo_config.config_mut::<DefaultGizmoConfigGroup>().0.render_layers = viewed.0.render_layers();

    let (mut transform, mut projection) = main_camera.into_inner();
    let Projection::Orthographic(ortho) = &mut *projection else {
        return;
    };
    if let Some(previous) = previous.replace(viewed.0) {
        views.insert(previous, CameraView { center: transform.translation.truncate(), scale: ortho.scale });
    }
    let view = views.get(&viewed.0).copied().unwrap_or_else(|| default_view(worlds.get(viewed.0)));
    transform.translation = view.center.extend(transform.translation.z);
    ortho.scale = view.scale;
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ViewedWorld(WorldId::DEEP_SPACE))
            .insert_resource(ZoomEnabled { enabled: false })
            .add_systems(Startup, spawn_cameras)
            .add_systems(Update, (
                // After the portal, so the view switches in the same frame the player changes world
                apply_viewed_world.run_if(resource_changed::<ViewedWorld>).after(interact::interact),
                minimap_follow_player.after(physics::sync_bodies),
                handle_zoom,
                toggle_zoom,
            ));
    }
}
