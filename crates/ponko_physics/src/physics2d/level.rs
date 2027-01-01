//! The level on its own: a copy of the physics with only what stands still
//! and what moves on a fixed way, for characters that are simulated again
//! and again (`net::LevelView`).

use rapier2d::parry::bounding_volume::BoundingVolume as _;
use rapier2d::prelude as rp;

use super::character::{self, Character2D, Who};
use super::{Collider, Link, Physics, collider_of, to_rp};
use crate::collision::BodyKind;
use crate::moving_platform::MovingPlatform;
use glam::Vec2;
use ponko_ecs::{Entity, World};

/// One platform of the level, and the way it goes.
struct Platform {
    entity: Entity,
    way: MovingPlatform,
    body: rp::RigidBodyHandle,
    collider: rp::ColliderHandle,
}

/// The fixed colliders and the platforms of a game's physics. Two machines
/// that loaded the same level have the same one, whatever ids their entities
/// have and in whatever order they came.
#[derive(Default)]
#[doc(hidden)]
pub struct Level2D {
    #[doc(hidden)]
    pub physics: Physics,
    platforms: Vec<Platform>,
    /// What it was made from.
    made: Option<u64>,
}

impl Level2D {
    /// Follows `from`: made again when a fixed collider came, went or changed.
    #[doc(hidden)]
    pub fn follow(&mut self, from: &Physics, world: &mut World) {
        self.physics.gravity = from.gravity;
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

    fn make(&mut self, from: &Physics, world: &World) {
        self.physics = Physics::new(from.gravity);
        self.physics.layers = from.layers.clone();
        self.platforms.clear();
        let mut parts: Vec<([u32; 13], Entity, &Link, Option<&MovingPlatform>)> = Vec::new();
        for (e, link) in from.links.pairs() {
            let way = world.get::<MovingPlatform>(e);
            if link.off || link.shape.sensor || (way.is_none() && link.rigid.kind != BodyKind::Fixed) {
                continue;
            }
            let Some(collider) = from.world.colliders.get(link.collider) else {
                continue;
            };
            let at = way.map_or(link.transform.position, |w| w.at(0.0).truncate());
            let shape = collider.shape().compute_local_aabb();
            let side = link.shape.one_way.unwrap_or(Vec2::ZERO);
            let key = [
                at.x,
                at.y,
                link.transform.rotation,
                link.shape.offset.x,
                link.shape.offset.y,
                shape.mins.x,
                shape.mins.y,
                shape.maxs.x,
                shape.maxs.y,
                side.x,
                side.y,
            ]
            .map(f32::to_bits);
            let [a, b, c, d, e2, f, g, h, i, j, k] = key;
            let groups = collider.collision_groups();
            let key = [
                a,
                b,
                c,
                d,
                e2,
                f,
                g,
                h,
                i,
                j,
                k,
                groups.memberships.bits(),
                groups.filter.bits(),
            ];
            parts.push((key, e, link, way));
        }
        // The order they are asked in decides between two that are as near.
        parts.sort_unstable_by_key(|(key, e, ..)| (*key, e.to_bits()));
        let params = self.physics.world.integration_parameters;
        for (_, e, link, way) in parts {
            let mut transform = link.transform;
            let mut rigid = link.rigid;
            rigid.kind = BodyKind::Fixed;
            if let Some(way) = way {
                transform.position = way.at(0.0).truncate();
                rigid.kind = BodyKind::Kinematic;
            }
            self.physics
                .insert(e, &transform, rigid, link.shape, false, super::Velocity::default());
            let Some(made) = self.physics.links.get(e).copied() else {
                continue;
            };
            let Some(collider) = self.physics.world.colliders.get(made.collider) else {
                continue;
            };
            let mut reach = collider.compute_aabb();
            if let Some(way) = way {
                // Around its whole way, so the tree stays as it is.
                let first = way.at(0.0).truncate();
                for p in &way.points {
                    let there = collider.compute_aabb().translated(to_rp(p.truncate() - first));
                    reach.merge(&there);
                }
                self.platforms.push(Platform {
                    entity: e,
                    way: way.clone(),
                    body: made.body,
                    collider: made.collider,
                });
            }
            // Queries see it without a step, and the tree follows from the order.
            self.physics.world.broad_phase.set_aabb(&params, made.collider, reach);
        }
    }

    /// Puts the platforms where they are at `time`, on their way for `dt`.
    #[doc(hidden)]
    pub fn at(&mut self, time: f64, dt: f32) {
        let world = &mut self.physics.world;
        for p in &self.platforms {
            let Some(body) = world.bodies.get_mut(p.body) else {
                continue;
            };
            let pose = rp::Pose::from_parts(to_rp(p.way.at(time).truncate()), body.position().rotation);
            body.set_position(pose, false);
            body.set_linvel(to_rp(p.way.velocity(time, dt).truncate()), false);
            if let Some(c) = world.colliders.get_mut(p.collider) {
                let local = c.position_wrt_parent().copied().unwrap_or_default();
                c.set_position(pose * local);
            }
        }
    }
}

impl Physics {
    /// One step of a character that isn't in this world, from `at`: where it
    /// gets to. With `falls`, one-way colliders don't hold it until it is out
    /// of them.
    #[doc(hidden)]
    pub fn walk(&self, c: &mut Character2D, shape: &Collider, at: Vec2, falls: &mut bool, dt: f32) -> Vec2 {
        if dt <= 0.0 || !at.is_finite() {
            return at;
        }
        let nobody = Entity::from_bits(u64::MAX);
        let own = collider_of(*shape, self.layers.groups(shape.layer), true, nobody);
        let pose = |at: Vec2| rp::Pose::from_parts(to_rp(at), rp::Rotation::IDENTITY) * *own.position();
        let start = pose(at);
        let who = Who {
            entity: nobody,
            body: None,
            groups: own.collision_groups(),
            shape: own.shape(),
            start,
            falls: *falls,
        };
        let at = at + character::walk(self, &who, c, dt, &mut Vec::new());
        *falls = *falls && self.in_one_way(&own, &pose(at));
        at
    }

    /// Whether `own` at `pose` is in a one-way collider, or just over one.
    fn in_one_way(&self, own: &rp::Collider, pose: &rp::Pose) -> bool {
        let reach = own.shape().compute_aabb(pose).loosened(super::one_way::NEAR);
        let queries = self
            .world
            .query_pipeline_with_filter(rp::QueryFilter::default().groups(own.collision_groups()));
        queries.intersect_aabb_conservative(reach).any(|(_, c)| {
            let platform = Entity::from_bits(c.user_data as u64);
            let one_way = self.links.get(platform).is_some_and(|l| l.shape.one_way.is_some());
            one_way
                && rapier2d::parry::query::contact(pose, own.shape(), c.position(), c.shape(), super::one_way::NEAR)
                    .is_ok_and(|c| c.is_some())
        })
    }
}
