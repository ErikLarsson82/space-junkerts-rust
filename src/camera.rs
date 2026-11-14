use bevy::{camera::{ScalingMode, Viewport, visibility::RenderLayers}, prelude::*};

use crate::{
    nicknames::Nickname,
    ControllerInput, HUD_WIDTH, NATIVE, Sandbox,
    interact::Interactable,
    physics::{self, InWorld, PIXELS_PER_METER, PhysicsWorld, PhysicsWorlds, WorldId, meters_to_world},
    player::PlayerParts,
    terminal::TerminalScreen,
};

const ZOOM_SPEED: f32 = 1.4;
const ZOOM_MIN: f32 = 0.01;
const ZOOM_MAX: f32 = 8.;

// Zoom of the main view when it is switched to a world
const DEEP_SPACE_SCALE: f32 = 1.;
const INTERIOR_SCALE: f32 = 0.75;

// The minimaps are stacked down the HUD, one slot per player, in physical pixels. The slots in the HUD art are
// MINIMAP_STEP apart, with their insides 340 px tall, so each minimap leaves a 4 px margin inside its frame.
const MINIMAP_POSITION: UVec2 = UVec2::new(1936, 16);
pub(crate) const MINIMAP_SIZE: UVec2 = UVec2::new(608, 332);
const MINIMAP_STEP: u32 = 360;

// The zoom levels of a minimap, as the scale of its camera, from the closest. West switches to the next one.
const MINIMAP_SCALES: [f32; 3] = [0.5, 1., 2.];

// Angle from "right" to the direction the astronaut faces in the sprite art (0 = drawn facing right)
// const MINIMAP_FACING_OFFSET: f32 = 0.; // TODO: decide

/// The main view, which shows the world in MainView
#[derive(Component)] pub(crate) struct CameraMarker;
/// A player's minimap, which shows the world the player is in. See PlayerParts.
#[derive(Component)] pub(crate) struct MiniCam {
    /// The index in MINIMAP_SCALES of its zoom level
    zoom_level: usize,
}

#[derive(Resource)]
pub(crate) struct ZoomEnabled {
    pub(crate) enabled: bool
}

/// The world the main view shows. It is picked in a terminal's Camera menu, and in sandbox mode Select on any
/// controller also cycles through deep space and the modules in it.
#[derive(Resource)]
pub(crate) struct MainView(pub(crate) WorldId);

/// Where a camera looks, in bevy world units
#[derive(Clone, Copy)]
struct CameraView {
    center: Vec2,
    scale: f32,
}

fn spawn_cameras(mut commands: Commands) {
    // Pointed at its world by update_main_view
    commands.spawn((
        Camera2d,
        Camera { order: 0, ..default() },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical { viewport_height: 1440. },
            ..OrthographicProjection::default_2d()
        }),
        WorldId::DEEP_SPACE.render_layers(),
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
}

/// The minimap of player `number`, in its slot in the HUD. It is pointed at the player by minimap_follow_player.
pub(crate) fn spawn_minimap(commands: &mut Commands, number: usize) -> Entity {
    commands.spawn((
        Camera2d,
        Camera {
            // Drawn after the main view and the HUD
            order: 2 + number as isize,
            viewport: Some(minimap_viewport(number)),
            clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.1, 0.15)),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scale: MINIMAP_SCALES[0],
            ..OrthographicProjection::default_2d()
        }),
        WorldId::DEEP_SPACE.render_layers(),
        MiniCam { zoom_level: 0 },
    )).id()
}

fn minimap_viewport(number: usize) -> Viewport {
    Viewport {
        physical_position: MINIMAP_POSITION + UVec2::Y * MINIMAP_STEP * number as u32,
        physical_size: MINIMAP_SIZE,
        ..default()
    }
}

/// The right stick of any player zooms the main view, while zoom is turned on in the debug menu, see debug_menu.rs
fn handle_zoom(
    mut projection: Single<&mut Projection, With<CameraMarker>>,
    players: Query<&ControllerInput>,
    time: Res<Time>,
) {
    let zoom: f32 = players.iter().map(|controller_input| controller_input.zoom).sum();
    if let Projection::Orthographic(ortho) = &mut **projection {
        // stick up = zoom in (smaller scale)
        let factor = (-zoom * ZOOM_SPEED * time.delta_secs()).exp();
        let scale = (ortho.scale * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        ortho.scale = scale;
    }
}

/// West switches a player's minimap to its next zoom level, and from the farthest back to the closest
fn zoom_minimaps(
    players: Query<(&ControllerInput, &PlayerParts)>,
    mut minimaps: Query<(&mut MiniCam, &mut Projection)>,
) {
    for (controller_input, parts) in &players {
        if !controller_input.minimap_zoom {
            continue;
        }
        let Ok((mut minimap, mut projection)) = minimaps.get_mut(parts.minimap) else {
            continue;
        };
        minimap.zoom_level = (minimap.zoom_level + 1) % MINIMAP_SCALES.len();
        if let Projection::Orthographic(ortho) = &mut *projection {
            ortho.scale = MINIMAP_SCALES[minimap.zoom_level];
        }
    }
}

/// Each minimap shows its player, in the world the player is in. While the player pilots a ship it shows the ship
/// instead, in deep space, as the terminal screen over the minimap is hidden then, see terminal.rs.
fn minimap_follow_player(
    players: Query<(&Transform, &InWorld, &PlayerParts, &TerminalScreen), Without<MiniCam>>,
    ships: Query<(&Transform, &InWorld), Without<MiniCam>>,
    mut minimaps: Query<(&mut Transform, &mut RenderLayers), With<MiniCam>>,
) {
    for (player, in_world, parts, screen) in &players {
        let Ok((mut minimap, mut layers)) = minimaps.get_mut(parts.minimap) else {
            continue;
        };
        let (followed, in_world) = screen.piloted()
            .and_then(|ship| ships.get(ship).ok())
            .unwrap_or((player, in_world));
        minimap.translation.x = followed.translation.x;
        minimap.translation.y = followed.translation.y;
        layers.set_if_neq(in_world.0.render_layers());
        // Rotating the camera with the player cancels the player's rotation on the minimap
        //minimap.rotation = player.rotation * Quat::from_rotation_z(MINIMAP_FACING_OFFSET); // TODO: decide
    }
}

/// Gizmos are drawn on the layers of every world, so every camera shows them. Each world is in its own
/// place, see WorldId::origin, so a camera only ever sees the gizmos of the world it looks at.
fn show_gizmos_in_every_world(worlds: NonSend<PhysicsWorlds>, mut gizmo_config: ResMut<GizmoConfigStore>) {
    let layers = worlds.worlds.keys().fold(RenderLayers::none(), |layers, id| layers.union(&id.render_layers()));
    let (config, _) = gizmo_config.config_mut::<DefaultGizmoConfigGroup>();
    if config.render_layers != layers {
        config.render_layers = layers;
    }
}

/// In sandbox mode, Select on any controller switches the main view to the next world: deep space, then the modules
/// in the order they were made, derelicts too. When the module of the world it shows is destroyed, it goes back to
/// deep space.
fn update_main_view(
    gamepads: Query<&Gamepad>,
    interactables: Query<&Interactable>,
    worlds: NonSend<PhysicsWorlds>,
    mut main_view: ResMut<MainView>,
    camera: Single<(&mut Transform, &mut Projection, &mut RenderLayers), With<CameraMarker>>,
    sandbox: Res<Sandbox>,
) {
    let options = view_options(interactables.iter());

    let next = if sandbox.0 && gamepads.iter().any(|gamepad| gamepad.just_pressed(GamepadButton::Select)) {
        let index = options.iter().position(|id| *id == main_view.0).map_or(0, |index| (index + 1) % options.len());
        options[index]
    } else if !options.contains(&main_view.0) {
        WorldId::DEEP_SPACE
    } else {
        main_view.0
    };
    // Only written when it differs, since writing marks it as changed
    if main_view.0 != next {
        main_view.0 = next;
    }

    // True when the game starts too, since the resource was just added
    if !main_view.is_changed() {
        return;
    }
    let view = default_view(main_view.0, worlds.get(main_view.0));
    let (mut transform, mut projection, mut layers) = camera.into_inner();
    transform.translation = view.center.extend(transform.translation.z);
    if let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scale = view.scale;
    }
    *layers = main_view.0.render_layers();
}

/// The worlds the main view can show: deep space, then the modules in the order they were made.
/// A module can be viewed for as long as the portal that leads into it from deep space is there.
pub(crate) fn view_options<'a>(interactables: impl Iterator<Item = &'a Interactable>) -> Vec<WorldId> {
    let mut options: Vec<WorldId> = interactables
        .filter_map(Interactable::leads_to)
        .filter(|id| *id != WorldId::DEEP_SPACE)
        .collect();
    options.push(WorldId::DEEP_SPACE);
    options.sort();
    options.dedup();
    options
}

/// A name for each of `options`, by `role` for a world inside a module that has one, as in "Silo", or else from the
/// RUBE file of its world: "cargo-module-layout" is "Cargo module".
/// A world inside a module with a nickname has it after its name, as in Cargo module "Agnes", see `nickname`.
/// Where several others have the same name they are numbered in order, "Cargo module #1" and "Cargo module #2".
pub(crate) fn view_names(
    options: &[WorldId],
    worlds: &PhysicsWorlds,
    role: impl Fn(WorldId) -> Option<&'static str>,
    nickname: impl Fn(WorldId) -> Option<&'static str>,
) -> Vec<String> {
    let names: Vec<String> = options.iter()
        .map(|id| {
            let name = match role(*id) {
                Some(role) => role.to_owned(),
                None => worlds.get(*id).name.trim_end_matches("-layout").replace('-', " "),
            };
            let mut letters = name.chars();
            letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
        })
        .collect();
    // The ones without a nickname are numbered among themselves
    let unnamed: Vec<Option<&String>> = options.iter().zip(&names).map(|(id, name)| nickname(*id).is_none().then_some(name)).collect();
    options.iter().zip(&names).enumerate()
        .map(|(index, (id, name))| {
            if let Some(nickname) = nickname(*id) {
                return Nickname(nickname).after(name);
            }
            if unnamed.iter().filter(|other| **other == Some(name)).count() == 1 {
                return name.clone();
            }
            let number = unnamed[..=index].iter().filter(|other| **other == Some(name)).count();
            format!("{name} #{number}")
        })
        .collect()
}

/// Centers the backdrop of the world `id` on the screen, or in the part the HUD leaves free if it fits there
fn default_view(id: WorldId, world: &PhysicsWorld) -> CameraView {
    let scale = if id == WorldId::DEEP_SPACE { DEEP_SPACE_SCALE } else { INTERIOR_SCALE };
    let Some(backdrop) = &world.backdrop else {
        return CameraView { center: id.origin(), scale };
    };
    let mut center = meters_to_world(id, backdrop.center);
    if backdrop.size.x * PIXELS_PER_METER < (NATIVE.x - HUD_WIDTH) * scale {
        // The free part of the screen is centered half a HUD to the left of the camera
        center += Vec2::X * HUD_WIDTH / 2. * scale;
    }
    CameraView { center, scale }
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ZoomEnabled { enabled: false })
            .insert_resource(MainView(WorldId::DEEP_SPACE))
            .add_systems(Startup, spawn_cameras)
            .add_systems(Update, (
                minimap_follow_player.after(physics::sync_bodies),
                // Before zooming, so a zoom in the frame it switches is kept
                update_main_view.before(handle_zoom),
                handle_zoom,
                zoom_minimaps,
                show_gizmos_in_every_world,
            ));
    }
}
