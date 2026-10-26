//! Welding: holding the right trigger with the welder shows the weld piece in front of the astronaut, and the bumpers
//! turn it. Letting go while both of its weld points touch something welds the two together where the piece is.
//! The piece is authored in RUBE, with a circle fixture for each weld point, see WELDER_PATH.

use std::rc::Rc;

use bevy::{camera::visibility::RenderLayers, prelude::*};
use box2d_rs::b2_math::B2vec2;

use crate::{
    ControllerInput,
    physics::{self, InWorld, LinkKind, PhysicsWorlds, WorldId, circle_with, load_json, meters_to_world, to_b2, to_vec2},
    player::{Equipment, Player},
};

const WELDER_PATH: &str = "assets/welder.json";
// How far in front of the middle of the astronaut the middle of the piece is, in meters. As far as the crosshair.
const WELD_DISTANCE: f32 = 0.6;
// How fast the bumpers turn the piece, in rad/s
const TURN_SPEED: f32 = 2.;
// The piece is drawn in front of the modules and their panels, which go up to 1.6, and behind the players at 2
const PREVIEW_Z: f32 = 1.9;
// A weld is drawn in front of the two things it joins and their panels, behind the piece
const WELD_Z: f32 = 1.8;

/// The art of the piece for which of its weld points touch something, and of a finished weld
#[derive(Resource)]
struct WeldArt {
    unattached: Handle<Image>,
    a_attached: Handle<Image>,
    b_attached: Handle<Image>,
    both_attached: Handle<Image>,
    weld: Handle<Image>,
}

/// The weld points of the piece: their middle, relative to the middle of the piece, and their radius, in meters
#[derive(Resource)]
struct WeldPoints {
    a: (Vec2, f32),
    b: (Vec2, f32),
}

/// A player's weld piece, hidden until it holds the trigger with the welder in its hands
#[derive(Component)]
struct Welding {
    preview: Entity,
    /// How far the bumpers have turned the piece from the way the astronaut faces, in radians. Kept for the next weld.
    angle: f32,
    /// The piece was shown last frame, so letting go of the trigger now welds it
    showing: bool,
}

/// The sprite of a finished weld, placed by place_welds. Despawned when its weld is gone.
#[derive(Component)]
struct WeldMark;

fn load_welder(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(WeldArt {
        unattached: asset_server.load("4x/weld-both-unattached.png"),
        a_attached: asset_server.load("4x/weld-a-attached.png"),
        b_attached: asset_server.load("4x/weld-b-attached.png"),
        both_attached: asset_server.load("4x/weld-ab-attached.png"),
        weld: asset_server.load("4x/weld-slim.png"),
    });

    let json = load_json(WELDER_PATH);
    let body = &json["body"][0];
    let point = |name: &str| {
        let (center, radius) = circle_with(body, "weld_point", name)
            .unwrap_or_else(|| panic!("{WELDER_PATH} needs a circle fixture with weld_point {name}"));
        (to_vec2(center), radius)
    };
    commands.insert_resource(WeldPoints { a: point("a"), b: point("b") });
}

/// Every new player gets a weld piece of its own
fn add_weld_pieces(mut commands: Commands, art: Res<WeldArt>, players: Query<Entity, Added<Player>>) {
    for player in &players {
        let preview = commands.spawn((
            Sprite::from_image(art.unattached.clone()),
            Transform::from_xyz(0., 0., PREVIEW_Z),
            Visibility::Hidden,
            RenderLayers::layer(0),
        )).id();
        commands.entity(player).insert(Welding { preview, angle: 0., showing: false });
    }
}

/// Shows each welding player's piece in front of it, and welds when the trigger is let go with both weld points on
/// something. After the sync, so the piece is placed from where the player is in this frame.
fn weld(
    mut commands: Commands,
    mut worlds: NonSendMut<PhysicsWorlds>,
    time: Res<Time>,
    art: Res<WeldArt>,
    points: Res<WeldPoints>,
    mut players: Query<(Entity, &Player, &InWorld, &ControllerInput, &mut Welding)>,
    mut previews: Query<(&mut Sprite, &mut Transform, &mut Visibility, &mut RenderLayers)>,
) {
    for (entity, player, in_world, controller_input, mut welding) in &mut players {
        let holding = player.in_hands == Some(Equipment::Welder) && controller_input.use_held;
        if !holding && !welding.showing {
            continue;
        }
        welding.angle += controller_input.turn * TURN_SPEED * time.delta_secs();

        let world = worlds.get(in_world.0);
        let Some(body) = world.bodies.get(&entity).cloned() else {
            continue;
        };
        // In front of the astronaut, which faces right in its body
        let (center, angle) = {
            let body = body.borrow();
            (to_vec2(body.get_world_point(B2vec2::new(WELD_DISTANCE, 0.))), body.get_angle() + welding.angle)
        };
        let rotation = Vec2::from_angle(angle);
        // What each weld point is on. Not the astronaut doing the welding, and not both on the same thing or on two
        // things already welded together.
        let on = |(offset, radius): (Vec2, f32)| world.body_near(to_b2(center + rotation.rotate(offset)), radius, &[&body]);
        let on_a = on(points.a);
        let on_b = on(points.b).filter(|b| on_a.as_ref().is_none_or(|a| !Rc::ptr_eq(a, b) && !world.is_welded(a, b)));

        let Ok((mut sprite, mut transform, mut visibility, mut layers)) = previews.get_mut(welding.preview) else {
            continue;
        };
        if holding {
            let image = match (&on_a, &on_b) {
                (None, None) => &art.unattached,
                (Some(_), None) => &art.a_attached,
                (None, Some(_)) => &art.b_attached,
                (Some(_), Some(_)) => &art.both_attached,
            };
            if sprite.image != *image {
                sprite.image = image.clone();
            }
            *transform = Transform::from_translation(meters_to_world(in_world.0, center).extend(PREVIEW_Z))
                .with_rotation(Quat::from_rotation_z(angle));
            visibility.set_if_neq(Visibility::Inherited);
            layers.set_if_neq(in_world.0.render_layers());
            welding.showing = true;
            continue;
        }

        // Let go of the trigger, or switched away from the welder
        visibility.set_if_neq(Visibility::Hidden);
        welding.showing = false;
        if player.in_hands != Some(Equipment::Welder) {
            continue;
        }
        if let (Some(a), Some(b)) = (on_a, on_b) {
            let mark = commands.spawn((Sprite::from_image(art.weld.clone()), in_world.0.render_layers(), WeldMark)).id();
            worlds.get_mut(in_world.0).weld(a, b, to_b2(center), angle, Some(mark));
        }
    }
}

/// Puts the sprite of every weld where the weld is, turned the way it was made, and removes the ones whose weld is
/// gone, as when one of the bodies it joined was destroyed
fn place_welds(
    mut commands: Commands,
    worlds: NonSend<PhysicsWorlds>,
    mut marks: Query<(Entity, &mut Transform), With<WeldMark>>,
) {
    let mut placed: Vec<(Entity, WorldId, B2vec2, f32)> = Vec::new();
    for (id, world) in &worlds.worlds {
        for link in world.links.iter().filter(|link| link.kind == LinkKind::Weld) {
            if let Some(mark) = link.mark {
                let (at, angle) = link.mark_place();
                placed.push((mark, *id, at, angle));
            }
        }
    }
    for (mark, mut transform) in &mut marks {
        match placed.iter().find(|(placed_mark, ..)| *placed_mark == mark) {
            Some((_, id, at, angle)) => {
                *transform = Transform::from_translation(meters_to_world(*id, to_vec2(*at)).extend(WELD_Z))
                    .with_rotation(Quat::from_rotation_z(*angle));
            }
            None => commands.entity(mark).despawn(),
        }
    }
}

pub struct WelderPlugin;

impl Plugin for WelderPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_welder)
            .add_systems(Update, (
                add_weld_pieces,
                weld.after(physics::sync_bodies),
                place_welds.after(weld),
            ));
    }
}
