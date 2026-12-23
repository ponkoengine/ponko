//! Physics ground for a large terrain: heightfield colliders streamed in
//! round collider foci, made from the ground as drawn, following a moving
//! focus and the world origin, and made again when the ground is edited.
#![cfg(all(feature = "3d", feature = "physics3d"))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, RwLock};

use ponko::d3::{Collider, ColliderFocus, QueryFilter, RigidBody, Transform};
use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainColliders, LargeTerrainDesc, TerrainRegion};

fn hills(x: f32, z: f32) -> f32 {
    120.0 * (x / 900.0).sin() * (z / 700.0).cos() + 15.0 * (x / 61.0 + z / 47.0).sin()
}

/// Craters (centre, radius, depth) the fill function reads.
type Craters = Arc<RwLock<Vec<(Vec2, f32, f32)>>>;

fn ground(craters: &[(Vec2, f32, f32)], p: Vec2) -> f32 {
    let dug: f32 = craters
        .iter()
        .map(|&(at, radius, depth)| depth * (1.0 - p.distance(at) / radius).max(0.0))
        .sum();
    hills(p.x, p.y) - dug
}

/// 32 km, 7 levels: finest tiles 500 m wide, heights 7.8 m apart.
fn terrain(ctx: &mut Ctx, craters: &Craters) -> LargeTerrain {
    let desc = LargeTerrainDesc::new(vec2(-16_000.0, -16_000.0), 32_000.0, 7).with_max_uploads(16);
    let read = craters.clone();
    LargeTerrain::new(
        desc,
        ctx.gfx.default_material(),
        move |region: &TerrainRegion, out: &mut [f32]| {
            let craters = read.read().unwrap();
            let n = region.count();
            for (k, h) in out.iter_mut().enumerate() {
                *h = ground(&craters, region.point(k % n, k / n));
            }
        },
    )
    .with_colliders(LargeTerrainColliders::default().with_friction(1.0))
}

/// What a probe down at a point found: the physics hit's height and
/// entity, and the terrain's own ray hit's height, level and collider.
#[derive(Debug, Clone, Copy)]
struct Probe {
    physics: Option<(f32, Entity)>,
    terrain: Option<(f32, u32)>,
    collider: Option<Entity>,
}

fn probe(ctx: &Ctx, terrain: &LargeTerrain, x: f32, z: f32) -> Probe {
    let from = vec3(x, 2_000.0, z);
    let physics = ctx
        .physics3d
        .cast_ray(from, Vec3::NEG_Y, 5_000.0, QueryFilter::default())
        .map(|h| (h.point.y, h.entity));
    let terrain_hit = terrain
        .cast_ray(from, Vec3::NEG_Y, f32::INFINITY)
        .map(|h| (h.point.y, h.level));
    Probe {
        physics,
        terrain: terrain_hit,
        collider: terrain.collider_at(x, z),
    }
}

/// The physics ground at each point is the terrain's, from the finest
/// level, on the collider of the tile under it.
fn assert_solid(probes: &[Probe], finest: u32, what: &str) {
    for p in probes {
        let (Some((py, entity)), Some((ty, level))) = (p.physics, p.terrain) else {
            panic!("{what}: no ground at a probe: {p:?}");
        };
        assert!((py - ty).abs() < 2e-3, "{what}: physics at {py}, drawn at {ty}: {p:?}");
        assert_eq!(level, finest, "{what}: {p:?}");
        assert_eq!(Some(entity), p.collider, "{what}: {p:?}");
    }
}

/// What the run saw, phase by phase.
#[derive(Default, Debug)]
struct Seen {
    /// Updates that had colliders before the finest tiles round the focus were in.
    early_colliders: u32,
    at_a: Vec<Probe>,
    away_from_a: Option<Probe>,
    colliders_at_a: usize,
    at_b: Vec<Probe>,
    a_after_move: Option<Probe>,
    dug_at_b: Option<(f32, Probe)>,
    ball: Option<(f32, f32)>,
}

const FINEST: u32 = 6;

#[test]
fn colliders_follow_a_focus_and_the_edited_ground() {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let out = seen.clone();
    let craters = Craters::default();
    let state: Rc<RefCell<Option<(LargeTerrain, Entity)>>> = Rc::default();
    let setup_state = state.clone();
    let setup_craters = craters.clone();
    // World positions of the two places the focus visits (x, z).
    let a = vec2(1_234.0, -2_345.0);
    let b = vec2(7_456.0, 3_210.0);
    let mut phase = 0;
    let mut wait = 0;
    let mut ball = None;
    Game::new("t", 1280, 720)
        .headless_frames(true)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .system(move |ctx: &mut Ctx| {
            let mut state = state.borrow_mut();
            let Some((terrain, focus)) = state.as_mut() else { return };
            let focus = *focus;
            let origin = ctx.gfx.world_origin();
            let local = |p: Vec2| origin.to_local(glam::DVec3::new(f64::from(p.x), 0.0, f64::from(p.y)));
            let eye = ctx.world.get::<Transform>(focus).unwrap().position + vec3(0.0, 3_000.0, 0.0);
            terrain.update_from(ctx, eye);
            let mut seen = out.borrow_mut();
            let settled = terrain.is_settled();
            if !settled {
                std::thread::sleep(std::time::Duration::from_millis(1));
                wait = 0;
                let at = ctx.world.get::<Transform>(focus).unwrap().position;
                let near = vec2(at.x, at.z);
                if terrain.stats().colliders > 0
                    && !terrain.is_region_ready(near - Vec2::splat(150.0), near + Vec2::splat(150.0))
                {
                    seen.early_colliders += 1;
                }
                return;
            }
            // Settled: give physics a few steps to take the colliders in.
            wait += 1;
            if wait < 4 {
                return;
            }
            wait = 0;
            let ring = |c: Vec3| -> Vec<Vec2> {
                (0..12)
                    .map(|k| {
                        let angle = k as f32 * 0.52;
                        vec2(c.x, c.z) + vec2(angle.cos(), angle.sin()) * (10.0 + k as f32 * 8.0)
                    })
                    .collect()
            };
            match phase {
                0 => {
                    let at = local(a);
                    seen.at_a = ring(at).iter().map(|p| probe(ctx, terrain, p.x, p.y)).collect();
                    seen.away_from_a = Some(probe(ctx, terrain, at.x + 2_000.0, at.z));
                    seen.colliders_at_a = terrain.stats().colliders;
                    // The origin moves 3 km, and the focus goes to B.
                    ponko::origin::shift(ctx, vec3(3_000.0, 0.0, -1_000.0));
                    let to = ctx.gfx.world_origin().to_local(glam::DVec3::new(
                        f64::from(b.x),
                        f64::from(hills(b.x, b.y)),
                        f64::from(b.y),
                    ));
                    ctx.world.get_mut::<Transform>(focus).unwrap().position = to;
                    phase = 1;
                }
                1 => {
                    let at = local(b);
                    seen.at_b = ring(at).iter().map(|p| probe(ctx, terrain, p.x, p.y)).collect();
                    let was = local(a);
                    seen.a_after_move = Some(probe(ctx, terrain, was.x, was.z));
                    // A crater at B: the fill function changes, then the ground is refreshed.
                    craters.write().unwrap().push((b, 60.0, 20.0));
                    terrain.refresh_region(
                        ctx,
                        vec2(at.x, at.z) - Vec2::splat(60.0),
                        vec2(at.x, at.z) + Vec2::splat(60.0),
                    );
                    phase = 2;
                }
                2 => {
                    let at = local(b);
                    let want = ground(&craters.read().unwrap(), b);
                    seen.dug_at_b = Some((want, probe(ctx, terrain, at.x, at.z)));
                    // A ball dropped into the crater comes to rest on its floor.
                    ball = Some(ctx.world.spawn((
                        Transform::at(vec3(at.x, want + 6.0, at.z)),
                        RigidBody {
                            lock_rotation: true,
                            ..RigidBody::dynamic()
                        },
                        Collider::sphere(0.5).friction(1.0),
                    )));
                    phase = 3;
                }
                3 => {
                    // Settled stays true: count frames here instead.
                    wait = -200;
                    phase = 4;
                }
                _ => {
                    let p = ctx.world.get::<Transform>(ball.unwrap()).unwrap().position;
                    seen.ball = Some((p.y, terrain.height_at(p.x, p.z).unwrap()));
                    ctx.quit();
                }
            }
        })
        .run_headless_with(60_000, move |ctx| {
            let terrain = terrain(ctx, &setup_craters);
            let at = vec3(a.x, hills(a.x, a.y), a.y);
            let focus = ctx.world.spawn((Transform::at(at), ColliderFocus::new(150.0, 250.0)));
            *setup_state.borrow_mut() = Some((terrain, focus));
        });
    let seen = seen.take();
    println!("{seen:#?}");
    assert!(seen.early_colliders > 0, "colliders came from coarser tiles first");
    assert_solid(&seen.at_a, FINEST, "round A");
    // 150 m round a focus over 500 m tiles: at most 2 × 2 tiles, at least one.
    assert!((1..=4).contains(&seen.colliders_at_a), "{}", seen.colliders_at_a);
    let away = seen.away_from_a.unwrap();
    assert!(
        away.physics.is_none() && away.collider.is_none(),
        "no ground 2 km away: {away:?}"
    );
    assert_solid(&seen.at_b, FINEST, "round B, after an origin shift");
    let gone = seen.a_after_move.unwrap();
    assert!(gone.physics.is_none() && gone.collider.is_none(), "A dropped: {gone:?}");
    let (want, dug) = seen.dug_at_b.unwrap();
    assert_solid(&[dug], FINEST, "the crater");
    let (floor, before) = (dug.physics.unwrap().0, hills(b.x, b.y));
    // The triangles round the cone's tip stop short of it by up to a third of its depth.
    assert!(
        floor < before - 12.0 && floor > want - 0.5,
        "the crater floor at {floor}: {before} dug to {want}"
    );
    let (y, floor) = seen.ball.unwrap();
    assert!(
        (y - (floor + 0.5)).abs() < 0.1,
        "the ball rests at {y} on ground at {floor}"
    );
}

// ANCHOR: large_terrain_colliders
/// Solid ground round the player: heightfield colliders on the finest
/// tiles within 200 m of it, kept until it's 300 m away.
fn solid_ground(ctx: &mut Ctx, world: LargeTerrain, player: Entity) -> LargeTerrain {
    ctx.world.insert(player, ColliderFocus::new(200.0, 300.0));
    world.with_colliders(LargeTerrainColliders::default().with_friction(0.8))
}
// ANCHOR_END: large_terrain_colliders

#[test]
fn the_guide_player_stands_on_solid_ground() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let player = ctx.world.spawn((Transform::at(vec3(100.0, 0.0, -50.0)),));
        let world = terrain(ctx, &Craters::default());
        let mut world = solid_ground(ctx, world, player);
        let eye = vec3(100.0, hills(100.0, -50.0) + 50.0, -50.0);
        for _ in 0..60_000 {
            world.update_from(ctx, eye);
            if world.is_settled() && world.collider_at(100.0, -50.0).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(world.collider_at(100.0, -50.0).is_some(), "ground under the player");
        assert_eq!(world.collider_at(5_000.0, 0.0), None, "none far away");
    });
}
