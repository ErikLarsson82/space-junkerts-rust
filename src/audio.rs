//! Music and sound effects. The music plays for the first INTRO_SECONDS and then fades out. After that there is
//! always an ambience loop, the hum of a module while the main view shows an inside, and the void of deep space
//! while it shows deep space. The sound effects play when an astronaut goes through a hatch, opens a screen at a
//! panel, takes equipment from a cargo spot, hits something, or is stunned.
//! Everything here listens to what other systems have done: MainView, InWorld, TerminalScreen, the hit log,
//! Stunned and PickedUp.

use std::collections::{HashMap, HashSet};

use bevy::{audio::Volume, prelude::*};

use crate::{
    camera::MainView,
    inventory::PickedUp,
    physics::{self, InWorld, PhysicsWorlds, WorldId, prefab_mass},
    player::{ASTRONAUT_PATH, Player},
    stun::Stunned,
    terminal::TerminalScreen,
};

const MUSIC_PATH: &str = "music/moebius-2.mp3";
const HUM_PATH: &str = "sfx/cockpit-idle-hum-loop.wav";
const VOID_PATH: &str = "sfx/deep-space-void-tension-loop.wav";
const AIRLOCK_PATH: &str = "sfx/airlock-cycle-close.wav";
const IMPACT_PATH: &str = "sfx/impact-station-wall-2.wav";
const TYPING_PATH: &str = "sfx/keyboard-typing-burst-1.wav";
const STUN_PATH: &str = "sfx/railgun-shot-3.wav";
const STUN_UNTIL_REVIVED_PATH: &str = "sfx/railgun-shot-2.wav";
const PICK_UP_PATH: &str = "sfx/railgun-magazine-insert.wav";

// The music plays this long from the start, and then fades out over MUSIC_FADE_SECONDS
const INTRO_SECONDS: f32 = 10.;
const MUSIC_FADE_SECONDS: f32 = 3.;
// How fast an ambience loop fades in or out when the main view changes world, in seconds from silent to full
const AMBIENCE_FADE_SECONDS: f32 = 1.5;
const HUM_VOLUME: f32 = 0.6;
const VOID_VOLUME: f32 = 0.6;

// An astronaut that changes speed by less than this in a hit makes no sound, in m/s. It keeps resting against a
// wall quiet.
const IMPACT_MIN_SPEED: f32 = 0.5;
// A hit that changes its speed by this much is at full volume, in m/s
const IMPACT_FULL_SPEED: f32 = 4.;
// One astronaut makes at most one impact sound this often, in seconds, as a bounce is hits over several steps
const IMPACT_COOLDOWN_SECONDS: f32 = 0.25;

/// The music that plays at the start
#[derive(Component)]
struct Music;

/// A loop that plays at `volume` while the main view shows the kind of world it is for
#[derive(Component)]
struct Ambience {
    inside: bool,
    volume: f32,
}

/// The sounds that are played again and again, loaded once
#[derive(Resource)]
struct Sounds {
    airlock: Handle<AudioSource>,
    impact: Handle<AudioSource>,
    typing: Handle<AudioSource>,
    stun: Handle<AudioSource>,
    stun_until_revived: Handle<AudioSource>,
    pick_up: Handle<AudioSource>,
}

/// The mass of an astronaut, in kg, to tell how hard a hit was for her
#[derive(Resource)]
struct AstronautMass(f32);

fn start_audio(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((Music, AudioPlayer::new(asset_server.load(MUSIC_PATH)), PlaybackSettings::DESPAWN));
    // Both loops play from the start, silent until their turn, so they only ever fade
    for (path, inside, volume) in [(HUM_PATH, true, HUM_VOLUME), (VOID_PATH, false, VOID_VOLUME)] {
        commands.spawn((
            Ambience { inside, volume },
            AudioPlayer::new(asset_server.load(path)),
            PlaybackSettings { volume: Volume::SILENT, ..PlaybackSettings::LOOP },
        ));
    }
    commands.insert_resource(Sounds {
        airlock: asset_server.load(AIRLOCK_PATH),
        impact: asset_server.load(IMPACT_PATH),
        typing: asset_server.load(TYPING_PATH),
        stun: asset_server.load(STUN_PATH),
        stun_until_revived: asset_server.load(STUN_UNTIL_REVIVED_PATH),
        pick_up: asset_server.load(PICK_UP_PATH),
    });
    commands.insert_resource(AstronautMass(prefab_mass(ASTRONAUT_PATH)));
}

/// Plays a sound once at `volume`, on an entity of its own that is gone when it ends
fn play(commands: &mut Commands, sound: &Handle<AudioSource>, volume: f32) {
    commands.spawn((
        AudioPlayer::new(sound.clone()),
        PlaybackSettings { volume: Volume::Linear(volume), ..PlaybackSettings::DESPAWN },
    ));
}

/// Fades the music out after INTRO_SECONDS, and stops it once it is silent
fn fade_music(mut commands: Commands, time: Res<Time>, mut music: Query<(Entity, &mut AudioSink), With<Music>>) {
    let fade = (time.elapsed_secs() - INTRO_SECONDS) / MUSIC_FADE_SECONDS;
    for (entity, mut sink) in &mut music {
        if fade >= 1. {
            commands.entity(entity).despawn();
        } else if fade > 0. {
            sink.set_volume(Volume::Linear(1. - fade));
        }
    }
}

/// Fades in the loop for the world the main view shows, and fades out the other. Deep space stays silent while the
/// music plays.
fn fade_ambience(time: Res<Time>, main_view: Res<MainView>, mut loops: Query<(&Ambience, &mut AudioSink)>) {
    let inside = main_view.0 != WorldId::DEEP_SPACE;
    let step = time.delta_secs() / AMBIENCE_FADE_SECONDS;
    for (ambience, mut sink) in &mut loops {
        let on = ambience.inside == inside && (inside || time.elapsed_secs() >= INTRO_SECONDS);
        let target = if on { ambience.volume } else { 0. };
        let volume = sink.volume().to_linear();
        let volume = if volume < target { (volume + step * ambience.volume).min(target) } else { (volume - step * ambience.volume).max(target) };
        sink.set_volume(Volume::Linear(volume));
    }
}

/// The airlock cycles when an astronaut goes through a hatch into another world
fn play_airlock(mut commands: Commands, sounds: Res<Sounds>, players: Query<Ref<InWorld>, With<Player>>) {
    if players.iter().any(|in_world| in_world.is_changed() && !in_world.is_added()) {
        play(&mut commands, &sounds.airlock, 0.2);
    }
}

/// Typing, once, when a player's screen opens at a panel
fn play_typing(
    mut commands: Commands,
    sounds: Res<Sounds>,
    // The players whose screen was open last frame
    mut was_open: Local<HashSet<Entity>>,
    screens: Query<(Entity, &TerminalScreen)>,
) {
    for (player, screen) in &screens {
        if screen.open && was_open.insert(player) {
            play(&mut commands, &sounds.typing, 1.);
        } else if !screen.open {
            was_open.remove(&player);
        }
    }
}

/// A thud when an astronaut hits something hard enough, louder the harder the hit
fn play_impacts(
    mut commands: Commands,
    time: Res<Time>,
    sounds: Res<Sounds>,
    astronaut: Res<AstronautMass>,
    worlds: NonSend<PhysicsWorlds>,
    // When each astronaut last made a sound, in seconds since the start
    mut last_played: Local<HashMap<Entity, f32>>,
    players: Query<(), With<Player>>,
) {
    let now = time.elapsed_secs();
    let mut hardest: HashMap<Entity, f32> = HashMap::new();
    for world in worlds.worlds.values() {
        for hit in &world.hits.borrow().0 {
            for player in [hit.a, hit.b].into_iter().flatten().filter(|entity| players.contains(*entity)) {
                let speed = hardest.entry(player).or_default();
                *speed = speed.max(hit.impulse / astronaut.0);
            }
        }
    }
    for (player, speed) in hardest {
        let cooled_down = last_played.get(&player).is_none_or(|last| now - last >= IMPACT_COOLDOWN_SECONDS);
        if speed < IMPACT_MIN_SPEED || !cooled_down {
            continue;
        }
        last_played.insert(player, now);
        let volume = ((speed - IMPACT_MIN_SPEED) / (IMPACT_FULL_SPEED - IMPACT_MIN_SPEED)).clamp(0.2, 1.);
        play(&mut commands, &sounds.impact, volume);
    }
}

/// A click when a player takes equipment from a cargo spot
fn play_pick_up(mut commands: Commands, sounds: Res<Sounds>, mut picked_up: MessageReader<PickedUp>) {
    for _ in picked_up.read() {
        play(&mut commands, &sounds.pick_up, 1.);
    }
}

/// A shot when an astronaut is stunned, another one when it is until revived. Not again while a stun is only made
/// longer, as that changes the stun without inserting it.
fn play_stun(insert: On<Insert, Stunned>, mut commands: Commands, sounds: Res<Sounds>, stunned: Query<&Stunned>) {
    let Ok(stunned) = stunned.get(insert.entity) else {
        return;
    };
    let sound = if stunned.until_revived() { &sounds.stun_until_revived } else { &sounds.stun };
    play(&mut commands, sound, 1.);
}

pub(crate) struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, start_audio)
            .add_observer(play_stun)
            // Right after the step, while its hits are there
            .add_systems(FixedUpdate, play_impacts.after(physics::step_physics))
            .add_systems(Update, (fade_music, fade_ambience, play_airlock, play_typing, play_pick_up));
    }
}
