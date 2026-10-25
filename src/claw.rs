//! The claw module chomps up the asteroid-a that drift into its jaws, and leaves raw materials behind.
//! It has no inside to enter, so it has no battery of its own, and only chomps while something powers it.

use bevy::prelude::*;
use box2d_rs::b2_fixture::FixturePtr;

use crate::{
    physics::{self, AsteroidA, InWorld, PhysicsWorlds, RawMaterial, UserData},
    power::{Powered, UsesPower},
    tools::break_asteroid_a,
};

pub(crate) const CLAW_MODULE_PATH: &str = "assets/claw-module.json";
// Shown in place of the claw's art for a moment after each chomp
const CHOMP_SPRITE: &str = "4x/claw-module-chomp.png";
const IDLE_SPRITE: &str = "4x/claw-module.png";
const CHOMP_SECONDS: f32 = 0.15;
// What a chomped asteroid-a leaves behind, with the chance of each. Far more than the drill gets out of it.
const CLAW_YIELD: [(RawMaterial, f32); 2] = [(RawMaterial::Metal, 0.8), (RawMaterial::Ice, 0.2)];

#[derive(Component, Default)]
#[require(UsesPower)]
pub(crate) struct ClawModule {
    /// How long the chomp frame is still shown
    chomp_seconds: f32,
}

/// Chomps every asteroid-a that touches the chomp area of a powered claw module, which is its jaws.
/// After the step, as bodies can't be destroyed during it.
fn chomp(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    mut claws: Query<(Entity, &InWorld, &mut ClawModule, &mut Sprite, Has<Powered>)>,
    asteroid_as: Query<(), With<AsteroidA>>,
) {
    for (claw, in_world, mut module, mut sprite, powered) in &mut claws {
        let Some(body) = worlds.get(in_world.0).bodies.get(&claw) else {
            continue;
        };

        let chomped: Vec<Entity> = body.borrow().get_contact_list().iter().filter_map(|edge| {
            // Without power the jaws don't close, though a chomp that started still finishes below
            if !powered {
                return None;
            }
            let edge = edge.borrow();
            let contact = edge.contact.upgrade()?;
            let contact = contact.borrow();
            let contact = contact.get_base();
            let is_jaws = |fixture: &FixturePtr<UserData>| fixture.borrow().get_user_data().is_some_and(|data| data.chomp_area);
            if !contact.is_touching() || !(is_jaws(&contact.get_fixture_a()) || is_jaws(&contact.get_fixture_b())) {
                return None;
            }
            let entity = edge.other.upgrade()?.borrow().get_user_data()?.entity?;
            asteroid_as.contains(entity).then_some(entity)
        }).collect();

        if !chomped.is_empty() {
            module.chomp_seconds = CHOMP_SECONDS;
        }
        for asteroid in chomped {
            break_asteroid_a(&mut commands, &asset_server, &mut worlds, in_world.0, asteroid, &CLAW_YIELD);
        }

        let was_chomping = module.chomp_seconds > 0.;
        module.chomp_seconds = (module.chomp_seconds - time.delta_secs()).max(0.);
        let image = asset_server.load(if module.chomp_seconds > 0. { CHOMP_SPRITE } else { IDLE_SPRITE });
        if was_chomping && sprite.image != image {
            sprite.image = image;
        }
    }
}

pub struct ClawPlugin;

impl Plugin for ClawPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedUpdate, chomp.after(physics::step_physics));
    }
}
