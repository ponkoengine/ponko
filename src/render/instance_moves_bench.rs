//! Offscreen benchmark of partial instance updates: 1% of a 100,000-instance
//! batch moves every frame, handed over by replacing every transform
//! (`Graphics::update_instance_batch`, the only way before) or by moving
//! just those instances (`Graphics::set_instance_transforms`), on the
//! GPU-driven and the CPU path. No window is opened. Run explicitly, in
//! release:
//! `cargo test --release --lib --features gpu-tests instance_moves_benchmark -- --ignored --nocapture`.
//! The results are in `crates/ponko_bench/INSTANCE_MOVES.md`.
use super::gpu3d::BatchPath;
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::prelude::*;
use crate::render::traffic;
use crate::render::{MaterialDesc, MeshData};
use std::time::Instant;

const SIZE: (u32, u32) = (1280, 720);
/// A square grid of this many instances a side, 1 m apart.
const SIDE: usize = 316;
/// Instances moved a frame: 1% of `SIDE * SIDE`.
const MOVED: usize = SIDE * SIDE / 100;
const WARM_UP: usize = 60;
const FRAMES: usize = 600;

/// How a frame's moves reach the batch.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// Every transform replaced (`update_instance_batch`).
    Replace,
    /// One `set_instance_transforms` call for a run of `MOVED` instances.
    MoveRun,
    /// `MOVED` calls of one instance each, spread over the batch (every
    /// 100th instance).
    MoveScattered,
}

/// Instance `i` at frame `k`: on the grid, the moved ones bobbing up and
/// down within their cell.
fn at(i: usize, k: usize) -> Mat4 {
    let (x, z) = ((i % SIDE) as f32, (i / SIDE) as f32);
    let y = 0.2 + (k as f32 * 0.1 + i as f32).sin() * 0.3;
    Mat4::from_translation(vec3(x, y, z))
}

/// The instances moved at frame `k`.
fn moved(mode: Mode, k: usize) -> impl Iterator<Item = usize> {
    let shift = k % 100;
    (0..MOVED).map(move |j| match mode {
        Mode::MoveScattered => j * 100 + shift,
        _ => (shift * MOVED + j) % (SIDE * SIDE),
    })
}

/// What one run measured, per measured frame.
struct Measured {
    /// Milliseconds the game thread spent handing the moves over: the
    /// engine's calls, and the renderer taking them (writing records).
    handed: Vec<f64>,
    /// Milliseconds of the frame: that plus preparing, recording and
    /// submitting, until the GPU finished it.
    frames: Vec<f64>,
    /// Bytes of batch data uploaded.
    bytes: Vec<f64>,
}

fn run(path: BatchPath, mode: Mode) -> Option<Measured> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        ..Default::default()
    })?;
    rig.renderer.batching.path = path;
    rig.keep_order = true;
    let mesh = rig.mesh(
        &MeshData::cube(0.3),
        literal!(MaterialDesc {
            color: Color::WHITE,
            ..Default::default()
        }),
    );
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 80.0;
    // Over the middle of the field, looking across it.
    let centre = vec3(SIDE as f32 * 0.5, 0.0, SIDE as f32 * 0.5);
    rig.ctx.scene3d.camera.far = 400.0;
    rig.ctx.scene3d.camera.position = centre + vec3(0.0, 40.0, 60.0);
    rig.ctx.scene3d.camera.look_at(centre);
    let mut transforms: Vec<Mat4> = (0..SIDE * SIDE).map(|i| at(i, 0)).collect();
    let batch = rig.batch(mesh, &transforms, Default::default());
    let mut out = Measured {
        handed: Vec::new(),
        frames: Vec::new(),
        bytes: Vec::new(),
    };
    let mut one = [Mat4::IDENTITY];
    let mut run = vec![Mat4::IDENTITY; MOVED];
    for k in 1..=WARM_UP + FRAMES {
        traffic::take();
        let start = Instant::now();
        match mode {
            Mode::Replace => {
                for i in moved(mode, k) {
                    transforms[i] = at(i, k);
                }
                // As a game does: the engine's batch, then the renderer's.
                assert!(rig.ctx.gfx.update_instance_batch(batch, &transforms));
                rig.upload(batch);
            }
            Mode::MoveRun => {
                let first = moved(mode, k).next().expect("moves");
                for (j, m) in run.iter_mut().enumerate() {
                    *m = at(first + j, k);
                }
                rig.ctx.gfx.set_instance_transforms(batch, first, &run);
            }
            Mode::MoveScattered => {
                for i in moved(mode, k) {
                    one[0] = at(i, k);
                    rig.ctx.gfx.set_instance_transforms(batch, i, &one);
                }
            }
        }
        // What the next frame does first, timed here.
        let (renderer, gpu, assets) = (&mut rig.renderer, &rig.gpu, &mut rig.ctx.gfx.assets3d);
        renderer.move_instances_gathered(&gpu.device, &gpu.queue, |send| assets.flush_instance_moves(send));
        let handed = start.elapsed().as_secs_f64() * 1e3;
        let bytes = traffic::take().static_batches;
        let cost = rig.frame();
        if k <= WARM_UP {
            continue;
        }
        out.handed.push(handed);
        out.frames.push(handed + cost.frame_ms);
        out.bytes.push(bytes as f64);
    }
    Some(out)
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

#[test]
#[ignore = "benchmark: run in release with --ignored --nocapture"]
fn instance_moves_benchmark() {
    println!(
        "{} instances, {MOVED} moved a frame, {FRAMES} frames after {WARM_UP} warm-up",
        SIDE * SIDE
    );
    println!(
        "| path | handed over by | KiB uploaded a frame | hand-over ms (p50 / p99) | frame ms (p50 / p95 / p99) |"
    );
    println!("|---|---|---|---|---|");
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        for mode in [Mode::Replace, Mode::MoveRun, Mode::MoveScattered] {
            let Some(m) = run(path, mode) else {
                return;
            };
            let name = match mode {
                Mode::Replace => "`update_instance_batch`",
                Mode::MoveRun => "`set_instance_transforms`, one run",
                Mode::MoveScattered => "`set_instance_transforms`, 1,000 scattered",
            };
            println!(
                "| {} | {name} | {:.0} | {:.3} / {:.3} | {:.2} / {:.2} / {:.2} |",
                if path == BatchPath::Gpu { "GPU" } else { "CPU" },
                percentile(&m.bytes, 0.5) / 1024.0,
                percentile(&m.handed, 0.5),
                percentile(&m.handed, 0.99),
                percentile(&m.frames, 0.5),
                percentile(&m.frames, 0.95),
                percentile(&m.frames, 0.99),
            );
        }
    }
}
