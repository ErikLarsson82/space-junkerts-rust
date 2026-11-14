//! The starting cargo module shows how its ship is doing on its hull, with cargo-module-hud drawn over its art: small
//! bars for the raw materials the whole ship stores, see material_bars.rs, a tiny battery for its on-board battery,
//! which steps down and blinks when it runs empty like the other battery animations, and a lightning bolt that lights
//! up while the ship makes power. The big bolt that is the art of the generator module lights up the same way.
//! A ship makes power while one of its generators is active, oxidizing ice into fuel or burning fuel into charge, or
//! while someone turns one of its handcranks. Anything tethered or docked counts, as the on-board batteries share
//! their charge, so the lifeboat and the generator module light up together.
//! The battery module shows the charge of its on-board battery on its hull, with the full size battery animation.
//! Not here: the generator is in generator.rs, the handcrank in terminal.rs, and the on-board battery in interact.rs.

use std::collections::HashSet;

use bevy::prelude::*;

use crate::{
    battery_indicator::{self, EmptySeconds, Sheet},
    derelict::RoleArt,
    generator::Generator,
    interact::{BatteryCharge, Interactable, ON_BOARD_CAPACITY},
    material_bars::{ART_PIXEL, Bar, BarLayout, BarSprites, fill_bar_sprites, ship_materials, spawn_bar_sprites},
    module_roles::ModuleRole,
    physics::{InWorld, PhysicsWorlds},
    player::Player,
    spacecraft::tethered_to,
    storage::RawStorage,
    terminal::TerminalScreen,
};

// The art of the generator module, see module_roles.rs, with its bolt lit
const GENERATOR_MODULE_ART: &str = "4x/generator-module.png";
const GENERATOR_MODULE_ON_ART: &str = "4x/generator-module-on.png";

const HUD_ART: &str = "4x/cargo-module-hud.png";
const BATTERY_ART: &str = "4x/battery_animation_tiny.png";
const GENERATION_ON_ART: &str = "4x/electrical-generation-on.png";
const GENERATION_OFF_ART: &str = "4x/electrical-generation-off.png";

// Everything here is in pixels of the 1x art, from the top left of the hud, which is drawn on the middle of the
// module's 20 pixels wide art, inside its frame
const HUD_SIZE: Vec2 = Vec2::new(16., 16.);
/// The bars down the top left of the hud
const HUD_BARS: BarLayout = BarLayout { lefts: [1., 3., 5.], size: Vec2::new(1., 6.), bottom: 9., background: HUD_SIZE };
// Where the top left pixel of the tiny battery is, and of the lightning bolt, and how big they are
const BATTERY_AT: Vec2 = Vec2::new(7., 7.);
const BATTERY_SIZE: Vec2 = Vec2::new(8., 8.);
const GENERATION_AT: Vec2 = Vec2::new(1., 8.);
const GENERATION_SIZE: Vec2 = Vec2::new(5., 7.);
// The tiny battery has 4 frames from full to nearly empty, then an empty one and one with a cross. It blinks between
// the cross and the empty one, and stays on the cross, as the big battery animation does, see BATTERY_FRAMES.
const BATTERY_SHEET: Sheet = Sheet { charge_frames: 4, empty_frames: 2 };
const BATTERY_ART_FRAMES: u32 = 6;
// The frame of the art for each frame of BATTERY_SHEET: the cross first of the two empty ones, as the blink stays
// on its first frame
const BATTERY_FRAMES: [usize; BATTERY_ART_FRAMES as usize] = [0, 1, 2, 3, 5, 4];
// In front of the module's art, and behind its power indicator and docking ports at 0.1
const HUD_Z: f32 = 0.05;

/// A module that shows how its ship is doing on its hull
#[derive(Component)]
pub(crate) struct ModuleHud;

/// The parts of the hud of a module, its children, and how long its battery has been empty
#[derive(Component)]
struct HudParts {
    bars: BarSprites,
    battery: Entity,
    generation: Entity,
    empty_seconds: EmptySeconds,
}

#[derive(Resource)]
struct HudArt {
    generation_on: Handle<Image>,
    generation_off: Handle<Image>,
    generator_module: Handle<Image>,
    generator_module_on: Handle<Image>,
}

fn load_hud_art(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(HudArt {
        generation_on: asset_server.load(GENERATION_ON_ART),
        generation_off: asset_server.load(GENERATION_OFF_ART),
        generator_module: asset_server.load(GENERATOR_MODULE_ART),
        generator_module_on: asset_server.load(GENERATOR_MODULE_ON_ART),
    });
}

/// What makes power right now: the active generators, and the modules whose handcrank someone is turning, which are
/// the modules the cranking astronauts are inside of
fn power_makers(
    generators: &Query<(Entity, &Generator)>,
    screens: &Query<(&TerminalScreen, &InWorld)>,
    portals: &Query<(&Interactable, &ChildOf)>,
) -> HashSet<Entity> {
    let cranked = screens.iter()
        .filter(|(screen, _)| screen.handcranking())
        .filter_map(|(_, in_world)| {
            portals.iter().find(|(portal, _)| portal.leads_to() == Some(in_world.0)).map(|(_, parent)| parent.parent())
        });
    generators.iter()
        .filter(|(_, generator)| generator.active())
        .map(|(module, _)| module)
        .chain(cranked)
        .collect()
}

/// The ship `module` is part of makes power, see power_makers
fn makes_power(worlds: &PhysicsWorlds, module: Entity, makers: &HashSet<Entity>) -> bool {
    !makers.is_empty() && tethered_to(worlds, module).iter().any(|entity| makers.contains(entity))
}

/// The full size battery animation on the hull of the battery module, which shows the charge of its on-board battery as
/// its battery panel inside does. A child of the module, with RoleArt, so it is hidden while the module is derelict.
#[derive(Component)]
pub(crate) struct HullBattery(EmptySeconds);

impl HullBattery {
    /// The battery of a derelict starts out empty, so it doesn't blink from the start
    pub(crate) fn new() -> Self {
        Self(EmptySeconds::blinked(battery_indicator::SHEET))
    }
}

/// Steps the battery on each battery module's hull by the charge of its on-board battery, and blinks it when that runs
/// empty, silently, as the battery panel inside blinks with a sound of its own
fn show_hull_batteries(
    time: Res<Time>,
    modules: Query<&Children, With<ModuleRole>>,
    portals: Query<&Interactable>,
    batteries: Query<(&InWorld, &BatteryCharge)>,
    mut hull_batteries: Query<(&mut HullBattery, &mut Sprite)>,
) {
    for children in &modules {
        // The on-board battery is in the world the module's portal leads into
        let inside: Vec<_> = children.iter().filter_map(|child| portals.get(child).ok()?.leads_to()).collect();
        let Some(charge) = batteries.iter().find(|(in_world, _)| inside.contains(&in_world.0)).map(|(_, charge)| charge.0) else {
            continue;
        };
        for child in children {
            let Ok((mut hull_battery, mut sprite)) = hull_batteries.get_mut(*child) else {
                continue;
            };
            let frame = hull_battery.0.frame(charge, ON_BOARD_CAPACITY, time.delta_secs(), None);
            if let Some(atlas) = &mut sprite.texture_atlas
                && atlas.index != frame
            {
                atlas.index = frame;
            }
        }
    }
}

/// Lights the bolt that is the art of each generator module while its ship makes power
fn light_generator_modules(
    art: Res<HudArt>,
    worlds: NonSend<PhysicsWorlds>,
    modules: Query<(Entity, &ModuleRole, &Children)>,
    generators: Query<(Entity, &Generator)>,
    screens: Query<(&TerminalScreen, &InWorld)>,
    hatches: Query<(&Interactable, &ChildOf)>,
    mut role_art: Query<&mut Sprite, With<RoleArt>>,
) {
    let makers = power_makers(&generators, &screens, &hatches);
    for (module, role, children) in &modules {
        if *role != ModuleRole::Generator {
            continue;
        }
        let image = if makes_power(&worlds, module, &makers) { &art.generator_module_on } else { &art.generator_module };
        for child in children {
            if let Ok(mut sprite) = role_art.get_mut(*child)
                && sprite.image != *image
            {
                sprite.image = image.clone();
            }
        }
    }
}

/// Where the middle of something at `at`, `size` big on the hud, is from the middle of the module, in bevy world units
fn on_hud(at: Vec2, size: Vec2) -> Vec2 {
    Vec2::new(at.x + size.x / 2. - HUD_SIZE.x / 2., HUD_SIZE.y / 2. - at.y - size.y / 2.) * ART_PIXEL
}

/// Every new module with a ModuleHud gets the hud drawn over it, with its parts
fn add_module_huds(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    art: Res<HudArt>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    modules: Query<(Entity, &InWorld), Added<ModuleHud>>,
) {
    for (module, in_world) in &modules {
        let layers = in_world.0.render_layers();
        let hud = commands.spawn((
            Sprite::from_image(asset_server.load(HUD_ART)),
            Transform::from_xyz(0., 0., HUD_Z),
            layers.clone(),
        )).id();
        let bars = spawn_bar_sprites(&mut commands, &HUD_BARS, Vec2::ZERO, HUD_Z + 0.01, layers.clone());
        let frame = (BATTERY_SIZE * ART_PIXEL).as_uvec2();
        let layout = layouts.add(TextureAtlasLayout::from_grid(frame, BATTERY_ART_FRAMES, 1, None, None));
        let battery = commands.spawn((
            Sprite::from_atlas_image(asset_server.load(BATTERY_ART), TextureAtlas { layout, index: 0 }),
            Transform::from_translation(on_hud(BATTERY_AT, BATTERY_SIZE).extend(HUD_Z + 0.01)),
            layers.clone(),
        )).id();
        let generation = commands.spawn((
            Sprite::from_image(art.generation_off.clone()),
            Transform::from_translation(on_hud(GENERATION_AT, GENERATION_SIZE).extend(HUD_Z + 0.01)),
            layers,
        )).id();
        let mut children = vec![hud, battery, generation];
        children.extend(bars.bars);
        commands.entity(module).add_children(&children).insert(HudParts {
            bars,
            battery,
            generation,
            empty_seconds: EmptySeconds::new(BATTERY_SHEET),
        });
    }
}

/// Fills the bars of each hud, steps its battery by the charge of the module's on-board battery, and lights its
/// lightning bolt while the generator is active
#[allow(clippy::too_many_arguments)]
fn show_module_huds(
    time: Res<Time>,
    art: Res<HudArt>,
    worlds: NonSend<PhysicsWorlds>,
    mut modules: Query<(Entity, &mut HudParts, &Children)>,
    generators: Query<(Entity, &Generator)>,
    screens: Query<(&TerminalScreen, &InWorld)>,
    hatches: Query<(&Interactable, &ChildOf)>,
    portals: Query<&Interactable>,
    batteries: Query<(&InWorld, &BatteryCharge)>,
    storages: Query<&RawStorage, Without<Player>>,
    mut bar_sprites: Query<(&mut Sprite, &mut Transform), With<Bar>>,
    mut sprites: Query<(&mut Sprite, &mut Visibility), Without<Bar>>,
) {
    let makers = power_makers(&generators, &screens, &hatches);
    for (module, mut parts, children) in &mut modules {
        fill_bar_sprites(&parts.bars, ship_materials(&worlds, module, &storages), &mut bar_sprites);

        // The on-board battery is in the world the module's portal leads into
        let inside: Vec<_> = children.iter().filter_map(|child| portals.get(child).ok()?.leads_to()).collect();
        let charge = batteries.iter().find(|(in_world, _)| inside.contains(&in_world.0)).map(|(_, charge)| charge.0);
        if let Ok((mut sprite, mut visibility)) = sprites.get_mut(parts.battery) {
            // Without a battery only the outline on the hud shows. Silent, as the battery panel inside blinks with a
            // sound of its own.
            let frame = charge.map(|charge| parts.empty_seconds.frame(charge, ON_BOARD_CAPACITY, time.delta_secs(), None));
            let frame = frame.map(|frame| BATTERY_FRAMES[frame]);
            visibility.set_if_neq(if frame.is_some() { Visibility::Inherited } else { Visibility::Hidden });
            if let (Some(frame), Some(atlas)) = (frame, &mut sprite.texture_atlas)
                && atlas.index != frame
            {
                atlas.index = frame;
            }
        }

        if let Ok((mut sprite, _)) = sprites.get_mut(parts.generation) {
            let image = if makes_power(&worlds, module, &makers) { &art.generation_on } else { &art.generation_off };
            if sprite.image != *image {
                sprite.image = image.clone();
            }
        }
    }
}

pub(crate) struct ModuleHudPlugin;

impl Plugin for ModuleHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_hud_art)
            .add_systems(Update, ((add_module_huds, show_module_huds).chain(), light_generator_modules, show_hull_batteries));
    }
}
