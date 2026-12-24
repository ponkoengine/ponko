//! The walls of the 3D world, for sound.

use super::{LinkKind, Physics3D, from_rp as from, rp, to_rp as to};
use crate::audio::walls::{Mover, Seen, Space};
use glam::Vec3;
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
}
