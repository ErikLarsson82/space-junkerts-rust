//! Draws box2d's own view of the viewed world, and other test tools

use std::{cell::RefCell, rc::Rc};

use bevy::prelude::*;
use box2d_rs::{
    b2_body::B2bodyType,
    b2_draw::{B2color, B2draw, B2drawShapeFlags, B2drawTrait},
    b2_math::{B2Transform, B2vec2},
    b2_world::B2worldPtr,
};

use crate::{ControllerInput, Sandbox};

use super::{
    PIXELS_PER_METER, meters_to_world, to_b2, to_vec2,
    world::{InWorld, PhysicsWorld, PhysicsWorlds, UserData, WorldId},
};

// Length of the axes drawn for a body's center of mass, in meters
const DEBUG_AXIS_LENGTH: f32 = 0.5;

// Speed given to a body by the impulse button, in m/s
const IMPULSE_SPEED: f32 = 20.;

/// Draws the box2d shapes of every world, toggled with D
#[derive(Resource, Default, PartialEq)]
pub(crate) struct PhysicsDebug(pub(crate) bool);

enum DrawCommand {
    Polygon(Vec<B2vec2>, B2color),
    Circle(B2vec2, f32, B2color),
    Segment(B2vec2, B2vec2, B2color),
}

/// Collects what box2d wants drawn, so it can be replayed with gizmos afterwards
#[derive(Default)]
pub(crate) struct DebugDrawBuffer {
    base: B2draw,
    commands: Vec<DrawCommand>,
}

impl B2drawTrait for DebugDrawBuffer {
    fn get_base(&self) -> &B2draw {
        &self.base
    }
    fn get_base_mut(&mut self) -> &mut B2draw {
        &mut self.base
    }
    fn draw_polygon(&mut self, vertices: &[B2vec2], color: B2color) {
        self.commands.push(DrawCommand::Polygon(vertices.to_vec(), color));
    }
    fn draw_solid_polygon(&mut self, vertices: &[B2vec2], color: B2color) {
        self.draw_polygon(vertices, color);
    }
    fn draw_circle(&mut self, center: B2vec2, radius: f32, color: B2color) {
        self.commands.push(DrawCommand::Circle(center, radius, color));
    }
    fn draw_solid_circle(&mut self, center: B2vec2, radius: f32, axis: B2vec2, color: B2color) {
        self.draw_circle(center, radius, color);
        self.draw_segment(center, center + radius * axis, color);
    }
    fn draw_segment(&mut self, p1: B2vec2, p2: B2vec2, color: B2color) {
        self.commands.push(DrawCommand::Segment(p1, p2, color));
    }
    fn draw_transform(&mut self, xf: B2Transform) {
        let x_axis = xf.p + DEBUG_AXIS_LENGTH * xf.q.get_xaxis();
        let y_axis = xf.p + DEBUG_AXIS_LENGTH * xf.q.get_yaxis();
        self.draw_segment(xf.p, x_axis, B2color::new(1., 0., 0.));
        self.draw_segment(xf.p, y_axis, B2color::new(0., 1., 0.));
    }
    fn draw_point(&mut self, p: B2vec2, size: f32, color: B2color) {
        // size is in pixels
        self.draw_circle(p, size / 2. / PIXELS_PER_METER, color);
    }
}

/// Gives a box2d world a buffer to draw into
pub(crate) fn attach_debug_draw(world: &B2worldPtr<UserData>) -> Rc<RefCell<DebugDrawBuffer>> {
    let debug_draw = Rc::new(RefCell::new(DebugDrawBuffer::default()));
    debug_draw.borrow_mut().base.set_flags(
        B2drawShapeFlags::SHAPE_BIT | B2drawShapeFlags::JOINT_BIT | B2drawShapeFlags::CENTER_OF_MASS_BIT,
    );
    world.borrow_mut().set_debug_draw(debug_draw.clone());
    debug_draw
}

fn draw_world(id: WorldId, world: &PhysicsWorld, gizmos: &mut Gizmos) {
    world.world.borrow().debug_draw();

    let to_world = |p: B2vec2| meters_to_world(id, to_vec2(p));
    for command in world.debug_draw.borrow_mut().commands.drain(..) {
        match command {
            DrawCommand::Polygon(vertices, color) => {
                let first = vertices.first().copied();
                gizmos.linestrip_2d(vertices.into_iter().chain(first).map(to_world), to_color(color));
            }
            DrawCommand::Circle(center, radius, color) => {
                gizmos.circle_2d(to_world(center), radius * PIXELS_PER_METER, to_color(color));
            }
            DrawCommand::Segment(p1, p2, color) => {
                gizmos.line_2d(to_world(p1), to_world(p2), to_color(color));
            }
        }
    }
}

fn to_color(color: B2color) -> Color {
    Color::srgba(color.r, color.g, color.b, color.a)
}

fn toggle_physics_debug(keys: Res<ButtonInput<KeyCode>>, mut debug: ResMut<PhysicsDebug>) {
    if keys.just_pressed(KeyCode::KeyD) {
        debug.0 = !debug.0;
    }
}

fn draw_debug(worlds: NonSend<PhysicsWorlds>, mut gizmos: Gizmos) {
    for (id, world) in &worlds.worlds {
        draw_world(*id, world, &mut gizmos);
    }
}

/// In sandbox mode, South button (A / cross) kicks a random dynamic body in the player's world in a random direction
fn impulse_random_body(worlds: NonSend<PhysicsWorlds>, players: Query<(&ControllerInput, &InWorld)>) {
    for (controller_input, in_world) in &players {
        if !controller_input.kick {
            continue;
        }

        let bodies: Vec<_> = worlds.get(in_world.0).world.borrow().get_body_list().iter()
            .filter(|body| body.borrow().get_type() == B2bodyType::B2DynamicBody)
            .collect();
        if bodies.is_empty() {
            continue;
        }

        let mut body = bodies[fastrand::usize(..bodies.len())].borrow_mut();
        let direction = Vec2::from_angle(fastrand::f32() * std::f32::consts::TAU);
        // Scaled by mass so light and heavy bodies get the same speed
        let impulse = direction * body.get_mass() * IMPULSE_SPEED;
        body.apply_linear_impulse_to_center(to_b2(impulse), true);
    }
}

pub(crate) struct DebugPlugin;

impl Plugin for DebugPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PhysicsDebug>()
            .add_systems(Update, (
                impulse_random_body.run_if(resource_equals(Sandbox(true))),
                toggle_physics_debug,
                draw_debug.run_if(resource_equals(PhysicsDebug(true))),
            ));
    }
}
