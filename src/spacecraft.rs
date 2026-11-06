//! The spacecraft the astronauts build to travel away in, the end goal of the game. For now its parts are only built
//! at a terminal, and it travels once it has every part and enough ice for fuel in the ship modules. Travelling only
//! shows a victory for VICTORY_SECONDS, and the game carries on.
//! Not here: the terminal menus are in terminal.rs, and the victory music is played in audio.rs.

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::prelude::*;
use box2d_rs::b2_body::BodyPtr;

use crate::physics::{LinkKind, PhysicsWorlds, RawMaterial, UserData};

// The spacecraft needs this much ice for fuel to travel, or none in free mode
const ICE_FOR_FUEL: u32 = 20;
// How long the victory is shown, before the music fades
pub(crate) const VICTORY_SECONDS: f32 = 3.;
const VICTORY_TEXT: &str = "Victory!";
const VICTORY_SIZE: f32 = 96.;
const VICTORY_COLOR: Color = Color::WHITE;

/// The parts of the spacecraft
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SpacecraftPart {
    Cockpit,
    Engine,
}

impl SpacecraftPart {
    pub(crate) const ALL: [SpacecraftPart; 2] = [SpacecraftPart::Cockpit, SpacecraftPart::Engine];

    pub(crate) fn name(self) -> &'static str {
        match self {
            SpacecraftPart::Cockpit => "Cockpit",
            SpacecraftPart::Engine => "Engine",
        }
    }

    /// The raw materials it takes from the ship module's storage, and how many of each
    pub(crate) fn cost(self) -> &'static [(RawMaterial, u32)] {
        use RawMaterial::{ElectronicCircuit, Metal};
        match self {
            SpacecraftPart::Cockpit => &[(Metal, 6), (ElectronicCircuit, 2)],
            SpacecraftPart::Engine => &[(Metal, 8), (ElectronicCircuit, 1)],
        }
    }
}

/// Which parts of the spacecraft are built
#[derive(Resource, Default)]
pub(crate) struct Spacecraft([bool; SpacecraftPart::ALL.len()]);

impl Spacecraft {
    pub(crate) fn has(&self, part: SpacecraftPart) -> bool {
        self.0[part as usize]
    }

    pub(crate) fn build(&mut self, part: SpacecraftPart) {
        self.0[part as usize] = true;
    }

    /// It has every part, and enough fuel to travel
    pub(crate) fn can_travel(&self, fuel: Fuel) -> bool {
        self.0.iter().all(|&built| built) && fuel.is_enough()
    }
}

/// The ice for fuel there is, and how much the spacecraft needs to travel
#[derive(Clone, Copy)]
pub(crate) struct Fuel {
    pub(crate) ice: u32,
    pub(crate) needed: u32,
}

impl Fuel {
    /// In free mode the spacecraft needs no fuel
    pub(crate) fn new(ice: u32, free: bool) -> Self {
        Self { ice, needed: if free { 0 } else { ICE_FOR_FUEL } }
    }

    pub(crate) fn is_enough(self) -> bool {
        self.ice >= self.needed
    }
}

/// The spacecraft travelled away
#[derive(Message)]
pub(crate) struct Victory;

/// The ice for fuel: what `module` stores, and what every module tethered to it stores. `ice_in` gives the ice an
/// entity stores, or None for anything that isn't a ship module.
pub(crate) fn tethered_ice(worlds: &PhysicsWorlds, module: Entity, ice_in: impl Fn(Entity) -> Option<u32>) -> u32 {
    tethered_to(worlds, module).into_iter().filter_map(ice_in).sum()
}

/// `module` first, and then everything tethered to it, tether by tether, as power goes along them. Through anything
/// tethered, as an astronaut holding two tethers, so it can be more than ship modules.
pub(crate) fn tethered_to(worlds: &PhysicsWorlds, module: Entity) -> Vec<Entity> {
    let mut tethers: HashMap<Entity, Vec<Entity>> = HashMap::new();
    for world in worlds.worlds.values() {
        for link in world.links.iter().filter(|link| link.kind == LinkKind::Tether) {
            let entity = |body: &BodyPtr<UserData>| body.borrow().get_user_data().and_then(|data| data.entity);
            if let (Some(a), Some(b)) = (entity(&link.a), entity(&link.b)) {
                tethers.entry(a).or_default().push(b);
                tethers.entry(b).or_default().push(a);
            }
        }
    }

    let mut queue = VecDeque::from([module]);
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    while let Some(entity) = queue.pop_front() {
        if !seen.insert(entity) {
            continue;
        }
        found.push(entity);
        queue.extend(tethers.get(&entity).into_iter().flatten());
    }
    found
}

/// The victory text, gone after VICTORY_SECONDS
#[derive(Component)]
struct VictoryText(Timer);

fn show_victory(mut commands: Commands, mut victories: MessageReader<Victory>, shown: Query<Entity, With<VictoryText>>) {
    if victories.read().count() == 0 {
        return;
    }
    // Another victory starts it over
    for text in &shown {
        commands.entity(text).despawn();
    }
    commands.spawn((
        VictoryText(Timer::from_seconds(VICTORY_SECONDS, TimerMode::Once)),
        Node {
            width: Val::Percent(100.),
            height: Val::Percent(100.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        // In front of the rest of the ui
        GlobalZIndex(20),
        children![(
            Text::new(VICTORY_TEXT),
            TextFont { font_size: FontSize::Px(VICTORY_SIZE), ..default() },
            TextColor(VICTORY_COLOR),
        )],
    ));
}

fn hide_victory(mut commands: Commands, time: Res<Time>, mut shown: Query<(Entity, &mut VictoryText)>) {
    for (entity, mut text) in &mut shown {
        if text.0.tick(time.delta()).just_finished() {
            commands.entity(entity).despawn();
        }
    }
}

pub(crate) struct SpacecraftPlugin;

impl Plugin for SpacecraftPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Spacecraft>()
            .add_message::<Victory>()
            .add_systems(Update, (show_victory, hide_victory).chain());
    }
}
