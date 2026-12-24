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
