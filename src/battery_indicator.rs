//! A battery indicator in the corner of each player's minimap, for the charge of the battery the astronaut carries.
//! It steps down from full to nearly empty, and when the battery runs empty it blinks EMPTY_PLAYS times and stays
//! empty, and again each time the astronaut tries to use something with it empty, but not while it is still blinking,
//! so holding the trigger doesn't restart it every frame. It is only there while the minimap shows a map, so not
//! behind a terminal or an inventory.
//! The on-board battery panels inside the modules show their charge with the same animation, and blink the same way
//! when they run empty, and again when an astronaut tries to charge from one that is empty.
//! Not here: the charge is in Player::power, see player.rs, and BatteryCharge, see interact.rs, and it is used up and
//! charged in power.rs and terminal.rs.

use bevy::prelude::*;

use crate::{
    camera::MINIMAP_SIZE,
    derelict,
    interact::{BatteryCharge, ON_BOARD_CAPACITY},
    inventory::InventoryScreen,
    player::{Player, PlayerParts},
    terminal::TerminalScreen,
};

pub(crate) const ART: &str = "4x/battery-animation.png";
pub(crate) const FRAME: UVec2 = UVec2::new(48, 52);
pub(crate) const SHEET: Sheet = Sheet { charge_frames: 8, empty_frames: 4 };
pub(crate) const FRAMES: u32 = (SHEET.charge_frames + SHEET.empty_frames) as u32;
// The blink plays this many times, and then it stays on the first frame of it
const EMPTY_PLAYS: usize = 2;
const EMPTY_FRAME_SECONDS: f32 = 0.15;
// How far its background is from the top left corner of the minimap, in pixels of the minimap
const MARGIN: f32 = 6.;
// The background round it, one pixel of the 1x art wider on every side
const PADDING: f32 = 4.;
/// Where the left edge and the bottom of its background are, in pixels of the minimap, for what goes under it
pub(crate) const BATTERY_INDICATOR_LEFT: f32 = MARGIN;
pub(crate) const BATTERY_INDICATOR_BOTTOM: f32 = MARGIN + FRAME.y as f32 + 2. * PADDING;
/// Where the right edge and the top of its background are, in pixels of the minimap, for what goes beside it
pub(crate) const BATTERY_INDICATOR_RIGHT: f32 = MARGIN + FRAME.x as f32 + 2. * PADDING;
pub(crate) const BATTERY_INDICATOR_TOP: f32 = MARGIN;
const BACKGROUND_COLOR: Color = Color::srgb(0x30 as f32 / 255., 0x62 as f32 / 255., 0x30 as f32 / 255.);

/// A player tried to use something that runs on its battery, and the battery is empty. Or the entity is an on-board
/// battery that a player tried to charge from, and it is empty.
#[derive(Message)]
pub(crate) struct BatteryEmpty(pub(crate) Entity);

/// A battery indicator started blinking, see BatteryEmpty
#[derive(Message)]
pub(crate) struct BatteryBlinked;

/// The frames of a battery animation in a row: the first `charge_frames` go from full to nearly empty, and the
/// `empty_frames` after them blink when it runs empty
#[derive(Clone, Copy)]
pub(crate) struct Sheet {
    pub(crate) charge_frames: usize,
    pub(crate) empty_frames: usize,
}

impl Sheet {
    /// How long the blink takes, all its plays
    fn blink_seconds(self) -> f32 {
        (self.empty_frames * EMPTY_PLAYS) as f32 * EMPTY_FRAME_SECONDS
    }
}

/// How long ago a battery ran empty, while it is empty, for an animation in `sheet`
pub(crate) struct EmptySeconds {
    sheet: Sheet,
    seconds: Option<f32>,
    /// The next blink makes no sound
    silent: bool,
}

impl EmptySeconds {
    pub(crate) fn new(sheet: Sheet) -> Self {
        Self { sheet, seconds: None, silent: false }
    }

    /// As if it had blinked already, so a battery that is empty from the start doesn't blink
    pub(crate) fn blinked(sheet: Sheet) -> Self {
        Self { seconds: Some(sheet.blink_seconds()), ..Self::new(sheet) }
    }

    /// Blinks without a sound if the battery is empty from the start, as the players' are
    fn silent(sheet: Sheet) -> Self {
        Self { silent: true, ..Self::new(sheet) }
    }

    /// Blinks again, unless it is still blinking
    fn restart(&mut self) {
        if self.seconds.is_some_and(|seconds| seconds >= self.sheet.blink_seconds()) {
            self.seconds = None;
        }
    }

    /// The frame for a battery with `charge` out of `capacity`, `delta` seconds after the last one. Writes
    /// BatteryBlinked to `blinked` as it starts blinking, if it is given one.
    pub(crate) fn frame(
        &mut self,
        charge: u32,
        capacity: u32,
        delta: f32,
        blinked: Option<&mut MessageWriter<BatteryBlinked>>,
    ) -> usize {
        let Sheet { charge_frames, empty_frames } = self.sheet;
        if charge > 0 {
            self.seconds = None;
            self.silent = false;
            // Can be over the capacity after the battery is put away, see Player::power
            let used = (1. - charge as f32 / capacity as f32).max(0.);
            return ((used * charge_frames as f32) as usize).min(charge_frames - 1);
        }
        // Counts on while it is covered too, so it doesn't blink again later
        if self.seconds.is_none() && !std::mem::take(&mut self.silent) && let Some(blinked) = blinked {
            blinked.write(BatteryBlinked);
        }
        let seconds = self.seconds.get_or_insert(0.);
        *seconds += delta;
        let step = (*seconds / EMPTY_FRAME_SECONDS) as usize;
        charge_frames + if *seconds < self.sheet.blink_seconds() { step % empty_frames } else { 0 }
    }
}

/// A player's battery indicator
#[derive(Component)]
struct BatteryIndicator {
    /// The background, with the image of the battery as its child
    node: Entity,
    image: Entity,
    empty_seconds: EmptySeconds,
}

/// The empty blink of an on-board battery panel, whose sprite is the animation, see interact.rs
#[derive(Component)]
struct OnBoardBattery(EmptySeconds);

/// Every new player gets a battery indicator on its minimap
fn add_battery_indicators(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    players: Query<(Entity, &PlayerParts), Added<PlayerParts>>,
) {
    let screen = MINIMAP_SIZE.as_vec2();
    // The ui is laid out in the minimap's viewport, so it is placed in parts of it
    let percent = |part: f32, whole: f32| Val::Percent(part / whole * 100.);
    for (player, parts) in &players {
        let layout = layouts.add(TextureAtlasLayout::from_grid(FRAME, FRAMES, 1, None, None));
        let image = commands.spawn((
            ImageNode::from_atlas_image(asset_server.load(ART), TextureAtlas { layout, index: 0 }),
            Node {
                position_type: PositionType::Absolute,
                left: percent(PADDING, FRAME.x as f32 + 2. * PADDING),
                top: percent(PADDING, FRAME.y as f32 + 2. * PADDING),
                width: percent(FRAME.x as f32, FRAME.x as f32 + 2. * PADDING),
                height: percent(FRAME.y as f32, FRAME.y as f32 + 2. * PADDING),
                ..default()
            },
        )).id();
        let node = commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: percent(MARGIN, screen.x),
                top: percent(MARGIN, screen.y),
                width: percent(FRAME.x as f32 + 2. * PADDING, screen.x),
                height: percent(FRAME.y as f32 + 2. * PADDING, screen.y),
                ..default()
            },
            BackgroundColor(BACKGROUND_COLOR),
            UiTargetCamera(parts.minimap),
        )).add_child(image).id();
        commands.entity(player).insert(BatteryIndicator { node, image, empty_seconds: EmptySeconds::silent(SHEET) });
    }
}

/// Shows how much charge is left, or blinks once it has run out. Hidden while a screen covers the map.
fn show_battery_charge(
    time: Res<Time>,
    mut tried_empty: MessageReader<BatteryEmpty>,
    mut blinked: MessageWriter<BatteryBlinked>,
    mut players: Query<(&Player, &TerminalScreen, &InventoryScreen, &mut BatteryIndicator)>,
    mut nodes: Query<&mut Visibility, With<Node>>,
    mut images: Query<&mut ImageNode>,
) {
    for BatteryEmpty(player) in tried_empty.read() {
        if let Ok((player, _, _, mut indicator)) = players.get_mut(*player)
            && player.power == 0
        {
            indicator.empty_seconds.restart();
        }
    }

    for (player, terminal, inventory, mut indicator) in &mut players {
        let (Ok(mut visibility), Ok(mut image)) = (nodes.get_mut(indicator.node), images.get_mut(indicator.image)) else {
            continue;
        };
        let covered = terminal.open || inventory.is_open();
        visibility.set_if_neq(if covered { Visibility::Hidden } else { Visibility::Inherited });

        let frame = indicator.empty_seconds.frame(player.power as u32, player.capacity() as u32, time.delta_secs(), Some(&mut blinked));
        if let Some(atlas) = &mut image.texture_atlas
            && atlas.index != frame
        {
            atlas.index = frame;
        }
    }
}

/// Every new on-board battery blinks when it runs empty, but not one that is empty from the start
fn add_on_board_batteries(mut commands: Commands, batteries: Query<(Entity, &BatteryCharge), Added<BatteryCharge>>) {
    for (entity, charge) in &batteries {
        let empty_seconds = if charge.0 == 0 { EmptySeconds::blinked(SHEET) } else { EmptySeconds::new(SHEET) };
        commands.entity(entity).insert(OnBoardBattery(empty_seconds));
    }
}

/// Shows how much charge each on-board battery has left, or blinks once it has run out
fn show_on_board_charge(
    time: Res<Time>,
    mut tried_empty: MessageReader<BatteryEmpty>,
    mut blinked: MessageWriter<BatteryBlinked>,
    mut batteries: Query<(&BatteryCharge, &mut OnBoardBattery, &mut Sprite)>,
) {
    for BatteryEmpty(battery) in tried_empty.read() {
        if let Ok((charge, mut battery, _)) = batteries.get_mut(*battery)
            && charge.0 == 0
        {
            battery.0.restart();
        }
    }

    for (charge, mut battery, mut sprite) in &mut batteries {
        let frame = battery.0.frame(charge.0, ON_BOARD_CAPACITY, time.delta_secs(), Some(&mut blinked));
        if let Some(atlas) = &mut sprite.texture_atlas
            && atlas.index != frame
        {
            atlas.index = frame;
        }
    }
}

pub(crate) struct BatteryIndicatorPlugin;

impl Plugin for BatteryIndicatorPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BatteryEmpty>()
            .add_message::<BatteryBlinked>()
            .add_systems(Update, (
                (add_battery_indicators, show_battery_charge).chain(),
                // After a derelict's battery is emptied, so it is empty from the start and doesn't blink
                (add_on_board_batteries, show_on_board_charge).chain().after(derelict::empty_derelict_batteries),
            ));
    }
}
