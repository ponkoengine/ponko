//! A procedural world 256 km across, drawn by one `LargeTerrain`: a
//! quadtree of terrain tiles 12 levels deep (heights down to 2 m apart),
//! built on worker threads around the camera and freed behind it. Each
//! tile, at every level, is painted with a colour image of its own (fields
//! and woods from a function), and C digs a crater ahead of the camera:
//! the tiles over it, at every level, are built again and swapped in.
//!
//!   `cargo run --release --example large_terrain --features 3d`
//!
//! The camera flies on by itself; the arrows steer, W and S change speed,
//! Q and E go down and up, C digs. `SHOT=path.png` digs a crater ahead at
//! frame 560, saves frame 600 and quits.
//!
//! `BENCH=1` flies a fixed path for 3000 frames, the same distance each
//! frame whatever the frame time (`BENCH_STEP` metres, default 5.7: 340 m/s
//! at 60 frames a second; 113 crosses the world corner to corner), then
//! prints the frame-time percentiles, the terrain's memory, its uploads and
//! the worst frame, and quits. `BENCH_ERROR` sets the screen error in pixels
//! (default 2).

use std::sync::{Arc, RwLock};

use ponko::prelude::*;
use ponko::render::{MaterialDesc, Sky};
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};

const WINDOW: (u32, u32) = (1280, 720);
const WORLD: f32 = 256_000.0;
const FRAMES: usize = 3000;

fn noise(x: f32, z: f32) -> f32 {
    let hash = |i: i32, j: i32| {
        let h = (i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263)) as u32;
        let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        (h >> 8) as f32 / (1u32 << 24) as f32
    };
    let (i, j) = (x.floor() as i32, z.floor() as i32);
    let (fx, fz) = (x - x.floor(), z - z.floor());
    let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let top = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * sx;
    let bottom = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * sx;
    top + (bottom - top) * sz
}

/// Hills and mountain ranges: 13 octaves from 15 km down to 1 m.
fn height(x: f32, z: f32) -> f32 {
    let mut h = 0.0;
    let (mut scale, mut amp) = (1.0 / 15_000.0, 900.0);
    for _ in 0..13 {
        h += (noise(x * scale, z * scale) - 0.5) * amp;
        scale *= 2.1;
        amp *= 0.47;
    }
    let ridge = 1.0 - (noise(x / 9_000.0 + 7.3, z / 9_000.0 - 2.1) - 0.5).abs() * 2.0;
    h + ridge.powi(4) * 1400.0
}

/// Craters dug so far: centre (x, z), radius and depth. The fill
/// functions read them on the worker threads.
type Craters = Arc<RwLock<Vec<(Vec2, f32, f32)>>>;

/// How far `craters` lower the ground at `p`, and how close it is to a
/// crater's middle (0 outside them all, 1 at a middle).
fn dug(craters: &[(Vec2, f32, f32)], p: Vec2) -> (f32, f32) {
    let (mut depth, mut inside) = (0.0, 0.0f32);
    for &(at, radius, d) in craters {
        let t = 1.0 - p.distance(at) / radius;
        if t > 0.0 {
            // A bowl, with a rim thrown up around it.
            depth += d * (t * std::f32::consts::FRAC_PI_2).sin();
            inside = inside.max(t);
        } else if t > -0.4 {
            depth -= d * 0.15 * (1.0 + t / 0.4) * (-t / 0.4);
        }
    }
    (depth, inside)
}

fn fill(craters: &Craters, region: &TerrainRegion, out: &mut [f32]) {
    let craters = craters.read().unwrap();
    let n = region.count();
    for (k, h) in out.iter_mut().enumerate() {
        let p = region.point(k % n, k / n);
        *h = height(p.x, p.y) - dug(&craters, p).0;
    }
}

/// Land cover: a patchwork of fields 300 to 600 m across in four crops,
/// woods where a slow noise is high, and bare earth in the craters.
fn paint(craters: &Craters, region: &TerrainRegion, out: &mut [u8]) {
    const CROPS: [[f32; 3]; 4] = [
        [0.55, 0.62, 0.30],
        [0.80, 0.72, 0.42],
        [0.42, 0.55, 0.25],
        [0.62, 0.52, 0.34],
    ];
    let craters = craters.read().unwrap();
    let n = region.count();
    for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let p = region.point(k % n, k / n);
        let field = noise((p.x / 450.0).floor() + 0.5, (p.y / 380.0).floor() + 0.5);
        let mut c = CROPS[((field * 4.0) as usize).min(3)];
        let wood = noise(p.x / 2500.0 + 3.1, p.y / 2500.0 - 1.7);
        if wood > 0.62 {
            c = [0.25, 0.36, 0.18];
        }
        let inside = dug(&craters, p).1;
        if inside > 0.0 {
            c = [0.36, 0.30, 0.25];
        }
        let srgb = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
        *pixel = [srgb(c[0]), srgb(c[1]), srgb(c[2]), 255];
    }
}

/// The ground's colors: the tile's own colours (`s.albedo`, its colour
/// image) on gentle ground, rock on steep ground, snow high up.
const GROUND: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    let steep = 1.0 - s.normal.y;
    let grain = noise2(s.world.xz * 0.35) * 0.5 + noise2(s.world.xz * 0.002) * 0.5;
    let grass = s.albedo * (0.45 + 0.25 * grain);
    let rock = mix(vec3<f32>(0.33, 0.31, 0.29), vec3<f32>(0.48, 0.46, 0.43), grain);
    var c = mix(grass, rock, smoothstep(0.18, 0.32, steep));
    let snow_line = 1100.0 + grain * 200.0;
    c = mix(c, vec3<f32>(0.92, 0.94, 0.97), smoothstep(snow_line, snow_line + 80.0, s.world.y) * (1.0 - smoothstep(0.35, 0.55, steep)));
    out.albedo = c;
    out.roughness = 0.9;
    return out;
}";

/// What the bench measures, frame by frame.
#[derive(Default)]
struct Bench {
    /// Frame times, ms (from the end of one frame's update to the next).
    frames: Vec<f32>,
    /// The terrain's own update time, ms, and uploads, per frame.
    updates: Vec<(f32, u32)>,
    last: Option<ponko::perf::Instant>,
    most_loaded: usize,
    most_cpu: u64,
    most_gpu: u64,
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    sorted[((sorted.len() - 1) as f32 * p).round() as usize]
}

fn main() {
    let bench = std::env::var("BENCH").is_ok();
    let step: f32 = std::env::var("BENCH_STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5.7);
    let error: f32 = std::env::var("BENCH_ERROR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2.0);
    let shot = std::env::var("SHOT").ok();
    let levels = LargeTerrainDesc::levels_for(WORLD, 65, 2.0);
    let desc = LargeTerrainDesc::new(vec2(-WORLD / 2.0, -WORLD / 2.0), WORLD, levels)
        .with_max_loading(16)
        .with_max_uploads(4)
        .with_max_screen_error(error);
    let mut terrain: Option<LargeTerrain> = None;
    let craters = Craters::default();
    // Frames from each dig to its swap.
    let mut dug_at: Option<u64> = None;
    let mut swaps_after: Vec<u64> = Vec::new();
    let (mut yaw, mut speed, mut altitude) = (std::f32::consts::FRAC_PI_4, 340.0f32, 300.0f32);
    let mut stats = Bench::default();
    Game::new("Ponko: large terrain", WINDOW.0, WINDOW.1)
        .vsync(!bench)
        .system(move |ctx: &mut Ctx| {
            if ctx.input.key_pressed(Key::Escape) {
                ctx.quit();
            }
            let dt = ctx.time.dt();
            if ctx.input.key_down(Key::Left) {
                yaw += dt * 0.8;
            }
            if ctx.input.key_down(Key::Right) {
                yaw -= dt * 0.8;
            }
            if ctx.input.key_down(Key::W) {
                speed = (speed + 400.0 * dt).min(6000.0);
            }
            if ctx.input.key_down(Key::S) {
                speed = (speed - 400.0 * dt).max(0.0);
            }
            if ctx.input.key_down(Key::E) {
                altitude += 200.0 * dt;
            }
            if ctx.input.key_down(Key::Q) {
                altitude = (altitude - 200.0 * dt).max(20.0);
            }
            // Fly on, keeping above the ground ahead.
            let rotation = Quat::from_rotation_y(yaw);
            let travel = if bench { step } else { speed * dt };
            let mut at = ctx.scene3d.camera.position + rotation * Vec3::NEG_Z * travel;
            let ahead = at + rotation * Vec3::NEG_Z * 1500.0;
            let floor = height(at.x, at.z).max(height(ahead.x, ahead.z));
            at.y += (floor + altitude - at.y) * if bench { 0.05 } else { (dt * 1.5).min(1.0) };
            ctx.scene3d.camera.position = at;
            ctx.scene3d.camera.rotation = rotation * Quat::from_rotation_x(-0.2);

            let terrain = terrain.get_or_insert_with(|| {
                let shader = ctx.gfx.create_shader("ground", GROUND);
                ctx.gfx.warm_render_pipelines();
                let ground = ctx
                    .gfx
                    .create_material(MaterialDesc::color(Color::WHITE).with_shader(shader));
                let (heights, colors) = (craters.clone(), craters.clone());
                LargeTerrain::new(desc, ground, move |r: &TerrainRegion, out: &mut [f32]| {
                    fill(&heights, r, out)
                })
                .with_colors(64, move |r: &TerrainRegion, out: &mut [u8]| paint(&colors, r, out))
            });
            // C (or the screenshot's frame 560, or every 500 frames of the
            // bench): a crater on the ground 500 m ahead.
            let frame = ctx.time.frame();
            let dig = ctx.input.key_pressed(Key::C)
                || (shot.is_some() && frame == 560)
                || (bench && frame > 0 && frame.is_multiple_of(500));
            if dig {
                let ahead = ctx.scene3d.camera.position + rotation * Vec3::NEG_Z * 500.0;
                let at = vec2(ahead.x, ahead.z);
                craters.write().unwrap().push((at, 90.0, 35.0));
                // The rim reaches 40% past the radius.
                terrain.refresh_region(ctx, at - Vec2::splat(130.0), at + Vec2::splat(130.0));
                dug_at = Some(frame);
            }
            terrain.update(ctx);
            if terrain.stats().swaps > 0
                && let Some(at) = dug_at.take()
            {
                swaps_after.push(ctx.time.frame() - at);
            }

            if bench {
                let now = ponko::perf::Instant::now();
                if let Some(last) = stats.last {
                    stats.frames.push((now - last).as_secs_f32() * 1000.0);
                }
                stats.last = Some(now);
                let t = terrain.stats();
                stats.updates.push((t.update_ms, t.uploads));
                stats.most_loaded = stats.most_loaded.max(t.loaded);
                stats.most_cpu = stats.most_cpu.max(t.cpu_bytes);
                stats.most_gpu = stats.most_gpu.max(t.gpu_bytes);
                if ctx.time.frame() as usize == FRAMES {
                    report(&stats, terrain, step, ctx);
                    println!(
                        "craters: {} dug, swapped in {swaps_after:?} frames after",
                        swaps_after.len()
                    );
                    ctx.quit();
                }
            }
            if ctx.time.frame() == 600
                && let Some(path) = &shot
            {
                ctx.gfx.save_screenshot(path);
            }
            if ctx.time.frame() == 602 && shot.is_some() {
                ctx.quit();
            }
        })
        .setup(|ctx| {
            ctx.scene3d.post.bloom = 0.05;
            ctx.scene3d.lighting.sun_direction = Sky::sun_direction_at(15.5);
            ctx.scene3d.lighting.shadow_distance = 1500.0;
            ctx.scene3d.camera.far = 90_000.0;
            ctx.scene3d.sky.fog_density = 0.000_02;
            ctx.scene3d.sky.fog_height = 400.0;
            ctx.scene3d.sky.fog_falloff = 2000.0;
            let start = vec2(120_000.0, 120_000.0);
            ctx.scene3d.camera.position = vec3(start.x, height(start.x, start.y) + 300.0, start.y);
        })
        .run();
}

fn report(stats: &Bench, terrain: &LargeTerrain, step: f32, ctx: &Ctx) {
    // The first frames build the root levels: count from frame 60.
    let frames = &stats.frames[60.min(stats.frames.len())..];
    let mut sorted = frames.to_vec();
    sorted.sort_by(f32::total_cmp);
    let (worst_at, worst) = frames
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, &ms)| (i + 60, ms))
        .unwrap_or((0, 0.0));
    let updates = &stats.updates[60.min(stats.updates.len())..];
    let mut update_ms: Vec<f32> = updates.iter().map(|u| u.0).collect();
    update_ms.sort_by(f32::total_cmp);
    let uploads: u32 = updates.iter().map(|u| u.1).sum();
    let most_uploads = updates.iter().map(|u| u.1).max().unwrap_or(0);
    let worst_update = stats.updates.get(worst_at).copied().unwrap_or_default();
    // Frames that uploaded tiles against those that didn't (the uploads'
    // GPU work lands in the frame's render).
    let mean = |pick: &dyn Fn(u32) -> bool| {
        let picked: Vec<f32> = frames
            .iter()
            .zip(&updates[1.min(updates.len())..])
            .filter(|(_, u)| pick(u.1))
            .map(|(ms, _)| *ms)
            .collect();
        (picked.iter().sum::<f32>() / picked.len().max(1) as f32, picked.len())
    };
    let (with, with_n) = mean(&|n| n > 0);
    let (without, without_n) = mean(&|n| n == 0);
    let t = terrain.stats();
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    println!(
        "large terrain: {:.0} km flown in {} frames ({step} m a frame), {} levels, {} px screen error, window {}",
        step * FRAMES as f32 / 1000.0,
        FRAMES,
        terrain.desc().levels,
        terrain.desc().max_screen_error,
        ctx.window_size()
    );
    println!(
        "frame ms: p50 {:.2}  p95 {:.2}  p99 {:.2}  max {:.2} (frame {worst_at}: terrain update {:.2} ms, {} uploads)",
        percentile(&sorted, 0.5),
        percentile(&sorted, 0.95),
        percentile(&sorted, 0.99),
        worst,
        worst_update.0,
        worst_update.1
    );
    println!(
        "terrain update ms: p50 {:.2}  p99 {:.2}  max {:.2}; {uploads} uploads ({:.2} a frame, at most {most_uploads})",
        percentile(&update_ms, 0.5),
        percentile(&update_ms, 0.99),
        update_ms.last().copied().unwrap_or(0.0),
        uploads as f32 / updates.len().max(1) as f32
    );
    println!("mean frame ms: {with:.2} with uploads ({with_n} frames), {without:.2} without ({without_n} frames)");
    println!(
        "memory: {} tiles loaded now ({} drawn, finest level {}), at most {}; CPU {:.1} MB now, at most {:.1}; GPU {:.1} MB now, at most {:.1}",
        t.loaded,
        t.drawn,
        t.finest_level,
        stats.most_loaded,
        mb(t.cpu_bytes),
        mb(stats.most_cpu),
        mb(t.gpu_bytes),
        mb(stats.most_gpu)
    );
    println!("{:?}", ctx.perf.render_stats());
}
