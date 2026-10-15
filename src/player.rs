
use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use crate::{
    ControllerInput,
    physics::{self, InWorld, PhysicsWorlds, to_b2},
};

pub(crate) const ASTRONAUT_PATH: &str = "assets/astronaut.json";

// Acceleration at full stick while floating, in m/s^2
const PLAYER_THRUST: f32 = 5.;
// Angle from "right" to the direction the astronaut faces in the sprite art (0 = drawn facing right)
const PLAYER_FACING: f32 = 0.;
// Fastest the player turns towards where it aims, in rad/s
const PLAYER_TURN_SPEED: f32 = 3.;
// How fast the turn picks up and stops, in rad/s^2
const PLAYER_TURN_ACCELERATION: f32 = 8.;
// Turn speed per radian left to turn, which slows the turn down as it gets there
const PLAYER_TURN_GAIN: f32 = 4.;

// How long each frame of an animation is shown
const FRAME_SECONDS: f32 = 0.1;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Equipment {
    Drill,
    Emp,
    Battery
}

/// Its sprite is chosen by animate_player
#[derive(Component)]
#[require(Sprite)]
pub(crate) struct Player {
    pub(crate) in_hands: Option<Equipment>,
    /// What is in its hands is being used, see use_tool
    pub(crate) active: bool,
    pub(crate) power: u8,
}

/// A row of animation frames in one image
struct SpriteSheet {
    image: Handle<Image>,
    layout: Handle<TextureAtlasLayout>,
    frames: usize,
}

#[derive(Resource)]
struct PlayerSprites {
    idle: Handle<Image>,
    drill: Handle<Image>,
    emp: Handle<Image>,
    battery: Handle<Image>,
    drill_active: SpriteSheet,
    emp_active: SpriteSheet,
}

fn load_player_sprites(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let mut sheet = |path: &'static str, frame_size: UVec2, frames: u32| SpriteSheet {
        image: asset_server.load(path),
        layout: layouts.add(TextureAtlasLayout::from_grid(frame_size, frames, 1, None, None)),
        frames: frames as usize,
    };
    let drill_active = sheet("4x/astronaut-drill-active.png", UVec2::new(52, 52), 9);
    let emp_active = sheet("4x/astronaut-emp-active.png", UVec2::new(32, 44), 3);

    commands.insert_resource(PlayerSprites {
        idle: asset_server.load("4x/astronaut-idle.png"),
        drill: asset_server.load("4x/astronaut-drill-idle.png"),
        emp: asset_server.load("4x/astronaut-emp-idle.png"),
        battery: asset_server.load("4x/astronaut-battery-power.png"),
        drill_active,
        emp_active,
    });
}

/// Runs before each step, so the thrust is applied once per step
fn drive_player(
    worlds: NonSend<PhysicsWorlds>,
    player: Single<(Entity, &InWorld), With<Player>>,
    controller_input: Res<ControllerInput>,
    time: Res<Time>,
) {
    let (entity, in_world) = *player;
    let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
        return;
    };
    let mut body = body.borrow_mut();

    let force = controller_input.movement * body.get_mass() * PLAYER_THRUST;
    body.apply_force_to_center(to_b2(force), true);

    // Turns to face where the player aims, and stops turning when it lets go of the stick
    let mut wanted_turn = 0.;
    if controller_input.aim != Vec2::ZERO {
        let wanted_angle = controller_input.aim.to_angle() - PLAYER_FACING;
        // The shortest way round, between -PI and PI
        let left_to_turn = (wanted_angle - body.get_angle() + PI).rem_euclid(TAU) - PI;
        wanted_turn = (left_to_turn * PLAYER_TURN_GAIN).clamp(-PLAYER_TURN_SPEED, PLAYER_TURN_SPEED);
    }
    let turn = body.get_angular_velocity();
    let max_change = PLAYER_TURN_ACCELERATION * time.delta_secs();
    body.set_angular_velocity(turn + (wanted_turn - turn).clamp(-max_change, max_change));
}

fn toggle_equipment(keys: Res<ButtonInput<KeyCode>>, mut player: Single<&mut Player>) {
    if !keys.just_pressed(KeyCode::KeyE) {
        return;
    }
    player.in_hands = match player.in_hands {
        None => Some(Equipment::Drill),
        Some(Equipment::Drill) => Some(Equipment::Emp),
        Some(Equipment::Emp) => Some(Equipment::Battery),
        Some(Equipment::Battery) => None,
    };
    player.active = false;
}

/// Shows what is in the player's hands, animated while it is in use
fn animate_player(
    time: Res<Time>,
    sprites: Res<PlayerSprites>,
    player: Single<(&mut Player, &mut Sprite)>,
    mut frame_seconds: Local<f32>,
) {
    let (mut player, mut sprite) = player.into_inner();

    // Steps the animation, if one is playing
    if let Some(atlas) = &mut sprite.texture_atlas {
        *frame_seconds += time.delta_secs();
        if *frame_seconds >= FRAME_SECONDS {
            *frame_seconds -= FRAME_SECONDS;
            let emp = player.in_hands == Some(Equipment::Emp);
            let frames = if emp { sprites.emp_active.frames } else { sprites.drill_active.frames };
            if atlas.index + 1 < frames {
                atlas.index += 1;
            } else if emp {
                // The EMP goes off once, the drill keeps going
                player.active = false;
            } else {
                atlas.index = 0;
            }
        }
    }

    // True when the player is spawned and whenever it was changed, also by the lines above
    if player.is_changed() {
        let (image, sheet) = match (player.in_hands, player.active) {
            (None, _) => (&sprites.idle, None),
            (Some(Equipment::Battery), _) => (&sprites.battery, None),
            (Some(Equipment::Drill), false) => (&sprites.drill, None),
            (Some(Equipment::Emp), false) => (&sprites.emp, None),
            (Some(Equipment::Drill), true) => (&sprites.drill_active.image, Some(&sprites.drill_active)),
            (Some(Equipment::Emp), true) => (&sprites.emp_active.image, Some(&sprites.emp_active)),            
        };
        sprite.image = image.clone();
        sprite.texture_atlas = sheet.map(|sheet| TextureAtlas { layout: sheet.layout.clone(), index: 0 });
        *frame_seconds = 0.;
    }
}

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_player_sprites)
            .add_systems(FixedUpdate, drive_player.before(physics::step_physics))
            .add_systems(Update, (
                toggle_equipment,
                animate_player.after(toggle_equipment),
            ));
    }
}
