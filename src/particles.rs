//! Particles: squares the size of one pixel of the 1x art, drawn on its pixel grid so they look like part of the art.
//! They fly off where they burst from, slow down, fade out and are gone.
//! Others ask for a burst with commands.trigger(Burst { .. }), in one of the styles here: debris and wreckage where
//! things break up, sprays where a drill or a bullet hits, and thruster exhaust. Astronauts that hit something give off
//! sparks by themselves, see spark_collisions, and a red splash when it stuns them.

use std::f32::consts::PI;

use bevy::prelude::*;
use box2d_rs::{
    b2_body::B2body,
    b2_collision::{B2rayCastInput, B2rayCastOutput},
};

use crate::{
    physics::{
        self, ART_PIXELS_PER_METER, PIXELS_PER_METER, PhysicsWorlds, RawMaterial, UserData, WorldId, meters_to_world, to_b2,
        to_vec2,
    },
    player::Player,
    stun::IMPACT_STUN_SPEED,
};

// One pixel of the 1x art, in bevy world units
const PIXEL: f32 = PIXELS_PER_METER / ART_PIXELS_PER_METER;
// In front of the bodies
const IN_FRONT_Z: f32 = 1.5;
// Behind the bodies, so exhaust from the middle of a ship comes out from under it
const BEHIND_Z: f32 = 0.9;
// The back of a ship's hull is looked for this far behind its middle, in meters. Longer than any ship.
const HULL_SEARCH: f32 = 5.;

// The colors of the art, from the darkest
const DARKEST: Color = Color::srgb(0x0f as f32 / 255., 0x38 as f32 / 255., 0x0f as f32 / 255.);
const DARK: Color = Color::srgb(0x30 as f32 / 255., 0x62 as f32 / 255., 0x30 as f32 / 255.);
const LIGHT: Color = Color::srgb(0x8b as f32 / 255., 0xac as f32 / 255., 0x0f as f32 / 255.);
const LIGHTEST: Color = Color::srgb(0x9b as f32 / 255., 0xbc as f32 / 255., 0x0f as f32 / 255.);
// Reds for a hit that stuns, from the darkest
const RED_DARK: Color = Color::srgb(0x5a as f32 / 255., 0x0a as f32 / 255., 0x0a as f32 / 255.);
const RED: Color = Color::srgb(0xb0 as f32 / 255., 0x18 as f32 / 255., 0x18 as f32 / 255.);
const RED_LIGHT: Color = Color::srgb(0xf0 as f32 / 255., 0x40 as f32 / 255., 0x30 as f32 / 255.);
// An astronaut whose speed changes by less than this in a hit gives off no sparks, in m/s. The same as for the thud
// of the hit, see audio.rs.
const COLLISION_MIN_SPEED: f32 = 0.5;

/// How a burst of particles looks and moves
#[derive(Clone, Copy)]
pub(crate) struct ParticleStyle {
    /// How many particles there are, from the first to the second, picked at random
    pub(crate) count: (u32, u32),
    /// Each particle gets one of them at random
    pub(crate) colors: &'static [Color],
    /// How fast a particle flies off, from the first to the second, in m/s, picked at random for each
    pub(crate) speed: (f32, f32),
    /// How far from the direction of the burst a particle can fly off, either way, in radians. PI is all around.
    pub(crate) spread: f32,
    /// How long a particle lasts, from the first to the second, in seconds, picked at random for each
    pub(crate) seconds: (f32, f32),
    /// How much of its speed a particle loses each second, from 0 to 1
    pub(crate) drag: f32,
    pub(crate) z: f32,
}

/// Bits of rock where an asteroid-a broke up, all around
pub(crate) const DEBRIS: ParticleStyle = ParticleStyle {
    count: (8, 14),
    colors: &[DARKEST, DARK, LIGHT],
    speed: (0.3, 1.5),
    spread: PI,
    seconds: (0.3, 0.8),
    drag: 0.9,
    z: IN_FRONT_Z,
};

// Ice and metal burst in colors of their own when a drill wears them away, as they would be lost in the greens
const ICE_LIGHT: Color = Color::srgb(0xa8 as f32 / 255., 0xd8 as f32 / 255., 0xf0 as f32 / 255.);
const ICE: Color = Color::srgb(0x50 as f32 / 255., 0x98 as f32 / 255., 0xd8 as f32 / 255.);
const ICE_DARK: Color = Color::srgb(0x20 as f32 / 255., 0x50 as f32 / 255., 0x98 as f32 / 255.);
const METAL_LIGHT: Color = Color::srgb(0xc0 as f32 / 255., 0xc0 as f32 / 255., 0xc0 as f32 / 255.);
const METAL: Color = Color::srgb(0x80 as f32 / 255., 0x80 as f32 / 255., 0x80 as f32 / 255.);
const METAL_DARK: Color = Color::srgb(0x48 as f32 / 255., 0x48 as f32 / 255., 0x48 as f32 / 255.);

/// The color of a raw material, as its burst shows it when a drill wears it away: gray metal, blue ice, and the green
/// of the art for electronic circuits, which don't burst. The storage bars are filled with it, see material_bars.rs.
pub(crate) fn material_color(material: RawMaterial) -> Color {
    match material {
        RawMaterial::Metal => METAL,
        RawMaterial::Ice => ICE,
        RawMaterial::ElectronicCircuit => LIGHTEST,
    }
}

/// An explosion of shards all around where a drill wore away ice
pub(crate) const ICE_BURST: ParticleStyle = ParticleStyle {
    count: (28, 40),
    colors: &[ICE_LIGHT, ICE, ICE_DARK],
    speed: (0.5, 3.),
    spread: PI,
    seconds: (0.4, 1.),
    drag: 0.8,
    z: IN_FRONT_Z,
};

/// An explosion of filings all around where a drill wore away metal
pub(crate) const METAL_BURST: ParticleStyle = ParticleStyle {
    count: (28, 40),
    colors: &[METAL_LIGHT, METAL, METAL_DARK],
    speed: (0.5, 3.),
    spread: PI,
    seconds: (0.4, 1.),
    drag: 0.8,
    z: IN_FRONT_Z,
};

/// An explosion of rock all around where a drill pulverized a small asteroid
pub(crate) const PULVERIZED: ParticleStyle = ParticleStyle {
    count: (35, 50),
    colors: &[DARKEST, DARK, LIGHT, LIGHTEST],
    speed: (0.5, 3.5),
    spread: PI,
    seconds: (0.4, 1.2),
    drag: 0.8,
    z: IN_FRONT_Z,
};

/// Bits flying everywhere where an enemy ship was wrecked
pub(crate) const WRECKAGE: ParticleStyle = ParticleStyle {
    count: (40, 60),
    colors: &[DARKEST, DARK, LIGHT, LIGHTEST],
    speed: (0.5, 4.),
    spread: PI,
    seconds: (0.6, 1.5),
    drag: 0.7,
    z: IN_FRONT_Z,
};

/// A few sparks off what a drill is on but does nothing to, each step it is on it. Burst back at the driller.
pub(crate) const DRILL_GLANCE: ParticleStyle = ParticleStyle {
    count: (0, 1),
    colors: &[LIGHT, LIGHTEST],
    speed: (0.5, 1.5),
    spread: 0.9,
    seconds: (0.1, 0.3),
    drag: 0.95,
    z: IN_FRONT_Z,
};

/// Lots of bits off what a drill is working on, each step it is on it. Burst back at the driller.
pub(crate) const DRILL_BITE: ParticleStyle = ParticleStyle {
    count: (2, 4),
    colors: &[DARKEST, DARK, LIGHT, LIGHTEST],
    speed: (0.8, 2.5),
    spread: 1.2,
    seconds: (0.2, 0.5),
    drag: 0.9,
    z: IN_FRONT_Z,
};

/// A few sparks where a bullet hit something it does nothing to. Burst back the way the bullet came.
pub(crate) const BULLET_GLANCE: ParticleStyle = ParticleStyle {
    count: (2, 4),
    colors: &[LIGHT, LIGHTEST],
    speed: (0.5, 2.),
    spread: 1.,
    seconds: (0.1, 0.3),
    drag: 0.95,
    z: IN_FRONT_Z,
};

/// Lots of bits where a bullet hit an astronaut or an enemy ship. Burst back the way the bullet came.
pub(crate) const BULLET_HIT: ParticleStyle = ParticleStyle {
    count: (10, 16),
    colors: &[DARKEST, DARK, LIGHT, LIGHTEST],
    speed: (1., 3.),
    spread: 1.4,
    seconds: (0.2, 0.6),
    drag: 0.9,
    z: IN_FRONT_Z,
};

/// Sparks where an astronaut hit something, all around
const COLLISION: ParticleStyle = ParticleStyle {
    count: (3, 6),
    colors: &[LIGHT, LIGHTEST],
    speed: (0.5, 1.5),
    spread: PI,
    seconds: (0.15, 0.4),
    drag: 0.9,
    z: IN_FRONT_Z,
};

/// A big red splash where an astronaut hit something hard enough to be stunned, all around
const STUN_SPLASH: ParticleStyle = ParticleStyle {
    count: (30, 45),
    colors: &[RED_DARK, RED, RED_LIGHT],
    speed: (1., 4.),
    spread: PI,
    seconds: (0.4, 1.),
    drag: 0.8,
    z: IN_FRONT_Z,
};

/// A thin puff from the maneuvering jets of a ship without an engine, now and then while they push it. Burst the
/// opposite way of the push.
pub(crate) const JET_EXHAUST: ParticleStyle = ParticleStyle {
    count: (1, 1),
    colors: &[DARK, LIGHT],
    speed: (0.5, 1.2),
    spread: 0.15,
    seconds: (0.15, 0.35),
    drag: 0.9,
    z: BEHIND_Z,
};

/// Exhaust from the back of a ship, each step its thrusters push it. Burst the opposite way of the push.
pub(crate) const EXHAUST: ParticleStyle = ParticleStyle {
    count: (0, 2),
    colors: &[DARK, LIGHT, LIGHTEST],
    speed: (1., 2.5),
    spread: 0.25,
    seconds: (0.3, 0.7),
    drag: 0.8,
    z: BEHIND_Z,
};

/// A burst of particles at `position`, in meters in the world `world`, flying off `direction` as far as the style
/// spreads them. They fly off on top of `velocity`, in m/s, so a burst from something moving moves along with it.
#[derive(Event)]
pub(crate) struct Burst {
    pub(crate) world: WorldId,
    pub(crate) position: Vec2,
    pub(crate) velocity: Vec2,
    pub(crate) direction: Vec2,
    pub(crate) style: ParticleStyle,
}

/// Exhaust in `style` from a ship whose thrusters push it `direction`, out of the back of its hull, wherever that is
/// the way the ship is pushed. Behind the ship, so a little of it is hidden under the hull.
pub(crate) fn exhaust(world: WorldId, ship: &B2body<UserData>, direction: Vec2, style: ParticleStyle) -> Burst {
    let center = to_vec2(ship.get_world_center());
    // From well behind the ship towards its middle, the first fixture of its own that the ray meets is the back of it
    let input = B2rayCastInput { p1: to_b2(center - direction * HULL_SEARCH), p2: to_b2(center), max_fraction: 1. };
    let mut nearest: f32 = 1.;
    // Against the shapes, with the ship's transform, as a fixture's own ray cast borrows its body, which the thrusters
    // have borrowed already
    let transform = ship.get_transform();
    for fixture in ship.get_fixture_list().iter() {
        let fixture = fixture.borrow();
        if fixture.is_sensor() {
            continue;
        }
        let shape = fixture.get_shape();
        for child in 0..shape.get_child_count() {
            let mut output = B2rayCastOutput::default();
            if shape.ray_cast(&mut output, &input, transform, child) {
                nearest = nearest.min(output.fraction);
            }
        }
    }
    Burst {
        world,
        position: center - direction * HULL_SEARCH * (1. - nearest),
        velocity: to_vec2(ship.get_linear_velocity()),
        direction: -direction,
        style,
    }
}

#[derive(Component)]
struct Particle {
    /// Where it is, in bevy world units. It is drawn at the art pixel this is in.
    position: Vec2,
    /// In bevy world units per second
    velocity: Vec2,
    drag: f32,
    z: f32,
    seconds: f32,
    lifetime: f32,
}

fn spawn_burst(burst: On<Burst>, mut commands: Commands) {
    let style = burst.style;
    let origin = meters_to_world(burst.world, burst.position);
    // From meters, which have y up like bevy's world
    let carried = burst.velocity * PIXELS_PER_METER;
    let between = |(low, high): (f32, f32)| low + fastrand::f32() * (high - low);
    for _ in 0..fastrand::u32(style.count.0..=style.count.1) {
        let direction = Vec2::from_angle(burst.direction.to_angle() + between((-style.spread, style.spread)));
        let velocity = carried + direction * between(style.speed) * PIXELS_PER_METER;
        let lifetime = between(style.seconds);
        let color = style.colors[fastrand::usize(..style.colors.len())];
        commands.spawn((
            Particle { position: origin, velocity, drag: style.drag, z: style.z, seconds: 0., lifetime },
            Sprite::from_color(color, Vec2::splat(PIXEL)),
            Transform::from_translation(on_pixel_grid(origin).extend(style.z)),
            burst.world.render_layers(),
        ));
    }
}

/// The middle of the art pixel `position` is in
fn on_pixel_grid(position: Vec2) -> Vec2 {
    ((position / PIXEL).floor() + 0.5) * PIXEL
}

/// Moves the particles and slows them down, and fades them out over the second half of their lifetime
fn fly_particles(
    mut commands: Commands,
    time: Res<Time>,
    mut particles: Query<(Entity, &mut Particle, &mut Transform, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut particle, mut transform, mut sprite) in &mut particles {
        particle.seconds += dt;
        let left = 1. - particle.seconds / particle.lifetime;
        if left <= 0. {
            commands.entity(entity).despawn();
            continue;
        }
        let slowed = particle.velocity * (1. - particle.drag).powf(dt);
        particle.velocity = slowed;
        particle.position += slowed * dt;
        transform.translation = on_pixel_grid(particle.position).extend(particle.z);
        sprite.color.set_alpha((left * 2.).min(1.));
    }
}

/// Sparks where an astronaut hit something in the last step, or a red splash where the hit was hard enough to stun it.
/// One burst for each hit, for the astronaut whose speed changed the most when two astronauts hit each other.
fn spark_collisions(mut commands: Commands, worlds: NonSend<PhysicsWorlds>, players: Query<(), With<Player>>) {
    for (id, world) in &worlds.worlds {
        for hit in &world.hits.borrow().0 {
            // How much the speed of each astronaut in the hit changed, and how it moves now
            let hardest = [hit.a, hit.b].into_iter().flatten()
                .filter(|entity| players.contains(*entity))
                .filter_map(|player| {
                    let body = world.bodies.get(&player)?.borrow();
                    Some((hit.impulse / body.get_mass(), to_vec2(body.get_linear_velocity())))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((speed, velocity)) = hardest else {
                continue;
            };
            let style = match speed {
                speed if speed >= IMPACT_STUN_SPEED => STUN_SPLASH,
                speed if speed >= COLLISION_MIN_SPEED => COLLISION,
                _ => continue,
            };
            commands.trigger(Burst { world: *id, position: hit.point, velocity, direction: Vec2::X, style });
        }
    }
}

pub(crate) struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(spawn_burst)
            // Right after the step, while its hits are there
            .add_systems(FixedUpdate, spark_collisions.after(physics::step_physics))
            .add_systems(Update, fly_particles);
    }
}
