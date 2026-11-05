//! Dashing with Left trigger. A quick press dashes the way the left stick points, with a puff of speed lines.
//! Holding it stops the astronaut dead, and it shakes harder the longer it is held, with a pixel where the left stick
//! aims. Letting go launches it that way, faster the longer it was held.
//! Not here: the speed lines are played in effects.rs.

use bevy::prelude::*;

use crate::{
    ControllerInput,
    effects::DashLines,
    physics::{self, ART_PIXELS_PER_METER, InWorld, PIXELS_PER_METER, PhysicsWorlds, to_b2, to_vec2},
    player::Player,
    stun::Stunned,
};

// A press shorter than this is a quick dash, in seconds. Held longer it charges.
const TAP_SECONDS: f32 = 0.2;
// How much speed a quick dash adds, in m/s. An astronaut tops out at 8 m/s on its own thrust.
const TAP_SPEED: f32 = 4.;
// How long it takes to charge fully once it is charging, in seconds, and how fast it launches at full charge, in m/s
const CHARGE_SECONDS: f32 = 0.8;
const MAX_CHARGE_SPEED: f32 = 16.;
// How far a charging astronaut shakes, at the start and at full charge, in pixels of the 4x art
const SHAKE_MIN: f32 = 1.;
const SHAKE_MAX: f32 = 10.;
// The aim marker is this far from the middle of the astronaut, in meters, and one pixel of the 1x art
const AIM_DISTANCE: f32 = 1.;
const AIM_SIZE: f32 = PIXELS_PER_METER / ART_PIXELS_PER_METER;
const AIM_COLOR: Color = Color::WHITE;

/// How long a player has held Left trigger, if it is held, and where it aims
#[derive(Component, Default)]
pub(crate) struct Dash {
    held_seconds: Option<f32>,
    /// The left stick, while charging. The stick doesn't move the astronaut then, see hold_still.
    aim: Vec2,
    /// The pixel that shows where it aims, while charging
    marker: Option<Entity>,
}

impl Dash {
    /// Held long enough to be charging
    pub(crate) fn charging(&self) -> bool {
        self.held_seconds.is_some_and(|held| held >= TAP_SECONDS)
    }

    /// How far it has charged, from 0 when it starts charging to 1 at full charge. Both the shaking and the speed of
    /// the launch follow it.
    fn charge(&self) -> f32 {
        let held = self.held_seconds.unwrap_or(0.);
        ((held - TAP_SECONDS) / CHARGE_SECONDS).clamp(0., 1.)
    }
}

/// Runs before each step, after the thrust of the players, so a charging astronaut stays where it is.
/// Dashes when Left trigger is let go. A stunned astronaut loses its charge without dashing.
fn dash(
    mut commands: Commands,
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    mut players: Query<(Entity, &InWorld, &ControllerInput, &mut Dash, Has<Stunned>), With<Player>>,
) {
    for (entity, in_world, controller_input, mut dash, stunned) in &mut players {
        let Some(body) = worlds.get(in_world.0).bodies.get(&entity) else {
            continue;
        };
        let mut body = body.borrow_mut();
        if stunned {
            dash.held_seconds = None;
            continue;
        }

        if controller_input.dash_held {
            let held = dash.held_seconds.map_or(0., |held| held + time.delta_secs());
            dash.held_seconds = Some(held);
            if dash.charging() {
                body.set_linear_velocity(to_b2(Vec2::ZERO));
            }
            continue;
        }
        if dash.held_seconds.is_none() {
            continue;
        }
        let (charging, speed) = (dash.charging(), dash.charge() * MAX_CHARGE_SPEED);
        dash.held_seconds = None;

        // The way the astronaut faces when its stick points nowhere. It faces right in its art.
        let facing = Vec2::from_angle(body.get_angle());
        if charging {
            let direction = dash.aim.try_normalize().unwrap_or(facing);
            body.set_linear_velocity(to_b2(direction * speed));
        } else {
            let direction = controller_input.movement.try_normalize().unwrap_or(facing);
            let velocity = to_vec2(body.get_linear_velocity());
            body.set_linear_velocity(to_b2(velocity + direction * TAP_SPEED));
            commands.trigger(DashLines { world: in_world.0, position: to_vec2(body.get_position()), direction });
        }
    }
}

/// A charging astronaut's left stick aims the dash instead of moving it
fn hold_still(mut players: Query<(&mut ControllerInput, &mut Dash)>) {
    for (mut controller_input, mut dash) in &mut players {
        if dash.charging() {
            dash.aim = controller_input.movement;
            controller_input.movement = Vec2::ZERO;
        }
    }
}

/// After the sync, which puts the astronaut back where its body is every frame. Shakes a charging astronaut, and puts
/// its aim marker where the left stick points, or takes it away once it is no longer charging.
fn shake(
    mut commands: Commands,
    mut players: Query<(&mut Transform, &InWorld, &mut Dash)>,
    mut markers: Query<&mut Transform, Without<Dash>>,
) {
    for (mut transform, in_world, mut dash) in &mut players {
        if !dash.charging() {
            if let Some(marker) = dash.marker.take() {
                commands.entity(marker).despawn();
            }
            continue;
        }

        // From where the astronaut is before it shakes, the way it launches: where the stick points, or else the way
        // it faces, which is right in its art
        let facing = (transform.rotation * Vec3::X).truncate();
        let direction = dash.aim.try_normalize().unwrap_or(facing);
        let aim_at = transform.translation.truncate() + direction * AIM_DISTANCE * PIXELS_PER_METER;
        let aim_at = aim_at.extend(transform.translation.z + 0.5);
        match dash.marker.and_then(|marker| markers.get_mut(marker).ok()) {
            Some(mut marker) => marker.translation = aim_at,
            None => {
                let marker = commands.spawn((
                    Sprite::from_color(AIM_COLOR, Vec2::splat(AIM_SIZE)),
                    Transform::from_translation(aim_at),
                    in_world.0.render_layers(),
                )).id();
                dash.marker = Some(marker);
            }
        }

        let reach = SHAKE_MIN + (SHAKE_MAX - SHAKE_MIN) * dash.charge();
        let offset = Vec2::new(fastrand::f32() * 2. - 1., fastrand::f32() * 2. - 1.) * reach;
        transform.translation += offset.extend(0.);
    }
}

pub(crate) struct DashPlugin;

impl Plugin for DashPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, hold_still.after(crate::read_gamepads))
            .add_systems(FixedUpdate, dash.after(crate::player::drive_players).before(physics::step_physics))
            .add_systems(Update, shake.after(physics::sync_bodies));
    }
}
