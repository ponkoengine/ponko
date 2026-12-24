//! The walls of the 2D world, for sound.

use rapier2d::prelude as rp;

use super::Physics;
use crate::audio::walls::{Mover, Seen, Space};
use glam::Vec3;
use ponko_ecs::Entity;

/// [`LEAST`](crate::physics_walls::LEAST) for what gets pushed around: from
/// the side, a crate and somebody walking look alike.
const LEAST_PUSHED: f32 = 2.0;

fn to(v: Vec3) -> rp::Vector {
    rp::Vector::new(v.x, v.y)
}

fn from(v: rp::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, 0.0)
}

impl Physics {
    fn wall_changes(&self) -> u64 {
        self.fixed_changes
    }
}

fn large(size: Vec3, pushed: bool) -> bool {
    let least = if pushed {
        LEAST_PUSHED
    } else {
        crate::physics_walls::LEAST
    };
    size.x.max(size.y) >= least
}

fn walks(physics: &Physics, entity: Entity) -> bool {
    physics.links.get(entity).is_some_and(|link| link.character)
}

fn pose(collider: &rp::Collider) -> [f32; 7] {
    let (at, turn) = (collider.position().translation, collider.position().rotation);
    [at.x, at.y, turn.angle(), 0.0, 0.0, 0.0, 0.0]
}

// 50 pixels are a metre, as for the physics itself.
crate::physics_walls::walls!(Physics, rp, 50.0, true, to, from, large, walks, pose);
