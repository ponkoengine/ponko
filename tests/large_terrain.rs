//! Large terrain without a window: which tiles a quadtree draws along a
//! flight, how close they stay to the full-resolution heights, what they
//! keep in memory, and moving the origin.
#![cfg(feature = "3d")]

use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};

/// Hills with detail at every scale, each octave half the last: the
/// kind of ground the screen-error rule assumes.
fn height(x: f32, z: f32) -> f32 {
    let mut h = 0.0;
    let (mut freq, mut amp) = (1.0 / 9000.0, 900.0);
    for k in 0..10 {
        let (a, b) = (k as f32 * 1.7, k as f32 * 2.3);
        h += ((x * freq + a).sin() * (z * freq * 1.3 + b).cos()) * amp;
        freq *= 2.03;
        amp *= 0.5;
    }
    h
}

fn fill(region: &TerrainRegion, out: &mut [f32]) {
    let n = region.count();
    for (k, h) in out.iter_mut().enumerate() {
        let p = region.point(k % n, k / n);
        *h = height(p.x, p.y);
    }
}

/// 64 km, heights down to 7.8 m apart.
fn desc() -> LargeTerrainDesc {
    LargeTerrainDesc::new(vec2(-32_000.0, -32_000.0), 64_000.0, 8).with_max_uploads(64)
}

fn settle(terrain: &mut LargeTerrain, ctx: &mut Ctx, eye: Vec3) {
    for _ in 0..60_000 {
        terrain.update_from(ctx, eye);
        if terrain.is_settled() {
            return;
        }
        // Wait for the workers, at most a minute.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the terrain didn't settle");
}

/// The drawn tiles cover the terrain's square once: their areas add up to
/// it and no two overlap.
fn assert_covers_once(terrain: &LargeTerrain) {
    let desc = terrain.desc();
    let tiles: Vec<_> = terrain.drawn_tiles().map(|t| (t.corner, t.size)).collect();
    let area: f64 = tiles.iter().map(|(_, s)| f64::from(*s) * f64::from(*s)).sum();
    let whole = f64::from(desc.size) * f64::from(desc.size);
    assert!((area - whole).abs() < whole * 1e-9, "{area} of {whole}");
    for (i, (a, sa)) in tiles.iter().enumerate() {
        for (b, sb) in &tiles[i + 1..] {
            let apart = a.x + sa <= b.x || b.x + sb <= a.x || a.z + sa <= b.z || b.z + sb <= a.z;
            assert!(apart, "tiles at {a} and {b} overlap");
        }
    }
}

#[test]
fn drawn_tiles_cover_the_world_once_along_a_flight() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let mut terrain = LargeTerrain::new(desc(), ground, fill);
        let mut finest = 0;
        for step in 0..12 {
            let (x, z) = (-30_000.0 + step as f32 * 5_000.0, -20_000.0 + step as f32 * 3_500.0);
            let eye = vec3(x, height(x, z) + 120.0, z);
            settle(&mut terrain, ctx, eye);
            assert_covers_once(&terrain);
            finest = finest.max(terrain.stats().finest_level);
            // Under the eye, the finest level.
            let under = terrain.finest_tile_at(x, z).unwrap();
            assert_eq!(under.level, 7, "at step {step}");
        }
        assert_eq!(finest, 7);
    });
}

/// The largest screen error, in pixels, of `desc`'s drawn ground against
/// the full-resolution heights, seen from a low, a middle and a high eye.
fn worst_screen_error(ctx: &mut Ctx, desc: LargeTerrainDesc) -> f32 {
    let ground = ctx.gfx.default_material();
    let mut terrain = LargeTerrain::new(desc, ground, fill);
    let spacing = desc.finest_spacing();
    // Pixels per world unit, one unit away (the camera's default fov).
    let pixels = 720.0 / (2.0 * (ctx.scene3d.camera.fov_y * 0.5).tan());
    let mut worst: f32 = 0.0;
    for (x, z, above) in [
        (0.0, 0.0, 30.0),
        (11_000.0, -7_000.0, 400.0),
        (-20_000.0, 25_000.0, 3_000.0),
    ] {
        let eye = vec3(x, height(x, z) + above, z);
        settle(&mut terrain, ctx, eye);
        for tile in terrain.drawn_tiles() {
            // Every 4th full-resolution height on the tile.
            let count = (tile.size / spacing) as usize;
            for j in (0..=count).step_by(4) {
                for i in (0..=count).step_by(4) {
                    let (dx, dz) = (i as f32 * spacing, j as f32 * spacing);
                    let (wx, wz) = (tile.corner.x + dx, tile.corner.z + dz);
                    let drawn = tile
                        .heightfield
                        .height_at(dx.min(tile.size), dz.min(tile.size))
                        .unwrap();
                    let truth = height(wx, wz);
                    let distance = (vec3(wx, truth, wz) - eye).length().max(1.0);
                    worst = worst.max((drawn - truth).abs() * pixels / distance);
                }
            }
        }
    }
    terrain.clear(ctx);
    worst
}

#[test]
fn the_ground_stays_within_the_screen_error_of_full_resolution() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let desc = desc();
        let worst = worst_screen_error(ctx, desc);
        println!("worst screen error: {worst:.2} px");
        assert!(
            worst <= desc.max_screen_error,
            "{worst} px against a limit of {}",
            desc.max_screen_error
        );
        // The negative control: a loose limit lets the ground stray further.
        let loose = worst_screen_error(ctx, desc.with_max_screen_error(40.0));
        println!("worst screen error with a 40 px limit: {loose:.2} px");
        assert!(loose > desc.max_screen_error * 2.0, "{loose} px");
    });
}

#[test]
fn memory_stays_bounded_while_flying_on() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let mut terrain = LargeTerrain::new(desc(), ground, fill);
        let mut most = 0;
        for step in 0..40 {
            let x = -30_000.0 + step as f32 * 1_500.0;
            let eye = vec3(x, height(x, 0.0) + 200.0, 0.0);
            settle(&mut terrain, ctx, eye);
            let stats = terrain.stats();
            assert_eq!(stats.loading, 0);
            assert!(stats.drawn <= stats.loaded);
            most = most.max(stats.loaded);
        }
        // A few hundred tiles at most, however far it flies.
        assert!(most < 400, "{most} tiles loaded at once");
        let stats = terrain.stats();
        assert_eq!(stats.gpu_bytes > 0, stats.loaded > 0);
        assert!(stats.cpu_bytes >= stats.loaded as u64 * 65 * 65 * 4);
    });
}

#[test]
fn heights_come_from_the_finest_loaded_tile() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let desc = desc();
        let mut terrain = LargeTerrain::new(desc, ground, fill);
        assert_eq!(terrain.height_at(0.0, 0.0), None, "nothing loaded yet");
        let eye = vec3(100.0, height(100.0, 100.0) + 10.0, 100.0);
        settle(&mut terrain, ctx, eye);
        // On a full-resolution grid point, exactly the height there.
        let s = desc.finest_spacing();
        let (x, z) = (s * 13.0, s * 14.0);
        assert!((terrain.height_at(x, z).unwrap() - height(x, z)).abs() < 1e-2);
        assert!(terrain.normal_at(x, z).unwrap().y > 0.0);
        assert_eq!(terrain.height_at(40_000.0, 0.0), None, "outside the terrain");
    });
}

#[test]
fn holes_have_no_ground() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let desc = LargeTerrainDesc::new(Vec2::ZERO, 1024.0, 3).with_resolution(17);
        let mut terrain = LargeTerrain::new(desc, ground, |region: &TerrainRegion, out: &mut [f32]| {
            let n = region.count();
            for (k, h) in out.iter_mut().enumerate() {
                let p = region.point(k % n, k / n);
                // A square pit with no ground from 100 to 200 along both axes.
                let inside = (100.0..=200.0).contains(&p.x) && (100.0..=200.0).contains(&p.y);
                *h = if inside { f32::NAN } else { 5.0 };
            }
        });
        settle(&mut terrain, ctx, vec3(150.0, 20.0, 150.0));
        assert_eq!(terrain.height_at(150.0, 150.0), None);
        assert_eq!(terrain.height_at(500.0, 500.0), Some(5.0));
    });
}

#[test]
fn tiles_follow_an_origin_shift_without_rebuilding() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let mut terrain = LargeTerrain::new(desc(), ground, fill);
        let eye = vec3(9_000.0, height(9_000.0, 0.0) + 100.0, 0.0);
        settle(&mut terrain, ctx, eye);
        let before = terrain.stats();
        let corners: Vec<Vec3> = terrain.drawn_tiles().map(|t| t.corner).collect();
        let h = terrain.height_at(9_000.0, 0.0).unwrap();
        let shift = vec3(8_000.0, 0.0, 0.0);
        terrain.set_offset(ctx, shift);
        assert_eq!(terrain.offset(), shift);
        // The same tiles, drawn 8 km further west; the ground under the
        // shifted eye is where it was.
        let moved: Vec<Vec3> = terrain.drawn_tiles().map(|t| t.corner + shift).collect();
        assert_eq!(moved, corners);
        assert_eq!(terrain.height_at(1_000.0, 0.0), Some(h));
        terrain.update_from(ctx, eye - shift);
        let after = terrain.stats();
        assert_eq!((after.uploads, after.frees), (0, 0), "no tile rebuilt");
        assert_eq!(after.drawn, before.drawn);
        // The entities moved with them.
        let mut xs: Vec<f32> = ctx
            .world
            .query::<(&ponko::d3::Transform, &ponko::render::Model)>()
            .iter()
            .filter(|(_, m)| m.mesh != ponko::render::Mesh::NONE)
            .map(|(t, _)| t.position.x)
            .collect();
        xs.sort_by(f32::total_cmp);
        let mut expected: Vec<f32> = terrain.drawn_tiles().map(|t| t.corner.x).collect();
        expected.sort_by(f32::total_cmp);
        assert_eq!(xs, expected);
    });
}

#[test]
fn clearing_frees_every_tile() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let mut terrain = LargeTerrain::new(desc(), ground, fill);
        settle(&mut terrain, ctx, vec3(0.0, 1500.0, 0.0));
        assert!(ctx.world.query::<&ponko::render::Model>().iter().count() > 0);
        terrain.clear(ctx);
        assert_eq!(ctx.world.query::<&ponko::render::Model>().iter().count(), 0);
        assert_eq!(terrain.drawn_tiles().count(), 0);
        settle(&mut terrain, ctx, vec3(0.0, 1500.0, 0.0));
        assert_covers_once(&terrain);
    });
}

// ANCHOR: large_terrain
/// A world 256 km across, heights down to 2 m apart, from one function.
fn ridges(x: f32, z: f32) -> f32 {
    (x * 0.0003).sin() * (z * 0.00025).cos() * 600.0 + (x * 0.01 + z * 0.013).sin() * 15.0
}

fn make_world(ctx: &mut Ctx) -> LargeTerrain {
    let levels = LargeTerrainDesc::levels_for(256_000.0, 65, 2.0); // 12
    let desc = LargeTerrainDesc::new(vec2(-128_000.0, -128_000.0), 256_000.0, levels);
    let ground = ctx.gfx.default_material();
    // On worker threads: fill the region's heights.
    LargeTerrain::new(desc, ground, |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        for (k, h) in out.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            *h = ridges(p.x, p.y);
        }
    })
}

/// Every frame: the tiles follow the camera.
fn fly(ctx: &mut Ctx, world: &mut LargeTerrain) {
    world.update(ctx);
}
// ANCHOR_END: large_terrain

#[test]
fn the_guide_world_streams_around_the_camera() {
    Game::new("t", 640, 360).run_headless(0, |ctx| {
        let mut world = make_world(ctx);
        assert_eq!(world.desc().levels, 12);
        ctx.scene3d.camera.position = vec3(0.0, 700.0, 0.0);
        for _ in 0..60_000 {
            fly(ctx, &mut world);
            if world.is_settled() {
                break;
            }
            // Wait for the workers, at most a minute.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(world.is_settled() && world.stats().drawn > 0);
        assert!(world.height_at(0.0, 0.0).is_some());
    });
}

#[test]
#[should_panic(expected = "one more than a power of two")]
fn a_resolution_off_the_powers_of_two_is_refused() {
    let desc = LargeTerrainDesc::new(Vec2::ZERO, 1000.0, 4).with_resolution(64);
    let _ = Game::new("t", 1, 1).run_headless(0, move |ctx| {
        let _ = LargeTerrain::new(desc, ctx.gfx.default_material(), |_, _| {});
    });
}

/// The terrain follows the engine's world origin by itself: the shift
/// moves its tiles, and the next update rebuilds nothing.
#[test]
fn tiles_follow_the_engine_origin() {
    Game::new("t", 1280, 720).run_headless(0, |ctx| {
        let ground = ctx.gfx.default_material();
        let mut terrain = LargeTerrain::new(desc(), ground, fill);
        let eye = vec3(9_000.0, height(9_000.0, 0.0) + 100.0, 0.0);
        settle(&mut terrain, ctx, eye);
        let before = terrain.stats();
        let mut corners: Vec<Vec3> = terrain.drawn_tiles().map(|t| t.corner).collect();
        let h = terrain.height_at(9_000.0, 0.0).unwrap();
        let shift = vec3(8_192.0, 0.0, 0.0);
        ponko::origin::shift(ctx, shift);
        terrain.update_from(ctx, eye - shift);
        let after = terrain.stats();
        assert_eq!((after.uploads, after.frees), (0, 0), "no tile rebuilt");
        assert_eq!(after.drawn, before.drawn);
        assert_eq!(terrain.offset(), Vec3::ZERO, "its own offset stays");
        // The same tiles, 8 km further west, and the ground where it was.
        let mut moved: Vec<Vec3> = terrain.drawn_tiles().map(|t| t.corner + shift).collect();
        let order = |a: &Vec3, b: &Vec3| a.x.total_cmp(&b.x).then(a.z.total_cmp(&b.z));
        corners.sort_by(order);
        moved.sort_by(order);
        assert_eq!(moved, corners);
        assert_eq!(terrain.height_at(9_000.0 - shift.x, 0.0), Some(h));
        // The entities were moved by the shift itself, to the same places.
        let mut xs: Vec<f32> = ctx
            .world
            .query::<(&ponko::d3::Transform, &ponko::render::Model)>()
            .iter()
            .filter(|(_, m)| m.mesh != ponko::render::Mesh::NONE)
            .map(|(t, _)| t.position.x)
            .collect();
        xs.sort_by(f32::total_cmp);
        let mut expected: Vec<f32> = terrain.drawn_tiles().map(|t| t.corner.x).collect();
        expected.sort_by(f32::total_cmp);
        assert_eq!(xs, expected);
    });
}
