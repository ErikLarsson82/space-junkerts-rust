//! How hard bodies hit each other, collected from box2d during a step. smash.rs makes a game of it.

use std::{cell::RefCell, rc::Rc};

use bevy::prelude::*;
use box2d_rs::{
    b2_body::BodyPtr,
    b2_collision::B2worldManifold,
    b2_contact::B2contactDynTrait,
    b2_fixture::FixturePtr,
    b2_world::B2worldPtr,
    b2_world_callbacks::{B2contactImpulse, B2contactListener},
};

use super::world::UserData;

/// Two bodies that pushed each other apart in the last step
pub(crate) struct Hit {
    /// The entities of the two bodies. None for a body of the world file, such as a wall.
    pub(crate) a: Option<Entity>,
    pub(crate) b: Option<Entity>,
    /// How hard, in N·s: the momentum it took to keep them apart, over all the points they touch at
    pub(crate) impulse: f32,
    /// Where they touch, in meters: the middle of the points they touch at
    pub(crate) point: Vec2,
    /// The two bodies, a and b
    bodies: [BodyPtr<UserData>; 2],
}

impl Hit {
    /// It is between these two bodies, either way round
    pub(super) fn is_between(&self, one: &BodyPtr<UserData>, other: &BodyPtr<UserData>) -> bool {
        let [a, b] = &self.bodies;
        Rc::ptr_eq(a, one) && Rc::ptr_eq(b, other) || Rc::ptr_eq(a, other) && Rc::ptr_eq(b, one)
    }
}

/// The hits of the last step. Emptied at the start of every step, see PhysicsWorld::step.
#[derive(Default)]
pub(crate) struct HitLog(pub(crate) Vec<Hit>);

impl B2contactListener<UserData> for HitLog {
    // Called after the solver, when box2d no longer borrows the bodies. Called more than once for a contact in a step
    // where continuous physics steps again, and those are logged as hits of their own.
    fn post_solve(&mut self, contact: &mut dyn B2contactDynTrait<UserData>, impulse: &B2contactImpulse) {
        let entity = |fixture: FixturePtr<UserData>| fixture.borrow().get_body().borrow().get_user_data()?.entity;
        let contact = contact.get_base();
        let bodies = [contact.get_fixture_a().borrow().get_body(), contact.get_fixture_b().borrow().get_body()];
        let mut manifold = B2worldManifold::default();
        contact.get_world_manifold(&mut manifold);
        let points = &manifold.points[..contact.get_manifold().point_count];
        let point = points.iter().map(|point| Vec2::new(point.x, point.y)).sum::<Vec2>() / points.len().max(1) as f32;
        self.0.push(Hit {
            a: entity(contact.get_fixture_a()),
            b: entity(contact.get_fixture_b()),
            impulse: impulse.normal_impulses[..impulse.count as usize].iter().sum(),
            point,
            bodies,
        });
    }
}

/// Gives a box2d world a log to report its hits to
pub(crate) fn attach_hit_log(world: &B2worldPtr<UserData>) -> Rc<RefCell<HitLog>> {
    let hits = Rc::new(RefCell::new(HitLog::default()));
    world.borrow_mut().set_contact_listener(hits.clone());
    hits
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use box2d_rs::{
        b2_body::{B2body, B2bodyDef, B2bodyType},
        b2_fixture::B2fixtureDef,
        b2_math::B2vec2,
        b2_world::B2world,
        shapes::b2_circle_shape::B2circleShape,
    };

    use super::*;
    use crate::physics::world::BodyData;

    /// Two balls of the same mass meeting head on, each at `speed`, without bouncing, stop each other dead: the hit
    /// takes away the momentum of one of them
    #[test]
    fn head_on_hit_is_the_momentum_of_one() {
        let world = B2world::<UserData>::new(B2vec2::new(0., 0.));
        let hits = attach_hit_log(&world);
        let speed = 4.;
        let ball = |x: f32, velocity: f32, entity: Option<Entity>| {
            let body_def = B2bodyDef {
                body_type: B2bodyType::B2DynamicBody,
                position: B2vec2::new(x, 0.),
                linear_velocity: B2vec2::new(velocity, 0.),
                user_data: Some(BodyData { entity }),
                ..Default::default()
            };
            let body = B2world::create_body(world.clone(), &body_def);
            let mut shape = B2circleShape::default();
            shape.base.m_radius = 0.5;
            let fixture_def = B2fixtureDef { density: 1., shape: Some(Rc::new(RefCell::new(shape))), ..Default::default() };
            B2body::create_fixture(body.clone(), &fixture_def);
            body
        };
        let a = ball(-2., speed, Some(Entity::PLACEHOLDER));
        ball(2., -speed, None);

        let mut hardest = 0.;
        for _ in 0..60 {
            hits.borrow_mut().0.clear();
            world.borrow_mut().step(1. / 60., 8, 3);
            for hit in &hits.borrow().0 {
                assert_eq!((hit.a, hit.b), (Some(Entity::PLACEHOLDER), None));
                // They meet halfway, as they come at the same speed from the same distance
                assert!(hit.point.length() < 0.1, "hit at {}", hit.point);
                hardest = f32::max(hardest, hit.impulse);
            }
        }
        let momentum = a.borrow().get_mass() * speed;
        assert!((hardest - momentum).abs() < momentum * 0.1, "hit {hardest} N·s, momentum {momentum} kg·m/s");
    }
}
