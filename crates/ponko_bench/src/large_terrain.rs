//! A `LargeTerrain` refreshed after a small edit (a crater 40 m across)
//! under a camera near the ground: the tiles whose heights or colours the
//! crater reaches, built again on the job threads and swapped in. The terrain
//! is the guide's: 256 km, 12 levels, 65 heights per tile side, heights
//! from 10 octaves of waves.
//!
//! ```sh
//! cargo run --release -p ponko_bench -- terrain/
//! ```
//!
//! The timed operation is one refresh, from `refresh_region` to the update
//! that swaps the new tiles in (updating as fast as it can meanwhile). It
//! also prints the job threads' time in the fill functions (heights and
//! colours), and the game thread's time in the updates that uploaded the
//! refresh's tiles or swapped them in.
//! Headless: the GPU's share of uploads isn't included.
//!
//! `terrain/pick-*` time `LargeTerrain::cast_ray` for the rays through a
//! 32 × 18 grid of screen points, from a camera 40 m up looking down at
//! 75 degrees (`pick-down`), and 300 m up looking down at 30 degrees
//! (`pick-ground`) and at 4 degrees, out to the horizon (`pick-horizon`);
//! `terrain/profile-1km` the exact ground profile along a 1 km segment
//! from under the camera. `terrain/drag-flatten` levels a strip 30 m wide
//! that grows 1 m every update, refreshing the new part every update as a
//! drag tool does, and times the updates; `terrain/drag-flatten-colliders`
//! does the same with heightfield colliders following the drag, and
//! `terrain/collision-mesh-65` times one tile's collision mesh.
//! `terrain/fly-fast` flies at 6.8 km/s 300 m up. The drags and the flight
//! run 60 updates a second.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ponko::d3::{ColliderFocus, TerrainCollider, Transform as Transform3D};
use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainColliders, LargeTerrainDesc, TerrainRegion, TerrainSample};

use crate::{Bench, report};

const REFRESHES: usize = 40;
const WORLD: f32 = 256_000.0;

fn hills(x: f32, z: f32) -> f32 {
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

/// A strip levelled by a drag: from, to, half its width, its height.
type Stroke = (Vec2, Vec2, f32, f32);

/// The ground with its craters (centre, radius, depth), and the job
/// threads' time in the fill functions, in nanoseconds.
#[derive(Clone, Default)]
struct Ground {
    craters: Arc<RwLock<Vec<(Vec2, f32, f32)>>>,
    /// The drag's strip, while there is one.
    stroke: Arc<RwLock<Option<Stroke>>>,
    fill_ns: Arc<AtomicU64>,
}

impl Ground {
    fn height(&self, craters: &[(Vec2, f32, f32)], x: f32, z: f32) -> f32 {
        let mut h = hills(x, z);
        for &(at, radius, depth) in craters {
            let d = vec2(x, z).distance(at);
            if d < radius {
                h -= depth * (1.0 - d / radius);
            }
        }
        h
    }
}

pub fn run(b: &mut Bench) {
    for (name, colors) in [
        ("terrain/refresh-finest", false),
        ("terrain/refresh-finest-colors-64", true),
    ] {
        if b.skips(name) {
            continue;
        }
        let (mut times, fill, update, worst_update, builds) = refreshes(colors);
        let record = report::Record::new(name, report::Kind::Steady, 0, &mut times);
        println!(
            "{name:<36} refresh to swap: median {:>7.3} ms, worst {:>7.3} ms   {builds} tiles built each   \
             fill functions {:>7.3} ms of job time   game thread {:>6.3} ms in the updates that uploaded or swapped, worst {:>6.3} ms",
            crate::ms(record.p50),
            crate::ms(record.max),
            crate::ms(fill),
            crate::ms(update),
            crate::ms(worst_update),
        );
        b.report(record);
    }
    tools(b);
}

/// The guide's terrain, heights only, settled under `eye`.
fn settled(ctx: &mut Ctx, ground: &Ground, eye: Vec3) -> LargeTerrain {
    let levels = LargeTerrainDesc::levels_for(WORLD, 65, 2.0);
    let desc = LargeTerrainDesc::new(vec2(-WORLD / 2.0, -WORLD / 2.0), WORLD, levels)
        .with_max_loading(16)
        .with_max_uploads(4);
    let heights = ground.clone();
    let mut terrain = LargeTerrain::new(
        desc,
        ctx.gfx.default_material(),
        move |region: &TerrainRegion, out: &mut [f32]| {
            let start = Instant::now();
            let stroke = *heights.stroke.read().unwrap();
            let n = region.count();
            for (k, h) in out.iter_mut().enumerate() {
                let p = region.point(k % n, k / n);
                *h = heights.levelled(stroke, p);
            }
            heights
                .fill_ns
                .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
        },
    );
    while {
        terrain.update_from(ctx, eye);
        !terrain.is_settled()
    } {
        std::thread::sleep(Duration::from_micros(200));
    }
    terrain
}

impl Ground {
    /// The hills, levelled to the stroke's height within its width of the
    /// segment it runs along.
    fn levelled(&self, stroke: Option<Stroke>, p: Vec2) -> f32 {
        let h = hills(p.x, p.y);
        let Some((a, b, half, level)) = stroke else { return h };
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
        let d = p.distance(a + ab * t);
        // Levelled within `half`, blending back to the hills over 5 m.
        let blend = ((d - half) / 5.0).clamp(0.0, 1.0);
        level + (h - level) * blend
    }
}

/// The picking, profile and drag-tool benchmarks.
fn tools(b: &mut Bench) {
    let names = [
        "terrain/pick-down",
        "terrain/pick-ground",
        "terrain/pick-horizon",
        "terrain/profile-1km",
        "terrain/drag-flatten",
        "terrain/fly-fast",
        "terrain/drag-flatten-colliders",
        "terrain/collision-mesh-65",
    ];
    if names.iter().all(|n| b.skips(n)) {
        return;
    }
    let out = Arc::new(std::sync::Mutex::new(Vec::new()));
    let result = out.clone();
    let wanted: Vec<bool> = names.iter().map(|n| !b.skips(n)).collect();
    Game::new("terrain tools", 1280, 720).run_headless_with(0, move |ctx| {
        let ground = Ground::default();
        let at = vec2(-40_321.0, 17_654.0);
        let eye = vec3(at.x, hills(at.x, at.y) + 300.0, at.y);
        let mut terrain = settled(ctx, &ground, eye);
        let mut records = Vec::new();
        for (k, pitch) in [(0, -1.3f32), (1, -0.52), (2, -0.07)] {
            if !wanted[k] {
                continue;
            }
            // Looking down from 40 m (the finest tiles answer), or from 300 m.
            let eye = if k == 0 { eye - vec3(0.0, 260.0, 0.0) } else { eye };
            let camera = &mut ctx.scene3d.camera;
            camera.position = eye;
            camera.rotation = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(pitch);
            terrain.update_from(ctx, eye);
            while !terrain.is_settled() {
                std::thread::sleep(Duration::from_micros(200));
                terrain.update_from(ctx, eye);
            }
            let (mut times, mut hits, mut levels) = (Vec::new(), 0, [0u32; 32]);
            for _ in 0..20 {
                for j in 0..18 {
                    for i in 0..32 {
                        let screen = vec2((i as f32 + 0.5) * 40.0, (j as f32 + 0.5) * 40.0);
                        let (from, dir) = ctx.scene3d.camera.screen_ray(screen);
                        let start = Instant::now();
                        let hit = std::hint::black_box(terrain.cast_ray(from, dir, f32::INFINITY));
                        times.push(start.elapsed());
                        if let Some(hit) = hit {
                            hits += 1;
                            levels[hit.level as usize] += 1;
                        }
                    }
                }
            }
            let finest = levels[terrain.desc().levels as usize - 1];
            records.push((names[k], times, format!("{hits} hits, {finest} from the finest level")));
        }
        if wanted[3] {
            let mut profile: Vec<TerrainSample> = Vec::with_capacity(4096);
            let mut times = Vec::new();
            for k in 0..200 {
                let angle = k as f32 * 0.31;
                let to = at + vec2(angle.cos(), angle.sin()) * 1000.0;
                let start = Instant::now();
                std::hint::black_box(terrain.profile(at, to, &mut profile));
                times.push(start.elapsed());
            }
            records.push((names[3], times, format!("{} points", profile.len())));
        }
        for (k, colliders) in [(4, false), (6, true)] {
            if !wanted[k] {
                continue;
            }
            // Back down near the ground, then drag (with heightfield
            // colliders round the drag, for the second).
            *ground.stroke.write().unwrap() = None;
            let eye = vec3(at.x, hills(at.x, at.y) + 60.0, at.y);
            terrain = settled(ctx, &ground, eye);
            if colliders {
                terrain = terrain.with_colliders(LargeTerrainColliders::default());
            }
            let focus = colliders.then(|| {
                let p = vec3(at.x, 0.0, at.y);
                ctx.world.spawn((Transform3D::at(p), ColliderFocus::new(60.0, 90.0)))
            });
            terrain.update_from(ctx, eye);
            let (mut rebuilt, mut last) = (0u32, Vec::new());
            let level = hills(at.x, at.y);
            let (mut times, mut builds, mut swaps) = (Vec::new(), 0, 0);
            let fill_before = ground.fill_ns.load(Ordering::Relaxed);
            let start_builds = terrain.stats().builds;
            let frames = 600;
            let mut next = Instant::now();
            for frame in 0..frames {
                // 60 updates a second, as a game's frames come.
                next += Duration::from_micros(16_667);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                let (from, to) = (at, at + vec2(frame as f32 + 1.0, 0.0));
                *ground.stroke.write().unwrap() = Some((from, to, 15.0, level));
                // The part the last metre changed, with the blend round it.
                let reach = Vec2::splat(20.0);
                terrain.refresh_region(ctx, to - vec2(1.0, 0.0) - reach, to + reach);
                if let Some(focus) = focus
                    && let Some(t) = ctx.world.get_mut::<Transform3D>(focus)
                {
                    t.position = vec3(to.x, 0.0, to.y);
                }
                terrain.update_from(ctx, eye);
                let stats = terrain.stats();
                times.push(Duration::from_secs_f32(stats.update_ms / 1000.0));
                swaps += stats.swaps;
                // Colliders whose mesh changed this update.
                let now: Vec<_> = ctx.world.query::<&TerrainCollider>().iter().map(|c| c.mesh).collect();
                rebuilt += now.iter().filter(|m| !last.contains(*m)).count() as u32;
                last = now;
            }
            builds += terrain.stats().builds - start_builds;
            let fill = Duration::from_nanos(ground.fill_ns.load(Ordering::Relaxed) - fill_before);
            let mut note = format!(
                "{:.1} tile builds an update, {:.2} ms of fill functions an update, {} tiles swapped in",
                builds as f64 / f64::from(frames),
                crate::ms(fill) / f64::from(frames),
                swaps
            );
            if let Some(focus) = focus {
                note += &format!(
                    ", {:.2} collision meshes made an update, {} colliders",
                    f64::from(rebuilt) / f64::from(frames),
                    terrain.stats().colliders
                );
                terrain.clear(ctx);
                ctx.world.despawn(focus);
            }
            records.push((names[k], times, note));
        }
        if wanted[5] {
            // 6.8 km/s (113 m a frame at 60 frames a second) at 300 m.
            let ground = Ground::default();
            let start = vec2(-100_000.0, -90_000.0);
            let eye = |frame: u32| {
                let p = start + vec2(1.0, 0.9).normalize() * 113.0 * frame as f32;
                vec3(p.x, hills(p.x, p.y) + 300.0, p.y)
            };
            terrain = settled(ctx, &ground, eye(0));
            let (mut times, mut uploads, mut frees) = (Vec::new(), 0, 0);
            let mut next = Instant::now();
            let frames = 1200;
            for frame in 1..=frames {
                next += Duration::from_micros(16_667);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                terrain.update_from(ctx, eye(frame));
                let stats = terrain.stats();
                times.push(Duration::from_secs_f32(stats.update_ms / 1000.0));
                uploads += stats.uploads;
                frees += stats.frees;
            }
            records.push((
                names[5],
                times,
                format!(
                    "{:.2} uploads and {:.2} frees an update, {} tiles loaded at the end",
                    f64::from(uploads) / f64::from(frames),
                    f64::from(frees) / f64::from(frames),
                    terrain.stats().loaded
                ),
            ));
        }
        if wanted[7] {
            // One tile's collision mesh: made from its 65 x 65 heights and
            // handed to the physics world, as a refreshed tile's is.
            let heights: Vec<f32> = (0..65 * 65).map(|k| hills(k as f32, (k / 65) as f32)).collect();
            let mut times = Vec::new();
            for _ in 0..500 {
                let start = Instant::now();
                let data = ponko::d3::CollisionMeshData::heightfield(&heights, 64.0);
                let mesh = ctx.physics3d.add_mesh(&data);
                times.push(start.elapsed());
                ctx.physics3d.free(mesh);
            }
            records.push((names[7], times, String::from("heightfield shape and add_mesh")));
        }
        *result.lock().unwrap() = records;
    });
    for (name, mut times, note) in out.lock().unwrap().drain(..) {
        let record = report::Record::new(name, report::Kind::Steady, 0, &mut times);
        println!(
            "{name:<36} median {:>8.4} ms  p99 {:>8.4} ms  worst {:>8.4} ms   {note}",
            crate::ms(record.p50),
            crate::ms(record.p99),
            crate::ms(record.max),
        );
        b.report(record);
    }
}

/// Times [`REFRESHES`] refreshes; returns their times, and per refresh the
/// mean job time in the fill functions, the mean game-thread time in
/// updates, the worst single update and the tiles built.
fn refreshes(colors: bool) -> (Vec<Duration>, Duration, Duration, Duration, u64) {
    let out = Arc::new(std::sync::Mutex::new(None));
    let result = out.clone();
    Game::new("terrain refresh", 1280, 720).run_headless_with(0, move |ctx| {
        let ground = Ground::default();
        let levels = LargeTerrainDesc::levels_for(WORLD, 65, 2.0);
        let desc = LargeTerrainDesc::new(vec2(-WORLD / 2.0, -WORLD / 2.0), WORLD, levels)
            .with_max_loading(16)
            .with_max_uploads(4);
        let heights = ground.clone();
        let mut terrain = LargeTerrain::new(
            desc,
            ctx.gfx.default_material(),
            move |region: &TerrainRegion, out: &mut [f32]| {
                let start = Instant::now();
                let craters = heights.craters.read().unwrap().clone();
                let n = region.count();
                for (k, h) in out.iter_mut().enumerate() {
                    let p = region.point(k % n, k / n);
                    *h = heights.height(&craters, p.x, p.y);
                }
                heights
                    .fill_ns
                    .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
            },
        );
        if colors {
            let paint = ground.clone();
            terrain = terrain.with_colors(64, move |region: &TerrainRegion, out: &mut [u8]| {
                let start = Instant::now();
                let craters = paint.craters.read().unwrap().clone();
                let n = region.count();
                for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let p = region.point(k % n, k / n);
                    let burnt = craters.iter().any(|&(at, radius, _)| p.distance(at) < radius);
                    let green = (120.0 + paint.height(&[], p.x, p.y) * 0.05).clamp(0.0, 255.0) as u8;
                    *pixel = if burnt { [60, 45, 35, 255] } else { [70, green, 40, 255] };
                }
                paint
                    .fill_ns
                    .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
            });
        }
        // The centre of a finest tile (125 m wide) a third of the way into
        // each of its ancestors (1365 is 0b10101010101), so no coarser
        // neighbour reaches over the crater.
        let middle = -WORLD / 2.0 + 125.0 * 1365.5;
        let at = vec2(middle, middle);
        let eye = vec3(at.x, hills(at.x, at.y) + 60.0, at.y);
        let settle = |terrain: &mut LargeTerrain, ctx: &mut Ctx| {
            while {
                terrain.update_from(ctx, eye);
                !terrain.is_settled()
            } {
                std::thread::sleep(Duration::from_micros(200));
            }
        };
        settle(&mut terrain, ctx);
        let (mut times, mut fill, mut update, mut worst, mut builds) = (Vec::new(), 0, 0.0f64, 0.0f32, 0);
        for k in 0..REFRESHES {
            ground
                .craters
                .write()
                .unwrap()
                .push((at + vec2(k as f32 % 5.0, 0.0), 20.0, 4.0));
            ground.fill_ns.store(0, Ordering::Relaxed);
            let before = terrain.stats().builds;
            let start = Instant::now();
            terrain.refresh_region(ctx, at - Vec2::splat(22.0), at + Vec2::splat(22.0));
            loop {
                terrain.update_from(ctx, eye);
                let stats = terrain.stats();
                // The updates that did the refresh's work: uploads and the swap.
                if stats.uploads > 0 || stats.swaps > 0 {
                    update += f64::from(stats.update_ms);
                    worst = worst.max(stats.update_ms);
                }
                if stats.swaps > 0 {
                    break;
                }
            }
            times.push(start.elapsed());
            fill += ground.fill_ns.load(Ordering::Relaxed);
            builds = terrain.stats().builds - before;
            settle(&mut terrain, ctx);
        }
        let n = REFRESHES as u32;
        *result.lock().unwrap() = Some((
            times,
            Duration::from_nanos(fill) / n,
            Duration::from_secs_f64(update / 1000.0) / n,
            Duration::from_secs_f32(worst / 1000.0),
            builds,
        ));
    });
    out.lock().unwrap().take().expect("the benchmark ran")
}
