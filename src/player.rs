use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use crate::{
    AllPlayers, Controller, ControllerInput, Sandbox, camera,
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

/// What the astronaut can look like. Each is one image of the drawn art, see POSE_FILES.
#[derive(Clone, Copy)]
enum Pose {
    Idle,
    Grabbing,
    Drill,
    DrillActive,
    Emp,
    EmpActive,
    Battery,
    BatteryEmpty,
    Schematic,
    Welder,
    Tether,
    Box,
}

const POSES: usize = 12;

/// The image of each pose, in the order of Pose
const POSE_FILES: [&str; POSES] = [
    "4x/astronaut-idle.png",
    "4x/astronaut-grabbing.png",
    "4x/astronaut-drill-idle.png",
    "4x/astronaut-drill-active.png",
    "4x/astronaut-emp-idle.png",
    "4x/astronaut-emp-active.png",
    "4x/astronaut-battery-power.png",
    "4x/astronaut-battery-empty.png",
    "4x/astronaut-schematic.png",
    "4x/astronaut-welder.png",
    "4x/astronaut-tether.png",
    "4x/astronaut-box.png",
];

const fn rgb(hex: u32) -> [u8; 3] {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

/// The colors the astronaut is drawn with that each player's palette replaces, darkest first.
/// The lightest green, #9bbc0f, is the color of power, so it stays the same for everyone.
const DRAWN_COLORS: [[u8; 3]; 4] = [rgb(0x0f380f), rgb(0x306230), rgb(0x6a931e), rgb(0x8bac0f)];

/// What each player's astronaut is drawn with instead of DRAWN_COLORS, by player number: blue, red, purple, yellow.
/// The same lightness steps as the Game Boy greens, turned to another hue.
const PLAYER_PALETTES: [[[u8; 3]; 4]; MAX_PLAYERS] = [
    [rgb(0x242856), rgb(0x484e89), rgb(0x4f81db), rgb(0x529dff)],
    [rgb(0x4e1e02), rgb(0x7f4221), rgb(0xcc5c49), rgb(0xf26d64)],
    [rgb(0x451c40), rgb(0x733f6c), rgb(0xa564be), rgb(0xbd7be8)],
    [rgb(0x2c3200), rgb(0x515b10), rgb(0x948502), rgb(0xb79b04)],
];

/// How a pose that is a row of animation frames is cut up
struct SpriteSheet {
    layout: Handle<TextureAtlasLayout>,
    frames: usize,
}

#[derive(Resource)]
struct PlayerSprites {
    /// The art as drawn, by Pose
    drawn: [Handle<Image>; POSES],
    /// The art in each player's colors, by player number and Pose. Empty until recolor_player_sprites fills them in.
    players: [[Handle<Image>; POSES]; MAX_PLAYERS],
    drill_active: SpriteSheet,
    emp_active: SpriteSheet,
}

fn load_player_sprites(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    images: Res<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let mut sheet = |frame_size: UVec2, frames: u32| SpriteSheet {
        layout: layouts.add(TextureAtlasLayout::from_grid(frame_size, frames, 1, None, None)),
        frames: frames as usize,
    };
    commands.insert_resource(PlayerSprites {
        drawn: POSE_FILES.map(|path| asset_server.load(path)),
        players: std::array::from_fn(|_| std::array::from_fn(|_| images.reserve_handle())),
        drill_active: sheet(UVec2::new(52, 52), 9),
        emp_active: sheet(UVec2::new(32, 44), 3),
    });
}

/// Once the drawn art has loaded, makes a copy of it in each player's colors
fn recolor_player_sprites(sprites: Res<PlayerSprites>, mut images: ResMut<Assets<Image>>, mut done: Local<bool>) {
    if *done {
        return;
    }
    let Some(drawn) = sprites.drawn.iter().map(|image| images.get(image).cloned()).collect::<Option<Vec<Image>>>() else {
        return;
    };
    for (player, palette) in sprites.players.iter().zip(&PLAYER_PALETTES) {
        for (handle, image) in player.iter().zip(&drawn) {
            if let Err(error) = images.insert(handle, recolor(image, palette)) {
                warn!("Could not add a recolored astronaut: {error}");
            }
        }
    }
    *done = true;
}

/// A copy of an image with every pixel of a color in DRAWN_COLORS changed to the color in the same place in `palette`
fn recolor(image: &Image, palette: &[[u8; 3]; 4]) -> Image {
    let mut image = image.clone();
    // PNGs load as 8 bit RGBA
    if image.texture_descriptor.format.block_copy_size(None) != Some(4) {
        warn!("Can't recolor an astronaut image in {:?}", image.texture_descriptor.format);
        return image;
    }
    for pixel in image.data.iter_mut().flat_map(|data| data.chunks_exact_mut(4)) {
        if let Some(index) = DRAWN_COLORS.iter().position(|color| pixel[..3] == color[..]) {
            pixel[..3].copy_from_slice(&palette[index]);
        }
    }
    image
}

/// Spawns player `number` close to the player spawn point, with its minimap and aim markers. Without a controller it
/// stands still until a controller takes it over, see join_players.
fn add_player(
    commands: &mut Commands,
    asset_server: &AssetServer,
    worlds: &mut PhysicsWorlds,
    number: usize,
    sandbox: bool,
    controller: Option<Entity>,
) {
    let mut new_player = Player::new(number);
    if sandbox {
        new_player.power = PERSONAL_CAPACITY;
    }
    let Some(player) = physics::spawn_player(commands, asset_server, worlds, number, new_player) else {
        return;
    };
    if let Some(controller) = controller {
        commands.entity(player).insert(Controller(controller));
    }
    let (crosshair, help_text) = interact::spawn_aim_markers(commands, asset_server);
    let minimap = camera::spawn_minimap(commands, number);
    commands.entity(player).insert(PlayerParts { minimap, crosshair, help_text, terminal: None });
    info!("Player {} joined", number + 1);
}

/// Any button on a controller that has no player yet gives it one: the first player without a controller, or else a
/// new player close to the player spawn point
fn join_players(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    gamepads: Query<(Entity, &Gamepad)>,
    players: Query<(Entity, &Player, Option<&Controller>)>,
    sandbox: Res<Sandbox>,
) {
    // Also counts the players spawned or taken over in this frame, which the query doesn't see yet
    let mut numbers: Vec<usize> = players.iter().map(|(_, player, _)| player.number).collect();
    let mut controllers: Vec<Entity> = players.iter().filter_map(|(.., controller)| Some(controller?.0)).collect();
    let mut free: Vec<(usize, Entity)> = players.iter()
        .filter(|(.., controller)| controller.is_none())
        .map(|(entity, player, _)| (player.number, entity))
        .collect();
    free.sort();
    let mut free = free.into_iter();

    for (gamepad_entity, gamepad) in &gamepads {
        if gamepad.get_just_pressed().next().is_none() || controllers.contains(&gamepad_entity) {
            continue;
        }
        controllers.push(gamepad_entity);

        if let Some((number, player)) = free.next() {
            commands.entity(player).insert(Controller(gamepad_entity));
            info!("A controller took over player {}", number + 1);
            continue;
        }
        // The lowest number nobody has
        let Some(number) = (0..MAX_PLAYERS).find(|number| !numbers.contains(number)) else {
            continue;
        };
        add_player(&mut commands, &asset_server, &mut worlds, number, sandbox.0, Some(gamepad_entity));
        numbers.push(number);
    }
}

/// With `--all-players`, every player is there from the start, without a controller until one takes it over
fn spawn_all_players(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    sandbox: Res<Sandbox>,
    mut done: Local<bool>,
) {
    if *done {
        return;
    }
    *done = true;
    for number in 0..MAX_PLAYERS {
        add_player(&mut commands, &asset_server, &mut worlds, number, sandbox.0, None);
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
            let pose = match (player.in_hands, player.active) {
                (None, false) => Pose::Idle,
                (None, true) => Pose::Grabbing,
                (Some(Equipment::Battery), _) if player.power == 0 => Pose::BatteryEmpty,
                (Some(Equipment::Battery), _) => Pose::Battery,
                (Some(Equipment::Schematic), _) => Pose::Schematic,
                (Some(Equipment::Welder), _) => Pose::Welder,
                (Some(Equipment::Tether), _) => Pose::Tether,
                (Some(Equipment::Box), _) => Pose::Box,
                (Some(Equipment::Drill), false) => Pose::Drill,
                (Some(Equipment::Emp), false) => Pose::Emp,
                (Some(Equipment::Drill), true) => Pose::DrillActive,
                (Some(Equipment::Emp), true) => Pose::EmpActive,
            };
            let sheet = match pose {
                Pose::DrillActive => Some(&sprites.drill_active),
                Pose::EmpActive => Some(&sprites.emp_active),
                _ => None,
            };
            let image = &sprites.players[player.number][pose as usize];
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
                spawn_all_players.before(physics::sync_bodies).run_if(resource_equals(AllPlayers(true))),
                recolor_player_sprites,
                switch_equipment.run_if(resource_equals(Sandbox(true))),
                animate_players.after(switch_equipment),
            ));
    }
}
