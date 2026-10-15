//! Aiming with the right stick, and interacting with what the crosshair is on

use bevy::{camera::visibility::RenderLayers, prelude::*};
use box2d_rs::b2_math::B2vec2;

use crate::{
    ControllerInput,
    camera::ViewedWorld,
    physics::{self, InWorld, InteractableDef, PIXELS_PER_METER, PhysicsDebug, PhysicsWorlds, WorldId, to_b2, world_to_meters},
    player::{ASTRONAUT_PATH, Player},
    terminal::TerminalScreen,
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

// A lit up interactable flashes in this color and sends out a ring, once every this many seconds
const GLOW_COLOR: Color = Color::srgb(1., 0.8, 0.2);
const GLOW_SECONDS: f32 = 1.2;
// How far the ring gets before it has faded, as a multiple of the interactable's radius
const GLOW_RING_GROWTH: f32 = 1.8;

/// What happens when the player interacts with something
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    /// Travel to this world
    Portal(WorldId),
    Cargo,
    /// With its charge
    Battery(i32),
    Terminal,
}

impl Action {
    /// The art of an interactable in the world `id`
    fn sprite(self, id: WorldId) -> &'static str {
        match self {
            // A hatch is seen from the outside in deep space
            Action::Portal(_) if id == WorldId::DEEP_SPACE => "4x/hatch-exterior.png",
            Action::Portal(_) => "4x/hatch-interior.png",
            Action::Cargo => "4x/cargo-interior.png",
            Action::Battery(_) => "4x/battery-interior.png",
            Action::Terminal => "4x/terminal.png",
        }
    }

    /// The size of a frame and the number of frames in a row, for art that is an animation
    fn sprite_sheet(self) -> Option<(UVec2, u32)> {
        match self {
            Action::Terminal => Some((UVec2::new(20, 24), 15)),
            _ => None,
        }
    }
}

/// The charge of an on-board battery, which starts at what its RUBE file says
#[derive(Component)]
pub(crate) struct BatteryCharge(pub(crate) u8);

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
}

impl HelpTextSprites {
    fn of(&self, action: Action) -> &Handle<Image> {
        match action {
            Action::Portal(_) => &self.enter,
            Action::Cargo => &self.cargo,
            Action::Battery(_) => &self.battery,
            Action::Terminal => &self.terminal,
        }
    }
}

/// Something in a world the player can interact with
#[derive(Component)]
pub(crate) struct Interactable {
    action: Action,
    /// In meters
    radius: f32,
    /// The player is aiming and close enough to see that this can be interacted with
    lit: bool,
}

#[derive(Component)]
struct Crosshair;

#[derive(Component)]
struct HelpText;

/// The interactable the crosshair is on, which is what the interact button acts on
#[derive(Resource, Default)]
pub(crate) struct Focus(Option<Entity>);

fn spawn_crosshair(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((
        Sprite::from_image(asset_server.load(CROSSHAIR_SPRITE)),
        Transform::from_xyz(0., 0., 3.),
        Visibility::Hidden,
        RenderLayers::layer(0),
        Crosshair,
    ));
    commands.spawn((
        Sprite::default(),
        Transform::from_xyz(0., 0., 3.),
        Visibility::Hidden,
        RenderLayers::layer(0),
        HelpText,
    ));
    commands.insert_resource(HelpTextSprites {
        enter: asset_server.load("4x/help-text/help-text-enter.png"),
        cargo: asset_server.load("4x/help-text/help-text-cargo.png"),
        battery: asset_server.load("4x/help-text/help-text-battery.png"),
        terminal: asset_server.load("4x/help-text/help-text-terminal.png"),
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
        Sprite::from_image(asset_server.load(def.action.sprite(id))),
        Transform::from_translation(translation),
        InWorld(id),
        id.render_layers(),
    )).id();

    if let Action::Battery(charge) = def.action {
        commands.entity(entity).insert(BatteryCharge(charge.clamp(0, 100) as u8));
    }
    if let Some((frame_size, frames)) = def.action.sprite_sheet() {
        let layout = asset_server.add(TextureAtlasLayout::from_grid(frame_size, frames, 1, None, None));
        commands.entity(entity).insert((
            Sprite::from_atlas_image(asset_server.load(def.action.sprite(id)), TextureAtlas { layout, index: 0 }),
            Animation { frames: frames as usize, timer: Timer::from_seconds(FRAME_SECONDS, TimerMode::Repeating) },
        ));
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

/// Puts the crosshair next to the player, in the direction of the right stick
fn aim_crosshair(
    controller_input: Res<ControllerInput>,
    player: Single<(&Transform, &InWorld), (With<Player>, Without<Crosshair>)>,
    crosshair: Single<(&mut Transform, &mut Visibility, &mut RenderLayers), With<Crosshair>>,
) {
    let (player_transform, in_world) = *player;
    let (mut transform, mut visibility, mut layers) = crosshair.into_inner();

    let aiming = controller_input.aim != Vec2::ZERO;
    visibility.set_if_neq(shown(aiming));
    if aiming {
        let offset = controller_input.aim.normalize() * CROSSHAIR_DISTANCE * PIXELS_PER_METER;
        transform.translation = (player_transform.translation.truncate() + offset).extend(transform.translation.z);
        layers.set_if_neq(in_world.0.render_layers());
    }
}

/// While the player aims, lights up the interactables around it and focuses the one the crosshair is on
fn scan_interactables(
    mut focus: ResMut<Focus>,
    player: Single<(&Transform, &InWorld), With<Player>>,
    crosshair: Single<(&Transform, &Visibility), With<Crosshair>>,
    mut interactables: Query<(Entity, &mut Interactable, &InWorld, &GlobalTransform)>,
    help_text: Single<(&mut Transform, &mut Visibility, &mut RenderLayers, &mut Sprite), (With<HelpText>, Without<Crosshair>, Without<Player>)>,
    help_text_sprites: Res<HelpTextSprites>,
) {
    let (player_transform, in_world) = *player;
    let (crosshair_transform, crosshair_visibility) = *crosshair;
    let aiming = *crosshair_visibility != Visibility::Hidden;
    let player_position = player_transform.translation.truncate();
    let crosshair_position = crosshair_transform.translation.truncate();

    // The closest one to the crosshair, with its distance
    let mut closest: Option<(f32, Entity)> = None;
    for (entity, mut interactable, interactable_world, transform) in &mut interactables {
        let position = transform.translation().truncate();
        let radius = interactable.radius * PIXELS_PER_METER;
        let reachable = aiming && interactable_world.0 == in_world.0;

        interactable.lit = reachable && position.distance(player_position) < SCAN_RADIUS * PIXELS_PER_METER + radius;

        let distance = position.distance(crosshair_position);
        let closer = closest.is_none_or(|(closest_distance, _)| distance < closest_distance);
        if reachable && distance < CROSSHAIR_RADIUS * PIXELS_PER_METER + radius && closer {
            closest = Some((distance, entity));
        }
    }

    focus.0 = closest.map(|(_, entity)| entity);
    let focused = focus.0.and_then(|entity| interactables.get(entity).ok());

    let (mut transform, mut visibility, mut layers, mut sprite) = help_text.into_inner();
    visibility.set_if_neq(shown(focused.is_some()));
    if let Some((_, interactable, _, interactable_transform)) = focused {
        let radius = interactable.radius * PIXELS_PER_METER;
        let above = interactable_transform.translation().truncate() + Vec2::Y * (radius + HELP_TEXT_GAP * PIXELS_PER_METER);
        transform.translation = above.extend(transform.translation.z);
        layers.set_if_neq(in_world.0.render_layers());
        let image = help_text_sprites.of(interactable.action);
        if sprite.image != *image {
            sprite.image = image.clone();
        }
    }
}

/// Lit up interactables flash and send out a ring. The focused one stays bright and keeps a ring around it.
fn glow_interactables(
    time: Res<Time>,
    focus: Res<Focus>,
    mut interactables: Query<(Entity, &Interactable, &GlobalTransform, &mut Sprite)>,
    mut gizmos: Gizmos,
) {
    // Goes from 0 to 1 over and over
    let pulse = (time.elapsed_secs() / GLOW_SECONDS).fract();

    for (entity, interactable, transform, mut sprite) in &mut interactables {
        if !interactable.lit {
            if sprite.color != Color::WHITE {
                sprite.color = Color::WHITE;
            }
            continue;
        }
        let position = transform.translation().truncate();
        let radius = interactable.radius * PIXELS_PER_METER;

        if focus.0 == Some(entity) {
            sprite.color = GLOW_COLOR;
            gizmos.circle_2d(position, radius, GLOW_COLOR);
        } else {
            sprite.color = GLOW_COLOR.mix(&Color::WHITE, pulse);
        }
        let ring_radius = radius * (1. + pulse * (GLOW_RING_GROWTH - 1.));
        gizmos.circle_2d(position, ring_radius, GLOW_COLOR.with_alpha(1. - pulse));
    }
}

/// Right bumper performs the action of the focused interactable
pub(crate) fn interact(
    mut commands: Commands,
    controller_input: Res<ControllerInput>,
    mut focus: ResMut<Focus>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    player: Single<(Entity, &mut InWorld), With<Player>>,
    interactables: Query<(&Interactable, &InWorld, &GlobalTransform, Option<&ChildOf>), Without<Player>>,
    mut viewed: ResMut<ViewedWorld>,
    mut terminal: ResMut<TerminalScreen>,
) {
    if !controller_input.interact {
        return;
    }
    let Some((target, (interactable, ..))) = focus.0.and_then(|focused| Some((focused, interactables.get(focused).ok()?))) else {
        return;
    };

    match interactable.action {
        Action::Portal(to) => {
            let (entity, mut in_world) = player.into_inner();
            let from = in_world.0;

            // The player arrives at the portal that leads back, moving along with whatever that portal is on
            let exit = interactables.iter().find(|(interactable, interactable_world, ..)| {
                interactable_world.0 == to && interactable.action == Action::Portal(from)
            });
            let Some((_, _, exit_transform, exit_parent)) = exit else {
                warn!("{to:?} has no portal back to {from:?}");
                return;
            };
            let position = to_b2(world_to_meters(exit_transform.translation().truncate()));
            let velocity = exit_parent
                .and_then(|parent| worlds.get(to).bodies.get(&parent.parent()))
                .map(|body| body.borrow().get_linear_velocity_from_world_point(position))
                .unwrap_or(B2vec2::zero());

            // A box2d body can't leave its world, so the player's is destroyed and built again in the other world
            let angle = worlds.get(from).bodies[&entity].borrow().get_angle();
            worlds.get_mut(from).remove(entity);
            if worlds.load_prefab(to, entity, ASTRONAUT_PATH, position, angle).is_none() {
                warn!("{ASTRONAUT_PATH} needs a body");
                return;
            }
            worlds.get(to).bodies[&entity].borrow_mut().set_linear_velocity(velocity);

            in_world.0 = to;
            commands.entity(entity).insert(to.render_layers());
            viewed.0 = to;
            // What was focused is in the world the player just left
            focus.0 = None;
        }
        Action::Cargo => info!("The player interacted with cargo"),
        Action::Battery(_) => terminal.open_battery(target),
        Action::Terminal => terminal.open_terminal(),
    }
}

/// Shows the reach of the scan and of the crosshair
fn draw_interact_debug(
    player: Single<&Transform, With<Player>>,
    crosshair: Single<(&Transform, &Visibility), With<Crosshair>>,
    mut gizmos: Gizmos,
) {
    let (crosshair_transform, crosshair_visibility) = *crosshair;
    if *crosshair_visibility == Visibility::Hidden {
        return;
    }
    let color = Color::srgb(1., 1., 0.);
    gizmos.circle_2d(player.translation.truncate(), SCAN_RADIUS * PIXELS_PER_METER, color);
    gizmos.circle_2d(crosshair_transform.translation.truncate(), CROSSHAIR_RADIUS * PIXELS_PER_METER, color);
}

pub struct InteractPlugin;

impl Plugin for InteractPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Focus>()
            .add_systems(Startup, spawn_crosshair)
            .add_systems(Update, (
                // Acts on what was focused in the previous frame, which is what the player saw when it pressed
                interact,
                // After the sync, so the crosshair is placed from where the player is in this frame
                (aim_crosshair, scan_interactables, glow_interactables).chain().after(physics::sync_bodies),
                animate_sprites,
                draw_interact_debug.after(aim_crosshair).run_if(resource_equals(PhysicsDebug(true))),
            ));
    }
}
