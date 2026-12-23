//! One-way colliders ([`Collider::one_way`](super::Collider::one_way)):
//! platforms a body jumps up through and then stands on, and dropping down
//! through them.

use std::f32::consts::FRAC_PI_2;

use rapier2d::parry::bounding_volume::BoundingVolume as _;
use rapier2d::parry::query::contact;
use rapier2d::prelude as rp;

use super::{Link, Physics, from_rp};
use crate::physics_links::LinkTable;
use glam::Vec2;
use ponko_ecs::Entity;

/// The cosine of how far a contact may lean from the solid side and still
/// hold: 1.2 radians (about 70°), as in 3D, so a sloped platform holds too.
pub(super) const LEAN: f32 = 0.362_357_75;

/// Bodies this near a platform (pixels) stand on it, and are still on their
/// way through it while they drop.
pub(super) const NEAR: f32 = 1.0;

/// A body passing down through a one-way collider: the body, the collider's
/// entity.
pub(super) type Dropping = (Entity, Entity);

/// What rapier asks about one-way colliders, the only ones that have the
/// hook switched on: no other contact pays for it.
pub(super) struct Hooks<'a> {
    pub links: &'a LinkTable<Link>,
    pub dropping: &'a [Dropping],
}

/// States of a contact with a one-way collider, kept in the contact
/// manifold's user data (so a saved physics state has them).
const UNKNOWN: u32 = 0;
const ALLOWED: u32 = 1;
const FORBIDDEN: u32 = 2;

impl rp::PhysicsHooks for Hooks<'_> {
    /// Every contact is computed ([`modify_solver_contacts`] judges it). A
    /// body so fast that rapier sweeps it is stopped only where it would fall
    /// through the solid side: by the sweep it would else catch on the edge of
    /// the next platform, and stop a moment under one it jumps through.
    ///
    /// [`modify_solver_contacts`]: rp::PhysicsHooks::modify_solver_contacts
    fn filter_contact_pair(&self, context: &rp::PairFilterContext) -> Option<rp::SolverFlags> {
        let pairs = [
            (context.collider1, context.collider2, context.rigid_body2),
            (context.collider2, context.collider1, context.rigid_body1),
        ];
        let through = pairs.into_iter().any(|(platform, other, body)| {
            let (Some(platform), Some(other)) = (context.colliders.get(platform), context.colliders.get(other)) else {
                return false;
            };
            let entity = |c: &rp::Collider| Entity::from_bits(c.user_data as u64);
            let Some(up) = self.links.get(entity(platform)).and_then(|l| side(&l.shape)) else {
                return false;
            };
            // Only the sweep sees a body between where it was and will be.
            let Some(body) = body.and_then(|b| context.bodies.get(b)) else {
                return false;
            };
            if !body.is_dynamic() || body.position() == body.next_position() {
                return false;
            }
            let at = |body: &rp::Pose| *body * other.position_wrt_parent().copied().unwrap_or_default();
            let lands = height(platform, other, &at(body.position()), up) >= -NEAR * 0.1
                && height(platform, other, &at(body.next_position()), up) < -NEAR;
            !lands || self.dropping.contains(&(entity(other), entity(platform)))
        });
        (!through).then(rp::SolverFlags::default)
    }

    fn modify_solver_contacts(&self, context: &mut rp::ContactModificationContext) {
        let entity = |h| context.colliders.get(h).map(|c| Entity::from_bits(c.user_data as u64));
        let (Some(a), Some(b)) = (entity(context.collider1), entity(context.collider2)) else {
            return;
        };
        for (platform, other, first) in [(a, b, true), (b, a, false)] {
            if let Some(up) = self.links.get(platform).and_then(|l| side(&l.shape)) {
                let drops = self.dropping.contains(&(other, platform));
                let level = {
                    let (c1, c2) = (context.collider1, context.collider2);
                    let (platform, other) = if first { (c1, c2) } else { (c2, c1) };
                    let other = &context.colliders[other];
                    height(&context.colliders[platform], other, other.position(), up) >= -NEAR
                };
                pass(context, up, first, drops, level);
            }
        }
    }
}

/// The direction `c` is solid from, in its own frame, if it is one-way.
pub(super) fn side(c: &super::Collider) -> Option<Vec2> {
    c.one_way.and_then(Vec2::try_normalize)
}

/// How far `other`, at `pose`, is above the highest point of `platform`, seen
/// along its solid side `up`.
fn height(platform: &rp::Collider, other: &rp::Collider, pose: &rp::Pose, up: Vec2) -> f32 {
    // Both turned so that the solid side is +y: there the bounds are exact.
    let to_up = rp::Pose::rotation(FRAC_PI_2 - up.to_angle()) * platform.position().inverse();
    let top = platform.shape().compute_aabb(&(to_up * *platform.position())).maxs.y;
    let bottom = other.shape().compute_aabb(&(to_up * *pose)).mins.y;
    bottom - top
}

/// Clears the contacts of a body that comes from another side than `up`, or
/// that `drops`; it then keeps passing until it is out. A body `level` with
/// the top that touches the side (it slides over from the next platform) isn't
/// held up by it, nor sent through.
fn pass(context: &mut rp::ContactModificationContext, up: Vec2, first: bool, drops: bool, level: bool) {
    let Some(rigid) = context.rigid_mut() else {
        return;
    };
    if drops {
        rigid.solver_contacts.clear();
        *rigid.user_data = FORBIDDEN;
        return;
    }
    // The contact direction out of the platform, in its own frame.
    let local = if first {
        rigid.manifold.local_n1
    } else {
        rigid.manifold.local_n2
    };
    let from_above = from_rp(local).dot(up) >= LEAN;
    match *rigid.user_data {
        UNKNOWN if from_above => *rigid.user_data = ALLOWED,
        FORBIDDEN => {
            if from_above && rigid.solver_contacts.iter().all(|c| c.dist > 0.0) {
                *rigid.user_data = ALLOWED;
            } else {
                rigid.solver_contacts.clear();
            }
        }
        _ if from_above => {
            if rigid.solver_contacts.is_empty() {
                *rigid.user_data = UNKNOWN;
            }
        }
        // From the side, also after standing on it: never held.
        _ => {
            rigid.solver_contacts.clear();
            // A zero normal (touching at a single point) can't tell yet.
            if !level && local.length_squared() > 0.1 {
                *rigid.user_data = FORBIDDEN;
            }
        }
    }
}

/// Whether two colliders are within [`NEAR`] of each other.
fn near(a: &rp::Collider, b: &rp::Collider) -> bool {
    contact(a.position(), a.shape(), b.position(), b.shape(), NEAR).is_ok_and(|c| c.is_some())
}

impl Physics {
    /// Lets `body` fall through the one-way colliders
    /// ([`Collider::one_way`](super::Collider::one_way)) it stands on: "down
    /// and jump". It passes through them until it is out on the other side;
    /// everything else stays solid. Returns false if it isn't on one, so the
    /// same button can jump instead.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Player(Entity);
    /// fn jump(ctx: &mut Ctx, down: bool) {
    ///     let player = ctx.world.resource::<Player>().0;
    ///     if !(down && ctx.physics.drop_through(player)) {
    ///         ctx.physics.apply_impulse(player, vec2(0.0, -4000.0));
    ///     }
    /// }
    /// # assert!(!ponko::d2::Physics::default().drop_through(Entity::from_bits(1)));
    /// ```
    pub fn drop_through(&mut self, body: Entity) -> bool {
        let Some(link) = self.links.get(body) else {
            return false;
        };
        let Some(own) = self.world.colliders.get(link.collider) else {
            return false;
        };
        let reach = own.compute_aabb().loosened(NEAR);
        let mut on_one = false;
        let handle = link.body;
        for (_, c) in self
            .world
            .broad_phase
            .as_query_pipeline(
                self.world.narrow_phase.query_dispatcher(),
                &self.world.bodies,
                &self.world.colliders,
                rp::QueryFilter::default().exclude_rigid_body(handle).exclude_sensors(),
            )
            .intersect_aabb_conservative(reach)
        {
            let platform = Entity::from_bits(c.user_data as u64);
            let one_way = self.links.get(platform).is_some_and(|l| side(&l.shape).is_some());
            let touches = own.collision_groups().test(c.collision_groups());
            if one_way && touches && near(own, c) {
                on_one = true;
                if !self.dropping.contains(&(body, platform)) {
                    self.dropping.push((body, platform));
                }
            }
        }
        if on_one && let Some(b) = self.world.bodies.get_mut(handle) {
            b.wake_up(true);
        }
        on_one
    }

    /// After a step: bodies that are out of what they dropped through find
    /// it solid again.
    pub(super) fn end_drops(&mut self) {
        let mut dropping = std::mem::take(&mut self.dropping);
        dropping.retain(|&(body, platform)| {
            let collider = |e| self.world.colliders.get(self.links.get(e)?.collider);
            collider(body).zip(collider(platform)).is_some_and(|(a, b)| near(a, b))
        });
        self.dropping = dropping;
    }
}
