//! Stunned astronauts. A hard enough impact stuns an astronaut for IMPACT_STUN_SECONDS, and being hit by a running
//! drill for DRILL_STUN_SECONDS. A stunned astronaut drifts, deaf to its controller, and is drawn knocked out.
//! In sandbox mode K stuns the last astronaut to join until another astronaut revives it, by interacting with it.
//! While it is stunned, its player's minimap is covered by cowabunga.
//! Not here: the drill reports what it hits in tools.rs, the revive is done in interact.rs, and the pose in player.rs.

use bevy::prelude::*;

use crate::{
    ControllerInput, Sandbox,
    camera::MINIMAP_SIZE,
    inventory::InventoryScreen,
    interact::{self, Action},
    physics::{self, InWorld, InteractableDef, PhysicsWorlds},
    player::{Player, PlayerParts},
    terminal::TerminalScreen,
};

const IMPACT_STUN_SECONDS: f32 = 6.;
pub(crate) const DRILL_STUN_SECONDS: f32 = 12.;
// An astronaut whose speed changes by this much in one hit is stunned, in m/s. One alone tops out at 8 m/s, see
// PLAYER_THRUST.
pub(crate) const IMPACT_STUN_SPEED: f32 = 4.;
// Covers the minimap of a stunned astronaut's player. The art is a little taller than the minimap, so the bottom of
// it is cropped off to give it the same shape, keeping the eyes.
const COWABUNGA_ART: &str = "4x/cowabunga.png";
const COWABUNGA_WIDTH: f32 = 1364.;
// How close another astronaut's crosshair has to be to revive one, in meters. About the size of the astronaut.
const REVIVE_RADIUS: f32 = 0.25;

/// An astronaut that can't do anything until the stun wears off
#[derive(Component)]
pub(crate) struct Stunned {
    /// Seconds left. None until another astronaut revives it.
    seconds_left: Option<f32>,
    /// The interactable another astronaut revives it with, a child of it. Only while it is stunned until revived.
    revive: Option<Entity>,
}

impl Stunned {
    /// It stays stunned until another astronaut revives it
    pub(crate) fn until_revived(&self) -> bool {
        self.seconds_left.is_none()
    }
}

/// The cowabunga on the minimap of a stunned astronaut's player
#[derive(Component)]
struct Cowabunga(Entity);

/// Stuns an astronaut. A longer stun it already has stays. Ignored for anything that isn't an astronaut.
#[derive(Message)]
pub(crate) struct Stun {
    pub(crate) astronaut: Entity,
    /// None to stun it until another astronaut revives it
    pub(crate) seconds: Option<f32>,
}

/// Stuns the astronauts that changed speed by IMPACT_STUN_SPEED or more in a hit in the last step
fn stun_on_impact(worlds: NonSend<PhysicsWorlds>, players: Query<(), With<Player>>, mut stuns: MessageWriter<Stun>) {
    for world in worlds.worlds.values() {
        for hit in &world.hits.borrow().0 {
            for player in [hit.a, hit.b].into_iter().flatten().filter(|entity| players.contains(*entity)) {
                let Some(body) = world.bodies.get(&player) else {
                    continue;
                };
                if hit.impulse / body.borrow().get_mass() >= IMPACT_STUN_SPEED {
                    stuns.write(Stun { astronaut: player, seconds: Some(IMPACT_STUN_SECONDS) });
                }
            }
        }
    }
}

/// In sandbox mode K stuns the last astronaut to join, until another astronaut revives it
fn stun_last_player(keys: Res<ButtonInput<KeyCode>>, players: Query<(Entity, &Player)>, mut stuns: MessageWriter<Stun>) {
    if !keys.just_pressed(KeyCode::KeyK) {
        return;
    }
    if let Some((astronaut, _)) = players.iter().max_by_key(|(_, player)| player.number) {
        stuns.write(Stun { astronaut, seconds: None });
    }
}

/// Stuns the astronauts that were asked to be, and closes the screens they had open
fn apply_stuns(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut stuns: MessageReader<Stun>,
    mut players: Query<(&InWorld, Option<&mut Stunned>, &mut TerminalScreen, &mut InventoryScreen), With<Player>>,
) {
    for stun in stuns.read() {
        let Ok((in_world, stunned, mut terminal, mut inventory)) = players.get_mut(stun.astronaut) else {
            continue;
        };
        terminal.open = false;
        inventory.close();
        match (stunned, stun.seconds) {
            // Already until revived, which is the longest
            (Some(stunned), _) if stunned.seconds_left.is_none() => {}
            (Some(mut stunned), Some(seconds)) => {
                stunned.seconds_left = stunned.seconds_left.map(|left| left.max(seconds));
            }
            // Replaces a stun that would wear off
            (_, None) => {
                let def = InteractableDef { center: Default::default(), radius: REVIVE_RADIUS, action: Action::Revive };
                let revive = interact::spawn_interactable(&mut commands, &asset_server, in_world.0, Vec3::Z * 0.5, &def);
                commands.entity(stun.astronaut).add_child(revive);
                commands.entity(stun.astronaut).insert(Stunned { seconds_left: None, revive: Some(revive) });
            }
            (None, Some(seconds)) => {
                commands.entity(stun.astronaut).insert(Stunned { seconds_left: Some(seconds), revive: None });
            }
        }
    }
}

/// Wakes the astronauts whose stun has worn off
fn wear_off_stuns(mut commands: Commands, time: Res<Time>, mut stunned: Query<(Entity, &mut Stunned)>) {
    for (entity, mut stunned) in &mut stunned {
        if let Some(left) = &mut stunned.seconds_left {
            *left -= time.delta_secs();
            if *left <= 0. {
                wake(&mut commands, entity, &stunned);
            }
        }
    }
}

/// Ends an astronaut's stun
pub(crate) fn wake(commands: &mut Commands, astronaut: Entity, stunned: &Stunned) {
    if let Some(revive) = stunned.revive {
        commands.entity(revive).despawn();
    }
    commands.entity(astronaut).remove::<Stunned>();
}

/// Covers the minimap of the player once its astronaut is stunned. A longer stun replacing a shorter one keeps it.
fn cover_minimap(add: On<Add, Stunned>, mut commands: Commands, asset_server: Res<AssetServer>, parts: Query<&PlayerParts>) {
    let Ok(parts) = parts.get(add.entity) else {
        return;
    };
    let size = MINIMAP_SIZE.as_vec2();
    let height = COWABUNGA_WIDTH * size.y / size.x;
    let cover = commands.spawn((
        ImageNode { rect: Some(Rect::new(0., 0., COWABUNGA_WIDTH, height)), ..ImageNode::new(asset_server.load(COWABUNGA_ART)) },
        Node { width: Val::Percent(100.), height: Val::Percent(100.), ..default() },
        // Ui for this camera is laid out in its viewport, and drawn on top of what the camera shows. In front of the
        // rest of the minimap's ui too.
        UiTargetCamera(parts.minimap),
        GlobalZIndex(10),
    )).id();
    commands.entity(add.entity).insert(Cowabunga(cover));
}

fn uncover_minimap(remove: On<Remove, Stunned>, mut commands: Commands, covers: Query<&Cowabunga>) {
    if let Ok(cover) = covers.get(remove.entity) {
        commands.entity(cover.0).despawn();
        // The astronaut may be on its way out, as this also runs when it is despawned
        commands.entity(remove.entity).try_remove::<Cowabunga>();
    }
}

/// A stunned astronaut's controller does nothing, apart from zooming the views
fn ignore_controllers(mut players: Query<&mut ControllerInput, With<Stunned>>) {
    for mut controller_input in &mut players {
        let ControllerInput { zoom, minimap_zoom, .. } = *controller_input;
        *controller_input = ControllerInput { zoom, minimap_zoom, ..default() };
    }
}

pub(crate) struct StunPlugin;

impl Plugin for StunPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Stun>()
            .add_observer(cover_minimap)
            .add_observer(uncover_minimap)
            // Right after the step, while its hits are there
            .add_systems(FixedUpdate, stun_on_impact.after(physics::step_physics))
            // Right after the controllers are read, so nothing in Update sees what a stunned astronaut pressed
            .add_systems(PreUpdate, ignore_controllers.after(crate::read_gamepads))
            .add_systems(Update, (
                stun_last_player.run_if(resource_equals(Sandbox(true))),
                apply_stuns,
                wear_off_stuns,
            ));
    }
}
