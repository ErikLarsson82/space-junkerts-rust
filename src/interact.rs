//! Aiming with the right stick, and interacting with what the crosshair is on

use std::collections::HashSet;

use bevy::{camera::visibility::RenderLayers, prelude::*};
use box2d_rs::b2_math::B2vec2;

use crate::{
    ControllerInput,
    battery_indicator,
    physics::{
        self, ART_PIXELS_PER_METER, InWorld, InteractableDef, PIXELS_PER_METER, PhysicsDebug, PhysicsWorlds, WorldId, to_b2,
        world_to_meters,
    },
    player::{ASTRONAUT_PATH, Equipment, Player, PlayerParts},
    inventory::{CargoInventory, InventoryScreen},
    power::Powered,
    stun::{self, Stunned},
    terminal::{Handcrank, TerminalScreen},
};

const CROSSHAIR_SPRITE: &str = "4x/crosshair.png";

// While aiming, every interactable this close to the player lights up, in meters
const SCAN_RADIUS: f32 = 1.5;
// How far from the player the crosshair is, in meters
const CROSSHAIR_DISTANCE: f32 = 0.6;
// An interactable the crosshair is this close to can be interacted with, in meters. Half the crosshair art.
const CROSSHAIR_RADIUS: f32 = 0.15;
// How far above the interactable the help text is, in meters
const HELP_TEXT_GAP: f32 = 0.4;

// How long each frame of an animation is shown
const FRAME_SECONDS: f32 = 0.1;

// A lit up interactable flashes in this color, and its brackets pulse out once every this many seconds
const GLOW_COLOR: Color = Color::srgb(1., 0.8, 0.2);
const GLOW_SECONDS: f32 = 1.2;
// One pixel of the 1x art, which the brackets are drawn in
const PIXEL: f32 = PIXELS_PER_METER / ART_PIXELS_PER_METER;
// How long each arm of a bracket is, past its corner, in pixels of the 1x art
const BRACKET_ARM: f32 = 2.;
// How far out the brackets of an interactable that isn't focused pulse, in pixels of the 1x art
const BRACKET_PULSE: f32 = 3.;

/// What happens when the player interacts with something
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    /// Travel to this world
    Portal(WorldId),
    Cargo,
    /// With its charge
    Battery(i32),
    Terminal,
    /// Empties what the player carries into the construction site it is on, see construction.rs
    Deposit,
    /// Wakes the stunned astronaut it is on, see stun.rs
    Revive,
}

/// A player interacted with the deposit of a construction site
#[derive(Message)]
pub(crate) struct DepositRequested {
    pub(crate) player: Entity,
    /// The construction site the deposit is on
    pub(crate) site: Entity,
}

impl Action {
    /// The art of an interactable in the world `id`. None for one that is drawn by what it is on.
    fn sprite(self, id: WorldId) -> Option<&'static str> {
        match self {
            // A hatch is seen from the outside in deep space
            Action::Portal(_) if id == WorldId::DEEP_SPACE => Some("4x/hatch-exterior.png"),
            Action::Portal(_) => Some("4x/hatch-interior.png"),
            Action::Cargo => Some("4x/cargo-interior.png"),
            // Its frame shows its charge, see battery_indicator.rs
            Action::Battery(_) => Some(battery_indicator::ART),
            Action::Terminal => Some("4x/terminal.png"),
            // The construction site is the art, and the astronaut
            Action::Deposit | Action::Revive => None,
        }
    }

    /// The size of a frame and the number of frames in a row, for art that is an animation
    fn sprite_sheet(self) -> Option<(UVec2, u32)> {
        match self {
            Action::Terminal => Some((UVec2::new(20, 24), 15)),
            Action::Battery(_) => Some((battery_indicator::FRAME, battery_indicator::FRAMES)),
            _ => None,
        }
    }
}

/// An on-board battery is full at this charge, 5 times the battery an astronaut carries
pub(crate) const ON_BOARD_CAPACITY: u32 = 500;

/// The charge of an on-board battery. Its RUBE file gives what it starts at, in percent of ON_BOARD_CAPACITY.
#[derive(Component)]
pub(crate) struct BatteryCharge(pub(crate) u32);

/// Plays the frames of a sprite's sheet over and over
#[derive(Component)]
struct Animation {
    frames: usize,
    timer: Timer,
}

/// What the help text shows for each kind of interactable
#[derive(Resource)]
struct HelpTextSprites {
    enter: Handle<Image>,
    cargo: Handle<Image>,
    battery: Handle<Image>,
    terminal: Handle<Image>,
    deposit: Handle<Image>,
    revive: Handle<Image>,
}

impl HelpTextSprites {
    /// None for an action that has no help text art yet
    fn of(&self, action: Action) -> Option<&Handle<Image>> {
        match action {
            Action::Portal(_) => Some(&self.enter),
            Action::Cargo => Some(&self.cargo),
            Action::Battery(_) => Some(&self.battery),
            Action::Terminal => Some(&self.terminal),
            Action::Deposit => Some(&self.deposit),
            Action::Revive => Some(&self.revive),
        }
    }
}

/// The brackets round a lit up interactable: two bars for each corner, children of it
#[derive(Component)]
struct Brackets([Entity; 8]);

/// A bar of a bracket, along x when `horizontal`, at the corner `corner` points to, as signs of x and y
#[derive(Component)]
struct BracketBar {
    corner: Vec2,
    horizontal: bool,
}

impl BracketBar {
    /// Where it is, from the middle of the interactable, with the corner `corner` pixels out both ways
    fn translation(&self, corner: f32) -> Vec3 {
        let center = if self.horizontal {
            Vec2::new(corner - BRACKET_ARM / 2., corner)
        } else {
            Vec2::new(corner, corner - (BRACKET_ARM + 1.) / 2.)
        };
        // In front of the interactable's art
        (center * self.corner * PIXEL).extend(0.1)
    }
}

/// Something in a world the player can interact with
#[derive(Component)]
pub(crate) struct Interactable {
    action: Action,
    /// In meters
    radius: f32,
    /// A player is aiming and close enough to see that this can be interacted with
    lit: bool,
}

impl Interactable {
    /// The world a portal leads to
    pub(crate) fn leads_to(&self) -> Option<WorldId> {
        match self.action {
            Action::Portal(to) => Some(to),
            _ => None,
        }
    }
}

/// A player's crosshair, see PlayerParts
#[derive(Component)]
struct Crosshair;

/// The help text over what a player's crosshair is on, see PlayerParts
#[derive(Component)]
struct HelpText;

/// The interactable a player's crosshair is on, which is what its interact button acts on
#[derive(Component, Default)]
pub(crate) struct Focus(Option<Entity>);

/// The crosshair and the help text of a new player, hidden until it aims
pub(crate) fn spawn_aim_markers(commands: &mut Commands, asset_server: &AssetServer) -> (Entity, Entity) {
    let crosshair = commands.spawn((
        Sprite::from_image(asset_server.load(CROSSHAIR_SPRITE)),
        Transform::from_xyz(0., 0., 3.),
        Visibility::Hidden,
        RenderLayers::layer(0),
        Crosshair,
    )).id();
    let help_text = commands.spawn((
        Sprite::default(),
        Transform::from_xyz(0., 0., 3.),
        Visibility::Hidden,
        RenderLayers::layer(0),
        HelpText,
    )).id();
    (crosshair, help_text)
}

fn load_help_texts(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(HelpTextSprites {
        enter: asset_server.load("4x/help-text/help-text-enter.png"),
        cargo: asset_server.load("4x/help-text/help-text-cargo.png"),
        battery: asset_server.load("4x/help-text/help-text-battery.png"),
        terminal: asset_server.load("4x/help-text/help-text-terminal.png"),
        deposit: asset_server.load("4x/help-text/help-text-deposit.png"),
        revive: asset_server.load("4x/help-text/help-text-revive.png"),
    });
}

/// Spawns the entity of an interactable in the world `id`
pub(crate) fn spawn_interactable(
    commands: &mut Commands,
    asset_server: &AssetServer,
    id: WorldId,
    translation: Vec3,
    def: &InteractableDef,
) -> Entity {
    let entity = commands.spawn((
        Interactable { action: def.action, radius: def.radius, lit: false },
        Transform::from_translation(translation),
        Visibility::default(),
        InWorld(id),
        id.render_layers(),
    )).id();
    let Some(sprite) = def.action.sprite(id) else {
        return entity;
    };
    commands.entity(entity).insert(Sprite::from_image(asset_server.load(sprite)));

    if def.action == Action::Cargo {
        commands.entity(entity).insert(CargoInventory::default());
    }
    if let Action::Battery(charge) = def.action {
        commands.entity(entity).insert(BatteryCharge(charge.clamp(0, 100) as u32 * ON_BOARD_CAPACITY / 100));
    }
    if let Some((frame_size, frames)) = def.action.sprite_sheet() {
        let layout = asset_server.add(TextureAtlasLayout::from_grid(frame_size, frames, 1, None, None));
        commands.entity(entity).insert(Sprite::from_atlas_image(asset_server.load(sprite), TextureAtlas { layout, index: 0 }));
        // A battery's frame is picked by its charge instead
        if !matches!(def.action, Action::Battery(_)) {
            commands.entity(entity).insert(
                Animation { frames: frames as usize, timer: Timer::from_seconds(FRAME_SECONDS, TimerMode::Repeating) },
            );
        }
    }
    entity
}

fn animate_sprites(time: Res<Time>, mut sprites: Query<(&mut Sprite, &mut Animation)>) {
    for (mut sprite, mut animation) in &mut sprites {
        if animation.timer.tick(time.delta()).just_finished()
            && let Some(atlas) = &mut sprite.texture_atlas
        {
            atlas.index = (atlas.index + 1) % animation.frames;
        }
    }
}

fn shown(show: bool) -> Visibility {
    if show { Visibility::Inherited } else { Visibility::Hidden }
}

/// Puts each player's crosshair next to it, in the direction of its right stick
fn aim_crosshairs(
    players: Query<(&Player, &Transform, &InWorld, &ControllerInput, &PlayerParts), Without<Crosshair>>,
    mut crosshairs: Query<(&mut Transform, &mut Visibility, &mut RenderLayers), With<Crosshair>>,
) {
    for (player, player_transform, in_world, controller_input, parts) in &players {
        let Ok((mut transform, mut visibility, mut layers)) = crosshairs.get_mut(parts.crosshair) else {
            continue;
        };
        // No crosshair while grabbing with empty hands, or while welding, where the weld piece is in its place. That
        // also means nothing is focused to interact with. The right stick still turns the astronaut, see drive_players.
        let grabbing = player.in_hands.is_none() && player.active;
        let welding = player.in_hands == Some(Equipment::Welder) && controller_input.use_held;
        let aiming = controller_input.aim != Vec2::ZERO && !grabbing && !welding;
        visibility.set_if_neq(shown(aiming));
        if aiming {
            let offset = controller_input.aim.normalize() * CROSSHAIR_DISTANCE * PIXELS_PER_METER;
            transform.translation = (player_transform.translation.truncate() + offset).extend(transform.translation.z);
            layers.set_if_neq(in_world.0.render_layers());
        }
    }
}

/// While a player aims, lights up the interactables around it and focuses the one its crosshair is on
fn scan_interactables(
    mut players: Query<(&Transform, &InWorld, &PlayerParts, &mut Focus), With<Player>>,
    crosshairs: Query<(&Transform, &Visibility), (With<Crosshair>, Without<Player>)>,
    mut interactables: Query<(Entity, &mut Interactable, &InWorld, &GlobalTransform)>,
    mut help_texts: Query<(&mut Transform, &mut Visibility, &mut RenderLayers, &mut Sprite), (With<HelpText>, Without<Crosshair>, Without<Player>)>,
    help_text_sprites: Res<HelpTextSprites>,
) {
    // Lit up by any of the players
    let mut lit = HashSet::new();

    for (player_transform, in_world, parts, mut focus) in &mut players {
        let Ok((crosshair_transform, crosshair_visibility)) = crosshairs.get(parts.crosshair) else {
            continue;
        };
        let aiming = *crosshair_visibility != Visibility::Hidden;
        let player_position = player_transform.translation.truncate();
        let crosshair_position = crosshair_transform.translation.truncate();

        // The closest one to the crosshair, with its distance
        let mut closest: Option<(f32, Entity)> = None;
        for (entity, interactable, interactable_world, transform) in &interactables {
            if !aiming || interactable_world.0 != in_world.0 {
                continue;
            }
            let position = transform.translation().truncate();
            let radius = interactable.radius * PIXELS_PER_METER;

            if position.distance(player_position) < SCAN_RADIUS * PIXELS_PER_METER + radius {
                lit.insert(entity);
            }
            let distance = position.distance(crosshair_position);
            let closer = closest.is_none_or(|(closest_distance, _)| distance < closest_distance);
            if distance < CROSSHAIR_RADIUS * PIXELS_PER_METER + radius && closer {
                closest = Some((distance, entity));
            }
        }

        focus.0 = closest.map(|(_, entity)| entity);
        let focused = focus.0.and_then(|entity| interactables.get(entity).ok());

        let Ok((mut transform, mut visibility, mut layers, mut sprite)) = help_texts.get_mut(parts.help_text) else {
            continue;
        };
        let image = focused.and_then(|(_, interactable, ..)| help_text_sprites.of(interactable.action));
        visibility.set_if_neq(shown(image.is_some()));
        if let (Some((_, interactable, _, interactable_transform)), Some(image)) = (focused, image) {
            let radius = interactable.radius * PIXELS_PER_METER;
            let above = interactable_transform.translation().truncate() + Vec2::Y * (radius + HELP_TEXT_GAP * PIXELS_PER_METER);
            transform.translation = above.extend(transform.translation.z);
            layers.set_if_neq(in_world.0.render_layers());
            if sprite.image != *image {
                sprite.image = image.clone();
            }
        }
    }

    for (entity, mut interactable, ..) in &mut interactables {
        let is_lit = lit.contains(&entity);
        if interactable.lit != is_lit {
            interactable.lit = is_lit;
        }
    }
}

/// Lit up interactables flash, and get pixel brackets at the corners round them, which pulse out and fade. The
/// focused one stays bright, with its brackets steady and tight round it.
fn glow_interactables(
    mut commands: Commands,
    time: Res<Time>,
    focuses: Query<&Focus>,
    // An interactable without art of its own only gets the brackets
    mut interactables: Query<(Entity, &Interactable, &InWorld, Option<&mut Sprite>, Option<&Brackets>)>,
    mut bars: Query<(&BracketBar, &mut Transform, &mut Sprite), Without<Interactable>>,
) {
    // Goes from 0 to 1 over and over
    let pulse = (time.elapsed_secs() / GLOW_SECONDS).fract();

    for (entity, interactable, in_world, mut sprite, brackets) in &mut interactables {
        if !interactable.lit {
            if let Some(sprite) = &mut sprite
                && sprite.color != Color::WHITE
            {
                sprite.color = Color::WHITE;
            }
            if let Some(brackets) = brackets {
                for bar in brackets.0 {
                    commands.entity(bar).despawn();
                }
                commands.entity(entity).remove::<Brackets>();
            }
            continue;
        }

        let focused = focuses.iter().any(|focus| focus.0 == Some(entity));
        if let Some(sprite) = &mut sprite {
            sprite.color = if focused { GLOW_COLOR } else { GLOW_COLOR.mix(&Color::WHITE, pulse) };
        }

        // Whole pixels, so they move pixel by pixel like the art. The corners are just outside the interactable.
        let reach = (interactable.radius * PIXELS_PER_METER / PIXEL).round();
        let out = if focused { 0. } else { (pulse * BRACKET_PULSE).floor() + 1. };
        let corner = reach + out;
        let color = GLOW_COLOR.with_alpha(if focused { 1. } else { 1. - pulse });

        let Some(brackets) = brackets else {
            let bars = std::array::from_fn(|index| {
                let bar = BracketBar {
                    corner: Vec2::new(if index % 2 == 0 { 1. } else { -1. }, if index % 4 < 2 { 1. } else { -1. }),
                    horizontal: index < 4,
                };
                // The horizontal bar has the corner pixel, so the bars don't overlap where they meet
                let size = if bar.horizontal { Vec2::new(BRACKET_ARM + 1., 1.) } else { Vec2::new(1., BRACKET_ARM) };
                let translation = bar.translation(corner);
                commands.spawn((
                    bar,
                    Sprite::from_color(color, size * PIXEL),
                    Transform::from_translation(translation),
                    in_world.0.render_layers(),
                    ChildOf(entity),
                )).id()
            });
            commands.entity(entity).insert(Brackets(bars));
            continue;
        };
        for bar in brackets.0 {
            if let Ok((bar, mut transform, mut sprite)) = bars.get_mut(bar) {
                transform.translation = bar.translation(corner);
                sprite.color = color;
            }
        }
    }
}


/// Right bumper performs the action of the interactable the player's crosshair is on
pub(crate) fn interact(
    mut commands: Commands,
    mut worlds: NonSendMut<PhysicsWorlds>,
    mut players: Query<(Entity, &Player, &ControllerInput, &mut Focus, &mut InWorld, &mut TerminalScreen, &mut InventoryScreen)>,
    interactables: Query<(&Interactable, &InWorld, &GlobalTransform, Option<&ChildOf>), Without<Player>>,
    mut deposits: MessageWriter<DepositRequested>,
    powered: Query<(), With<Powered>>,
    handcranks: Query<(), With<Handcrank>>,
    stunned: Query<&Stunned>,
) {
    for (entity, player, controller_input, mut focus, mut in_world, mut terminal, mut inventory) in &mut players {
        // While welding, Right bumper turns the weld piece instead, see welder.rs
        let welding = player.in_hands == Some(Equipment::Welder) && controller_input.use_held;
        if !controller_input.interact || welding {
            continue;
        }
        let Some((target, (interactable, ..))) = focus.0.and_then(|focused| Some((focused, interactables.get(focused).ok()?))) else {
            continue;
        };

        match interactable.action {
            Action::Portal(to) => {
                let from = in_world.0;

                // The player arrives at the portal that leads back, moving along with whatever that portal is on
                let exit = interactables.iter().find(|(interactable, interactable_world, ..)| {
                    interactable_world.0 == to && interactable.action == Action::Portal(from)
                });
                let Some((_, _, exit_transform, exit_parent)) = exit else {
                    warn!("{to:?} has no portal back to {from:?}");
                    continue;
                };
                let position = to_b2(world_to_meters(to, exit_transform.translation().truncate()));
                let velocity = exit_parent
                    .and_then(|parent| worlds.get(to).bodies.get(&parent.parent()))
                    .map(|body| body.borrow().get_linear_velocity_from_world_point(position))
                    .unwrap_or(B2vec2::zero());

                // A box2d body can't leave its world, so the player's is destroyed and built again in the other world.
                // Upright, as the astronaut turned some other way can end up stuck in the walls round the portal.
                worlds.get_mut(from).remove(entity);
                if worlds.load_prefab(to, entity, ASTRONAUT_PATH, position, 0., 1., &[], None).is_none() {
                    warn!("{ASTRONAUT_PATH} needs a body");
                    continue;
                }
                // Out of the way of whatever is right at the hatch, such as a module docked next to it
                if !worlds.get(to).move_clear(entity) {
                    warn!("No clear spot by the portal into {to:?}, the astronaut may be stuck");
                }
                worlds.get(to).bodies[&entity].borrow_mut().set_linear_velocity(velocity);

                in_world.0 = to;
                commands.entity(entity).insert(to.render_layers());
                // What was focused is in the world the player just left
                focus.0 = None;
            }
            Action::Cargo => {
                stop(&worlds, entity, in_world.0);
                // A cargo spot needs its module to have power
                match module_around(&interactables, in_world.0) {
                    Some(module) if !powered.contains(module) => terminal.open_power_off(module),
                    _ => inventory.open(target),
                }
            }
            Action::Battery(_) => {
                stop(&worlds, entity, in_world.0);
                let module = module_around(&interactables, in_world.0);
                terminal.open_battery(target, module.is_some_and(|module| handcranks.contains(module)));
            }
            Action::Terminal => {
                stop(&worlds, entity, in_world.0);
                let module = module_around(&interactables, in_world.0);
                terminal.open_terminal(module, module.is_some_and(|module| handcranks.contains(module)));
            }
            Action::Deposit => {
                // A deposit is a child of its construction site
                if let Some((.., Some(parent))) = interactables.get(target).ok() {
                    deposits.write(DepositRequested { player: entity, site: parent.parent() });
                }
            }
            Action::Revive => {
                // A child of the stunned astronaut
                if let Some((.., Some(parent))) = interactables.get(target).ok()
                    && let Ok(stunned) = stunned.get(parent.parent())
                {
                    stun::wake(&mut commands, parent.parent(), stunned);
                }
            }
        }
    }
}

/// The module the world `inside` is the inside of: the one whose portal leads into it
fn module_around(
    interactables: &Query<(&Interactable, &InWorld, &GlobalTransform, Option<&ChildOf>), Without<Player>>,
    inside: WorldId,
) -> Option<Entity> {
    interactables.iter()
        .find(|(interactable, ..)| interactable.action == Action::Portal(inside))
        .and_then(|(.., parent)| parent.map(ChildOf::parent))
}

/// A player stops dead when it opens the screen of a panel (a terminal, battery or cargo spot), so it doesn't drift
/// off while working it. It gets no input while the screen is open, so it stays put unless something bumps into it.
fn stop(worlds: &PhysicsWorlds, entity: Entity, id: WorldId) {
    if let Some(body) = worlds.get(id).bodies.get(&entity) {
        let mut body = body.borrow_mut();
        body.set_linear_velocity(B2vec2::zero());
        body.set_angular_velocity(0.);
    }
}

/// Shows the reach of the scan and of the crosshair of every player that aims
fn draw_interact_debug(
    players: Query<(&Transform, &PlayerParts)>,
    crosshairs: Query<(&Transform, &Visibility), With<Crosshair>>,
    mut gizmos: Gizmos,
) {
    let color = Color::srgb(1., 1., 0.);
    for (player, parts) in &players {
        let Ok((crosshair_transform, crosshair_visibility)) = crosshairs.get(parts.crosshair) else {
            continue;
        };
        if *crosshair_visibility == Visibility::Hidden {
            continue;
        }
        gizmos.circle_2d(player.translation.truncate(), SCAN_RADIUS * PIXELS_PER_METER, color);
        gizmos.circle_2d(crosshair_transform.translation.truncate(), CROSSHAIR_RADIUS * PIXELS_PER_METER, color);
    }
}

pub struct InteractPlugin;

impl Plugin for InteractPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DepositRequested>()
            .add_systems(Startup, load_help_texts)
            .add_systems(Update, (
                // Acts on what was focused in the previous frame, which is what the player saw when it pressed
                interact,
                // After the sync, so the crosshair is placed from where the player is in this frame
                (aim_crosshairs, scan_interactables, glow_interactables).chain().after(physics::sync_bodies),
                animate_sprites,
                draw_interact_debug.after(aim_crosshairs).run_if(resource_equals(PhysicsDebug(true))),
            ));
    }
}
