//! Ragdolls: [`Ctx::start_ragdoll`] and [`Ctx::stop_ragdoll`].

use super::RagdollBone;
use crate::ctx::Ctx;
use crate::error::Error;
use ponko_ecs::Entity;
use ponko_physics::physics3d;

/// # Ragdolls
impl Ctx {
    /// Hands `entity`'s skeleton to physics, posed as it is now: one capsule
    /// body per bone in `bones`, joined to the nearest chosen bone above it.
    /// Needs [`Game::physics3d`](crate::game::Game::physics3d), and a [`Skeleton`](crate::anim::Skeleton) and
    /// [`d3::Transform`](crate::d3::Transform) on `entity`. Starting again restarts it.
    ///
    /// Remove or disable the entity's own collider or [`d3::Character`](crate::d3::Character) first,
    /// or the bones collide with it. Bones joined to each other don't collide.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if `entity` has
    /// no skeleton or transform or a bone names no joint,
    /// [`Invalid`](crate::error::ErrorKind::Invalid) if a joint is chosen twice or a
    /// radius or density isn't positive. A running ragdoll is left alone then.
    pub fn start_ragdoll(&mut self, entity: Entity, bones: &[RagdollBone]) -> Result<(), Error> {
        physics3d::start_ragdoll(&mut self.physics3d, &mut self.world, entity, bones)
    }

    /// Ends `entity`'s ragdoll: removes its bodies and joints, and blends
    /// the skeleton from where the ragdoll left it back to the animated
    /// pose over `seconds` (0: at once). The entity stays where it was; move
    /// it to where the ragdoll lies first (its root bone's body) if the
    /// animation should start from there. Does nothing without a ragdoll.
    /// ```
    /// # use ponko::prelude::*;
    /// # Game::new("t", 1, 1).physics3d(Vec3::ZERO).run_headless_with(1, |ctx| {
    /// # let skeleton = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("hips", None)]);
    /// # let e = ctx.world.spawn((ponko::d3::Transform::default(), skeleton));
    /// # ctx.start_ragdoll(e, &[ponko::d3::RagdollBone::new("hips", 0.15)]).unwrap();
    /// ctx.stop_ragdoll(e, 0.5); // half a second back to the animation
    /// # });
    /// ```
    pub fn stop_ragdoll(&mut self, entity: Entity, seconds: f32) {
        physics3d::stop_ragdoll(&mut self.world, entity, seconds);
    }
}
