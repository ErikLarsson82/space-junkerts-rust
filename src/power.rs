//! Which modules have power, and the batteries it comes from. A module runs on the on-board battery inside it, or on
//! the battery an astronaut holds close to it. Power also goes along tethers and docks, so a module tethered or docked
//! to something powered runs on the same battery. Every module that runs on a handheld battery drains it, while an
//! on-board battery is only drained by what it is used for. On-board batteries tethered or docked together share their
//! charge, evening out over time. A light on each module pulses while it has power. In free mode the batteries don't
//! drain.

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::{ecs::system::SystemParam, prelude::*};
use box2d_rs::b2_body::BodyPtr;

use crate::{
    FreePower,
    derelict::Derelict,
    interact::{BatteryCharge, Interactable},
    physics::{ART_PIXELS_PER_METER, InWorld, PIXELS_PER_METER, PhysicsWorlds, UserData, WorldId},
    player::{Equipment, Player},
    spacecraft::tethered_to,
};

// One pixel of the 1x art
const INDICATOR_SIZE: f32 = PIXELS_PER_METER / ART_PIXELS_PER_METER;
const INDICATOR_ON: Srgba = Srgba::rgb(0x9b as f32 / 255., 0xbc as f32 / 255., 0x0f as f32 / 255.);
const INDICATOR_OFF: Srgba = Srgba::BLACK;
// One pulse from off to on and back
const PULSE_SECONDS: f32 = 1.;

// A battery in an astronaut's hands powers the modules whose middle is this close to hers, in meters, and charges the
// astronauts this close
const HANDHELD_RANGE: f32 = 1.5;
// How fast a battery in an astronaut's hands charges each other astronaut in range, in charge per second. Quickly, so
// standing close tops them up.
const SHARE_PER_SECOND: f32 = 50.;
// How much charge each module that runs on a handheld battery takes from it, per second.
// The battery an astronaut carries holds 100, and lasts 200 s for one module.
const HANDHELD_DRAIN_PER_SECOND: f32 = 0.5;
// How fast charge flows between on-board batteries tethered or docked together, in charge per second. A full one
// evens out with an empty one in about 12 s.
const ON_BOARD_SHARE_PER_SECOND: f32 = 20.;
const RANGE_COLOR: Color = Color::srgba(0x9b as f32 / 255., 0xbc as f32 / 255., 0x0f as f32 / 255., 0.25);

/// A module that runs on power, and is Powered while a battery gives it some
#[derive(Component, Default)]
pub(crate) struct UsesPower;

/// A module that has power this frame, see distribute_power
#[derive(Component)]
pub(crate) struct Powered;

/// The battery a Powered module runs on this frame, for what drains it by being used, as a ship's drill does
#[derive(Component)]
pub(crate) struct RunsOn(pub(crate) Source);

/// How much charge a ship has altogether, which a derelict needs enough of to be repaired, see NeedsRepair
#[derive(SystemParam)]
pub(crate) struct ShipCharge<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    portals: Query<'w, 's, &'static Interactable>,
    on_board: Query<'w, 's, (&'static InWorld, &'static BatteryCharge)>,
    runs_on: Query<'w, 's, &'static RunsOn>,
}

impl ShipCharge<'_, '_> {
    /// The charge of every on-board battery of the ship `module` is part of, tethered or docked, and of the handheld
    /// batteries any of it runs on, which `handheld` gives the charge of, by the astronaut holding it
    pub(crate) fn of(&self, worlds: &PhysicsWorlds, module: Entity, handheld: impl Fn(Entity) -> u32) -> u32 {
        let ship = tethered_to(worlds, module);
        // The on-board batteries are in the worlds the portals of the ship lead into
        let inside: Vec<WorldId> = ship.iter()
            .flat_map(|entity| self.children.get(*entity).into_iter().flatten())
            .filter_map(|child| self.portals.get(*child).ok()?.leads_to())
            .collect();
        let on_board: u32 = self.on_board.iter().filter(|(in_world, _)| inside.contains(&in_world.0)).map(|(_, charge)| charge.0).sum();
        let mut holders: Vec<Entity> = ship.iter()
            .filter_map(|entity| match self.runs_on.get(*entity).ok()?.0 {
                Source::Handheld(player) => Some(player),
                Source::OnBoard(_) => None,
            })
            .collect();
        holders.sort();
        holders.dedup();
        on_board + holders.into_iter().map(handheld).sum::<u32>()
    }
}

/// Takes `per_second` charge for `seconds` from the battery a module `runs_on`, for what it is used for, as a ship's
/// drill or a drill station drilling. Only whole units are taken, and what is less than a unit yet is kept in `due`.
/// Nothing is taken in free mode.
pub(crate) fn drain_for_use(
    runs_on: Option<&RunsOn>,
    per_second: f32,
    seconds: f32,
    due: &mut f32,
    free: bool,
    batteries: &mut Query<&mut BatteryCharge>,
    players: &mut Query<&mut Player>,
) {
    *due += per_second * seconds;
    let whole = *due as u32;
    *due -= whole as f32;
    if whole == 0 || free {
        return;
    }
    match runs_on.map(|runs_on| runs_on.0) {
        Some(Source::OnBoard(battery)) => {
            if let Ok(mut charge) = batteries.get_mut(battery) {
                charge.0 = charge.0.saturating_sub(whole);
            }
        }
        Some(Source::Handheld(player)) => {
            if let Ok(mut player) = players.get_mut(player) {
                player.power = player.power.saturating_sub(whole as u16);
            }
        }
        None => {}
    }
}

/// A light on a module that pulses while the module is Powered. A child of the module.
/// Authored in RUBE as a circle sensor fixture with the custom property power_indicator.
#[derive(Component)]
struct PowerIndicator;

/// Where power comes from
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    /// An on-board battery, the interactable with a BatteryCharge
    OnBoard(Entity),
    /// The battery in a player's hands, with its charge in Player::power
    Handheld(Entity),
}

/// Spawns a power indicator at `center`, in meters from the middle of the module, which should be the middle of a pixel
/// of its art. Make it a child of the module.
pub(crate) fn spawn_power_indicator(commands: &mut Commands, id: WorldId, center: Vec2) -> Entity {
    commands.spawn((
        PowerIndicator,
        Sprite::from_color(INDICATOR_OFF, Vec2::splat(INDICATOR_SIZE)),
        // In front of the module's art
        Transform::from_translation((center * PIXELS_PER_METER).extend(0.1)),
        id.render_layers(),
    )).id()
}

/// Works out which battery each module runs on, drains the handheld batteries for it, and marks the modules that
/// have power
#[allow(clippy::too_many_arguments)]
pub(crate) fn distribute_power(
    mut commands: Commands,
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    // Charge each player's battery owes that is less than a whole unit yet
    mut drain_due: Local<HashMap<Entity, f32>>,
    modules: Query<(Entity, &InWorld, &Transform, Has<Powered>, Option<&Children>), With<UsesPower>>,
    portals: Query<&Interactable>,
    on_board: Query<(Entity, &InWorld, &BatteryCharge)>,
    mut players: Query<(Entity, &mut Player, &InWorld, &Transform)>,
    current_sources: Query<&RunsOn>,
    free: Res<FreePower>,
) {
    // What each source powers first, before power goes along tethers. On-board batteries come first, so a module
    // runs on its own battery when it has one with charge.
    let mut sources: Vec<(Source, Vec<Entity>)> = Vec::new();
    for (module, _, _, _, children) in &modules {
        // The on-board batteries are in the world the module's portal leads into
        let inside: Vec<WorldId> = children.into_iter().flatten()
            .filter_map(|child| portals.get(*child).ok()?.leads_to())
            .collect();
        let battery = on_board.iter()
            .find(|(_, in_world, charge)| charge.0 > 0 && inside.contains(&in_world.0));
        if let Some((battery, ..)) = battery {
            sources.push((Source::OnBoard(battery), vec![module]));
        }
    }
    for (entity, player, in_world, transform) in &players {
        if player.in_hands != Some(Equipment::Battery) || player.power == 0 {
            continue;
        }
        let position = transform.translation.truncate();
        let in_range = modules.iter()
            .filter(|(_, module_world, module_transform, ..)| {
                module_world.0 == in_world.0
                    && module_transform.translation.truncate().distance(position) < HANDHELD_RANGE * PIXELS_PER_METER
            })
            .map(|(module, ..)| module);
        // The player too, so power goes along a tether tied to her
        sources.push((Source::Handheld(entity), std::iter::once(entity).chain(in_range).collect()));
    }

    // Who is tethered to whom, both ways
    let mut tethers: HashMap<Entity, Vec<Entity>> = HashMap::new();
    for world in worlds.worlds.values() {
        for link in world.links.iter().filter(|link| link.kind.carries_power()) {
            let entity = |body: &BodyPtr<UserData>| body.borrow().get_user_data().and_then(|data| data.entity);
            if let (Some(a), Some(b)) = (entity(&link.a), entity(&link.b)) {
                tethers.entry(a).or_default().push(b);
                tethers.entry(b).or_default().push(a);
            }
        }
    }

    // Each module runs on the first source that reaches it
    let mut runs_on: HashMap<Entity, Source> = HashMap::new();
    for (source, start) in sources {
        let mut queue = VecDeque::from(start);
        let mut seen = HashSet::new();
        while let Some(entity) = queue.pop_front() {
            if !seen.insert(entity) {
                continue;
            }
            if modules.contains(entity) {
                runs_on.entry(entity).or_insert(source);
            }
            queue.extend(tethers.get(&entity).into_iter().flatten());
        }
    }

    // Every module drains the handheld battery it runs on
    let mut load: HashMap<Entity, u32> = HashMap::new();
    for source in runs_on.values().filter(|_| !free.0) {
        if let Source::Handheld(player) = source {
            *load.entry(*player).or_default() += 1;
        }
    }
    for (player, modules) in load {
        let due = drain_due.entry(player).or_default();
        *due += modules as f32 * HANDHELD_DRAIN_PER_SECOND * time.delta_secs();
        let whole = *due as u16;
        if whole == 0 {
            continue;
        }
        *due -= whole as f32;
        if let Ok((_, mut player, ..)) = players.get_mut(player) {
            player.power = player.power.saturating_sub(whole);
        }
    }

    for (module, _, _, has_power, _) in &modules {
        let source = runs_on.get(&module).copied();
        if source != current_sources.get(module).ok().map(|runs| runs.0) {
            match source {
                Some(source) => commands.entity(module).insert(RunsOn(source)),
                None => commands.entity(module).remove::<RunsOn>(),
            };
        }
        match (runs_on.contains_key(&module), has_power) {
            (true, false) => {
                commands.entity(module).insert(Powered);
            }
            (false, true) => {
                commands.entity(module).remove::<Powered>();
            }
            _ => {}
        }
    }
}

/// The power indicator of a module pulses while it has power, but not while it is derelict, see derelict.rs
fn pulse_power_indicators(
    time: Res<Time>,
    mut indicators: Query<(&ChildOf, &mut Sprite), With<PowerIndicator>>,
    powered: Query<(), (With<Powered>, Without<Derelict>)>,
) {
    // Goes from 0 to 1 and back, smoothly
    let pulse = 0.5 - 0.5 * (time.elapsed_secs() / PULSE_SECONDS * std::f32::consts::TAU).cos();
    for (parent, mut sprite) in &mut indicators {
        let on = if powered.contains(parent.parent()) { pulse } else { 0. };
        sprite.color = INDICATOR_OFF.mix(&INDICATOR_ON, on).into();
    }
}

/// An astronaut with the battery in its hands charges the batteries of the other astronauts in range from its own, up
/// to full, for as long as it has charge. With free power its own doesn't go down.
fn share_handheld_power(
    time: Res<Time>,
    free: Res<FreePower>,
    // Charge each astronaut is due that is less than a whole unit yet
    mut due: Local<HashMap<Entity, f32>>,
    mut players: Query<(Entity, &mut Player, &InWorld, &Transform)>,
) {
    let holders: Vec<(Entity, WorldId, Vec2)> = players.iter()
        .filter(|(_, player, ..)| player.in_hands == Some(Equipment::Battery) && player.power > 0)
        .map(|(entity, _, in_world, transform)| (entity, in_world.0, transform.translation.truncate()))
        .collect();
    for (holder, world, position) in holders {
        let in_range: Vec<Entity> = players.iter()
            .filter(|(entity, player, in_world, transform)| {
                *entity != holder
                    && in_world.0 == world
                    && player.room() > 0
                    && transform.translation.truncate().distance(position) < HANDHELD_RANGE * PIXELS_PER_METER
            })
            .map(|(entity, ..)| entity)
            .collect();
        for receiver in in_range {
            let Ok([(.., mut giver, _, _), (.., mut taker, _, _)]) = players.get_many_mut([holder, receiver]) else {
                continue;
            };
            let owed = due.entry(receiver).or_default();
            *owed += SHARE_PER_SECOND * time.delta_secs();
            let available = if free.0 { u16::MAX } else { giver.power };
            let whole = (*owed as u16).min(taker.room()).min(available);
            taker.power += whole;
            if !free.0 {
                giver.power -= whole;
            }
            // What couldn't be given isn't saved up for later
            *owed = (*owed - whole as f32).min(1.);
        }
    }
}

/// The on-board batteries of modules tethered or docked together share their charge: it flows from the fullest to the
/// emptiest, ON_BOARD_SHARE_PER_SECOND, until they are even. None of it is lost, and each keeps what it has when they
/// are parted.
fn share_on_board_charge(
    time: Res<Time>,
    worlds: NonSend<PhysicsWorlds>,
    // Charge due to flow that is less than a whole unit yet, the same for every group of batteries
    mut due: Local<f32>,
    modules: Query<(Entity, Option<&Children>), With<UsesPower>>,
    portals: Query<&Interactable>,
    mut on_board: Query<(Entity, &InWorld, &mut BatteryCharge)>,
) {
    *due += ON_BOARD_SHARE_PER_SECOND * time.delta_secs();
    let whole = *due as u32;
    if whole == 0 {
        return;
    }
    *due -= whole as f32;

    // The on-board battery of each module, which is in the world the module's portal leads into
    let battery_of: HashMap<Entity, Entity> = modules.iter()
        .filter_map(|(module, children)| {
            let inside: Vec<WorldId> = children.into_iter().flatten()
                .filter_map(|child| portals.get(*child).ok()?.leads_to())
                .collect();
            let (battery, ..) = on_board.iter().find(|(_, in_world, _)| inside.contains(&in_world.0))?;
            Some((module, battery))
        })
        .collect();

    let mut seen: HashSet<Entity> = HashSet::new();
    for &module in battery_of.keys() {
        if seen.contains(&module) {
            continue;
        }
        let group = tethered_to(&worlds, module);
        let mut batteries: Vec<Entity> = group.iter().filter_map(|entity| battery_of.get(entity).copied()).collect();
        seen.extend(group);
        batteries.sort();
        batteries.dedup();
        if batteries.len() < 2 {
            continue;
        }
        // A unit at a time from the fullest to the emptiest, so it evens out however many there are
        for _ in 0..whole {
            let charge = |battery: &Entity| on_board.get(*battery).map_or(0, |(.., charge)| charge.0);
            let (Some(fullest), Some(emptiest)) = (batteries.iter().max_by_key(|battery| charge(battery)), batteries.iter().min_by_key(|battery| charge(battery))) else {
                break;
            };
            if charge(fullest) < charge(emptiest) + 2 {
                break;
            }
            let Ok([(.., mut giver), (.., mut taker)]) = on_board.get_many_mut([*fullest, *emptiest]) else {
                break;
            };
            giver.0 -= 1;
            taker.0 += 1;
        }
    }
}

/// A faint ring round each astronaut whose battery is giving power, as far as it reaches
fn draw_handheld_range(players: Query<(&Player, &Transform)>, mut gizmos: Gizmos) {
    for (player, transform) in &players {
        if player.in_hands == Some(Equipment::Battery) && player.power > 0 {
            gizmos.circle_2d(transform.translation.truncate(), HANDHELD_RANGE * PIXELS_PER_METER, RANGE_COLOR);
        }
    }
}

pub struct PowerPlugin;

impl Plugin for PowerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (distribute_power, share_handheld_power, share_on_board_charge, pulse_power_indicators, draw_handheld_range));
    }
}
