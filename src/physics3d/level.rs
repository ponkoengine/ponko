//! The 3D level on its own: see [`physics::level`](crate::physics::level).

use rapier3d::parry::bounding_volume::BoundingVolume as _;
use rapier3d::parry::query::{ShapeCastOptions, contact};
use rapier3d::parry::shape::Shape as _;
use rapier3d::prelude as rp;

use super::character::{Capsule, Character3D, SKIN};
use super::{Link, LinkKind, Physics3D, body_of, from_rp, groups_to_rp, to_rp};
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
    /// How far it goes in the step at hand.
    ride: Vec3,
}

/// What the level is made of: the key it is sorted by, whose it is, its
/// collider, and its way if it has one.
type Part<'a> = ([u32; 15], Entity, &'a Link, rp::Collider, Option<&'a MovingPlatform>);

/// The fixed colliders (terrain and meshes too) and the platforms of a
/// game's 3D physics, the same on every machine that loaded the level.
#[derive(Default)]
pub(crate) struct Level3D {
    pub(crate) physics: Physics3D,
    platforms: Vec<Platform>,
    /// What it was made from.
    made: Option<u64>,
}

impl Level3D {
    /// Follows `from`: made again when a fixed collider came, went or changed.
    pub(crate) fn follow(&mut self, from: &Physics3D, world: &mut World) {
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

    fn make(&mut self, from: &Physics3D, world: &World) {
        self.physics = Physics3D::new(from.gravity);
        self.physics.layers = from.layers.clone();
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
                    ride: Vec3::ZERO,
                });
            }
            // Queries see it without a step, and the tree follows from the order.
            self.physics.world.broad_phase.set_aabb(&params, collider, reach);
        }
    }

    /// Puts the platforms where they are `dt` after `time`. Who stands on one
    /// goes there with it first ([`walk`](Self::walk)).
    pub(crate) fn at(&mut self, time: f64, dt: f32) {
        let world = &mut self.physics.world;
        for p in &mut self.platforms {
            let there = p.way.at(time + f64::from(dt));
            p.ride = there - p.way.at(time);
            let Some(body) = world.bodies.get_mut(p.body) else {
                continue;
            };
            let pose = rp::Pose::from_parts(to_rp(there), body.position().rotation);
            body.set_position(pose, false);
            if let Some(c) = world.colliders.get_mut(p.collider) {
                let local = c.position_wrt_parent().copied().unwrap_or_default();
                c.set_position(pose * local);
            }
        }
    }

    /// One step of a character that isn't in the physics, from `feet`: where
    /// it gets to.
    pub(crate) fn walk(&self, c: &mut Character3D, feet: Vec3, dt: f32) -> Vec3 {
        if dt <= 0.0 || !feet.is_finite() {
            return feet;
        }
        let ride = if c.grounded && c.velocity.y <= 0.0 {
            self.ride(c, feet)
        } else {
            Vec3::ZERO
        };
        let nobody = Entity::from_bits(u64::MAX);
        self.physics.move_character(nobody, c, feet + ride, dt)
    }

    /// How far the platform under `feet` takes `c`, until something is in
    /// the way.
    fn ride(&self, c: &Character3D, feet: Vec3) -> Vec3 {
        let capsule = Capsule::of(c, Vec3::ONE);
        let shape = capsule.shape();
        let pose = |feet: Vec3| rp::Pose::from_translation(to_rp(feet + Vec3::Y * capsule.center()));
        let world = &self.physics.world;
        let groups = groups_to_rp(self.physics.layers.groups(c.layer));
        for p in &self.platforms {
            let Some(collider) = world.colliders.get(p.collider) else {
                continue;
            };
            if p.ride == Vec3::ZERO || !collider.collision_groups().test(groups) {
                continue;
            }
            // Where it would stand if it rode this one.
            let there = pose(feet + p.ride);
            if !shape
                .compute_aabb(&there)
                .loosened(SKIN * 4.0)
                .intersects(&collider.compute_aabb())
            {
                continue;
            }
            let under = contact(&there, &shape, collider.position(), collider.shape(), SKIN * 4.0)
                .ok()
                .flatten()
                .is_some_and(|c| from_rp(c.normal2).y > 0.5);
            if !under {
                continue;
            }
            let filter = rp::QueryFilter::default()
                .exclude_sensors()
                .exclude_rigid_body(p.body)
                .groups(groups);
            let options = ShapeCastOptions {
                max_time_of_impact: 1.0,
                target_distance: SKIN * 0.5,
                stop_at_penetration: false,
                compute_impact_geometry_on_penetration: true,
            };
            let free = world
                .query_pipeline_with_filter(filter)
                .cast_shape(&pose(feet), to_rp(p.ride), &shape, options)
                .map_or(1.0, |(_, hit)| hit.time_of_impact);
            return p.ride * free;
        }
        Vec3::ZERO
    }
}
