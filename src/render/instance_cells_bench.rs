//! Offscreen benchmark of instance cells: a world of instances streamed
//! around a flying camera, kept as cells (each added and freed on its own)
//! against one batch made again whenever a cell comes or goes, on the
//! GPU-driven and the CPU path. No window is opened. Run explicitly, in
//! release:
//! `cargo test --release --lib --features gpu-tests instance_cells_benchmark -- --ignored --nocapture`.
//! The results are in `crates/ponko_bench/INSTANCE_CELLS.md`.
use super::gpu3d::BatchPath;
use super::instance_cells_render_test::{add_cell, free_batch, free_cell, sync, whole_batch};
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::prelude::*;
use crate::render::{InstanceBatch, InstanceCell, InstanceLevel, MaterialDesc, MeshData};
use crate::streaming::CellStreamer;
use std::collections::BTreeMap;
use std::time::Instant;

const SIZE: (u32, u32) = (1280, 720);
/// Width of a streamed cell, in metres, and its instances.
const CELL: f32 = 32.0;
const PER_CELL: usize = 1024;
const LOAD: f32 = 160.0;
const KEEP: f32 = 200.0;
/// New cells a frame at most (the game's upload budget).
const PER_FRAME: usize = 2;
const WARM_UP: usize = 60;
const FRAMES: usize = 600;
/// Metres the camera flies a frame: a new row of cells every 16 frames.
const SPEED: f32 = 2.0;

/// A cell's instances: a jittered grid of cubes 1 m apart.
fn instances((x, z): (i32, i32)) -> Vec<Mat4> {
    let side = (PER_CELL as f32).sqrt() as usize;
    let step = CELL / side as f32;
    (0..PER_CELL)
        .map(|i| {
            let (u, v) = ((i % side) as f32, (i / side) as f32);
            let jitter = ((i as i32 * 31 + x * 7 + z * 13).rem_euclid(9) as f32 - 4.0) * 0.05;
            Mat4::from_translation(vec3(
                x as f32 * CELL + (u + 0.5) * step + jitter,
                0.2,
                z as f32 * CELL + (v + 0.5) * step - jitter,
            ))
        })
        .collect()
}

/// What one run measured.
struct Measured {
    /// Milliseconds the game thread spent adding and freeing (or making the
    /// batch again), per cell that came or went.
    per_cell: Vec<f64>,
    /// Milliseconds of each frame that changed cells: the streaming work
    /// plus drawing, until the GPU finished.
    changed: Vec<f64>,
    /// Milliseconds of every frame, the same.
    frames: Vec<f64>,
    cells: usize,
    /// Per measured frame: draw calls over every pass, and on the CPU path
    /// the cells with instances in the camera's view.
    draws: Vec<f64>,
    in_view: Vec<f64>,
}

fn run(path: BatchPath, as_cells: bool) -> Option<Measured> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        ..Default::default()
    })?;
    rig.renderer.batching.path = path;
    let mesh = rig.mesh(
        &MeshData::cube(0.3),
        literal!(MaterialDesc {
            color: Color::WHITE,
            ..Default::default()
        }),
    );
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 80.0;
    rig.ctx.scene3d.camera.far = LOAD + CELL;
    let batch = rig.ctx.gfx.create_instance_batch(mesh, &[], Default::default());
    let mut streamer = CellStreamer::new(CELL, LOAD, KEEP);
    let mut cells: BTreeMap<(i32, i32), InstanceCell> = BTreeMap::new();
    let mut whole: Option<InstanceBatch> = None;
    let mut out = Measured {
        per_cell: Vec::new(),
        changed: Vec::new(),
        frames: Vec::new(),
        cells: 0,
        draws: Vec::new(),
        in_view: Vec::new(),
    };
    for k in 0..WARM_UP + FRAMES {
        let at = vec3(k as f32 * SPEED, 6.0, 0.0);
        rig.ctx.scene3d.camera.position = at;
        rig.ctx.scene3d.camera.look_at(at + vec3(1.0, -0.25, -0.4));
        let start = Instant::now();
        streamer.update(at, PER_FRAME);
        let moved = streamer.to_load().len() + streamer.to_drop().len();
        for cell in streamer.to_drop() {
            let handle = cells.remove(cell).expect("loaded");
            if as_cells {
                free_cell(&mut rig, handle);
            }
        }
        for &cell in streamer.to_load() {
            let handle = if as_cells {
                add_cell(&mut rig, batch, &instances(cell), &[])
            } else {
                InstanceCell::NONE
            };
            cells.insert(cell, handle);
        }
        if !as_cells && moved > 0 {
            if let Some(old) = whole.take() {
                free_batch(&mut rig, old);
            }
            let all: Vec<Mat4> = cells.keys().flat_map(|&c| instances(c)).collect();
            whole = Some(whole_batch(&mut rig, mesh, &all, &[]));
        }
        let streaming = start.elapsed().as_secs_f64() * 1e3;
        let cost = rig.frame();
        if k < WARM_UP {
            continue;
        }
        let frame = streaming + cost.frame_ms;
        out.frames.push(frame);
        out.draws.push(f64::from(cost.changes.draws));
        if path == BatchPath::Cpu && as_cells {
            let in_view = rig
                .renderer
                .static_batches
                .iter()
                .flatten()
                .filter(|b| b.visible.first().is_some_and(|l| !l.is_empty()))
                .count();
            out.in_view.push(in_view as f64);
        }
        if moved > 0 {
            out.changed.push(frame);
            out.per_cell.push(streaming / moved as f64);
        }
        out.cells = out.cells.max(cells.len());
    }
    Some(out)
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

/// Width of a cell of the draw benchmark, in metres, and its instances
/// (a 4 x 4 grid).
const DRAW_CELL: f32 = 4.0;
const DRAW_PER_CELL: usize = 16;
const DRAW_WARM_UP: usize = 20;
const DRAW_FRAMES: usize = 120;

/// What one run of the draw benchmark measured.
struct Drawn {
    /// Cells with instances in the camera's view (counted on the CPU path).
    visible: Option<usize>,
    /// Per frame, over every pass and view: draw calls, bind groups set,
    /// vertex buffers set (the same every frame: the scene stands still).
    draws: u32,
    bind_groups: u32,
    vertex_buffers: u32,
    /// GPU-driven path: bytes of the pools' records buffers handed out
    /// (each block padded to its pool's alignment), and of the pools'
    /// buffers.
    records: u64,
    pool_bytes: u64,
    frames: Vec<f64>,
}

/// `cells` cells laid out `columns` wide, all in the camera's view (from
/// above), with sun shadows: each cell on its own (`separate`, as before
/// cells were drawn together) or drawn together.
fn draw_run(path: BatchPath, cells: usize, columns: usize, separate: bool) -> Option<Drawn> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        ..Default::default()
    })?;
    rig.renderer.batching.path = path;
    rig.renderer.batching.separate_cells = separate;
    let mesh = rig.mesh(
        &MeshData::cube(0.3),
        literal!(MaterialDesc {
            color: Color::WHITE,
            ..Default::default()
        }),
    );
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 120.0;
    let batch = rig.ctx.gfx.create_instance_batch(mesh, &[], Default::default());
    let rows = cells.div_ceil(columns);
    let side = (DRAW_PER_CELL as f32).sqrt() as usize;
    for c in 0..cells {
        let (x, z) = ((c % columns) as f32, (c / columns) as f32);
        let transforms: Vec<Mat4> = (0..DRAW_PER_CELL)
            .map(|i| {
                let (u, v) = ((i % side) as f32 + 0.5, (i / side) as f32 + 0.5);
                Mat4::from_translation(vec3(
                    (x + u / side as f32) * DRAW_CELL,
                    0.2,
                    (z + v / side as f32) * DRAW_CELL,
                ))
            })
            .collect();
        add_cell(&mut rig, batch, &transforms, &[]);
    }
    // From above, the whole field in the 16:9 view (60 degrees tall).
    let (width, depth) = (columns as f32 * DRAW_CELL, rows as f32 * DRAW_CELL);
    let centre = vec3(width * 0.5, 0.0, depth * 0.5);
    let height = (width * 0.5 / 1.0).max(depth * 0.5 / 0.577) * 1.15;
    let camera = &mut rig.ctx.scene3d.camera;
    camera.far = height * 3.0;
    camera.position = centre + vec3(0.0, height, 1.0);
    camera.look_at(centre);
    let mut out = Drawn {
        visible: None,
        draws: 0,
        bind_groups: 0,
        vertex_buffers: 0,
        records: 0,
        pool_bytes: 0,
        frames: Vec::new(),
    };
    for k in 0..DRAW_WARM_UP + DRAW_FRAMES {
        let cost = rig.frame();
        if k < DRAW_WARM_UP {
            continue;
        }
        out.frames.push(cost.frame_ms);
        (out.draws, out.bind_groups, out.vertex_buffers) = (
            cost.changes.draws,
            cost.changes.bind_groups,
            cost.changes.vertex_buffers,
        );
    }
    (out.records, out.pool_bytes) = rig.renderer.pool_records();
    if path == BatchPath::Cpu {
        let in_view = rig
            .renderer
            .static_batches
            .iter()
            .flatten()
            .filter(|b| b.visible.first().is_some_and(|l| !l.is_empty()));
        out.visible = Some(in_view.count());
    }
    Some(out)
}

/// Draw calls and frame times of 100 and 1,000 visible cells, each cell on
/// its own and drawn together, on both paths.
fn draw_table() {
    println!(
        "| path | visible cells | cells drawn | draws per frame | bind groups set | vertex buffers set | records KiB (pools KiB) | frame ms (p50 / p95 / p99 / max) |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        for (cells, columns) in [(100, 10), (1000, 40)] {
            for separate in [true, false] {
                let Some(m) = draw_run(path, cells, columns, separate) else {
                    return;
                };
                println!(
                    "| {path:?} | {} | {} | {} | {} | {} | {} | {:.2} / {:.2} / {:.2} / {:.2} |",
                    m.visible.map_or_else(|| cells.to_string(), |v| v.to_string()),
                    if separate {
                        "each on its own (before)"
                    } else {
                        "together (after)"
                    },
                    m.draws,
                    m.bind_groups,
                    m.vertex_buffers,
                    if path == BatchPath::Gpu {
                        format!("{:.1} ({})", m.records as f64 / 1024.0, m.pool_bytes / 1024)
                    } else {
                        "-".to_string()
                    },
                    percentile(&m.frames, 0.5),
                    percentile(&m.frames, 0.95),
                    percentile(&m.frames, 0.99),
                    percentile(&m.frames, 1.0),
                );
            }
        }
    }
}

/// The burst benchmark: `BURST_BATCHES` batches of three distance levels,
/// `BURST_CELLS` live cells of `BURST_PER_CELL` instances spread over them
/// (as a streamed world after a floating origin moved: every cell's
/// transforms change in one frame).
const BURST_BATCHES: usize = 4;
const BURST_CELLS: usize = 1000;
const BURST_PER_CELL: usize = 16;
const BURST_CELL: f32 = 8.0;
const BURST_ROUNDS: usize = 20;

/// Cell `c`'s instances, moved by `shift` (a 4 x 4 grid in its square).
fn burst_instances(c: usize, shift: f32) -> Vec<Mat4> {
    let (x, z) = ((c % 32) as f32, (c / 32) as f32);
    (0..BURST_PER_CELL)
        .map(|i| {
            let (u, v) = ((i % 4) as f32 + 0.5, (i / 4) as f32 + 0.5);
            Mat4::from_translation(vec3(
                (x + u / 4.0) * BURST_CELL + shift,
                0.2,
                (z + v / 4.0) * BURST_CELL,
            ))
        })
        .collect()
}

/// What the burst benchmark measured, in milliseconds of the game thread
/// (the calls on both sides, as `Graphics` makes them with its renderer).
struct Burst {
    /// One cell replaced, then one freed and added again, per call.
    replace_one: Vec<f64>,
    free_one: Vec<f64>,
    /// Every live cell replaced in one frame: the calls, and the frame after.
    replace_all: Vec<f64>,
    frame_after: Vec<f64>,
    /// The frame after that, with nothing changed.
    steady: Vec<f64>,
}

fn burst_run(path: BatchPath, in_place: bool) -> Option<Burst> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        ..Default::default()
    })?;
    rig.renderer.batching.path = path;
    rig.renderer.batching.never_in_place = !in_place;
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 150.0;
    let batches: Vec<InstanceBatch> = (0..BURST_BATCHES)
        .map(|b| {
            let levels: Vec<InstanceLevel> = [(0.3, 0.0, 40.0), (0.25, 40.0, 120.0), (0.2, 120.0, f32::INFINITY)]
                .into_iter()
                .map(|(size, min_distance, max_distance)| InstanceLevel {
                    mesh: rig.mesh(
                        &MeshData::cube(size),
                        literal!(MaterialDesc {
                            color: Color::rgb(0.3 + 0.15 * b as f32, 0.6, 0.4),
                            ..Default::default()
                        }),
                    ),
                    min_distance,
                    max_distance,
                    camera: true,
                    shadows: true,
                })
                .collect();
            let batch = rig
                .ctx
                .gfx
                .create_instance_batch_levels(&levels, &[], &[], Default::default());
            sync(&mut rig, batch.id);
            batch
        })
        .collect();
    let mut cells: Vec<InstanceCell> = (0..BURST_CELLS)
        .map(|c| add_cell(&mut rig, batches[c % BURST_BATCHES], &burst_instances(c, 0.0), &[]))
        .collect();
    let centre = vec3(16.0 * BURST_CELL, 0.0, 16.0 * BURST_CELL);
    let camera = &mut rig.ctx.scene3d.camera;
    camera.far = 400.0;
    camera.position = centre + vec3(-60.0, 40.0, -60.0);
    camera.look_at(centre);
    for _ in 0..DRAW_WARM_UP {
        rig.frame();
    }
    let mut out = Burst {
        replace_one: Vec::new(),
        free_one: Vec::new(),
        replace_all: Vec::new(),
        frame_after: Vec::new(),
        steady: Vec::new(),
    };
    let replace = |rig: &mut BatchRig, cell: InstanceCell, transforms: &[Mat4]| {
        assert!(rig.ctx.gfx.replace_instance_cell(cell, transforms, &[]));
        let row = rig.ctx.gfx.instance_cell_row(cell).expect("uploaded");
        sync(rig, row);
    };
    for round in 0..BURST_ROUNDS {
        let shift = (round + 1) as f32 * 0.5;
        // One cell: replaced, then freed and added again.
        let c = round * 37 % BURST_CELLS;
        let start = Instant::now();
        replace(&mut rig, cells[c], &burst_instances(c, shift));
        out.replace_one.push(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        free_cell(&mut rig, cells[c]);
        out.free_one.push(start.elapsed().as_secs_f64() * 1e3);
        cells[c] = add_cell(&mut rig, batches[c % BURST_BATCHES], &burst_instances(c, shift), &[]);
        rig.frame();
        // Every cell in one frame.
        let transforms: Vec<Vec<Mat4>> = (0..BURST_CELLS).map(|c| burst_instances(c, shift)).collect();
        let start = Instant::now();
        for (c, t) in transforms.iter().enumerate() {
            replace(&mut rig, cells[c], t);
        }
        out.replace_all.push(start.elapsed().as_secs_f64() * 1e3);
        out.frame_after.push(rig.frame().frame_ms);
        out.steady.push(rig.frame().frame_ms);
    }
    Some(out)
}

/// Replacing and freeing cells with about a thousand live: one call, and
/// every cell in one frame, on both paths.
fn burst_table() {
    println!(
        "| path | replaced | live cells | replace one ms (p50 / max) | free one ms (p50 / max) | replace all ms (p50 / max) | frame after ms (p50 / max) | steady frame ms (p50) |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    // The CPU path always makes a replaced cell anew.
    for (path, in_place) in [(BatchPath::Gpu, false), (BatchPath::Gpu, true), (BatchPath::Cpu, false)] {
        let Some(m) = burst_run(path, in_place) else {
            return;
        };
        let how = if in_place { "in place" } else { "made anew" };
        println!(
            "| {path:?} | {how} | {BURST_CELLS} | {:.3} / {:.3} | {:.3} / {:.3} | {:.2} / {:.2} | {:.2} / {:.2} | {:.2} |",
            percentile(&m.replace_one, 0.5),
            percentile(&m.replace_one, 1.0),
            percentile(&m.free_one, 0.5),
            percentile(&m.free_one, 1.0),
            percentile(&m.replace_all, 0.5),
            percentile(&m.replace_all, 1.0),
            percentile(&m.frame_after, 0.5),
            percentile(&m.frame_after, 1.0),
            percentile(&m.steady, 0.5),
        );
    }
}

/// A world origin shift with `SHIFT_CELLS` live cells: every row moved by
/// one `Graphics::shift_origin`, as before (each row written again from
/// the engine's moved copy) and now (GPU-driven rows moved where they are).
const SHIFT_CELLS: usize = 4096;
const SHIFT_ROUNDS: usize = 20;

/// Cell `c`'s instances (a 4 x 4 grid in its square, 64 cells a row).
fn shift_instances(c: usize) -> Vec<Mat4> {
    let (x, z) = ((c % 64) as f32, (c / 64) as f32);
    (0..BURST_PER_CELL)
        .map(|i| {
            let (u, v) = ((i % 4) as f32 + 0.5, (i / 4) as f32 + 0.5);
            Mat4::from_translation(vec3((x + u / 4.0) * BURST_CELL, 0.2, (z + v / 4.0) * BURST_CELL))
        })
        .collect()
}

/// What the shift benchmark measured: milliseconds of the game thread for
/// the shift's calls, bytes of instance records uploaded, and the frame
/// after it and the one after that (until the GPU finished).
struct Shifted {
    call: Vec<f64>,
    bytes: Vec<f64>,
    frame_after: Vec<f64>,
    steady: Vec<f64>,
}

fn shift_run(path: BatchPath, on_gpu: bool) -> Option<Shifted> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        ..Default::default()
    })?;
    rig.renderer.batching.path = path;
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = 150.0;
    let batches: Vec<InstanceBatch> = (0..BURST_BATCHES)
        .map(|b| {
            let mesh = rig.mesh(
                &MeshData::cube(0.3),
                literal!(MaterialDesc {
                    color: Color::rgb(0.3 + 0.15 * b as f32, 0.6, 0.4),
                    ..Default::default()
                }),
            );
            let batch = rig.ctx.gfx.create_instance_batch(mesh, &[], Default::default());
            sync(&mut rig, batch.id);
            batch
        })
        .collect();
    for c in 0..SHIFT_CELLS {
        add_cell(&mut rig, batches[c % BURST_BATCHES], &shift_instances(c), &[]);
    }
    let centre = vec3(32.0 * BURST_CELL, 0.0, 32.0 * BURST_CELL);
    let camera = &mut rig.ctx.scene3d.camera;
    camera.far = 400.0;
    camera.position = centre + vec3(-60.0, 40.0, -60.0);
    camera.look_at(centre);
    for _ in 0..DRAW_WARM_UP {
        rig.frame();
    }
    let rows = rig.ctx.gfx.assets3d.instance_batches.len() as u32;
    let mut out = Shifted {
        call: Vec::new(),
        bytes: Vec::new(),
        frame_after: Vec::new(),
        steady: Vec::new(),
    };
    for round in 0..SHIFT_ROUNDS {
        // Back and forth, so the camera keeps its view of the field.
        let delta = if round % 2 == 0 {
            vec3(1024.0, 0.0, -512.0)
        } else {
            vec3(-1024.0, 0.0, 512.0)
        };
        let _ = crate::render::traffic::take();
        let start = Instant::now();
        rig.ctx.gfx.shift_origin(delta);
        if on_gpu {
            rig.renderer.shift_origin(
                &rig.gpu.device,
                &rig.gpu.queue,
                delta,
                &rig.ctx.gfx.assets3d.instance_batches,
            );
        } else {
            for row in 0..rows {
                sync(&mut rig, row);
            }
        }
        out.call.push(start.elapsed().as_secs_f64() * 1e3);
        out.bytes.push(crate::render::traffic::take().static_batches as f64);
        rig.ctx.scene3d.camera.position -= delta;
        out.frame_after.push(rig.frame().frame_ms);
        out.steady.push(rig.frame().frame_ms);
    }
    Some(out)
}

/// A world origin shift with thousands of live cells, before and after
/// GPU-driven rows were moved on the GPU.
fn shift_table() {
    println!(
        "| path | shift | live cells | instances | shift ms (p50 / max) | records uploaded (p50) | frame after ms (p50 / max) | steady frame ms (p50) |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for (path, on_gpu) in [(BatchPath::Gpu, false), (BatchPath::Gpu, true), (BatchPath::Cpu, true)] {
        let Some(m) = shift_run(path, on_gpu) else {
            return;
        };
        let how = if on_gpu {
            "moved by the renderer"
        } else {
            "every row written again"
        };
        println!(
            "| {path:?} | {how} | {SHIFT_CELLS} | {} | {:.2} / {:.2} | {:.0} KiB | {:.2} / {:.2} | {:.2} |",
            SHIFT_CELLS * BURST_PER_CELL,
            percentile(&m.call, 0.5),
            percentile(&m.call, 1.0),
            percentile(&m.bytes, 0.5) / 1024.0,
            percentile(&m.frame_after, 0.5),
            percentile(&m.frame_after, 1.0),
            percentile(&m.steady, 0.5),
        );
    }
}

/// `PONKO_CELLS_BENCH=draws` runs only the draw table, `stream` only the
/// streaming one, `burst` only the burst one, `shift` only the origin
/// shift one; unset, all four.
#[test]
#[ignore = "benchmark: run explicitly in release"]
fn instance_cells_benchmark() {
    let only = std::env::var("PONKO_CELLS_BENCH").unwrap_or_default();
    if only.is_empty() || only == "shift" {
        shift_table();
    }
    if only == "shift" {
        return;
    }
    if only.is_empty() || only == "burst" {
        burst_table();
    }
    if only == "burst" {
        return;
    }
    if only != "stream" {
        draw_table();
    }
    if only == "draws" {
        return;
    }
    println!(
        "| path | streamed as | live cells | upload ms per cell (p50 / p95 / max) | frame ms (p50 / p95 / p99 / max) | frames that changed cells, ms (p50 / p99) | draws per frame (p50 / max) | cells in the camera's view (p50) |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for path in [BatchPath::Gpu, BatchPath::Cpu] {
        for as_cells in [true, false] {
            // `None` only without a GPU, which the rig reports.
            let Some(m) = run(path, as_cells) else {
                return;
            };
            println!(
                "| {path:?} | {} | {} | {:.3} / {:.3} / {:.3} | {:.2} / {:.2} / {:.2} / {:.2} | {:.2} / {:.2} | {} / {} | {} |",
                if as_cells { "cells" } else { "one batch, made again" },
                m.cells,
                percentile(&m.per_cell, 0.5),
                percentile(&m.per_cell, 0.95),
                percentile(&m.per_cell, 1.0),
                percentile(&m.frames, 0.5),
                percentile(&m.frames, 0.95),
                percentile(&m.frames, 0.99),
                percentile(&m.frames, 1.0),
                percentile(&m.changed, 0.5),
                percentile(&m.changed, 0.99),
                percentile(&m.draws, 0.5),
                percentile(&m.draws, 1.0),
                if m.in_view.is_empty() {
                    "-".to_string()
                } else {
                    percentile(&m.in_view, 0.5).to_string()
                },
            );
        }
    }
}
