//! Piloting: a player at a terminal flies the ship module the terminal is in, along with whatever is docked, welded or
//! tethered to it. The left stick moves it like an astronaut, the right stick sideways turns it, and right stick up
//! fires its thrusters, which no ship has yet.
//! How a ship flies depends on its parts. A ship needs a cockpit to be piloted at all, and with only that it creeps
//! along on its maneuvering jets. With an engine too, and ice aboard for it to burn, it is fast and turns hard. Ship
//! Alpha is built to be flown, and has handling of its own.
//! Unlike an astronaut, nothing helps the pilot steer: a ship keeps turning after the stick is let go, until the
//! space drag stops it, and what is tethered to it is dragged along and slows it down.
//! Not here: the "Pilot ship" entry and its screen are in terminal.rs, and the sticks are read in main.rs.

use bevy::prelude::*;

use crate::{
    ControllerInput,
    particles::{EXHAUST, JET_EXHAUST, ParticleStyle, exhaust},
    physics::{self, InWorld, PhysicsWorlds, RawMaterial, ShipAlpha, to_b2, to_vec2},
    power::Powered,
    ship_modules::ShipPart,
    spacecraft::{SpacecraftPart, tethered_to},
    storage::RawStorage,
    terminal::TerminalScreen,
};

/// How a ship flies: its acceleration at full stick in m/s^2, and its turn acceleration at full stick in rad/s^2.
/// With the space drag it tops out at these / SPACE_DRAG. While it is pushed it gives off `exhaust`, in a step with
/// the chance `exhaust_chance`.
struct Handling {
    thrust: f32,
    turn: f32,
    exhaust: ParticleStyle,
    exhaust_chance: f32,
}

const SHIP_ALPHA: Handling = Handling { thrust: 1.5, turn: 0.8, exhaust: EXHAUST, exhaust_chance: 1. };
// A cockpit without an engine that has ice to burn
const MANEUVERING_JETS: Handling = Handling { thrust: 0.15, turn: 0.1, exhaust: JET_EXHAUST, exhaust_chance: 0.15 };
const ENGINE: Handling = Handling { thrust: 3., turn: 2.5, exhaust: EXHAUST, exhaust_chance: 1. };

/// Pushes every piloted ship the way its pilot steers. Each docked module of it is pushed by its share, so the ship
/// speeds up as one and doesn't twist itself on its docks.
fn fly_ships(
    mut commands: Commands,
    worlds: NonSend<PhysicsWorlds>,
    pilots: Query<(&TerminalScreen, &ControllerInput)>,
    // A ship without power doesn't fly, and its terminal says so
    ships: Query<(&InWorld, Has<ShipAlpha>), With<Powered>>,
    parts: Query<&ShipPart>,
    storages: Query<&RawStorage>,
) {
    for (screen, controller_input) in &pilots {
        let Some(ship) = screen.piloted() else {
            continue;
        };
        let Ok((in_world, ship_alpha)) = ships.get(ship) else {
            continue;
        };
        let world = worlds.get(in_world.0);

        // The parts and the ice of the ship, as the spacecraft counts them
        let aboard = tethered_to(&worlds, ship);
        let has = |part| aboard.iter().any(|entity| parts.get(*entity).is_ok_and(|ship_part| ship_part.0 == part));
        let ice: u32 = aboard.iter().filter_map(|entity| storages.get(*entity).ok()).map(|stored| stored.count(RawMaterial::Ice)).sum();
        let handling = match (ship_alpha, has(SpacecraftPart::Cockpit), has(SpacecraftPart::Engine) && ice > 0) {
            (true, ..) => SHIP_ALPHA,
            (false, false, _) => continue,
            (false, true, false) => MANEUVERING_JETS,
            (false, true, true) => ENGINE,
        };

        let mut modules = world.docked(ship);
        modules.push(ship);
        let bodies: Vec<_> = modules.iter().filter_map(|module| world.bodies.get(module)).collect();
        let Some(own) = world.bodies.get(&ship) else {
            continue;
        };
        // The whole ship turns round its middle, with the inertia of all of it
        let mass: f32 = bodies.iter().map(|body| body.borrow().get_mass()).sum();
        if mass <= 0. {
            continue;
        }
        let middle = bodies.iter()
            .map(|body| {
                let body = body.borrow();
                to_vec2(body.get_world_center()) * body.get_mass()
            })
            .sum::<Vec2>() / mass;
        let inertia: f32 = bodies.iter()
            .map(|body| {
                let body = body.borrow();
                body.get_inertia() + body.get_mass() * to_vec2(body.get_world_center()).distance_squared(middle)
            })
            .sum();

        for body in &bodies {
            let mut body = body.borrow_mut();
            let force = controller_input.ship_movement * body.get_mass() * handling.thrust;
            body.apply_force_to_center(to_b2(force), true);
        }
        let mut own = own.borrow_mut();
        if let Some(direction) = controller_input.ship_movement.try_normalize()
            && fastrand::f32() < handling.exhaust_chance
        {
            commands.trigger(exhaust(in_world.0, &own, direction, handling.exhaust));
        }
        own.apply_torque(controller_input.ship_turn * inertia * handling.turn, true);

        // controller_input.ship_thrust fires the thrusters, once ships have some
    }
}

pub struct PilotPlugin;

impl Plugin for PilotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedUpdate, fly_ships.before(physics::step_physics));
    }
}
