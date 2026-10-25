use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use crate::{
    Controller, ControllerInput, Sandbox, camera,
    interact::{self, Focus},
    physics::{self, InWorld, PhysicsWorlds, to_b2},
    terminal::TerminalScreen,
    inventory::InventoryScreen,
    storage::{ASTRONAUT_CAPACITY, RawStorage},
    tools::{DrillProgress, ToolEffects, WeldProgress},
};

pub(crate) const ASTRONAUT_PATH: &str = "assets/astronaut.json";

/// One per controller, and one minimap slot each in the HUD
pub(crate) const MAX_PLAYERS: usize = 4;

/// The battery an astronaut carries is full at this charge
pub(crate) const PERSONAL_CAPACITY: u8 = 100;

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
    Battery,
    /// Placed as a construction site, see construction.rs
    Schematic,
    /// Joins two bodies where they meet, see tools.rs
    Welder,
    /// Ties two bodies together with a rope, see tools.rs
    Tether,
    /// Pulls raw materials in and stores them, see tools.rs
    Box,
}

/// Its sprite is chosen by animate_player. Everything else a player needs comes along with it.
#[derive(Component)]
#[require(Sprite, ControllerInput, Focus, TerminalScreen, InventoryScreen, ToolEffects, DrillProgress, WeldProgress,
    RawStorage = RawStorage::new(ASTRONAUT_CAPACITY))]
pub(crate) struct Player {
    /// 0 to MAX_PLAYERS - 1, in the order the players joined. Picks its minimap slot.
    pub(crate) number: usize,
    pub(crate) in_hands: Option<Equipment>,
    /// What is in its hands is being used, see use_tool
    pub(crate) active: bool,
    pub(crate) power: u8,
    /// How long the current animation frame has been shown
    frame_seconds: f32,
}

impl Player {
    fn new(number: usize) -> Self {
        // Equipment is picked up from the cargo spots, see inventory.rs
        Self { number, in_hands: None, active: false, power: 0, frame_seconds: 0. }
    }
}

/// The entities that belong to a player
#[derive(Component)]
pub(crate) struct PlayerParts {
    pub(crate) minimap: Entity,
    pub(crate) crosshair: Entity,
    pub(crate) help_text: Entity,
    /// Spawned the first time the player opens a terminal, see show_terminal
    pub(crate) terminal: Option<Entity>,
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
    grabbing: Handle<Image>,
    drill: Handle<Image>,
    emp: Handle<Image>,
    battery: Handle<Image>,
    battery_empty: Handle<Image>,
    schematic: Handle<Image>,
    welder: Handle<Image>,
    tether: Handle<Image>,
    material_box: Handle<Image>,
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
        grabbing: asset_server.load("4x/astronaut-grabbing.png"),
        drill: asset_server.load("4x/astronaut-drill-idle.png"),
        emp: asset_server.load("4x/astronaut-emp-idle.png"),
        battery: asset_server.load("4x/astronaut-battery-power.png"),
        battery_empty: asset_server.load("4x/astronaut-battery-empty.png"),
        schematic: asset_server.load("4x/astronaut-schematic.png"),
        welder: asset_server.load("4x/astronaut-welder.png"),
        tether: asset_server.load("4x/astronaut-tether.png"),
        material_box: asset_server.load("4x/astronaut-box.png"),
        drill_active,
        emp_active,
    });
}

/// Any button on a controller that has no player yet spawns a player for it, close to the player spawn point
fn join_players(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    gamepads: Query<(Entity, &Gamepad)>,
    players: Query<(&Player, &Controller)>,
    sandbox: Res<Sandbox>,
) {
    // Also counts the players spawned in this frame, which the query doesn't see yet
    let mut numbers: Vec<usize> = players.iter().map(|(player, _)| player.number).collect();
    let mut controllers: Vec<Entity> = players.iter().map(|(_, controller)| controller.0).collect();

    for (gamepad_entity, gamepad) in &gamepads {
        if gamepad.get_just_pressed().next().is_none() || controllers.contains(&gamepad_entity) {
            continue;
        }
        // The lowest number nobody has
        let Some(number) = (0..MAX_PLAYERS).find(|number| !numbers.contains(number)) else {
            continue;
        };

        let mut new_player = Player::new(number);
        if sandbox.0 {
            new_player.power = PERSONAL_CAPACITY;
        }
        let bundle = (new_player, Controller(gamepad_entity));
        let Some(player) = physics::spawn_player(&mut commands, &asset_server, &mut worlds, number, bundle) else {
            continue;
        };
        let (crosshair, help_text) = interact::spawn_aim_markers(&mut commands, &asset_server);
        let minimap = camera::spawn_minimap(&mut commands, number);
        commands.entity(player).insert(PlayerParts { minimap, crosshair, help_text, terminal: None });

        info!("Player {} joined", number + 1);
        numbers.push(number);
        controllers.push(gamepad_entity);
    }
}

/// Runs before each step, so the thrust is applied once per step
fn drive_players(
    worlds: NonSend<PhysicsWorlds>,
    players: Query<(Entity, &InWorld, &ControllerInput), With<Player>>,
    time: Res<Time>,
) {
    for (entity, in_world, controller_input) in &players {
        let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
            continue;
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
}

/// In sandbox mode, North (Y / triangle) switches to the next thing to have in the hands. Otherwise equipment is
/// picked up from the cargo spots.
fn switch_equipment(mut players: Query<(&mut Player, &ControllerInput)>) {
    for (mut player, controller_input) in &mut players {
        if !controller_input.switch_equipment {
            continue;
        }
        player.in_hands = match player.in_hands {
            None => Some(Equipment::Drill),
            Some(Equipment::Drill) => Some(Equipment::Emp),
            Some(Equipment::Emp) => Some(Equipment::Battery),
            Some(Equipment::Battery) => Some(Equipment::Schematic),
            Some(Equipment::Schematic) => Some(Equipment::Welder),
            Some(Equipment::Welder) => Some(Equipment::Tether),
            Some(Equipment::Tether) => Some(Equipment::Box),
            Some(Equipment::Box) => None,
        };
        player.active = false;
    }
}

/// Shows what is in each player's hands, animated while it is in use
fn animate_players(time: Res<Time>, sprites: Res<PlayerSprites>, mut players: Query<(&mut Player, &mut Sprite)>) {
    for (mut player, mut sprite) in &mut players {
        // Steps the animation, if one is playing
        if let Some(atlas) = &mut sprite.texture_atlas {
            player.frame_seconds += time.delta_secs();
            if player.frame_seconds >= FRAME_SECONDS {
                player.frame_seconds -= FRAME_SECONDS;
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

        // True when the player is spawned and whenever it was changed, also by the lines above.
        // The frame time above changes it every frame while animating, so the sprite is only swapped when it differs.
        if player.is_changed() {
            let (image, sheet) = match (player.in_hands, player.active) {
                (None, false) => (&sprites.idle, None),
                (None, true) => (&sprites.grabbing, None),
                (Some(Equipment::Battery), _) if player.power == 0 => (&sprites.battery_empty, None),
                (Some(Equipment::Battery), _) => (&sprites.battery, None),
                (Some(Equipment::Schematic), _) => (&sprites.schematic, None),
                (Some(Equipment::Welder), _) => (&sprites.welder, None),
                (Some(Equipment::Tether), _) => (&sprites.tether, None),
                (Some(Equipment::Box), _) => (&sprites.material_box, None),
                (Some(Equipment::Drill), false) => (&sprites.drill, None),
                (Some(Equipment::Emp), false) => (&sprites.emp, None),
                (Some(Equipment::Drill), true) => (&sprites.drill_active.image, Some(&sprites.drill_active)),
                (Some(Equipment::Emp), true) => (&sprites.emp_active.image, Some(&sprites.emp_active)),
            };
            if sprite.image != *image {
                sprite.image = image.clone();
                sprite.texture_atlas = sheet.map(|sheet| TextureAtlas { layout: sheet.layout.clone(), index: 0 });
                player.frame_seconds = 0.;
            }
        }
    }
}

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_player_sprites)
            .add_systems(FixedUpdate, drive_players.before(physics::step_physics))
            .add_systems(Update, (
                // Before the sync, so a new player is drawn where its body is from its first frame
                join_players.before(physics::sync_bodies),
                switch_equipment.run_if(resource_equals(Sandbox(true))),
                animate_players.after(switch_equipment),
            ));
    }
}
