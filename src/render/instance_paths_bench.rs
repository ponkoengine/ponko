//! Offscreen benchmark of instances that move along paths: every instance
//! of a 10,000- or 100,000-instance batch moves every frame, as a path
//! batch (placed by a compute pass on the GPU-driven path, or by the
//! engine on the CPU path), against the game placing them itself and
//! handing every transform over with `Graphics::set_instance_transforms`.
//! No window is opened. Run explicitly, in release:
//! `cargo test --release --lib --features gpu-tests instance_paths_benchmark -- --ignored --nocapture`.
//! The results are in `crates/ponko_bench/INSTANCE_PATHS.md`.
use super::gpu3d::{BatchPath, Route};
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::prelude::*;
use crate::render::traffic;
use crate::render::{InstanceBatchOptions, InstancePath, MaterialDesc, MeshData, PathMotion};
use crate::three::paths::{BakedPaths, PathCall, transform};
use std::time::Instant;

const SIZE: (u32, u32) = (1280, 720);
/// Blocks along each side of a grid of streets; a closed path round each.
const BLOCKS: usize = 32;
const BLOCK: f32 = 20.0;
const WARM_UP: usize = 60;
const FRAMES: usize = 600;
const DT: f64 = 1.0 / 60.0;

/// How the instances move.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// A path batch: the game does nothing a frame (the clock runs).
    Paths,
    /// A batch of standing instances the game places itself each frame
    /// (with the same arithmetic) and hands over whole.
    Transforms,
}

fn streets() -> Vec<InstancePath> {
    let half = BLOCKS as f32 * BLOCK / 2.0;
    (0..BLOCKS * BLOCKS)
        .map(|i| {
            let (x0, z0) = ((i % BLOCKS) as f32 * BLOCK - half, (i / BLOCKS) as f32 * BLOCK - half);
            InstancePath::polyline(vec![
                vec3(x0, 0.0, z0),
                vec3(x0 + BLOCK, 0.0, z0),
                vec3(x0 + BLOCK, 0.0, z0 + BLOCK),
                vec3(x0, 0.0, z0 + BLOCK),
            ])
            .with_closed(true)
        })
        .collect()
}

fn motions(count: usize) -> Vec<PathMotion> {
    (0..count)
        .map(|i| {
            let block = (i * 7919) % (BLOCKS * BLOCKS);
            let way = if i % 2 == 0 { 1.0 } else { -1.0 };
            PathMotion::new(block as u32, (i % 97) as f32 * 0.8, way * (6.0 + (i % 11) as f32)).with_lane(1.5)
        })
        .collect()
}

/// What one run measured, per measured frame.
struct Measured {
    /// Milliseconds of the game thread handing the frame's motion over:
    /// placing and setting transforms, or the path batches' flush, and
    /// the renderer taking the moves.
    handed: Vec<f64>,
    /// Milliseconds of the whole frame, until the GPU finished it.
    frames: Vec<f64>,
    /// Bytes of instance batch data uploaded, and of everything uploaded.
    batch_bytes: Vec<f64>,
    all_bytes: Vec<f64>,
    /// Allocations our code made handing over and preparing the batches
    /// (wgpu's own, for a write or a pass, aren't counted).
    allocations: Vec<f64>,
}

fn run(count: usize, path: BatchPath, mode: Mode) -> Option<(Route, Measured)> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        ..Default::default()
    })?;
    rig.renderer.batching.path = path;
    rig.keep_order = true;
    let mut box_mesh = MeshData::cube(1.0);
    for p in &mut box_mesh.positions {
        *p *= vec3(0.8, 0.6, 1.8);
    }
    let mesh = rig.mesh(
        &box_mesh,
        literal!(MaterialDesc {
            color: Color::WHITE,
            ..Default::default()
        }),
    );
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 80.0;
    rig.ctx.scene3d.camera.far = 800.0;
    rig.ctx.scene3d.camera.position = vec3(0.0, 120.0, 260.0);
    rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
    let paths = streets();
    let motion = motions(count);
    let options = InstanceBatchOptions::default();
    // The game's own copy of the paths and motions, for placing them.
    let baked = BakedPaths::bake(&paths);
    let words: Vec<_> = motion
        .iter()
        .map(|m| {
            // Every motion loops: end bits 0.
            [
                [f32::from_bits(m.path), m.offset, m.speed, 0.0],
                [m.lane, m.bob_height, m.bob_rate, m.bank],
            ]
        })
        .collect();
    let mut transforms: Vec<Mat4> = words.iter().map(|w| transform(baked.place(w, 0.0))).collect();
    let batch = match mode {
        Mode::Paths => {
            let batch = rig.ctx.gfx.create_path_batch(mesh, &paths, &motion, &[], options);
            rig.upload(batch)
        }
        Mode::Transforms => rig.batch(mesh, &transforms, options),
    };
    let route = rig.renderer.batch_route(batch.id)?;
    let mut out = Measured {
        handed: Vec::new(),
        frames: Vec::new(),
        batch_bytes: Vec::new(),
        all_bytes: Vec::new(),
        allocations: Vec::new(),
    };
    for k in 1..=WARM_UP + FRAMES {
        let time = k as f64 * DT;
        let start = Instant::now();
        let (_, [_, _, allocations]) = crate::three::test_alloc::count_marked_allocations(|| {
            // Ours: wgpu's own staging for a write doesn't count.
            let _ours = crate::three::test_alloc::marked();
            match mode {
                Mode::Paths => {
                    // What `begin_frame` does.
                    rig.ctx.gfx.advance_instance_paths(DT);
                }
                Mode::Transforms => {
                    for (t, w) in transforms.iter_mut().zip(&words) {
                        *t = transform(baked.place(w, time as f32));
                    }
                    rig.ctx.gfx.set_instance_transforms(batch, 0, &transforms);
                }
            }
            // What the next frame's `prepare_3d` does first, timed here.
            let (renderer, gpu, assets) = (&mut rig.renderer, &rig.gpu, &mut rig.ctx.gfx.assets3d);
            assets.flush_instance_paths(Some(&mut |call| match call {
                PathCall::OnGpu(row) => renderer.instance_paths_on_gpu(row),
                PathCall::Frame(row, batch, frame) => {
                    renderer.advance_instance_paths(&gpu.device, &gpu.queue, row, batch, frame);
                    true
                }
            }));
            if !assets.moved_rows.is_empty() {
                renderer.move_instances_gathered(&gpu.device, &gpu.queue, |send| assets.flush_instance_moves(send));
            }
        });
        let handed = start.elapsed().as_secs_f64() * 1e3;
        let cost = rig.frame();
        let uploads = traffic::take();
        if k <= WARM_UP {
            continue;
        }
        out.handed.push(handed);
        out.frames.push(handed + cost.frame_ms);
        out.batch_bytes.push(uploads.static_batches as f64);
        let all = uploads.instances
            + uploads.sprites
            + uploads.static_batches
            + uploads.uniforms
            + uploads.lights
            + uploads.materials
            + uploads.skins
            + uploads.meshes
            + uploads.textures
            + uploads.other;
        out.all_bytes.push(all as f64);
        out.allocations.push((allocations + rig.prepared_allocations[2]) as f64);
    }
    Some((route, out))
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn instance_paths_benchmark() {
    println!(
        "{} closed paths, every instance moving every frame, {FRAMES} frames after {WARM_UP} warm-up",
        BLOCKS * BLOCKS
    );
    println!(
        "| instances | route | moved by | batch bytes a frame | all bytes a frame | hand-over ms (p50 / p99) | frame ms (p50 / p95 / p99) | own allocations a frame (max) |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for count in [10_000, 100_000] {
        for (path, mode) in [
            (BatchPath::Gpu, Mode::Paths),
            (BatchPath::Gpu, Mode::Transforms),
            (BatchPath::Cpu, Mode::Paths),
            (BatchPath::Cpu, Mode::Transforms),
        ] {
            let Some((route, m)) = run(count, path, mode) else {
                return;
            };
            let name = match mode {
                Mode::Paths => "path batch",
                Mode::Transforms => "`set_instance_transforms`, all",
            };
            println!(
                "| {count} | {route:?} | {name} | {:.0} | {:.0} | {:.3} / {:.3} | {:.2} / {:.2} / {:.2} | {:.0} |",
                percentile(&m.batch_bytes, 0.5),
                percentile(&m.all_bytes, 0.5),
                percentile(&m.handed, 0.5),
                percentile(&m.handed, 0.99),
                percentile(&m.frames, 0.5),
                percentile(&m.frames, 0.95),
                percentile(&m.frames, 0.99),
                percentile(&m.allocations, 1.0),
            );
        }
    }
}
