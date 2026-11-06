//! A battery indicator in the corner of each player's minimap, for the charge of the battery the astronaut carries.
//! It steps down from full to nearly empty, and when the battery runs empty it blinks EMPTY_PLAYS times and stays
//! empty, and again each time the astronaut tries to use something with it empty, but not while it is still blinking,
//! so holding the trigger doesn't restart it every frame. It is only there while the minimap shows a map, so not
//! behind a terminal or an inventory.
//! Not here: the charge is in Player::power, see player.rs, and it is used up and charged in power.rs and terminal.rs.

use bevy::prelude::*;

use crate::{
    camera::MINIMAP_SIZE,
    inventory::InventoryScreen,
    player::{Player, PlayerParts},
    terminal::TerminalScreen,
};

const ART: &str = "4x/battery-animation.png";
const FRAME: UVec2 = UVec2::new(48, 52);
// The first CHARGE_FRAMES go from full to nearly empty, and the EMPTY_FRAMES after them blink when it runs empty
const CHARGE_FRAMES: usize = 8;
const EMPTY_FRAMES: usize = 4;
// The blink plays this many times, and then it stays on the first frame of it
const EMPTY_PLAYS: usize = 2;
const EMPTY_FRAME_SECONDS: f32 = 0.15;
const BLINK_SECONDS: f32 = (EMPTY_FRAMES * EMPTY_PLAYS) as f32 * EMPTY_FRAME_SECONDS;
// How far its background is from the top left corner of the minimap, in pixels of the minimap
const MARGIN: f32 = 6.;
// The background round it, one pixel of the 1x art wider on every side
const PADDING: f32 = 4.;
const BACKGROUND_COLOR: Color = Color::srgb(0x30 as f32 / 255., 0x62 as f32 / 255., 0x30 as f32 / 255.);

/// A player tried to use something that runs on its battery, and the battery is empty
#[derive(Message)]
pub(crate) struct BatteryEmpty(pub(crate) Entity);

/// A battery indicator started blinking, see BatteryEmpty
#[derive(Message)]
pub(crate) struct BatteryBlinked;

/// A player's battery indicator, and how long ago its battery ran empty, while it is empty
#[derive(Component)]
struct BatteryIndicator {
    /// The background, with the image of the battery as its child
    node: Entity,
    image: Entity,
    empty_seconds: Option<f32>,
}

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
        let layout = layouts.add(TextureAtlasLayout::from_grid(FRAME, (CHARGE_FRAMES + EMPTY_FRAMES) as u32, 1, None, None));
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
        commands.entity(player).insert(BatteryIndicator { node, image, empty_seconds: None });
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
            && indicator.empty_seconds.is_some_and(|seconds| seconds >= BLINK_SECONDS)
        {
            indicator.empty_seconds = None;
        }
    }

    for (player, terminal, inventory, mut indicator) in &mut players {
        let (Ok(mut visibility), Ok(mut image)) = (nodes.get_mut(indicator.node), images.get_mut(indicator.image)) else {
            continue;
        };
        let covered = terminal.open || inventory.is_open();
        visibility.set_if_neq(if covered { Visibility::Hidden } else { Visibility::Inherited });

        let frame = if player.power > 0 {
            indicator.empty_seconds = None;
            // Can be over the capacity after the battery is put away, see Player::power
            let used = (1. - player.power as f32 / player.capacity() as f32).max(0.);
            ((used * CHARGE_FRAMES as f32) as usize).min(CHARGE_FRAMES - 1)
        } else {
            // Counts on while it is covered too, so it doesn't blink again later
            let seconds = indicator.empty_seconds.get_or_insert_with(|| {
                blinked.write(BatteryBlinked);
                0.
            });
            *seconds += time.delta_secs();
            let step = (*seconds / EMPTY_FRAME_SECONDS) as usize;
            CHARGE_FRAMES + if *seconds < BLINK_SECONDS { step % EMPTY_FRAMES } else { 0 }
        };
        if let Some(atlas) = &mut image.texture_atlas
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
            .add_systems(Update, (add_battery_indicators, show_battery_charge).chain());
    }
}
