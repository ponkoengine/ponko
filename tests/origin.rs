//! The world origin (feature `3d`): `origin::shift` moves everything the
//! engine holds in one step, and nothing seems to move.
#![cfg(feature = "3d")]
use ponko::math::DVec3;
use ponko::origin::{self, OriginShifted};
use ponko::prelude::*;

const SHIFT: Vec3 = Vec3::new(8192.0, 0.0, -4096.0);

#[test]
fn shifting_moves_transforms_cameras_and_views_by_minus_delta() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let a = ctx.world.spawn((d3::Transform::at(vec3(9000.0, 1.0, -4000.0)),));
        ctx.scene3d.camera.position = vec3(9000.0, 2.0, -4000.0);
        origin::shift(ctx, SHIFT);
        assert_eq!(
            ctx.world.get::<d3::Transform>(a).unwrap().position,
            vec3(808.0, 1.0, 96.0)
        );
        assert_eq!(ctx.scene3d.camera.position, vec3(808.0, 2.0, 96.0));
        assert_eq!(ctx.gfx.world_origin().position(), SHIFT.as_dvec3());
        assert_eq!(ctx.gfx.world_origin().shifts(), 1);
        let shifts = ctx.events.read::<OriginShifted>();
        assert_eq!(shifts.len(), 1);
        assert_eq!((shifts[0].delta, shifts[0].origin), (SHIFT, SHIFT.as_dvec3()));
    });
}

#[test]
fn a_zero_or_non_finite_shift_does_nothing() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        origin::shift(ctx, Vec3::ZERO);
        origin::shift(ctx, vec3(f32::NAN, 0.0, 0.0));
        assert_eq!(ctx.gfx.world_origin().shifts(), 0);
        assert!(ctx.events.read::<OriginShifted>().is_empty());
    });
}

#[test]
fn keep_near_shifts_in_whole_steps_only_past_the_radius() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let player = ctx.world.spawn((d3::Transform::at(vec3(100.0, 0.0, 0.0)),));
        let mut total = DVec3::ZERO;
        // Walk 50 km along +x: the player never gets farther than 1.5 radii.
        for _ in 0..500 {
            let t = ctx.world.get_mut::<d3::Transform>(player).unwrap();
            t.position.x += 100.0;
            let at = t.position;
            if let Some(d) = origin::keep_near(ctx, at, 2000.0) {
                assert_eq!(d.x % 1024.0, 0.0, "whole steps: {d}");
                total += d.as_dvec3();
            }
            assert!(ctx.world.get::<d3::Transform>(player).unwrap().position.x.abs() <= 3000.0);
        }
        let local = ctx.world.get::<d3::Transform>(player).unwrap().position;
        assert_eq!(ctx.gfx.world_origin().position(), total);
        assert_eq!(
            ctx.gfx.world_origin().to_absolute(local).x,
            50_100.0,
            "no drift: whole steps are exact"
        );
    });
}

#[cfg(feature = "physics3d")]
mod physics {
    use super::*;
    use ponko::d3::{Collider, QueryFilter, RigidBody, Velocity};

    #[test]
    fn bodies_keep_moving_and_queries_see_the_moved_world_at_once() {
        let (mut ball, mut floor) = (None, None);
        let mut world = Game::new("t", 1, 1)
            .physics3d(Vec3::ZERO)
            .sim_system(|ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 20 {
                    origin::shift(ctx, SHIFT);
                    // A ray straight down onto the floor, at the floor's new place.
                    let hit = ctx
                        .physics3d
                        .cast_ray(vec3(808.0, 3.0, 96.0), -Vec3::Y, 20.0, QueryFilter::default())
                        .map(|h| h.point);
                    assert_eq!(hit.map(|p| p.y), Some(0.5), "the floor is under its new place");
                }
            })
            .run_headless_with(40, |ctx| {
                floor = Some(ctx.world.spawn((
                    d3::Transform::at(vec3(9000.0, 0.0, -4000.0)),
                    RigidBody::fixed(),
                    Collider::cuboid(vec3(20.0, 1.0, 20.0)),
                )));
                ball = Some(ctx.world.spawn((
                    d3::Transform::at(vec3(9000.0, 5.0, -4000.0)),
                    RigidBody::dynamic(),
                    Collider::sphere(0.5),
                    Velocity {
                        linear: vec3(1.0, 0.0, 0.0),
                        angular: Vec3::ZERO,
                    },
                )));
            });
        // 40 ticks at 1 m/s from x = 9000 - 8192: 0.8 m along, nothing teleported.
        let p = world.get::<d3::Transform>(ball.unwrap()).unwrap().position;
        assert!((p - vec3(808.8, 5.0, 96.0)).length() < 0.05, "{p}");
        let v = world.get::<Velocity>(ball.unwrap()).unwrap().linear;
        assert!((v - vec3(1.0, 0.0, 0.0)).length() < 1e-3, "velocity carried on: {v}");
        let f = world.get_mut::<d3::Transform>(floor.unwrap()).unwrap().position;
        assert_eq!(f, vec3(808.0, 0.0, 96.0));
    }
}

#[test]
fn a_cell_streamer_keeps_its_cells_across_a_shift() {
    let mut cells = ponko::streaming::CellStreamer::new(256.0, 600.0, 800.0);
    cells.update(vec3(9000.0, 0.0, -4000.0), 1000);
    let mut before: Vec<_> = cells.loaded().collect();
    before.sort_unstable();
    let corner = cells.corner(before[0]);
    cells.set_origin(SHIFT.as_dvec3());
    cells.update(vec3(808.0, 0.0, 96.0), 1000);
    assert!(cells.to_load().is_empty() && cells.to_drop().is_empty());
    let mut after: Vec<_> = cells.loaded().collect();
    after.sort_unstable();
    assert_eq!(before, after);
    assert_eq!(cells.corner(before[0]), corner - SHIFT * vec3(1.0, 0.0, 1.0));
}

#[test]
fn far_terrain_built_after_a_shift_lands_where_it_was_and_keeps_its_cells() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let ground = ctx.gfx.default_material();
        // 2 km of ground sampled every 8 m, from (-1024, -1024): 16 meshes.
        let n = 257;
        let heights: Vec<f32> = (0..n * n).map(|i| (i % 7) as f32).collect();
        let mut far = ponko::terrain::FarTerrain::new(&heights, n, vec2(-1024.0, -1024.0), 8.0, 64.0, ground);
        far.set_cull_sphere(Vec3::ZERO, 3000.0);
        far.update(ctx);
        let placed = |ctx: &mut Ctx| {
            let mut at: Vec<[f32; 3]> = ctx
                .world
                .query::<(&d3::Transform, &Model)>()
                .iter()
                .map(|(t, _)| t.position.to_array())
                .collect();
            at.sort_by(|a, b| a.partial_cmp(b).unwrap());
            at
        };
        let before = placed(ctx);
        assert_eq!(before.len(), 16);
        let delta = vec3(4096.0, 3.0, -2048.0);
        ponko::origin::shift(ctx, delta);
        // No call: the next update reads the new origin.
        // Built again from nothing: where the shift moved the old meshes.
        let moved = placed(ctx);
        far.clear(ctx);
        far.update(ctx);
        assert_eq!(placed(ctx), moved);
        let expected: Vec<[f32; 3]> = before
            .iter()
            .map(|p| (Vec3::from_array(*p) - delta).to_array())
            .collect();
        assert_eq!(moved, expected);
        // Cells stay on the grid the corner was given on.
        far.cut((0, 0));
        assert!(far.is_cut((0, 0)));
        far.update(ctx);
        assert_eq!(far.mesh_count(), 16);
    });
}

/// A ball flies through a coin. Whenever the origin moves meanwhile, the
/// touch is told once, as when it doesn't.
#[cfg(feature = "physics3d")]
#[test]
fn a_touch_that_starts_as_the_origin_moves_is_told() {
    use ponko::d3;
    use std::{cell::Cell, rc::Rc};
    for shift_at in 0..30 {
        let touches = Rc::new(Cell::new(0));
        let seen = touches.clone();
        Game::new("test", 1, 1)
            .physics3d(Vec3::ZERO)
            .fixed_hz(60)
            .sim_system(move |ctx: &mut Ctx| {
                seen.set(seen.get() + ctx.events.read::<CollisionStarted>().len());
                if ctx.time.sim_tick() == shift_at {
                    ponko::origin::shift(ctx, vec3(500.0, 0.0, 0.0));
                }
            })
            .run_headless_with(40, |ctx| {
                let coin = d3::Collider::sphere(0.5).sensor();
                ctx.world
                    .spawn((d3::Transform::default(), d3::RigidBody::fixed(), coin));
                let speed = d3::Velocity {
                    linear: Vec3::X * 10.0,
                    ..Default::default()
                };
                let ball = d3::Collider::sphere(0.5);
                let at = d3::Transform::at(vec3(-3.0, 0.0, 0.0));
                ctx.world.spawn((at, d3::RigidBody::dynamic(), ball, speed));
            });
        assert_eq!(touches.get(), 1, "the origin moved at tick {shift_at}");
    }
}
