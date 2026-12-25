//! Cylinder colliders (barrels, pillars, wheels). Run with
//! `--features 3d,physics3d`.
#![cfg(all(feature = "physics3d", feature = "3d"))]

use ponko::d3::{Collider, CollisionMeshData, QueryFilter, RigidBody, Shape, Transform};
use ponko::prelude::*;
use std::f32::consts::FRAC_PI_2;

const SEEN: fn() -> QueryFilter = QueryFilter::default;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

#[test]
fn a_barrel_stands_on_its_end_and_rolls_on_its_side() {
    let mut bodies = Vec::new();
    let world = Game::new("barrels", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .run_headless_with(200, |ctx| {
            let slope = Quat::from_rotation_z(-0.15);
            ctx.world.spawn((
                Transform::default().rotated(slope),
                RigidBody::fixed(),
                Collider::cuboid(vec3(60.0, 1.0, 60.0)),
            ));
            let lying = slope * Quat::from_rotation_x(FRAC_PI_2);
            let barrel = Collider::cylinder(0.8, 0.3).friction(0.9);
            for (z, turned, high) in [(-10.0, slope, 0.4), (0.0, lying, 0.3)] {
                let at = slope * vec3(-10.0, 0.5 + high + 0.01, z);
                let place = Transform::at(at).rotated(turned);
                bodies.push((ctx.world.spawn((place, RigidBody::dynamic(), barrel)), at));
            }
        });
    let went = |(e, from): (Entity, Vec3)| world.get::<Transform>(e).unwrap().position.distance(from);
    let (stands, rolls) = (went(bodies[0]), went(bodies[1]));
    assert!(stands < 0.1, "the standing one stays: {stands}");
    assert!(rolls > 3.0, "the lying one rolls: {rolls}");
}

#[test]
fn casts_overlaps_and_ways_out_know_its_flat_ends_and_its_scale() {
    let game = Game::new("queries", 1, 1).physics3d(Vec3::ZERO);
    game.sim_system(|ctx: &mut Ctx| {
        if ctx.time.sim_tick() != 2 {
            return;
        }
        let p = &ctx.physics3d;
        // As wide as the larger scale across: 1 m, and 3 m tall.
        let down = |x: f32, z: f32| {
            let ray = p.cast_ray(vec3(x, 9.0, z), Vec3::NEG_Y, 20.0, SEEN());
            ray.map(|h| h.point.y)
        };
        assert!(near(down(0.0, 0.0).unwrap(), 1.5));
        assert!(near(down(0.95, 0.0).unwrap(), 1.5), "flat up to its edge");
        assert!(down(0.8, 0.8).is_none(), "round, not a box");
        let mut found = Vec::new();
        p.overlap_cylinder(vec3(0.0, 2.0, 0.0), 0.9, 0.5, Quat::IDENTITY, SEEN(), &mut found);
        assert!(found.is_empty(), "above it: {found:?}");
        p.overlap_cylinder(vec3(0.0, 2.0, 0.0), 1.1, 0.5, Quat::IDENTITY, SEEN(), &mut found);
        assert_eq!(found.len(), 1);
        // A wheel lying on its side meets the top with its round side.
        let wheel = Quat::from_rotation_z(FRAC_PI_2);
        let hit = p.cast_cylinder(vec3(0.0, 5.0, 0.0), 0.2, 0.5, wheel, Vec3::NEG_Y, 9.0, SEEN());
        assert!(near(hit.unwrap().distance, 3.0), "{hit:?}");
        let mut out = Vec::new();
        let cup = Shape::Cylinder {
            height: 1.0,
            radius: 0.2,
        };
        p.penetrations(cup, vec3(0.0, 1.9, 0.0), Quat::IDENTITY, SEEN(), &mut out);
        assert!(near(out[0].depth, 0.1) && out[0].normal.y > 0.99, "{out:?}");
        // One in a compound follows the same rule: 4 m tall, 1 m wide.
        assert!(near(down(20.95, 0.0).unwrap(), 2.0));
        assert!(down(20.8, 0.8).is_none());
    })
    .run_headless_with(3, |ctx| {
        let place = Transform {
            scale: vec3(2.0, 3.0, 1.0),
            ..Transform::default()
        };
        ctx.world.spawn((place, Collider::cylinder(1.0, 0.5)));
        let part = Shape::Cylinder {
            height: 2.0,
            radius: 0.5,
        };
        let data = CollisionMeshData::compound(&[(Vec3::ZERO, Quat::IDENTITY, part)]).unwrap();
        let shape = ctx.physics3d.add_mesh(&data);
        let place = Transform::at(Vec3::X * 20.0).scaled(2.0);
        ctx.world.spawn((place, Collider::mesh(shape)));
    });
}
