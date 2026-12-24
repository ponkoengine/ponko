//! Large terrain without a window: which tiles a quadtree draws along a
//! flight, how close they stay to the full-resolution heights, what they
//! keep in memory, and moving the origin.
#![cfg(feature = "3d")]

use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainHit, TerrainRegion, TerrainSample};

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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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

/// The camera, the tools and a map all ask the same ground.
#[test]
fn a_terrain_can_be_kept_in_a_resource() {
    struct Ground(LargeTerrain);
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mut terrain = LargeTerrain::new(desc(), material, fill);
        settle(&mut terrain, ctx, vec3(0.0, 200.0, 0.0));
        ctx.world.insert_resource(Ground(terrain));
        assert!(ctx.world.resource::<Ground>().0.finest_tile_at(0.0, 0.0).is_some());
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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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
    Game::new("t", 640, 360).run_headless_with(0, |ctx| {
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
    let _ = Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        let _ = LargeTerrain::new(desc, ctx.gfx.default_material(), |_, _| {});
    });
}

/// The terrain follows the engine's world origin by itself: the shift
/// moves its tiles, and the next update rebuilds nothing.
#[test]
fn tiles_follow_the_engine_origin() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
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

/// Ground that can be dug into: [`height`] with craters cut into it.
#[derive(Clone, Default)]
struct Diggable {
    /// Each crater's centre (x, z), radius and depth.
    craters: std::sync::Arc<std::sync::RwLock<Vec<(Vec2, f32, f32)>>>,
}

impl Diggable {
    fn height(&self, x: f32, z: f32) -> f32 {
        let mut h = height(x, z);
        for &(at, radius, depth) in self.craters.read().unwrap().iter() {
            let d = vec2(x, z).distance(at);
            if d < radius {
                h -= depth * (1.0 - d / radius);
            }
        }
        h
    }

    fn dig(&self, at: Vec2, radius: f32, depth: f32) {
        self.craters.write().unwrap().push((at, radius, depth));
    }

    fn terrain(&self, ctx: &mut Ctx, desc: LargeTerrainDesc) -> LargeTerrain {
        let ground = self.clone();
        LargeTerrain::new(
            desc,
            ctx.gfx.default_material(),
            move |region: &TerrainRegion, out: &mut [f32]| {
                let n = region.count();
                for (k, h) in out.iter_mut().enumerate() {
                    let p = region.point(k % n, k / n);
                    *h = ground.height(p.x, p.y);
                }
            },
        )
    }
}

/// The largest difference between the drawn tiles' heights (every 4th of
/// each tile's) and `ground`'s.
fn worst_drawn_difference(terrain: &LargeTerrain, ground: &Diggable) -> f32 {
    let n = terrain.desc().resolution as usize;
    let mut worst = 0.0f32;
    for tile in terrain.drawn_tiles() {
        let s = tile.size / (n - 1) as f32;
        for j in (0..n).step_by(4) {
            for i in (0..n).step_by(4) {
                let (dx, dz) = ((i as f32 * s).min(tile.size), (j as f32 * s).min(tile.size));
                let drawn = tile.heightfield.height_at(dx, dz).unwrap();
                let truth = ground.height(tile.corner.x + dx, tile.corner.z + dz);
                worst = worst.max((drawn - truth).abs());
            }
        }
    }
    worst
}

#[test]
fn a_refresh_rebuilds_the_tiles_that_read_its_region_and_no_others() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let desc = desc();
        let mut terrain = ground.terrain(ctx, desc);
        // Within one finest tile (500 m wide), clear of its edges.
        let tile = desc.size / (1 << (desc.levels - 1)) as f32;
        let crater = vec2(tile * 4.5, tile * 6.5);
        let eye = vec3(crater.x, height(crater.x, crater.y) + 60.0, crater.y);
        settle(&mut terrain, ctx, eye);
        assert_eq!(
            terrain.finest_tile_at(crater.x, crater.y).unwrap().level,
            desc.levels - 1
        );
        let outside = [
            crater + vec2(150.0, 0.0),
            crater - vec2(0.0, 200.0),
            vec2(9_000.0, -3_000.0),
        ];
        let before: Vec<Option<f32>> = outside.iter().map(|p| terrain.height_at(p.x, p.y)).collect();
        let old = terrain.height_at(crater.x, crater.y).unwrap();
        let normal_before = terrain.normal_at(crater.x + 30.0, crater.y).unwrap();
        let builds = terrain.stats().builds;

        ground.dig(crater, 60.0, 25.0);
        terrain.refresh_region(ctx, crater - Vec2::splat(60.0), crater + Vec2::splat(60.0));
        // The old tiles draw until the new ones swap in, all in one update.
        assert_eq!(terrain.height_at(crater.x, crater.y), Some(old));
        assert!(!terrain.is_settled());
        let mut swaps = Vec::new();
        for _ in 0..60_000 {
            terrain.update_from(ctx, eye);
            let stats = terrain.stats();
            if stats.swaps > 0 {
                swaps.push(stats.swaps);
            } else if swaps.is_empty() {
                assert_eq!(terrain.height_at(crater.x, crater.y), Some(old), "old until the swap");
            }
            assert_eq!(stats.frees, 0);
            if terrain.is_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(terrain.is_settled());
        let stats = terrain.stats();
        assert_eq!(stats.refreshing, 0);
        // One tile per level reads heights in the crater, and only they were
        // built again, except at level 0: its heights are 500 m apart, and
        // none lies within the crater's 120 m.
        assert_eq!(stats.builds - builds, u64::from(desc.levels - 1));
        assert_eq!(swaps, vec![desc.levels - 1], "every level swapped in together");
        let new = terrain.height_at(crater.x, crater.y).unwrap();
        assert!((new - (old - 25.0)).abs() < 0.05, "{old} dug to {new}");
        assert!((new - ground.height(crater.x, crater.y)).abs() < 0.05);
        // The crater's east side faces west, back into it.
        let normal = terrain.normal_at(crater.x + 30.0, crater.y).unwrap();
        assert!(normal.x < normal_before.x - 0.2, "{normal_before} became {normal}");
        let after: Vec<Option<f32>> = outside.iter().map(|p| terrain.height_at(p.x, p.y)).collect();
        assert_eq!(after, before, "the ground outside the region stays");
        assert!(worst_drawn_difference(&terrain, &ground) < 0.05);

        // Far away, coarse tiles draw the crater: they were rebuilt too.
        let far = vec3(crater.x + 12_000.0, 2_500.0, crater.y);
        settle(&mut terrain, ctx, far);
        let coarse = terrain
            .drawn_tiles()
            .find(|t| {
                let rel = crater - vec2(t.corner.x, t.corner.z);
                rel.x >= 0.0 && rel.y >= 0.0 && rel.x < t.size && rel.y < t.size
            })
            .unwrap();
        assert!(coarse.level < desc.levels - 1, "a coarser level draws it from afar");
        assert!(worst_drawn_difference(&terrain, &ground) < 0.05);
    });
}

#[test]
fn a_refresh_while_tiles_load_ends_with_the_newest_data() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let desc = desc().with_max_uploads(2);
        let mut terrain = ground.terrain(ctx, desc);
        let eye = vec3(0.0, height(0.0, 0.0) + 80.0, 0.0);
        let everywhere = (vec2(-40_000.0, -40_000.0), vec2(40_000.0, 40_000.0));
        // Dig and refresh every few updates while the first tiles still load,
        // and while the refreshed tiles still build.
        for k in 0..12 {
            for _ in 0..3 {
                terrain.update_from(ctx, eye);
            }
            ground.dig(vec2(k as f32 * 37.0 - 200.0, 50.0), 120.0, 10.0);
            terrain.refresh_region(ctx, everywhere.0, everywhere.1);
        }
        settle(&mut terrain, ctx, eye);
        assert_eq!(terrain.stats().refreshing, 0);
        assert_covers_once(&terrain);
        assert!(worst_drawn_difference(&terrain, &ground) < 0.05);
        let h = terrain.height_at(-100.0, 50.0).unwrap();
        assert!((h - ground.height(-100.0, 50.0)).abs() < 0.05);
    });
}

#[test]
fn a_small_refresh_rebuilds_only_the_levels_with_heights_inside_it() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let desc = desc();
        let mut terrain = ground.terrain(ctx, desc);
        // On a height of the finest two levels (7.8 m apart), between
        // those of every coarser level (15.6 m apart and more), inside a
        // finest tile.
        let spacing = desc.finest_spacing();
        let at = vec2(-32_000.0 + spacing * 4385.0, -32_000.0 + spacing * 4513.0);
        let eye = vec3(at.x, height(at.x, at.y) + 40.0, at.y);
        settle(&mut terrain, ctx, eye);
        let builds = terrain.stats().builds;
        let before = terrain.height_at(at.x, at.y).unwrap();
        ground.dig(at, 3.0, 2.0);
        terrain.refresh_region(ctx, at - Vec2::splat(3.0), at + Vec2::splat(3.0));
        settle(&mut terrain, ctx, eye);
        assert_eq!(
            terrain.stats().builds - builds,
            2,
            "one tile at each of the finest two levels"
        );
        let after = terrain.height_at(at.x, at.y).unwrap();
        assert!((before - after - 2.0).abs() < 1e-3, "{before} dug to {after}");
        // The coarser tiles were right as they were: none of their heights changed.
        assert!(worst_drawn_difference(&terrain, &ground) < 0.05);
        settle(&mut terrain, ctx, eye + vec3(0.0, 2_000.0, 6_000.0));
        assert!(worst_drawn_difference(&terrain, &ground) < 0.05);
    });
}

#[test]
fn a_refresh_outside_the_loaded_tiles_rebuilds_nothing() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let mut terrain = ground.terrain(ctx, desc());
        let eye = vec3(0.0, height(0.0, 0.0) + 80.0, 0.0);
        settle(&mut terrain, ctx, eye);
        let builds = terrain.stats().builds;
        // Outside the terrain's square: no tile is over it.
        terrain.refresh_region(ctx, vec2(50_000.0, 50_000.0), vec2(51_000.0, 51_000.0));
        assert!(terrain.is_settled());
        settle(&mut terrain, ctx, eye);
        assert_eq!(terrain.stats().builds, builds);
    });
}

/// Colours of each tile's own: made with the tile, swapped on a refresh and
/// freed with it.
#[test]
fn tile_colours_live_and_die_with_their_tiles() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        // Made on first use: before counting.
        let ground = ctx.gfx.default_material();
        let base = ctx.live_counts();
        let plain = {
            let mut terrain = LargeTerrain::new(desc(), ground, fill);
            settle(&mut terrain, ctx, vec3(0.0, 900.0, 0.0));
            let stats = terrain.stats();
            terrain.clear(ctx);
            stats
        };
        let sizes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = sizes.clone();
        let mut terrain =
            LargeTerrain::new(desc(), ground, fill).with_colors(32, move |region: &TerrainRegion, out: &mut [u8]| {
                seen.lock().unwrap().push((region.level(), region.count(), out.len()));
                out.fill(128);
            });
        settle(&mut terrain, ctx, vec3(0.0, 900.0, 0.0));
        let stats = terrain.stats();
        assert_eq!(stats.loaded, plain.loaded);
        // 32 × 32 RGBA and its mipmaps down to 1 × 1, for each tile.
        let image: u64 = [32u64, 16, 8, 4, 2, 1].iter().map(|s| s * s * 4).sum();
        assert_eq!(stats.gpu_bytes, plain.gpu_bytes + stats.loaded as u64 * image);
        let counts = ctx.live_counts();
        assert_eq!(counts.textures - base.textures, stats.loaded);
        assert_eq!(counts.materials - base.materials, stats.loaded);
        // Every level asks for the same number of pixels.
        let sizes = sizes.lock().unwrap().clone();
        assert!(sizes.iter().all(|&(_, count, len)| count == 32 && len == 32 * 32 * 4));
        assert!(sizes.iter().any(|s| s.0 == 0) && sizes.iter().any(|s| s.0 >= 4));
        // A refresh swaps a tile's image and material for new ones, freeing the old.
        terrain.refresh_region(ctx, vec2(-10.0, -10.0), vec2(10.0, 10.0));
        settle(&mut terrain, ctx, vec3(0.0, 900.0, 0.0));
        assert_eq!(ctx.live_counts().textures - base.textures, terrain.stats().loaded);
        terrain.clear(ctx);
        let after = ctx.live_counts();
        assert_eq!(
            (after.textures, after.materials, after.meshes),
            (base.textures, base.materials, base.meshes)
        );
    });
}

#[test]
#[should_panic(expected = "2 to 2048 pixels")]
fn a_colour_image_of_one_pixel_is_refused() {
    let _ = Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        let desc = LargeTerrainDesc::new(Vec2::ZERO, 1000.0, 4);
        let _ = LargeTerrain::new(desc, ctx.gfx.default_material(), |_, _| {}).with_colors(1, |_, _| {});
    });
}

// ANCHOR: large_terrain_edit
/// Craters dug so far (centre, radius, depth), read by the fill functions.
type Craters = std::sync::Arc<std::sync::RwLock<Vec<(Vec2, f32, f32)>>>;

fn dug(craters: &Craters, p: Vec2) -> f32 {
    let craters = craters.read().unwrap();
    craters
        .iter()
        .map(|&(at, radius, depth)| depth * (1.0 - p.distance(at) / radius).max(0.0))
        .sum()
}

fn make_painted_world(ctx: &mut Ctx, craters: &Craters) -> LargeTerrain {
    let desc = LargeTerrainDesc::new(vec2(-32_000.0, -32_000.0), 64_000.0, 8);
    let (heights, colors) = (craters.clone(), craters.clone());
    LargeTerrain::new(
        desc,
        ctx.gfx.default_material(),
        move |region: &TerrainRegion, out: &mut [f32]| {
            let n = region.count();
            for (k, h) in out.iter_mut().enumerate() {
                let p = region.point(k % n, k / n);
                *h = ridges(p.x, p.y) - dug(&heights, p);
            }
        },
    )
    // A 32 × 32 colour image for every tile, at every level.
    .with_colors(32, move |region: &TerrainRegion, out: &mut [u8]| {
        let n = region.count();
        for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            let field = ((p.x / 400.0).floor() + (p.y / 400.0).floor()).rem_euclid(2.0) == 0.0;
            *pixel = match (dug(&colors, p) > 0.0, field) {
                (true, _) => [90, 70, 55, 255],   // bare earth
                (_, true) => [110, 150, 60, 255], // grass
                _ => [200, 180, 100, 255],        // wheat
            };
        }
    })
}

/// A crater at `at`: change what the fill functions give, then refresh
/// the ground it covers.
fn dig(ctx: &mut Ctx, world: &mut LargeTerrain, craters: &Craters, at: Vec2) {
    craters.write().unwrap().push((at, 40.0, 12.0));
    world.refresh_region(ctx, at - Vec2::splat(40.0), at + Vec2::splat(40.0));
}
// ANCHOR_END: large_terrain_edit

#[test]
fn the_guide_crater_shows_once_swapped_in() {
    Game::new("t", 640, 360).run_headless_with(0, |ctx| {
        let craters = Craters::default();
        let mut world = make_painted_world(ctx, &craters);
        // On a full-resolution height (7.8 m apart), the crater's lowest point.
        let at = vec2(1000.0, 1000.0);
        let eye = vec3(at.x, ridges(at.x, at.y) + 50.0, at.y);
        settle(&mut world, ctx, eye);
        let before = world.height_at(at.x, at.y).unwrap();
        dig(ctx, &mut world, &craters, at);
        settle(&mut world, ctx, eye);
        let after = world.height_at(at.x, at.y).unwrap();
        assert!((before - after - 12.0).abs() < 0.05, "{before} to {after}");
    });
}

/// Where the ray from `from` along `dir` first goes below the ground
/// `height_at` reports, marching `step` at a time up to `max`: the
/// answer [`LargeTerrain::cast_ray`] must agree with.
fn marched(terrain: &LargeTerrain, from: Vec3, dir: Vec3, step: f32, max: f32) -> Option<f32> {
    let mut t = 0.0;
    while t < max {
        let p = from + dir * t;
        if let Some(h) = terrain.height_at(p.x, p.z)
            && p.y <= h
        {
            return Some(t);
        }
        t += step;
    }
    None
}

#[test]
fn a_ray_meets_the_ground_the_finest_loaded_tiles_have() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let desc = desc();
        let mut terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), fill);
        let eye = vec3(1_000.0, height(1_000.0, 2_000.0) + 150.0, 2_000.0);
        settle(&mut terrain, ctx, eye);
        let (mut finest, mut coarser) = (0, 0);
        for k in 0..64 {
            // Down at angles from steep to grazing, all round.
            let yaw = k as f32 * 2.399;
            let pitch = -0.08 - (k % 8) as f32 * 0.12;
            let dir = vec3(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
            let hit = terrain.cast_ray(eye, dir, f32::INFINITY);
            let reference = marched(&terrain, eye, dir, 0.25, 12_000.0);
            let (Some(hit), Some(t)) = (hit, reference) else {
                assert_eq!(hit.map(|h| h.distance), reference, "ray {k}");
                continue;
            };
            assert!(
                hit.distance <= t + 1e-3 && hit.distance > t - 0.25 - 1e-3,
                "ray {k}: hit at {} m, marched to {t} m",
                hit.distance
            );
            // On the ground, as `height_at` and `normal_at` have it, from the level that answered.
            let ground = terrain.ground_at(hit.point.x, hit.point.z).unwrap();
            assert!(
                (hit.point.y - ground.point.y).abs() < 2e-3,
                "ray {k}: {hit:?} vs {ground:?}"
            );
            assert_eq!(hit.level, ground.level);
            assert!(hit.normal.y > 0.0 && (hit.normal.length() - 1.0).abs() < 1e-5);
            assert!((hit.point - (eye + dir * hit.distance)).length() < 2e-3);
            if hit.level == desc.levels - 1 {
                finest += 1;
            } else {
                coarser += 1;
            }
        }
        assert!(
            finest > 8 && coarser >= 4,
            "near and far rays: {finest} finest, {coarser} coarser"
        );
        // A limit short of the ground, a ray up and a ray from below meet nothing.
        let down = terrain.cast_ray(eye, Vec3::NEG_Y, f32::INFINITY).unwrap();
        assert!((down.distance - 150.0).abs() < 1.0, "{down:?}");
        assert!(terrain.cast_ray(eye, Vec3::NEG_Y, down.distance - 0.01).is_none());
        assert!(terrain.cast_ray(eye, Vec3::Y, f32::INFINITY).is_none());
        let below = down.point - Vec3::Y * 5.0;
        assert!(
            terrain.cast_ray(below, Vec3::Y, f32::INFINITY).is_none(),
            "the underside"
        );
    });
}

#[test]
fn a_ray_falls_back_to_coarser_tiles_before_the_fine_ones_load() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let desc = desc().with_max_uploads(1);
        let mut terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), fill);
        let eye = vec3(0.0, height(0.0, 0.0) + 60.0, 0.0);
        let dir = vec3(0.3, -1.0, 0.2).normalize();
        let mut levels = Vec::new();
        for _ in 0..60_000 {
            terrain.update_from(ctx, eye);
            if let Some(hit) = terrain.cast_ray(eye, dir, f32::INFINITY) {
                if levels.last() != Some(&hit.level) {
                    levels.push(hit.level);
                }
                // Whatever level answers, the point is on its ground.
                let ground = terrain.ground_at(hit.point.x, hit.point.z).unwrap();
                assert!((hit.point.y - ground.point.y).abs() < 2e-3);
            }
            if terrain.is_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(levels.first(), Some(&0), "the root answers first");
        assert_eq!(levels.last(), Some(&(desc.levels - 1)), "the finest answers last");
        assert!(levels.windows(2).all(|w| w[0] < w[1]), "finer and finer: {levels:?}");
    });
}

#[test]
fn a_hit_far_from_the_origin_keeps_double_precision() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        // 8,000 km out: f32 would keep only half a metre there.
        let far = 8_000_000.0;
        let desc = LargeTerrainDesc::new(vec2(far, far), 64_000.0, 8).with_max_uploads(64);
        let shifted = move |region: &TerrainRegion, out: &mut [f32]| {
            let (corner, spacing) = region.exact();
            let n = region.count();
            for (k, h) in out.iter_mut().enumerate() {
                let x = corner[0] + (k % n) as f64 * spacing - far as f64;
                let z = corner[1] + (k / n) as f64 * spacing - far as f64;
                *h = height(x as f32, z as f32);
            }
        };
        let mut terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), shifted);
        terrain.set_offset(ctx, vec3(far + 30_000.0, 0.0, far + 30_000.0));
        // Drawn 30 km in from the corner, near zero.
        let eye = vec3(100.0, height(30_100.0, 30_000.0) + 80.0, 0.0);
        settle(&mut terrain, ctx, eye);
        let dir = vec3(0.4, -1.0, 0.1).normalize();
        let hit = terrain.cast_ray(eye, dir, f32::INFINITY).unwrap();
        assert_eq!(hit.level, desc.levels - 1);
        let world = hit.world - glam::DVec3::splat(f64::from(far) + 30_000.0) * glam::DVec3::new(1.0, 0.0, 1.0);
        assert!(
            (world.as_vec3() - hit.point).length() < 1e-3,
            "{world} vs {}",
            hit.point
        );
        // The same ground as near the origin, to the millimetre.
        let truth = height(hit.point.x + 30_000.0, hit.point.z + 30_000.0);
        let spacing = desc.finest_spacing();
        let near = terrain.height_at(hit.point.x, hit.point.z).unwrap();
        assert!((near - hit.point.y).abs() < 1e-3);
        // Between the heights, the ground is the triangles', within the slope's reach of the truth.
        assert!(
            (hit.point.y - truth).abs() < spacing * 2.0,
            "{} vs {truth}",
            hit.point.y
        );
    });
}

#[test]
fn ground_at_agrees_with_height_and_normal() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let desc = desc();
        let mut terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), fill);
        settle(&mut terrain, ctx, vec3(0.0, height(0.0, 0.0) + 100.0, 0.0));
        for (x, z) in [(3.0, 4.0), (-210.5, 77.25), (9_000.0, -12_000.0)] {
            let g = terrain.ground_at(x, z).unwrap();
            assert_eq!((g.point.x, g.point.z), (x, z));
            assert_eq!(Some(g.point.y), terrain.height_at(x, z));
            assert_eq!(Some(g.normal), terrain.normal_at(x, z));
            assert_eq!(g.level, terrain.finest_tile_at(x, z).unwrap().level);
            // Exactly the drawn triangles: the tile's own heightfield says the same.
            let tile = terrain.finest_tile_at(x, z).unwrap();
            let h = tile
                .heightfield
                .height_at(x - tile.corner.x, z - tile.corner.z)
                .unwrap();
            assert!((h - g.point.y).abs() < 1e-3, "{h} vs {}", g.point.y);
        }
        assert_eq!(terrain.ground_at(40_000.0, 0.0), None, "outside");
    });
}

#[test]
fn a_profile_follows_the_ground_exactly_between_its_points() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let desc = desc();
        let mut terrain = LargeTerrain::new(desc, ctx.gfx.default_material(), fill);
        let eye = vec3(0.0, height(0.0, 0.0) + 100.0, 0.0);
        settle(&mut terrain, ctx, eye);
        let mut profile = Vec::new();
        // Near (finest tiles) out to far (coarser ones), at an odd angle.
        let (from, to) = (vec2(-37.0, 12.5), vec2(4_100.0, 2_900.0));
        assert!(terrain.profile(from, to, &mut profile));
        assert!(profile.len() > 100, "{} points", profile.len());
        let first = profile.first().unwrap().point;
        let last = profile.last().unwrap().point;
        assert!((vec2(first.x, first.z) - from).length() < 1e-3);
        assert!((vec2(last.x, last.z) - to).length() < 1e-2);
        let levels: std::collections::BTreeSet<u32> = profile.iter().map(|s| s.level).collect();
        assert!(levels.len() >= 2, "several levels along it: {levels:?}");
        let along = |p: Vec3| (vec2(p.x, p.z) - from).length();
        for w in profile.windows(2) {
            let (a, b) = (w[0].point, w[1].point);
            assert!(along(b) >= along(a) - 1e-3, "in order");
            if along(b) - along(a) < 1e-3 {
                continue; // two levels meeting
            }
            // The ground between two points is the straight line between them.
            for f in [0.25, 0.5, 0.75] {
                let p = a.lerp(b, f);
                let h = terrain.height_at(p.x, p.z).unwrap();
                assert!((h - p.y).abs() < 2e-3, "{h} vs {} between {a} and {b}", p.y);
            }
        }
        // Over the edge of the terrain, part of it has no ground.
        let whole = terrain.profile(vec2(31_000.0, 0.0), vec2(33_000.0, 0.0), &mut profile);
        assert!(!whole);
        assert!(!profile.is_empty(), "the part over the terrain");
    });
}

#[test]
fn a_requested_region_loads_the_finest_tiles_and_says_when_it_is_ready() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let ground = Diggable::default();
        let desc = desc();
        let mut terrain = ground.terrain(ctx, desc);
        // High up: far from the eye, the finest tiles aren't needed for drawing.
        let eye = vec3(0.0, 3_000.0, 0.0);
        settle(&mut terrain, ctx, eye);
        let plot = vec2(14_000.0, -9_000.0);
        let (min, max) = (plot - Vec2::splat(30.0), plot + Vec2::splat(30.0));
        assert!(terrain.ground_at(plot.x, plot.y).unwrap().level < desc.levels - 1);
        assert!(!terrain.is_region_ready(min, max), "the negative control");
        let mut updates = 0;
        while !terrain.is_region_ready(min, max) {
            terrain.request_region(ctx, min, max);
            terrain.update_from(ctx, eye);
            updates += 1;
            assert!(updates < 60_000, "the region didn't load");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let exact = terrain.ground_at(plot.x, plot.y).unwrap();
        assert_eq!(exact.level, desc.levels - 1);
        // Still drawn from coarser tiles: the request only loads.
        assert!(terrain.stats().finest_level < desc.levels - 1);
        // Flattening it: not ready until the refresh swaps in, then exact again.
        ground.dig(plot, 20.0, 8.0);
        terrain.refresh_region(ctx, plot - Vec2::splat(20.0), plot + Vec2::splat(20.0));
        assert!(!terrain.is_region_ready(min, max));
        while !terrain.is_region_ready(min, max) {
            terrain.request_region(ctx, min, max);
            terrain.update_from(ctx, eye);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let dug = terrain.height_at(plot.x, plot.y).unwrap();
        assert!((dug - ground.height(plot.x, plot.y)).abs() < 0.05);
        // No longer asked for: freed again.
        settle(&mut terrain, ctx, eye);
        assert!(terrain.ground_at(plot.x, plot.y).unwrap().level < desc.levels - 1);
        assert!(
            terrain.is_region_ready(vec2(50_000.0, 0.0), vec2(51_000.0, 1.0)),
            "outside"
        );
    });
}

// ANCHOR: large_terrain_pick
/// A building tool's frame: the ground under the cursor, and the plot
/// there kept at full resolution while the tool works on it.
fn build_tool(
    ctx: &mut Ctx,
    world: &mut LargeTerrain,
    cursor: Vec2,
    road: &mut Vec<TerrainSample>,
) -> Option<TerrainHit> {
    let (from, dir) = ctx.scene3d.camera.screen_ray(cursor);
    // Where it's drawn (`hit.point`), and in double precision (`hit.world`).
    let hit = world.cast_ray(from, dir, 10_000.0)?;
    let plot = vec2(hit.point.x, hit.point.z);
    let (min, max) = (plot - Vec2::splat(25.0), plot + Vec2::splat(25.0));
    world.request_region(ctx, min, max); // before the update
    world.update(ctx);
    if world.is_region_ready(min, max) {
        // Exact: the ground along a road 200 m east, point by point.
        world.profile(plot, plot + vec2(200.0, 0.0), road);
    }
    Some(hit)
}
// ANCHOR_END: large_terrain_pick

#[test]
fn the_guide_tool_picks_the_ground_under_the_cursor_and_keeps_its_plot_exact() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        let mut world = make_world(ctx);
        let camera = &mut ctx.scene3d.camera;
        camera.position = vec3(500.0, ridges(500.0, 800.0) + 400.0, 800.0);
        camera.rotation = Quat::from_rotation_y(0.4) * Quat::from_rotation_x(-0.6);
        let eye = camera.position;
        settle(&mut world, ctx, eye);
        let mut road = Vec::new();
        let centre = vec2(640.0, 360.0);
        let mut frames = 0;
        let hit = loop {
            let hit = build_tool(ctx, &mut world, centre, &mut road).expect("ground under the cursor");
            if !road.is_empty() {
                break hit;
            }
            frames += 1;
            assert!(frames < 60_000, "the plot didn't load");
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        // The plot answers from the finest level, and the road starts on it.
        let plot = world.ground_at(hit.point.x, hit.point.z).unwrap();
        assert_eq!(plot.level, world.desc().levels - 1);
        let start = road[0].point;
        assert!((vec2(start.x, start.z) - vec2(hit.point.x, hit.point.z)).length() < 1e-3);
        let end = road.last().unwrap().point;
        assert!((end.x - hit.point.x - 200.0).abs() < 1e-2);
    });
}

/// The drawn tiles, each as its corner, size and level, sorted.
fn drawn(terrain: &LargeTerrain) -> Vec<(i64, i64, u32)> {
    let mut tiles: Vec<_> = terrain
        .drawn_tiles()
        .map(|t| (t.corner.x as i64, t.corner.z as i64, t.level))
        .collect();
    tiles.sort_unstable();
    tiles
}

#[test]
fn a_terrain_takes_its_detail_from_the_camera_it_is_given() {
    Game::new("t", 1280, 720).run_headless_with(0, |ctx| {
        // The camera that will draw the terrain: low over its middle.
        let mut near = ctx.scene3d.camera;
        near.position = vec3(100.0, 1300.0, 200.0);
        near.fov_y = 50f32.to_radians();
        // The main camera is elsewhere: far up and away.
        ctx.scene3d.camera.position = vec3(20_000.0, 30_000.0, 0.0);
        let mut terrain = LargeTerrain::new(desc(), ctx.gfx.default_material(), fill);
        for _ in 0..60_000 {
            terrain.update_for(ctx, &near);
            if terrain.is_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(terrain.is_settled());
        let for_near = drawn(&terrain);
        assert_covers_once(&terrain);
        // The same tiles as when that camera is the main one.
        let mut main = LargeTerrain::new(desc(), ctx.gfx.default_material(), fill);
        let far = ctx.scene3d.camera;
        ctx.scene3d.camera = near;
        settle(&mut main, ctx, near.position);
        assert_eq!(drawn(&main), for_near, "as if it were the main camera");
        // Negative control: from the far main camera, coarser tiles.
        ctx.scene3d.camera = far;
        settle(&mut main, ctx, far.position);
        let finest = |tiles: &[(i64, i64, u32)]| tiles.iter().map(|t| t.2).max().unwrap_or(0);
        assert!(
            finest(&drawn(&main)) < finest(&for_near),
            "the far camera wants coarser tiles: {} against {}",
            finest(&drawn(&main)),
            finest(&for_near)
        );
        // A narrower field of view looks closer: finer tiles.
        near.fov_y = 10f32.to_radians();
        for _ in 0..60_000 {
            terrain.update_for(ctx, &near);
            if terrain.is_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(drawn(&terrain).len() > for_near.len(), "zoomed in, more tiles");
    });
}
