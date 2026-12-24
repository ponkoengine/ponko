//! The walls of the 3D world, for sound.

use super::{LinkKind, Physics3D, from_rp as from, rp, to_rp as to};
use crate::audio::walls::{Mover, Seen, Space};
use glam::{Vec2, Vec3};
use ponko_ecs::Entity;

fn large(size: Vec3, pushed: bool) -> bool {
    use crate::physics_walls::{BEAM, LEAST};
    let long = size.max_element();
    let second = size.x + size.y + size.z - size.min_element() - long;
    long >= LEAST && second >= if pushed { LEAST } else { BEAM }
}

fn walks(physics: &Physics3D, entity: Entity) -> bool {
    let link = physics.links.get(entity);
    link.is_some_and(|link| matches!(link.kind, LinkKind::Character(_)))
}

fn pose(collider: &rp::Collider) -> [f32; 7] {
    let (at, turn) = (collider.position().translation, collider.position().rotation);
    [at.x, at.y, at.z, turn.x, turn.y, turn.z, turn.w]
}

crate::physics_walls::walls!(Physics3D, rp, 1.0, false, to, from, large, walks, pose);

impl Physics3D {
    /// Goes up when something that stands still changes, or comes near and
    /// goes with [`stream_colliders`](Self::stream_colliders).
    fn wall_changes(&self) -> u64 {
        self.fixed_changes + self.streamed
    }

    /// How high the topmost solid thing below `from` is, `reach` down: what
    /// stands still, and of the rest what sound counts as a wall too.
    pub(crate) fn topmost(&self, from: Vec3, reach: f32) -> Option<f32> {
        let stops = |_: rp::ColliderHandle, collider: &rp::Collider| {
            let body = collider.parent().and_then(|body| self.world.bodies.get(body));
            let fixed = body.is_none_or(|body| body.is_fixed());
            !collider.is_sensor() && (fixed || self.stops_sound(collider, Seen::default()))
        };
        let filter = rp::QueryFilter::default().predicate(&stops);
        let ray = rp::Ray::new(to(from), to(Vec3::NEG_Y));
        let (_, far) = self.world.cast_ray(&ray, reach, true, filter)?;
        Some(from.y - far)
    }

    /// Whether what is solid at `top`, its highest point there, is over open
    /// air, no more than `reach` down, with something under that: a roof is,
    /// a wall, a rock or the ground isn't.
    pub(crate) fn is_roof(&self, top: Vec3, reach: f32) -> bool {
        /// Lower than this, nobody is under it.
        const AIR: f32 = 0.5;
        const SKIN: f32 = 0.01;
        let stops = |_: rp::ColliderHandle, collider: &rp::Collider| {
            let body = collider.parent().and_then(|body| self.world.bodies.get(body));
            let fixed = body.is_none_or(|body| body.is_fixed());
            !collider.is_sensor() && (fixed || self.stops_sound(collider, Seen::default()))
        };
        let bottom = top.y - reach;
        let mut at = top - Vec3::Y * SKIN;
        // Down through the layers of a roof.
        for _ in 0..6 {
            let ray = rp::Ray::new(to(at), to(Vec3::NEG_Y));
            let left = at.y - bottom;
            let filter = rp::QueryFilter::default().predicate(&stops);
            let Some((hit, air)) = self.world.cast_ray(&ray, left, true, filter) else {
                return false;
            };
            if air >= AIR {
                return true;
            }
            let mut down = air;
            if air <= 0.0 {
                // Inside it: out at its lower side.
                let only = |handle: rp::ColliderHandle, _: &rp::Collider| handle == hit;
                let filter = rp::QueryFilter::default().predicate(&only);
                match self.world.cast_ray(&ray, left, false, filter) {
                    Some((_, thick)) => down = thick,
                    None => return false,
                }
            }
            at.y -= down + SKIN;
        }
        false
    }

    /// The boxes around what stands still over or under the ground from
    /// `min` to `max` (x and z), but for the ground itself: the colliders of
    /// `ground` and fields of heights.
    pub(crate) fn things_on(&self, ground: Entity, min: Vec2, max: Vec2, out: &mut Vec<(Vec3, Vec3)>) {
        const HIGH: f32 = 1e5;
        let lies = |_: rp::ColliderHandle, collider: &rp::Collider| self.lies_on(ground, collider);
        let filter = rp::QueryFilter::default().predicate(&lies);
        let column = rp::Aabb::new(
            to(Vec3::new(min.x, -HIGH, min.y)).into(),
            to(Vec3::new(max.x, HIGH, max.y)).into(),
        );
        let pipeline = self.world.query_pipeline_with_filter(filter);
        out.extend(pipeline.intersect_aabb_conservative(column).map(|(_, collider)| {
            let around = collider.compute_aabb();
            (from(around.mins), from(around.maxs))
        }));
    }

    /// Whether one of [`those things`](Self::things_on) lies on the ground at
    /// `at`, or less than `reach` over it. What is level with the ground
    /// may be what the ground is.
    pub(crate) fn is_covered(&self, ground: Entity, at: Vec3, reach: f32) -> bool {
        const LEVEL: f32 = 0.02;
        let lies = |_: rp::ColliderHandle, collider: &rp::Collider| self.lies_on(ground, collider);
        let filter = rp::QueryFilter::default().predicate(&lies);
        let ray = rp::Ray::new(to(at + Vec3::Y * reach), to(Vec3::NEG_Y));
        self.world.cast_ray(&ray, reach - LEVEL, true, filter).is_some()
    }

    fn lies_on(&self, ground: Entity, collider: &rp::Collider) -> bool {
        let body = collider.parent().and_then(|body| self.world.bodies.get(body));
        body.is_none_or(|body| body.is_fixed())
            && !collider.is_sensor()
            && collider.user_data as u64 != ground.to_bits()
            && collider.shape().as_heightfield().is_none()
    }
}
