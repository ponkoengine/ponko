//! The 3D level on its own: see `physics::level`.

use rapier3d::parry::bounding_volume::BoundingVolume as _;
use rapier3d::prelude as rp;

use super::{Link, LinkKind, Physics3D, body_of, from_rp, to_rp};
use crate::collision::BodyKind;
use crate::moving_platform::MovingPlatform;
use glam::Vec3;
use ponko_ecs::{Entity, World};

/// One platform of the level, and the way it goes.
struct Platform {
    entity: Entity,
    way: MovingPlatform,
    body: rp::RigidBodyHandle,
    collider: rp::ColliderHandle,
}

/// What the level is made of: the key it is sorted by, whose it is, its
/// collider, and its way if it has one.
type Part<'a> = ([u32; 15], Entity, &'a Link, rp::Collider, Option<&'a MovingPlatform>);

/// The fixed colliders (terrain and meshes too) and the platforms of a
/// game's 3D physics, the same on every machine that loaded the level.
#[derive(Default)]
#[doc(hidden)]
pub struct Level3D {
    #[doc(hidden)]
    pub physics: Physics3D,
    platforms: Vec<Platform>,
    /// What it was made from.
    made: Option<u64>,
}

impl Level3D {
    /// Follows `from`: made again when a fixed collider came, went or changed.
    #[doc(hidden)]
    pub fn follow(&mut self, from: &Physics3D, world: &mut World) {
        self.physics.gravity = from.gravity;
        // For its conveyor belts.
        self.physics.contact_table.clone_from(&from.contact_table);
        let mut ways = 0;
        let mut same = true;
        world.query::<(Entity, &MovingPlatform)>().for_each(|(e, way)| {
            if from.links.get(e).is_some() {
                ways += 1;
                same &= self.platforms.iter().any(|p| p.entity == e && p.way == *way);
            }
        });
        let known = self.made == Some(from.fixed_changes) && self.physics.layers == from.layers;
        if known && same && ways == self.platforms.len() {
            return;
        }
        self.made = Some(from.fixed_changes);
        self.make(from, world);
    }

    fn make(&mut self, from: &Physics3D, world: &World) {
        self.physics = Physics3D::new(from.gravity);
        self.physics.layers = from.layers.clone();
        self.physics.contact_table.clone_from(&from.contact_table);
        self.platforms.clear();
        let mut parts: Vec<Part<'_>> = Vec::new();
        for (e, link) in from.links.pairs() {
            let way = world.get::<MovingPlatform>(e);
            let stands = match link.kind {
                LinkKind::Body(rigid, _) => rigid.kind == BodyKind::Fixed || way.is_some(),
                LinkKind::Terrain(..) => true,
                LinkKind::Character(_) => false,
            };
            let Some(collider) = from
                .world
                .colliders
                .get(link.collider)
                .filter(|c| stands && !c.is_sensor())
            else {
                continue;
            };
            if link.off {
                continue;
            }
            // Also what collider streaming left out: that goes by where this
            // machine's camera is.
            let mut collider = collider.clone();
            collider.set_enabled(true);
            let at = way.map_or(link.curr.position, |w| w.at(0.0));
            let turn = link.curr.rotation.to_array();
            let offset = collider
                .position_wrt_parent()
                .map_or(Vec3::ZERO, |p| from_rp(p.translation));
            let shape = collider.shape().compute_local_aabb();
            let size = shape.maxs - shape.mins;
            let bits = [
                at.x, at.y, at.z, turn[0], turn[1], turn[2], turn[3], offset.x, offset.y, offset.z, size.x, size.y,
                size.z,
            ]
            .map(f32::to_bits);
            let groups = collider.collision_groups();
            let mut key = [0; 15];
            key[..13].copy_from_slice(&bits);
            key[13] = groups.memberships.bits();
            key[14] = groups.filter.bits();
            parts.push((key, e, link, collider, way));
        }
        // The order they are asked in decides between two that are as near.
        parts.sort_unstable_by_key(|(key, e, ..)| (*key, e.to_bits()));
        let params = self.physics.world.integration_parameters;
        for (_, e, link, collider, way) in parts {
            let mut pose = link.curr;
            let mut rigid = super::RigidBody3D::fixed();
            if let Some(way) = way {
                pose.position = way.at(0.0);
                rigid.kind = BodyKind::Kinematic;
            }
            let local = collider.position_wrt_parent().copied().unwrap_or_default();
            let mut reach = collider
                .shape()
                .compute_aabb(&(super::pose_to_rp(pose.position, pose.rotation) * local));
            let body = self
                .physics
                .world
                .insert_body(body_of(pose, rigid, super::Velocity3D::default()));
            let collider = self.physics.world.insert_collider(collider, Some(body));
            self.physics.links.insert(
                e,
                Link {
                    body,
                    collider,
                    active: true,
                    ..*link
                },
            );
            if let Some(way) = way {
                // Around its whole way, so the tree stays as it is.
                let first = reach;
                for p in &way.points {
                    reach.merge(&first.translated(to_rp(*p - pose.position)));
                }
                self.platforms.push(Platform {
                    entity: e,
                    way: way.clone(),
                    body,
                    collider,
                });
            }
            // Queries see it without a step, and the tree follows from the order.
            self.physics.world.broad_phase.set_aabb(&params, collider, reach);
        }
    }

    /// Puts the platforms where they are at `time`, with the speed they have
    /// for the `dt` after it.
    #[doc(hidden)]
    pub fn at(&mut self, time: f64, dt: f32) {
        let world = &mut self.physics.world;
        for p in &self.platforms {
            let Some(body) = world.bodies.get_mut(p.body) else {
                continue;
            };
            let pose = rp::Pose::from_parts(to_rp(p.way.at(time)), body.position().rotation);
            body.set_position(pose, false);
            body.set_linvel(to_rp(p.way.velocity(time, dt)), false);
            if let Some(c) = world.colliders.get_mut(p.collider) {
                let local = c.position_wrt_parent().copied().unwrap_or_default();
                c.set_position(pose * local);
            }
        }
    }
}
