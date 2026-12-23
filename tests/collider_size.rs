//! How large bodies are: with the scale of their entity, in 2D and 3D.
#![cfg(all(feature = "physics", feature = "physics3d"))]

use ponko::prelude::*;
use ponko::{d2, d3};

const LONG: Vec3 = vec3(6.0, 0.5, 1.0);

/// Where balls dropped over the ends of planks come to rest.
#[test]
fn a_body_is_as_large_as_its_scale_makes_it() {
    let mut balls = Vec::new();
    let world = Game::new("t", 1, 1)
        .physics(vec2(0.0, 980.0))
        .physics3d(vec3(0.0, -9.81, 0.0))
        .sim_system(|ctx: &mut Ctx| {
            // The second pair of planks grows while the game runs.
            if ctx.time.sim_tick() == 5 {
                ctx.world
                    .query::<(&mut d2::Transform, &Name)>()
                    .for_each(|(t, _)| t.scale = LONG.truncate());
                ctx.world
                    .query::<(&mut d3::Transform, &Name)>()
                    .for_each(|(t, _)| t.scale = LONG);
            }
        })
        .run_headless_with(120, |ctx| {
            for (z, grows) in [(0.0, false), (10.0, true)] {
                let scale = if grows { Vec3::ONE } else { LONG };
                let flat = d2::Transform::at(vec2(0.0, 1000.0 * z));
                let plank = d2::Transform {
                    scale: scale.truncate(),
                    ..flat
                };
                let e = ctx.world.spawn((plank, d2::Collider::rect(vec2(128.0, 128.0))));
                let at = flat.position + vec2(350.0, -100.0);
                balls.push(ctx.world.spawn((
                    d2::Transform::at(at),
                    d2::RigidBody::dynamic(),
                    d2::Collider::circle(10.0),
                )));
                let plank = d3::Transform {
                    scale,
                    ..d3::Transform::at(vec3(0.0, 0.0, z))
                };
                let e3 = ctx.world.spawn((plank, d3::Collider::cuboid(Vec3::ONE)));
                balls.push(ctx.world.spawn((
                    d3::Transform::at(vec3(2.8, 1.5, z)),
                    d3::RigidBody::dynamic(),
                    d3::Collider::sphere(0.1),
                )));
                if grows {
                    ctx.world.insert(e, Name("grows".into()));
                    ctx.world.insert(e3, Name("grows".into()));
                }
            }
        });
    for pair in balls.chunks(2) {
        let y = world.get::<d2::Transform>(pair[0]).unwrap().position.y % 10_000.0;
        assert!(
            (y - (-42.0)).abs() < 1.0 || (y - 9958.0).abs() < 1.0,
            "on the plank: {y}"
        );
        let y = world.get::<d3::Transform>(pair[1]).unwrap().position.y;
        assert!((y - 0.35).abs() < 0.02, "on the plank: {y}");
    }
}

#[derive(Component)]
struct Name(#[allow(dead_code)] String);

/// A table of three shapes, stretched and mirrored: its parts are where they
/// are drawn. And a hero twice as large bumps its head.
#[test]
fn compounds_and_characters_take_the_scale() {
    let mut hero = None;
    let world = Game::new("t", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 3 {
                return;
            }
            let down = |ctx: &Ctx, x: f32| {
                let hit = ctx
                    .physics3d
                    .cast_ray(vec3(x, 9.0, 50.0), Vec3::NEG_Y, 20.0, d3::QueryFilter::default());
                hit.map(|h| (h.point.y * 100.0).round() / 100.0)
            };
            // The box of 1 m at x 2, three times as long and mirrored.
            assert_eq!(down(ctx, -6.0), Some(1.0));
            assert_eq!(down(ctx, -7.4), Some(1.0));
            assert_eq!(down(ctx, 6.0), None);
            // The ball takes the larger side; the capsule is twice as tall.
            assert_eq!(down(ctx, 0.0), Some(1.5));
            assert_eq!(down(ctx, 9.0), Some(2.0));
        })
        .run_headless_with(60, |ctx| {
            let part = |x: f32, shape| (d3::Transform::at(vec3(x, 0.0, 0.0)), shape);
            let parts = [
                part(2.0, d3::Shape::Cuboid { size: Vec3::ONE }),
                part(0.0, d3::Shape::Sphere { radius: 0.5 }),
                part(-3.0, d3::Collider::capsule(2.0, 0.5).shape),
            ];
            let parts = parts.map(|(t, shape)| (t.position, t.rotation, shape));
            let data = d3::CollisionMeshData::compound(&parts).unwrap();
            let mesh = ctx.physics3d.add_mesh(&data);
            let table = d3::Transform {
                scale: vec3(-3.0, 2.0, 1.0),
                ..d3::Transform::at(vec3(0.0, 0.0, 50.0))
            };
            ctx.world.spawn((table, d3::Collider::mesh(mesh)));
            let slab = d3::Collider::cuboid(vec3(10.0, 1.0, 10.0));
            ctx.world.spawn((d3::Transform::at(vec3(0.0, -0.5, 0.0)), slab));
            // Room for a hero of 1.8 m, not for one twice as large.
            ctx.world.spawn((d3::Transform::at(vec3(5.0, 2.5, 0.0)), slab));
            let mut walks = d3::Character::new(1.8, 0.3);
            walks.velocity.x = 3.0;
            let large = d3::Transform::at(vec3(-3.0, 0.1, 0.0)).scaled(2.0);
            hero = Some(ctx.world.spawn((large, walks)));
        });
    let x = world.get::<d3::Transform>(hero.unwrap()).unwrap().position.x;
    assert!((x - -0.6).abs() < 0.1, "stopped by the ceiling's edge: {x}");
}

/// Whoever is asked, a capsule of 1.8 is 1.8 from end to end: under a ceiling
/// at 2.0 there is room for 0.2 more.
#[test]
fn a_capsule_is_as_tall_as_its_height_for_everyone() {
    Game::new("t", 1, 1)
        .physics(Vec2::ZERO)
        .physics3d(Vec3::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 2 {
                return;
            }
            let all = d3::QueryFilter::default();
            let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} is not {b}");
            let up = ctx
                .physics3d
                .cast_capsule(vec3(0.0, 0.95, 0.0), 1.8, 0.3, Vec3::Y, 9.0, all);
            near(up.unwrap().distance, 0.15);
            let mut found = Vec::new();
            ctx.physics3d
                .overlap_capsule(vec3(0.0, 1.0, 0.0), 1.99, 0.3, all, &mut found);
            assert!(found.is_empty());
            ctx.physics3d
                .overlap_capsule(vec3(0.0, 1.0, 0.0), 2.01, 0.3, all, &mut found);
            assert_eq!(found.len(), 2, "the floor and the ceiling");
            // A collider and a character of 1.8 m, seen by a ray from above.
            for x in [20.0, 30.0] {
                let hit = ctx.physics3d.cast_ray(vec3(x, 9.0, 0.0), Vec3::NEG_Y, 20.0, all);
                near(hit.unwrap().point.y, 1.8);
            }
            // Less tall than it is wide: a ball.
            let ball = ctx.physics3d.cast_ray(vec3(40.0, 9.0, 0.0), Vec3::NEG_Y, 20.0, all);
            near(ball.unwrap().point.y, 0.5);
            let flat = d2::QueryFilter::default();
            let up = ctx.physics.cast_capsule(Vec2::ZERO, 40.0, 8.0, Vec2::Y, 900.0, flat);
            near(up.unwrap().distance, 80.0);

            let tall = d3::Character::new(1.8, 0.3);
            let fits = |c: d3::Character, at: Vec3| c.fits(&ctx.physics3d, None, at);
            assert!(fits(tall, Vec3::ZERO));
            assert!(!fits(d3::Character::new(2.1, 0.3), Vec3::ZERO));
            assert!(!fits(tall, vec3(20.0, 0.0, 0.0)), "somebody is there");
            // A character looks through itself.
            let mut me = None;
            ctx.world
                .query::<(Entity, &d3::Character)>()
                .for_each(|(e, _)| me = Some(e));
            assert!(tall.fits(&ctx.physics3d, me, vec3(30.0, 0.0, 0.0)));
            assert!(!fits(tall, vec3(30.0, 0.0, 0.0)));
        })
        .run_headless_with(3, |ctx| {
            let slab = d3::Collider::cuboid(vec3(10.0, 1.0, 10.0));
            for y in [-0.5, 2.5] {
                ctx.world.spawn((d3::Transform::at(vec3(0.0, y, 0.0)), slab));
            }
            let hero = d3::Character::new(1.8, 0.3);
            ctx.world
                .spawn((d3::Transform::at(vec3(20.0, 0.0, 0.0)), hero.collider()));
            ctx.world.spawn((d3::Transform::at(vec3(30.0, 0.0, 0.0)), hero));
            let ball = d3::Collider::capsule(0.2, 0.5);
            ctx.world.spawn((d3::Transform::at(vec3(40.0, 0.0, 0.0)), ball));
            let wall = d2::Collider::rect(vec2(100.0, 10.0));
            ctx.world.spawn((d2::Transform::at(vec2(0.0, 105.0)), wall));
        });
}
