//! Offscreen benchmark of a model of several parts drawn 100,000 times,
//! with and without its levels of detail: a 2 m cart of a body and four
//! wheels, each with two cheaper authored levels (`_LOD1`, `_LOD2`), and
//! forty rivets, loaded with `Graphics::load_mesh_levels` (which also makes
//! the levels that leave out the rivets, then the wheels). The copies stand
//! on a grid as one instance batch, or drive round closed paths as one path
//! batch; the camera looks across the grid from above, so most of them are
//! a few pixels tall. "Without" draws the full model at every distance.
//!
//! A frame is timed from the game's `render_frame` until the GPU finished
//! it. Triangles drawn are counted from where the copies are: those whose
//! bounding sphere is in the view, by the level their distance picks.
//! No window is opened. Run explicitly, in release:
//! `cargo test --release --lib --features gpu-tests scene_levels_benchmark -- --ignored --nocapture`.
use super::render_test_support as support;
use crate::prelude::*;
use crate::render::{
    BatchCulling, InstanceBatchOptions, InstanceLevel, InstancePath, MeshData, MeshLevels, PathMotion,
};
use crate::three::gltf_levels::scene_files::SceneFile;
use std::time::Instant;

const SIZE: (u32, u32) = (1920, 1080);
const COPIES: usize = 100_000;
/// Copies along each side of the grid, and metres between them.
const SIDE: usize = 317;
const SPACING: f32 = 6.0;
const WARM_UP: usize = 60;
const FRAMES: usize = 300;

/// The cart as a glTF file, with its triangles at full detail.
fn cart() -> (crate::assets::MemorySource, usize) {
    let (file, full) = cart_file();
    let mut memory = crate::assets::MemorySource::new("cart");
    memory.insert("cart.gltf", file.into_bytes());
    (memory, full)
}

/// The cart's `.gltf` text, with its triangles at full detail.
fn cart_file() -> (String, usize) {
    let mut file = SceneFile::default();
    let paint = file.material([0.7, 0.2, 0.15]);
    let rubber = file.material([0.08, 0.08, 0.08]);
    let steel = file.material([0.6, 0.6, 0.65]);
    let mut nodes = Vec::new();
    let mut full = 0;
    let body = |file: &mut SceneFile, segments: u32| {
        let mut m = MeshData::sphere(1.0, segments);
        for p in &mut m.positions {
            *p *= vec3(1.0, 0.45, 0.6);
        }
        file.mesh(&m, paint)
    };
    let bodies = [body(&mut file, 64), body(&mut file, 20), body(&mut file, 8)];
    full += MeshData::sphere(1.0, 64).indices.len() / 3;
    let wheels = [32, 12, 6].map(|s| file.mesh(&MeshData::sphere(0.3, s), rubber));
    full += 4 * MeshData::sphere(0.3, 32).indices.len() / 3;
    let rivet = file.mesh(&MeshData::sphere(0.015, 8), steel);
    full += 40 * MeshData::sphere(0.015, 8).indices.len() / 3;
    for (k, mesh) in bodies.iter().enumerate() {
        nodes
            .push(serde_json::json!({ "name": format!("Body_LOD{k}"), "mesh": mesh, "translation": [0.0, 0.75, 0.0] }));
    }
    for w in 0..4 {
        let at = [
            if w % 2 == 0 { -0.65 } else { 0.65 },
            0.3,
            if w < 2 { -0.55 } else { 0.55 },
        ];
        for (k, mesh) in wheels.iter().enumerate() {
            nodes.push(serde_json::json!({ "name": format!("Wheel{w}_LOD{k}"), "mesh": mesh, "translation": at }));
        }
    }
    for r in 0..40 {
        let a = r as f32 * std::f32::consts::TAU / 40.0;
        nodes.push(serde_json::json!({ "mesh": rivet, "translation": [0.98 * a.cos(), 0.75, 0.58 * a.sin()] }));
    }
    let roots: Vec<usize> = (0..nodes.len()).collect();
    (file.file(serde_json::Value::Array(nodes), &roots), full)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Standing,
    Driving,
}

struct Measured {
    frames: Vec<f64>,
    triangles: u64,
    levels: usize,
}

fn run(kind: Kind, with_levels: bool, culling: BatchCulling) -> Option<Measured> {
    let gpu = support::gpu()?;
    let device = gpu.device.clone();
    let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, Vec2::new(SIZE.0 as f32, SIZE.1 as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, SIZE));
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    let (memory, _) = cart();
    ctx.assets.add_source(memory);
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(0.0, 25.0, 40.0);
    camera.far = 4_000.0;
    camera.look_at(vec3(0.0, 0.0, -300.0));
    ctx.scene3d.camera = camera;
    let levels = ctx.gfx.load_mesh_levels("cart.gltf");
    let group = levels.lod_group();
    let bands: Vec<InstanceLevel> = if with_levels {
        group.instance_levels(1.0, camera.fov_y, &ctx.scene3d.lod).unwrap()
    } else {
        vec![InstanceLevel {
            mesh: levels.levels[0].mesh,
            min_distance: 0.0,
            max_distance: f32::INFINITY,
            camera: true,
            shadows: true,
        }]
    };
    let half = SIDE as f32 * SPACING / 2.0;
    let place = |i: usize| {
        vec3(
            (i % SIDE) as f32 * SPACING - half,
            0.0,
            -((i / SIDE) as f32) * SPACING + 30.0,
        )
    };
    let options = InstanceBatchOptions::default().with_culling(culling);
    let batch = match kind {
        Kind::Standing => {
            let transforms: Vec<Mat4> = (0..COPIES)
                .map(|i| Mat4::from_rotation_translation(Quat::from_rotation_y(i as f32 * 2.4), place(i)))
                .collect();
            ctx.gfx.create_instance_batch_levels(&bands, &transforms, &[], options)
        }
        Kind::Driving => {
            // A closed loop of 4 x 4 grid steps round each block of 16 copies.
            let loops = COPIES / 16;
            let paths: Vec<InstancePath> = (0..loops)
                .map(|b| {
                    let p = place(b * 16);
                    let s = 4.0 * SPACING;
                    InstancePath::polyline(vec![
                        p,
                        p + vec3(s, 0.0, 0.0),
                        p + vec3(s, 0.0, -s),
                        p + vec3(0.0, 0.0, -s),
                    ])
                    .with_closed(true)
                })
                .collect();
            let motion: Vec<PathMotion> = (0..COPIES)
                .map(|i| PathMotion::new((i / 16 % loops) as u32, (i % 16) as f32 * 6.0, 8.0))
                .collect();
            ctx.gfx.create_path_batch_levels(&bands, &paths, &motion, &[], options)
        }
    };
    let mut frames = Vec::with_capacity(FRAMES);
    for k in 0..WARM_UP + FRAMES {
        if kind == Kind::Driving {
            ctx.gfx.advance_instance_paths(1.0 / 60.0);
        }
        let start = Instant::now();
        ctx.render_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        if k >= WARM_UP {
            frames.push(start.elapsed().as_secs_f64() * 1e3);
        }
    }
    // Triangles drawn: each copy in view by the level its distance picks.
    let tris: Vec<u64> = bands.iter().map(|b| mesh_triangles(&levels, b.mesh)).collect();
    let view_proj = camera.view_proj();
    let radius = group.size;
    let triangles = (0..COPIES)
        .map(|i| ctx.gfx.instance_transform(batch, i).unwrap().w_axis.truncate())
        .filter(|&p| in_view(view_proj, p, radius))
        .map(|p| {
            let d = p.distance(camera.position);
            bands
                .iter()
                .zip(&tris)
                .filter(|(b, _)| b.camera && d >= b.min_distance && d < b.max_distance)
                .map(|(_, t)| *t)
                .sum::<u64>()
        })
        .sum();
    Some(Measured {
        frames,
        triangles,
        levels: bands.len(),
    })
}

/// The triangles of `mesh`, one of `levels`: as the file reads.
fn mesh_triangles(levels: &MeshLevels, mesh: crate::render::Mesh) -> u64 {
    let (file, _) = cart_file();
    let loaded =
        crate::three::gltf::load("cart.gltf", file.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
    let mut counts = vec![loaded.data.indices.len() as u64 / 3];
    counts.extend(loaded.levels.iter().map(|l| l.indices.len() as u64 / 3));
    let k = levels.levels.iter().position(|l| l.mesh == mesh).unwrap();
    counts[k]
}

/// Whether a sphere of `radius` at `p` is inside the view's clip volume.
fn in_view(view_proj: Mat4, p: Vec3, radius: f32) -> bool {
    let c = view_proj * p.extend(1.0);
    let w = c.w + radius * 2.0;
    w > 0.0 && c.x.abs() <= w && c.y.abs() <= w && c.z <= w
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn scene_levels_benchmark() {
    let (_, full) = cart();
    println!(
        "{COPIES} carts of {full} triangles, {}x{} offscreen, {FRAMES} frames after {WARM_UP}",
        SIZE.0, SIZE.1
    );
    println!("| copies | batch | levels | culling | triangles drawn | frame ms (p50 / p95 / p99) |");
    println!("|---|---|---|---|---|---|");
    for kind in [Kind::Standing, Kind::Driving] {
        for with_levels in [false, true] {
            for culling in [BatchCulling::PreferGpu, BatchCulling::PreferCpu] {
                let Some(m) = run(kind, with_levels, culling) else {
                    return;
                };
                println!(
                    "| {COPIES} | {kind:?} | {} | {culling:?} | {} | {:.2} / {:.2} / {:.2} |",
                    if with_levels {
                        format!("on ({} bands)", m.levels)
                    } else {
                        "off".to_string()
                    },
                    m.triangles,
                    percentile(&m.frames, 0.5),
                    percentile(&m.frames, 0.95),
                    percentile(&m.frames, 0.99),
                );
            }
        }
    }
}

/// The cart's levels, as `load_mesh_levels` makes them: triangles, error
/// and where each starts with a 60 degree lens.
#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn scene_levels_benchmark_cart() {
    let (file, _) = cart_file();
    let loaded =
        crate::three::gltf::load("cart.gltf", file.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
    let size = loaded.data.extent();
    println!(
        "level 0: {} triangles, the full cart ({size:.2} m)",
        loaded.data.indices.len() / 3
    );
    for (k, level) in loaded.levels.iter().enumerate() {
        let from = crate::render::LodGroup::distance_at(
            size,
            size / (level.error * MeshLevels::SCREEN_LINES),
            60f32.to_radians(),
        );
        println!(
            "level {}: {} triangles, error {:.3} m, from {from:.0} m",
            k + 1,
            level.indices.len() / 3,
            level.error
        );
    }
}
