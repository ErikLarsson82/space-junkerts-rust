//! Piloting: a player at a terminal flies the ship module the terminal is in, along with whatever is welded or
//! tethered to it. The left stick moves it like an astronaut, the right stick sideways turns it, and right stick up
//! fires its thrusters, which no ship has yet.
//! Unlike an astronaut, nothing helps the pilot steer: a ship keeps turning after the stick is let go, until the
//! space drag stops it, and heavier ships turn and speed up more slowly.
//! Not here: the "Pilot ship" entry and its screen are in terminal.rs, and the sticks are read in main.rs.

use bevy::prelude::*;

use crate::{
    ControllerInput,
    particles::exhaust,
    physics::{self, InWorld, PhysicsWorlds, to_b2},
    power::Powered,
    terminal::TerminalScreen,
};

// Acceleration at full stick, in m/s^2. With the space drag the ship tops out at this / SPACE_DRAG.
const SHIP_THRUST: f32 = 1.5;
// Turn acceleration at full stick, in rad/s^2. With the space drag the ship turns at most this / SPACE_DRAG.
const SHIP_TURN_ACCELERATION: f32 = 0.8;

/// Pushes every piloted ship the way its pilot steers. Only the ship module's own body has the engines, so what is
/// welded or tethered to it is dragged along and makes it slower.
fn fly_ships(
    mut commands: Commands,
    worlds: NonSend<PhysicsWorlds>,
    pilots: Query<(&TerminalScreen, &ControllerInput)>,
    // A ship without power doesn't fly, and its terminal says so
    ships: Query<&InWorld, With<Powered>>,
) {
    for (screen, controller_input) in &pilots {
        let Some(ship) = screen.piloted() else {
            continue;
        };
        let Ok(in_world) = ships.get(ship) else {
            continue;
        };
        let Some(body) = worlds.get(in_world.0).bodies.get(&ship) else {
            continue;
        };
        let mut body = body.borrow_mut();

        let force = controller_input.ship_movement * body.get_mass() * SHIP_THRUST;
        body.apply_force_to_center(to_b2(force), true);
        if let Some(direction) = force.try_normalize() {
            commands.trigger(exhaust(in_world.0, &body, direction));
        }

        let torque = controller_input.ship_turn * body.get_inertia() * SHIP_TURN_ACCELERATION;
        body.apply_torque(torque, true);

        // controller_input.ship_thrust fires the thrusters, once ships have some
    }
}

pub struct PilotPlugin;

impl Plugin for PilotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedUpdate, fly_ships.before(physics::step_physics));
    }
}
