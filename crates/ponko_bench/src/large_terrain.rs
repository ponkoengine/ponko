//! A `LargeTerrain` refreshed after a small edit (a crater 40 m across)
//! under a camera near the ground: one finest tile and its ancestors, one
//! per level, built again on the job threads and swapped in. The terrain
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

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ponko::prelude::*;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};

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

/// The ground with its craters (centre, radius, depth), and the job
/// threads' time in the fill functions, in nanoseconds.
#[derive(Clone, Default)]
struct Ground {
    craters: Arc<RwLock<Vec<(Vec2, f32, f32)>>>,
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
}

/// Times [`REFRESHES`] refreshes; returns their times, and per refresh the
/// mean job time in the fill functions, the mean game-thread time in
/// updates, the worst single update and the tiles built.
fn refreshes(colors: bool) -> (Vec<Duration>, Duration, Duration, Duration, u64) {
    let out = Arc::new(std::sync::Mutex::new(None));
    let result = out.clone();
    Game::new("terrain refresh", 1280, 720).run_headless(0, move |ctx| {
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
