//! What a load and a rollback do to the ground that streams itself:
//! `LargeTerrain` (with its colliders), `Planet` and `FarTerrain` draw again
//! at their next update, with what they built before, and leave the other
//! entities alone.
#![cfg(all(feature = "3d", feature = "physics3d"))]

use ponko::d3::{QueryFilter, Transform};
use ponko::planet::{PatchSamples, Planet, PlanetAtmosphere, PlanetDesc, PlanetPatch};
use ponko::prelude::*;
use ponko::render::Mesh;
use ponko::terrain::{FarTerrain, LargeTerrain, LargeTerrainColliders, LargeTerrainDesc, TerrainRegion};

/// The entities that show something, by where they are and what they show,
/// in a fixed order.
fn drawn(ctx: &mut Ctx) -> Vec<String> {
    let mut out: Vec<String> = ctx
        .world
        .query::<(&Transform, &Model)>()
        .iter()
        .filter(|(_, m)| m.mesh != Mesh::NONE)
        .map(|(t, m)| format!("{:?} {:?}", t.position, m.mesh))
        .collect();
    out.sort();
    out
}

/// Entities of the game's, spawned among those of the ground.
fn spawn_markers(ctx: &mut Ctx, from: usize) -> Vec<Transform> {
    let markers: Vec<Transform> = (from..from + 40)
        .map(|i| Transform::at(vec3(i as f32, -500.0, 0.5)))
        .collect();
    for &t in &markers {
        ctx.world.spawn((t,));
    }
    markers
}

/// The markers in the world, in a fixed order.
fn markers(ctx: &mut Ctx) -> Vec<Transform> {
    let mut out: Vec<Transform> = ctx
        .world
        .query::<&Transform>()
        .iter()
        .copied()
        .filter(|t| t.position.y == -500.0)
        .collect();
    out.sort_by(|a, b| a.position.x.total_cmp(&b.position.x));
    out
}

/// Settles the ground with `update`, saves, loads twice and checks after
/// one more update each time.
fn check_load(ctx: &mut Ctx, mut update: impl FnMut(&mut Ctx) -> bool, clear: impl FnOnce(&mut Ctx)) {
    let mut saved = spawn_markers(ctx, 0);
    let mut early = ponko::ecs_core::WorldSnapshot::new();
    ctx.world.save_snapshot(&mut early).unwrap();
    let first = drawn(ctx);
    let mut waited = 0;
    while !update(ctx) {
        waited += 1;
        assert!(waited < 60_000, "the ground didn't settle");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    saved.extend(spawn_markers(ctx, 40));
    let before = drawn(ctx);
    assert!(!before.is_empty());
    // A rollback to now changes nothing.
    let entities = ctx.world.len();
    let mut now = ponko::ecs_core::WorldSnapshot::new();
    ctx.world.save_snapshot(&mut now).unwrap();
    ctx.world.restore_snapshot(&now).unwrap();
    assert!(update(ctx));
    assert_eq!((drawn(ctx), ctx.world.len()), (before.clone(), entities));
    // One to before the ground came takes it away, and gives its ids to
    // what the game spawns next.
    ctx.world.restore_snapshot(&early).unwrap();
    assert_eq!(drawn(ctx), first, "the rollback took what came since");
    spawn_markers(ctx, 40);
    assert!(update(ctx), "nothing is built again");
    assert_eq!((drawn(ctx), ctx.world.len()), (before.clone(), entities));
    assert_eq!(markers(ctx), saved, "the game's entities are untouched");
    let save = ctx.world.save().unwrap();
    assert_eq!(
        save["entities"].as_array().unwrap().len(),
        saved.len(),
        "the ground's entities aren't in the save"
    );
    for _ in 0..2 {
        ctx.world.load(&save).unwrap();
        assert!(drawn(ctx).is_empty(), "the load took them");
        assert!(update(ctx), "nothing is built again");
        assert_eq!(drawn(ctx), before);
        assert_eq!(markers(ctx), saved, "the save's entities are untouched");
    }
    // Also when the ground goes away before its next update.
    ctx.world.load(&save).unwrap();
    clear(ctx);
    assert_eq!(markers(ctx), saved);
    assert_eq!(ctx.world.query::<&Transform>().iter().count(), saved.len());
}

fn large_terrain(ctx: &mut Ctx) -> LargeTerrain {
    let desc = LargeTerrainDesc::new(vec2(-4_000.0, -4_000.0), 8_000.0, 5).with_max_uploads(64);
    LargeTerrain::new(
        desc,
        ctx.gfx.default_material(),
        |region: &TerrainRegion, out: &mut [f32]| {
            let n = region.count();
            for (k, h) in out.iter_mut().enumerate() {
                let p = region.point(k % n, k / n);
                *h = 40.0 * (p.x / 300.0).sin() * (p.y / 260.0).cos();
            }
        },
    )
    .with_colliders(LargeTerrainColliders::default())
}

#[test]
fn a_large_terrain_is_drawn_again_after_a_load() {
    Game::new("t", 640, 360).run_headless_with(0, |ctx| {
        let mut terrain = large_terrain(ctx);
        let ground = std::cell::RefCell::new(&mut terrain);
        check_load(
            ctx,
            |ctx| {
                let mut ground = ground.borrow_mut();
                ground.update_from(ctx, vec3(0.0, 200.0, 0.0));
                ground.is_settled()
            },
            |ctx| ground.borrow_mut().clear(ctx),
        );
    });
}

#[test]
fn a_planet_and_its_atmosphere_are_drawn_again_after_a_load() {
    Game::new("t", 640, 360).run_headless_with(0, |ctx| {
        let desc = PlanetDesc::new(1_000_000.0)
            .with_resolution(17)
            .with_levels(6)
            .with_max_uploads(64);
        let fill = |_: &PlanetPatch, out: &mut PatchSamples| out.heights.fill(0.0);
        let mut planet = Planet::new(desc, ctx.gfx.default_material(), fill);
        planet.set_atmosphere(ctx, Some(PlanetAtmosphere::default()));
        let ground = std::cell::RefCell::new(&mut planet);
        let eye = vec3(0.0, 0.0, 3_000_000.0);
        check_load(
            ctx,
            |ctx| {
                let mut ground = ground.borrow_mut();
                ground.update_from(ctx, eye);
                ground.is_settled()
            },
            |ctx| ground.borrow_mut().clear(ctx),
        );
    });
}

#[test]
fn a_far_terrain_is_drawn_again_after_a_load() {
    Game::new("t", 640, 360).run_headless_with(0, |ctx| {
        let heights = vec![3.0; 65 * 65];
        let material = ctx.gfx.default_material();
        let mut far = FarTerrain::new(&heights, 65, vec2(-1024.0, -1024.0), 32.0, 128.0, material);
        let ground = std::cell::RefCell::new(&mut far);
        check_load(
            ctx,
            |ctx| {
                ground.borrow_mut().update(ctx);
                true
            },
            |ctx| ground.borrow_mut().clear(ctx),
        );
    });
}

struct Ground(LargeTerrain);

#[test]
fn the_ground_is_solid_at_the_step_after_the_update_that_follows_a_load() {
    let hits = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let out = hits.clone();
    let state: std::rc::Rc<std::cell::RefCell<Option<Ground>>> = Default::default();
    let (make, mut loaded) = (state.clone(), None);
    Game::new("t", 640, 360)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let mut state = state.borrow_mut();
            let Some(Ground(terrain)) = state.as_mut() else { return };
            // Two frames after the load: its step has run.
            if loaded.is_some_and(|at| ctx.time.frame() == at + 1) {
                let from = vec3(5.0, 500.0, 5.0);
                let hit = ctx
                    .physics3d
                    .cast_ray(from, Vec3::NEG_Y, 2_000.0, QueryFilter::default());
                assert_eq!(hit.map(|h| h.entity), terrain.collider_at(5.0, 5.0));
                out.borrow_mut().push(hit.is_some());
            }
            terrain.update_from(ctx, vec3(0.0, 200.0, 0.0));
            if loaded.is_none() {
                if !terrain.is_settled() || terrain.collider_at(5.0, 5.0).is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    return;
                }
                let save = ctx.world.save().unwrap();
                ctx.world.load(&save).unwrap();
                terrain.update_from(ctx, vec3(0.0, 200.0, 0.0));
                assert!(terrain.collider_at(5.0, 5.0).is_some());
                loaded = Some(ctx.time.frame());
            }
        })
        .run_headless_with(3_000, move |ctx| {
            ctx.world
                .spawn((Transform::default(), ponko::d3::ColliderFocus::new(60.0, 90.0)));
            let terrain = large_terrain(ctx);
            *make.borrow_mut() = Some(Ground(terrain));
        });
    assert_eq!(*hits.borrow(), [true]);
}
