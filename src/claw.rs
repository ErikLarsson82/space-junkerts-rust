//! The claw module chomps up the small asteroids that drift into its jaws: it breaks up asteroid-c and asteroid-b
//! into smaller ones, and asteroid-a into raw materials, see asteroids.rs. Immunity doesn't keep anything from it, so
//! what it breaks up is chomped again as soon as it touches the jaws.
//! Tethered or docked to a cargo module it takes in metal and ice as well, into the module's storage, so what it
//! chomps out of an asteroid-a is taken in right away.
//! It has no inside to enter, so it has no battery of its own, and only chomps while something powers it.

use bevy::prelude::*;
use box2d_rs::b2_fixture::FixturePtr;

use crate::{
    effects::{Gain, Twinkle},
    asteroids::{AsteroidKind, break_asteroid},
    physics::{self, CargoModule, InWorld, PhysicsWorlds, RawMaterial, UserData, to_vec2},
    power::{Powered, UsesPower},
    storage::RawStorage,
};

pub(crate) const CLAW_MODULE_PATH: &str = "assets/claw-module.json";
// Shown in place of the claw's art for a moment after each chomp
const CHOMP_SPRITE: &str = "4x/claw-module-chomp.png";
const IDLE_SPRITE: &str = "4x/claw-module.png";
const CHOMP_SECONDS: f32 = 0.15;
// What a chomped asteroid-a leaves behind, with the chance of each. Ice as often as metal, as ice is needed for fuel.
pub(crate) const CLAW_YIELD: [(RawMaterial, f32); 2] = [(RawMaterial::Metal, 0.5), (RawMaterial::Ice, 0.5)];

#[derive(Component, Default)]
#[require(UsesPower)]
pub(crate) struct ClawModule {
    /// How long the chomp frame is still shown
    chomp_seconds: f32,
}

/// Chomps every small asteroid that touches the chomp area of a powered claw module, which is its jaws. Tethered to a
/// cargo module, it chomps the metal and ice there too, into the module's storage.
/// After the step, as bodies can't be destroyed during it.
#[allow(clippy::too_many_arguments)]
fn chomp(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    mut claws: Query<(Entity, &InWorld, &mut ClawModule, &mut Sprite, Has<Powered>)>,
    mut holds: Query<&mut RawStorage, With<CargoModule>>,
    // Immune or not, see the top of the file
    small_asteroids: Query<&AsteroidKind>,
    raw_materials: Query<&RawMaterial>,
) {
    for (claw, in_world, mut module, mut sprite, powered) in &mut claws {
        // The cargo modules the claw is tethered to, which what it takes in goes into, the first with room for it
        let hold: Vec<Entity> = worlds.get(in_world.0).tethered(claw).into_iter().filter(|entity| holds.contains(*entity)).collect();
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
            let metal_or_ice = matches!(raw_materials.get(entity), Ok(RawMaterial::Metal | RawMaterial::Ice));
            (small_asteroids.contains(entity) || !hold.is_empty() && metal_or_ice).then_some(entity)
        }).collect();

        for entity in chomped {
            if let Ok(&kind) = small_asteroids.get(entity) {
                // What it breaks up into is immune for a moment, and taken in after that
                break_asteroid(&mut commands, &asset_server, &mut worlds, in_world.0, entity, kind, &CLAW_YIELD);
            } else if let Ok(&material) = raw_materials.get(entity) {
                let world = worlds.get_mut(in_world.0);
                // A body touching with more than one fixture is only taken in once. While every storage is full of its
                // material the jaws leave it be.
                if !world.bodies.contains_key(&entity)
                    || !hold.iter().any(|hold| holds.get_mut(*hold).is_ok_and(|mut storage| storage.add(material)))
                {
                    continue;
                }
                let position = to_vec2(world.bodies[&entity].borrow().get_position());
                commands.trigger(Twinkle { world: in_world.0, position });
                commands.trigger(Gain { world: in_world.0, position, amount: 1, material: Some(material) });
                world.remove(entity);
                commands.entity(entity).despawn();
            }
            module.chomp_seconds = CHOMP_SECONDS;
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
