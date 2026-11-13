//! Music and sound effects. The music plays for the first INTRO_SECONDS and then fades out. After that there is
//! always an ambience loop, the hum of a module while the main view shows an inside, and the void of deep space
//! while it shows deep space. While an enemy ship is hostile, combat music plays instead, and fades back once it is
//! gone. The sound effects play when an astronaut goes through a hatch, opens a screen at a
//! panel, takes equipment from a cargo spot, hits something, or is stunned, and when an enemy ship turns hostile
//! or shoots, when an astronaut fires the auto rifle, and when a bullet hits an enemy ship. Every running drill, an
//! astronaut's or a drill station's, plays a loop. A generator boots when it gets going and shuts down when it
//! stops or stalls. A lost signal plays when a battery indicator blinks empty, and a reboot when the power comes back
//! to a module. A shockwave goes off when a drill destroys something, with a crash too when it is junk.
//! Everything here listens to what other systems have done: MainView, InWorld, TerminalScreen, the hit log,
//! Stunned, PickedUp, Hostile, BurstFired, RifleFired, BulletHit, DrillProgress, DrillStation, Generator,
//! BatteryBlinked, PowerRestored, DrillDestroyed and JunkDestroyed.

use std::collections::{HashMap, HashSet};

use bevy::{audio::Volume, prelude::*};

use crate::{
    asteroids::DrillDestroyed,
    battery_indicator::BatteryBlinked,
    bullets::{BulletHit, RifleFired},
    camera::MainView,
    drill_station::DrillStation,
    effects::Gain,
    enemy::{BurstFired, EnemyShip, Hostile},
    generator::Generator,
    inventory::PickedUp,
    junk::JunkDestroyed,
    lights::PowerRestored,
    physics::{self, InWorld, PhysicsWorlds, WorldId, prefab_mass},
    player::{ASTRONAUT_PATH, Equipment, Player},
    power::Powered,
    spacecraft::{VICTORY_SECONDS, Victory},
    stun::Stunned,
    terminal::TerminalScreen,
    tools::DrillProgress,
};

const MUSIC_PATH: &str = "music/moebius-2.mp3";
const COMBAT_MUSIC_PATH: &str = "music/moebius-3.mp3";
const VICTORY_MUSIC_PATH: &str = "music/moebius-4.mp3";
const HUM_PATH: &str = "sfx/cockpit-idle-hum-loop.wav";
const VOID_PATH: &str = "sfx/deep-space-void-tension-loop.wav";
const AIRLOCK_PATH: &str = "sfx/airlock-cycle-close.wav";
const IMPACT_PATH: &str = "sfx/impact-station-wall-2.wav";
const TYPING_PATH: &str = "sfx/keyboard-typing-burst-1.wav";
const SIGNAL_LOST_PATH: &str = "sfx/signal-lost.wav";
const DRILL_PATH: &str = "sfx/railgun-auto-loop.wav";
const STUN_PATH: &str = "sfx/railgun-shot-3.wav";
const STUN_UNTIL_REVIVED_PATH: &str = "sfx/railgun-shot-2.wav";
const PICK_UP_PATH: &str = "sfx/railgun-magazine-insert.wav";
const GAIN_PATH: &str = "sfx/success-chime.wav";
const HOSTILE_PATH: &str = "sfx/mech-chaingun-spin-down.wav";
const BURST_PATH: &str = "sfx/mech-autocannon-burst.wav";
// One of them at random for each shot
const RIFLE_PATH: &str = "sfx/blaster-rifle-suppressed-1.wav";
const ENEMY_HIT_PATH: &str = "sfx/blaster-rifle-suppressed-2.wav";
const BOOT_PATH: &str = "sfx/computer-boot.wav";
const SHUTDOWN_PATH: &str = "sfx/computer-shutdown.wav";
const REBOOT_PATH: &str = "sfx/system-reboot.wav";
const SHOCKWAVE_PATH: &str = "sfx/energy-shockwave.wav";
const BATTERY_EMPTY_VOLUME: f32 = 0.7;

// The music plays this long from the start, and then fades out over MUSIC_FADE_SECONDS
const INTRO_SECONDS: f32 = 10.;
const MUSIC_FADE_SECONDS: f32 = 3.;
// How fast an ambience loop fades in or out when the main view changes world, in seconds from silent to full
const AMBIENCE_FADE_SECONDS: f32 = 1.5;
const HUM_VOLUME: f32 = 0.6;
const VOID_VOLUME: f32 = 0.6;
const COMBAT_VOLUME: f32 = 1.;

// An astronaut that changes speed by less than this in a hit makes no sound, in m/s. It keeps resting against a
// wall quiet.
const IMPACT_MIN_SPEED: f32 = 0.5;
// A hit that changes its speed by this much is at full volume, in m/s
const IMPACT_FULL_SPEED: f32 = 4.;
// One astronaut makes at most one impact sound this often, in seconds, as a bounce is hits over several steps
const IMPACT_COOLDOWN_SECONDS: f32 = 0.25;

/// The music that plays at the start
#[derive(Component)]
struct Music {
    /// When it starts to fade out, in seconds since the start
    fade_at: f32,
}

/// When an ambience loop plays
#[derive(Clone, Copy, PartialEq)]
enum Mood {
    /// The main view shows the inside of a module
    Inside,
    /// The main view shows deep space, after the music at the start
    DeepSpace,
    /// An enemy ship is hostile
    Combat,
}

/// A loop that plays at `volume` in its mood
#[derive(Component)]
struct Ambience {
    mood: Mood,
    volume: f32,
    /// How far it has faded in, from 0 to `volume`
    current: f32,
}

// How loud a drill's loop is: an astronaut's running drill, on an asteroid or not, and a drilling drill station
const DRILL_VOLUME: f32 = 0.03;
const DRILL_ON_ASTEROID_VOLUME: f32 = 0.06;
const DRILL_STATION_VOLUME: f32 = 0.04;

/// The loop of the drill of an astronaut or a drill station, which plays for as long as the drill runs
#[derive(Component)]
struct DrillLoop(Entity);

/// The sounds that are played again and again, loaded once
#[derive(Resource)]
struct Sounds {
    airlock: Handle<AudioSource>,
    impact: Handle<AudioSource>,
    typing: Handle<AudioSource>,
    signal_lost: Handle<AudioSource>,
    drill: Handle<AudioSource>,
    stun: Handle<AudioSource>,
    stun_until_revived: Handle<AudioSource>,
    pick_up: Handle<AudioSource>,
    gain: Handle<AudioSource>,
    hostile: Handle<AudioSource>,
    burst: Handle<AudioSource>,
    rifle: Handle<AudioSource>,
    enemy_hit: Handle<AudioSource>,
    boot: Handle<AudioSource>,
    shutdown: Handle<AudioSource>,
    reboot: Handle<AudioSource>,
    shockwave: Handle<AudioSource>,
}

/// The mass of an astronaut, in kg, to tell how hard a hit was for her
#[derive(Resource)]
struct AstronautMass(f32);

fn start_audio(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((Music { fade_at: INTRO_SECONDS }, AudioPlayer::new(asset_server.load(MUSIC_PATH)), PlaybackSettings::DESPAWN));
    // The loops play from the start, silent until their turn, so they only ever fade
    let loops = [
        (HUM_PATH, Mood::Inside, HUM_VOLUME),
        (VOID_PATH, Mood::DeepSpace, VOID_VOLUME),
        (COMBAT_MUSIC_PATH, Mood::Combat, COMBAT_VOLUME),
    ];
    for (path, mood, volume) in loops {
        commands.spawn((
            Ambience { mood, volume, current: 0. },
            AudioPlayer::new(asset_server.load(path)),
            PlaybackSettings { volume: Volume::SILENT, ..PlaybackSettings::LOOP },
        ));
    }
    commands.insert_resource(Sounds {
        airlock: asset_server.load(AIRLOCK_PATH),
        impact: asset_server.load(IMPACT_PATH),
        typing: asset_server.load(TYPING_PATH),
        signal_lost: asset_server.load(SIGNAL_LOST_PATH),
        drill: asset_server.load(DRILL_PATH),
        stun: asset_server.load(STUN_PATH),
        stun_until_revived: asset_server.load(STUN_UNTIL_REVIVED_PATH),
        pick_up: asset_server.load(PICK_UP_PATH),
        gain: asset_server.load(GAIN_PATH),
        hostile: asset_server.load(HOSTILE_PATH),
        burst: asset_server.load(BURST_PATH),
        rifle: asset_server.load(RIFLE_PATH),
        enemy_hit: asset_server.load(ENEMY_HIT_PATH),
        boot: asset_server.load(BOOT_PATH),
        shutdown: asset_server.load(SHUTDOWN_PATH),
        reboot: asset_server.load(REBOOT_PATH),
        shockwave: asset_server.load(SHOCKWAVE_PATH),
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

/// Fades the music out after INTRO_SECONDS, and stops it once it is silent.
/// A sink's volume leaves out the global volume, so the fades put it in themselves, or --mute wouldn't mute them.
fn fade_music(
    mut commands: Commands,
    time: Res<Time>,
    global: Res<GlobalVolume>,
    mut music: Query<(Entity, &Music, &mut AudioSink)>,
) {
    for (entity, music, mut sink) in &mut music {
        let fade = (time.elapsed_secs() - music.fade_at) / MUSIC_FADE_SECONDS;
        if fade >= 1. {
            commands.entity(entity).despawn();
        } else if fade > 0. {
            sink.set_volume(Volume::Linear(1. - fade) * global.volume);
        }
    }
}

/// Fades in the loop for the mood, and fades out the others. Deep space stays silent while the music plays. The
/// combat music starts from its beginning each time a fight starts.
fn fade_ambience(
    time: Res<Time>,
    global: Res<GlobalVolume>,
    main_view: Res<MainView>,
    hostile: Query<(), With<Hostile>>,
    mut was_combat: Local<bool>,
    mut loops: Query<(&mut Ambience, &mut AudioSink)>,
) {
    let mood = match main_view.0 {
        _ if !hostile.is_empty() => Some(Mood::Combat),
        WorldId::DEEP_SPACE if time.elapsed_secs() < INTRO_SECONDS => None,
        WorldId::DEEP_SPACE => Some(Mood::DeepSpace),
        _ => Some(Mood::Inside),
    };
    let fight_started = mood == Some(Mood::Combat) && !*was_combat;
    *was_combat = mood == Some(Mood::Combat);
    let step = time.delta_secs() / AMBIENCE_FADE_SECONDS;
    for (mut ambience, mut sink) in &mut loops {
        if fight_started && ambience.mood == Mood::Combat && ambience.current == 0. {
            // Not every format can seek, and then it carries on from where it is
            let _ = sink.try_seek(std::time::Duration::ZERO);
        }
        let target = if mood == Some(ambience.mood) { ambience.volume } else { 0. };
        let (current, full) = (ambience.current, ambience.volume);
        ambience.current = if current < target { (current + step * full).min(target) } else { (current - step * full).max(target) };
        sink.set_volume(Volume::Linear(ambience.current) * global.volume);
    }
}

/// The airlock cycles when an astronaut goes through a hatch into another world
fn play_airlock(mut commands: Commands, sounds: Res<Sounds>, players: Query<Ref<InWorld>, With<Player>>) {
    if players.iter().any(|in_world| in_world.is_changed() && !in_world.is_added()) {
        play(&mut commands, &sounds.airlock, 0.2);
    }
}

/// A boot when a generator gets going, started with ice, and a shutdown when it stops or stalls
fn play_generators(
    mut commands: Commands,
    sounds: Res<Sounds>,
    // The generators that were active last frame
    mut was_active: Local<HashSet<Entity>>,
    generators: Query<(Entity, &Generator)>,
) {
    for (module, generator) in &generators {
        if generator.active() && was_active.insert(module) {
            play(&mut commands, &sounds.boot, 1.);
        } else if !generator.active() && was_active.remove(&module) {
            play(&mut commands, &sounds.shutdown, 1.);
        }
    }
}

/// A lost signal when a battery indicator blinks empty, which it doesn't do again while it is blinking
fn play_battery_empty(mut commands: Commands, sounds: Res<Sounds>, mut blinked: MessageReader<BatteryBlinked>) {
    for _ in blinked.read() {
        play(&mut commands, &sounds.signal_lost, BATTERY_EMPTY_VOLUME);
    }
}

/// A reboot when the power comes back to a module, once a frame however many there were
fn play_power_restored(mut commands: Commands, sounds: Res<Sounds>, mut restored: MessageReader<PowerRestored>) {
    if restored.read().count() > 0 {
        play(&mut commands, &sounds.reboot, 0.4);
    }
}

/// Typing, once, when a player's screen opens at a panel, or a lost signal when its module has no power
fn play_typing(
    mut commands: Commands,
    sounds: Res<Sounds>,
    // The players whose screen was open last frame
    mut was_open: Local<HashSet<Entity>>,
    screens: Query<(Entity, &TerminalScreen)>,
    powered: Query<(), With<Powered>>,
) {
    for (player, screen) in &screens {
        if screen.open && was_open.insert(player) {
            let sound = if screen.shows_power_off(&powered) { &sounds.signal_lost } else { &sounds.typing };
            play(&mut commands, sound, 1.);
        } else if !screen.open {
            was_open.remove(&player);
        }
    }
}

/// A loop for every running drill, louder when an astronaut's drill is on an asteroid. It starts with the drill and
/// stops with it.
fn play_drills(
    mut commands: Commands,
    sounds: Res<Sounds>,
    global: Res<GlobalVolume>,
    players: Query<(Entity, &Player, &DrillProgress)>,
    stations: Query<(Entity, &DrillStation)>,
    mut loops: Query<(Entity, &DrillLoop, Option<&mut AudioSink>)>,
) {
    // How loud each running drill is, by the astronaut or station it belongs to
    let mut running: HashMap<Entity, f32> = players.iter()
        .filter(|(_, player, _)| player.in_hands == Some(Equipment::Drill) && player.active)
        .map(|(entity, _, progress)| {
            (entity, if progress.on_asteroid() { DRILL_ON_ASTEROID_VOLUME } else { DRILL_VOLUME })
        })
        .chain(stations.iter().filter(|(_, station)| station.drilling()).map(|(entity, _)| (entity, DRILL_STATION_VOLUME)))
        .collect();

    for (entity, drill, sink) in &mut loops {
        match running.remove(&drill.0) {
            // There is no sink until it has started playing
            Some(volume) => {
                if let Some(mut sink) = sink {
                    sink.set_volume(Volume::Linear(volume) * global.volume);
                }
            }
            None => commands.entity(entity).despawn(),
        }
    }
    // The ones left have just started
    for (owner, volume) in running {
        commands.spawn((
            DrillLoop(owner),
            AudioPlayer::new(sounds.drill.clone()),
            PlaybackSettings { volume: Volume::Linear(volume), ..PlaybackSettings::LOOP },
        ));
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

/// The guns spin when an enemy ship turns hostile
/// A chime for raw materials gained, once a frame however many there were
fn play_gain(_: On<Gain>, mut commands: Commands, sounds: Res<Sounds>, time: Res<Time>, mut played_at: Local<Option<f32>>) {
    let now = time.elapsed_secs();
    if *played_at != Some(now) {
        *played_at = Some(now);
        play(&mut commands, &sounds.gain, 1.);
    }
}

/// The victory music, in place of any music that plays, fading out once the victory is no longer shown
fn play_victory(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    time: Res<Time>,
    mut victories: MessageReader<Victory>,
    music: Query<Entity, With<Music>>,
) {
    if victories.read().count() == 0 {
        return;
    }
    for entity in &music {
        commands.entity(entity).despawn();
    }
    commands.spawn((
        Music { fade_at: time.elapsed_secs() + VICTORY_SECONDS },
        AudioPlayer::new(asset_server.load(VICTORY_MUSIC_PATH)),
        PlaybackSettings::DESPAWN,
    ));
}

/// A shockwave when a drill destroys something, once a frame however many things it was
fn play_drill_destroyed(
    _: On<DrillDestroyed>,
    mut commands: Commands,
    sounds: Res<Sounds>,
    time: Res<Time>,
    mut played_at: Local<Option<f32>>,
) {
    let now = time.elapsed_secs();
    if *played_at != Some(now) {
        *played_at = Some(now);
        play(&mut commands, &sounds.shockwave, 1.);
    }
}

/// A crash and a shockwave when a drill destroys junk, once a frame however many pieces it was
fn play_junk_destroyed(
    _: On<JunkDestroyed>,
    mut commands: Commands,
    sounds: Res<Sounds>,
    time: Res<Time>,
    mut played_at: Local<Option<f32>>,
) {
    let now = time.elapsed_secs();
    if *played_at != Some(now) {
        *played_at = Some(now);
        play(&mut commands, &sounds.impact, 1.);
        play(&mut commands, &sounds.shockwave, 1.);
    }
}

fn play_hostile(_: On<Add, Hostile>, mut commands: Commands, sounds: Res<Sounds>) {
    play(&mut commands, &sounds.hostile, 1.);
}

/// One burst of autocannon fire for each burst of bullets
fn play_bursts(mut commands: Commands, sounds: Res<Sounds>, mut bursts: MessageReader<BurstFired>) {
    for _ in bursts.read() {
        play(&mut commands, &sounds.burst, 1.);
    }
}

/// A shot for each bullet of the auto rifle
fn play_rifle(mut commands: Commands, sounds: Res<Sounds>, mut fired: MessageReader<RifleFired>) {
    for _ in fired.read() {
        play(&mut commands, &sounds.rifle, 1.);
    }
}

/// A hit for each bullet that hits an enemy ship
fn play_enemy_hits(
    mut commands: Commands,
    sounds: Res<Sounds>,
    mut hits: MessageReader<BulletHit>,
    enemy_ships: Query<(), With<EnemyShip>>,
) {
    for hit in hits.read() {
        if enemy_ships.contains(hit.target) {
            play(&mut commands, &sounds.enemy_hit, 1.);
        }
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
            .add_observer(play_hostile)
            .add_observer(play_gain)
            .add_observer(play_drill_destroyed)
            .add_observer(play_junk_destroyed)
            // Right after the step, while its hits are there
            .add_systems(FixedUpdate, play_impacts.after(physics::step_physics))
            .add_systems(Update, (fade_music, fade_ambience, play_airlock, play_typing, play_pick_up, play_bursts, play_rifle, play_enemy_hits, play_victory, play_drills, play_generators, play_battery_empty, play_power_restored));
    }
}
