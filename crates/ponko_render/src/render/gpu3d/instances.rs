//! Static instance batches: persistent instance records, culled per view
//! and distance level, drawn with as few commands as the device allows.
//!
//! A batch takes one of two paths, chosen when it is made
//! ([`Renderer3D::set_instance_batch`]):
//!
//! - **GPU-driven** (devices with compute culling, batches the measured
//!   crossover or the game's [`BatchCulling`] sends here: one level, at
//!   least [`GPU_BATCH_MIN`] instances, or [`GPU_BATCH_TRIANGLES`]
//!   triangles over all instances, and no see-through material): the batch's records and
//!   cells live in a [`Pool`] shared by all such batches, and each of its
//!   views (a batch level seen by a camera or a shadow view) has a visible
//!   list in one of the pool's [`Page`]s. Every frame a four-stage compute
//!   sequence per page culls all its views (a table of *jobs* says which), writing
//!   each job's visible instance indices and the instance counts of its
//!   indirect draw arguments. A level is then drawn with one indirect draw
//!   per material, whatever is visible. A pool gets another page when its
//!   views outgrow one buffer, so a view always has a place.
//! - **CPU** (WebGL2 and other devices without compute culling, small
//!   batches, and batches that exceed a device limit): the batch's cells are
//!   culled on the CPU and the instances drawn straight from a vertex
//!   buffer, one draw per run of neighbouring visible instances (instance
//!   cells' runs of their shared buffer join across cells). Distances
//!   are tested per instance where a cell straddles a band's edge, so both
//!   paths draw the same instances but for those outside the view or hidden
//!   behind others, which leave no pixels.
//!
//! Every device limit a batch can hit is checked before the GPU is asked:
//! a batch or a view that doesn't fit falls back or is skipped, and says so
//! once (`traffic::too_big`), instead of failing wgpu's validation.

use super::*;
use crate::render::{BatchCulling, InstanceBatchStats, InstanceLevel};
use crate::three::gi::GI_BATCH_FACES;
use crate::three::instances::{Batch, BatchFacing, Cell, Moved};

use crate::render::capabilities::{GPU_BATCH_MIN, GPU_BATCH_TRIANGLES};

mod blend_order;
mod paths;
mod shift;
use blend_order::BlendOrder;

/// Bytes of an instance's record in a pool (six vec4s) and of a cell's.
const RECORD: u64 = 96;
const CELL: u64 = 32;
/// Bytes of the record of an instance of a batch with custom values: its
/// value is a seventh vec4. Only such batches' records are this wide.
const CUSTOM_RECORD: u64 = 112;
/// Bytes of an instance's custom value on the CPU path: in a vertex buffer
/// of its own next to the instances'.
const CUSTOM: u64 = 16;

/// Bytes of one of `batch`'s records in a pool.
fn record_bytes(custom: bool) -> u64 {
    if custom { CUSTOM_RECORD } else { RECORD }
}
/// Bytes a record of a path batch (`travels`) takes besides: the last
/// frame's transform, three vec4s after any custom value (see `paths.wgsl`).
const PAST: u64 = 48;
/// Bytes of a record of a batch with or without custom values, and with or
/// without the last frame's transform (a path batch).
fn record_bytes_of(custom: bool, travels: bool) -> u64 {
    record_bytes(custom) + if travels { PAST } else { 0 }
}
/// Bytes of an instance on the CPU path's vertex buffer.
const VERTEX: u64 = size_of::<Instance3D>() as u64;
/// Bytes of one indirect draw's arguments.
const ARGS: u64 = 20;
/// A job's flag (see `instances.wgsl`): the view is an instance cell's in
/// a cell pool, so its list holds indices into the whole records buffer,
/// and its parts' draw arguments are the flags' upper 24 bits (its group's
/// columns, or 1 for a cell drawn on its own) draws apart.
const GROUPED: u32 = 16;
/// A job's flags for a batch of which some instances mirror the mesh: its
/// view lists only those that do, or only those that don't.
const ONLY_MIRRORED: u32 = 32;
const ONLY_PLAIN: u32 = 64;
/// Words of a job in a page's table, and floats of a view in the frame's.
const JOB: usize = 12;
const VIEW: usize = 28;
/// The first buffer of each kind a pool makes holds this much (it doubles).
const FIRST_BYTES: u64 = 64 << 10;
/// Keep empty buffers across short streaming gaps, then return their memory.
const EMPTY_FRAMES: u8 = 8;

/// Buffer identities survive replacement of the arena, page or pool slot.
fn next_generation() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What a batch level is drawn in order of (see `order_batches`): its
/// first part's shader, sidedness and material.
type DrawKey = (u32, u32, u32);

/// Which path the batches made from now on take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub enum BatchPath {
    /// The renderer picks: the GPU-driven path where the device has it and
    /// the batch is large enough to gain from it.
    #[default]
    Auto,
    /// CPU cell culling and direct draws, also where compute culling exists.
    #[cfg_attr(not(test), allow(dead_code))]
    Cpu,
    /// Compute culling and indirect draws wherever the device can, also
    /// for small batches.
    #[cfg_attr(not(test), allow(dead_code))]
    Gpu,
}

/// Why a batch is on the path it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum Route {
    /// Culled by the compute pass, drawn indirectly.
    Gpu,
    /// On the CPU: under the crossover (fewer than [`GPU_BATCH_MIN`]
    /// instances, a see-through material or several levels), or forced.
    CpuSmall,
    /// On the CPU: the device has no compute culling.
    CpuNoCompute,
    /// On the CPU: its records are more than one storage binding holds.
    CpuOverLimit,
    /// Not drawn: its instances are more than a buffer holds.
    Dropped,
}

/// A call into wgpu from the batch drawing code. In test builds, what the
/// call allocates is wgpu's, not the batch code's: a test asserts that the
/// batch code itself allocates nothing while a frame is recorded.
macro_rules! gpu {
    ($call:expr) => {{
        #[cfg(any(test, feature = "test-support"))]
        let _wgpu = crate::three::test_alloc::unmarked();
        $call
    }};
}

/// One view's frustum and eye, for this frame's culling of every batch.
#[derive(Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct SlotView {
    #[doc(hidden)]
    pub planes: [glam::Vec4; 6],
    #[doc(hidden)]
    pub eye: Vec3,
    /// An icon draws a world of its own, without the game's batches or crowds.
    #[doc(hidden)]
    pub isolated: bool,
    /// A target camera's culling box `(min, max)`: batches, cells and
    /// crowds that don't touch it aren't drawn in this view.
    #[doc(hidden)]
    pub cull_box: Option<(Vec3, Vec3)>,
}

impl SlotView {
    /// Whether the box from `min` to `max` touches the view's culling box
    /// (true without one).
    pub(super) fn in_cull_box(&self, min: Vec3, max: Vec3) -> bool {
        self.cull_box
            .is_none_or(|(lo, hi)| min.cmple(hi).all() && max.cmpge(lo).all())
    }
}

/// How many changed batch boxes wait for the next frame's shadow plan
/// before they are joined into one (see `Renderer3D::set_instance_batch`).
const MAX_SHADOW_BOXES: usize = 4096;

/// What `prepare_static`'s whole-row test reads of one batch row, worked out
/// when the row is set rather than every frame: its box and bounding
/// sphere, how far its camera and shadow levels reach, and its flags. Kept
/// in one dense array, so testing thousands of rows against every view
/// reads a few cache lines a row instead of each row's scattered state.
#[derive(Clone, Copy, Default)]
struct HotRow {
    min: Vec3,
    max: Vec3,
    center: Vec3,
    radius: f32,
    /// The farthest band of the camera's (0) and the shadows' (1) levels.
    reach: [f32; 2],
    /// Whether any level draws for the camera (bit 0) and the shadows (bit 1).
    kinds: u8,
    live: bool,
    dropped: bool,
    compute: bool,
    casts: bool,
    /// Whether global illumination's probes see it.
    in_probes: bool,
}

impl HotRow {
    fn of(batch: &StaticBatch, shadowless: &[u32]) -> Self {
        let mut reach = [0.0f32; 2];
        let mut kinds = 0u8;
        for l in &batch.levels {
            // Ascending (see `Frame3D::static_shadowless`).
            let shadows = l.shadows && shadowless.binary_search(&l.mesh.slot()).is_err();
            for (kind, on) in [l.camera, shadows].into_iter().enumerate() {
                if on {
                    kinds |= 1 << kind;
                    reach[kind] = reach[kind].max(l.max_distance);
                }
            }
        }
        if batch.legacy_distance {
            reach = [batch.options.max_distance; 2];
        }
        Self {
            min: batch.min,
            max: batch.max,
            center: (batch.min + batch.max) * 0.5,
            radius: (batch.max - batch.min).length() * 0.5,
            reach,
            kinds,
            // A row without instances (a cell group's parent batch, an
            // emptied batch) draws nothing in any view.
            live: batch.count > 0,
            dropped: batch.route == Route::Dropped,
            compute: batch.compute,
            casts: batch.casts(),
            in_probes: batch.options.bounced_light,
        }
    }
}

/// The renderer's batch settings and per-frame scratch (kept between
/// frames, so a steady frame allocates nothing).
#[derive(Default)]
#[doc(hidden)]
pub struct Batching {
    /// The path batches made from now on take (tests and benchmarks force one).
    pub path: BatchPath,
    /// This frame's views, by slot (crowds cull against them too).
    #[doc(hidden)]
    pub slots: Vec<SlotView>,
    /// Every live batch level as (key, mesh, batch, level), sorted (see
    /// `order_batches`): levels of one pipeline, material and mesh are
    /// drawn together, so they share what is bound.
    order: Vec<(DrawKey, u32, u32, u32)>,
    /// This frame's draws, by view slot: the (batch, level) pairs of
    /// `order` that draw anything in the view (see `list_static_draws`).
    draw_lists: Vec<Vec<(u32, u32)>>,
    /// Scratch for `prepare_static`: which views draw each level of a batch.
    level_kinds: Vec<u8>,
    /// Whether `order` must be made again (a batch was set or a material
    /// changed since).
    pub(super) order_stale: bool,
    /// What the per-frame view test reads of each batch row, by row, packed
    /// apart from the rows (see `HotRow`): most rows of a large streamed
    /// population are in no view, and the frame then never touches them.
    hot: Vec<HotRow>,
    /// Whether every row of `hot` must be worked out again (a material
    /// changed, or which meshes cast shadows), and the rows set since.
    pub(super) hot_stale: bool,
    hot_rows: Vec<u32>,
    /// The batches set since a frame last took them (see `shaders/ahead.rs`).
    pub(super) noted: Vec<u32>,
    /// By row: whether last frame's views drew it (or might have: a row
    /// set since). A row that no view sees this frame and none saw last
    /// frame has nothing to clear and is skipped whole.
    touched: Vec<bool>,
    /// Scratch for `prepare_static`: the view slots a row is in.
    passing: Vec<u32>,
    /// The boxes (before and after) of the casting batches set since the
    /// shadow views were last planned: the views they reach are drawn
    /// again, tested once per frame (see `flush_batch_shadows`), not once
    /// per change.
    pub(super) shadow_boxes: Vec<(Vec3, Vec3)>,
    /// Scratch for `order_batches`: each drawn mesh's key, slot and place,
    /// and by mesh slot, its index there.
    order_meshes: Vec<(DrawKey, u32, u32)>,
    order_rank: Vec<u32>,
    /// The limits already reported (see `report`), so each is said once.
    reported: u32,
    /// Views not drawn this frame because of a device limit.
    skipped: u32,
    /// Whether a dispatch had more cells or jobs than the device takes.
    clamped: bool,
    /// The batches already reported as over a limit, by id: an update of
    /// such a batch doesn't say it again.
    said: Vec<u32>,
    /// The culling dispatches of the last prepared frame.
    dispatches: u32,
    /// The jobs (batch, view and level) culled in the last prepared frame.
    jobs: u32,
    /// Whether the compute pass tests the camera's jobs against the depth grid.
    occlusion: bool,
    /// Whether the frame had more views than its buffer takes.
    capped: bool,
    /// How often a CPU-path list was built since the renderer was made
    /// (tests watch it: a view at rest builds none).
    built: u32,
    /// Scratch for lists cut down once culled (see `keep_probe_visible`
    /// and `keep_facing`).
    probe_runs: Vec<(u32, u32)>,
    /// While batches keep `origin_radii` (global illumination is on, or
    /// was until a moment ago): the frames since it was last on.
    probe_radii: Option<u32>,
    /// Tests and benchmarks: GPU-culled probe face views without the size
    /// cut, as before it, to compare.
    #[cfg(any(test, feature = "test-support"))]
    pub no_probe_cut: bool,
    /// Tests and benchmarks: the probes' views test every instance of the
    /// cells they see, without leaving out whole cells too far from them
    /// first (see `far_from_probes`), as before that, to compare.
    #[cfg(any(test, feature = "test-support"))]
    pub no_far_cells: bool,
    /// Cells of CPU-culled batches the probes' views left out whole as too
    /// far from their probe in the last prepared frame (tests).
    #[doc(hidden)]
    pub far_cells: u32,
    /// The instance vertices of every instance cell on the CPU path, one
    /// range each (made with the first such cell).
    cell_vertices: Option<CellVertices>,
    /// This frame's draws of the CPU path's cells (see `join_cell_runs`):
    /// per view slot, mesh and level, the visible runs of every cell there,
    /// as instances of the shared vertex buffer, joined where one cell's
    /// run ends where another's starts. Sorted by (slot, leader, level).
    joined: Vec<JoinedCells>,
    joined_runs: Vec<(u32, u32)>,
    /// Scratch: the CPU path's cells' batch levels as (mesh, mirrored,
    /// level, batch).
    join_keys: Vec<(u32, bool, u32, u32)>,
    /// Tests and benchmarks: each instance cell on its own, as before cells
    /// were drawn together (a vertex buffer of its own on the CPU path,
    /// its own bind group and draws on the GPU-driven path, its block of
    /// records in the batches' pools), to compare. Set before the first
    /// batch is made.
    #[cfg(any(test, feature = "test-support"))]
    pub separate_cells: bool,
    /// Tests: GPU-driven cells in their own pools but each drawn on its
    /// own, as on a device without `Features::INDIRECT_FIRST_INSTANCE`.
    /// Set before the first batch is made.
    #[cfg(any(test, feature = "test-support"))]
    pub ungrouped_cells: bool,
    /// Tests and benchmarks: how many replacements were written in place
    /// (see `replace_in_place`) since the batching began.
    #[cfg(any(test, feature = "test-support"))]
    pub replaced_in_place: u32,
    /// Benchmarks: make every replaced batch anew, as before in-place
    /// replacement, to compare.
    #[cfg(any(test, feature = "test-support"))]
    pub never_in_place: bool,
    /// The records `write_instance_records` writes to a pool (kept, so
    /// changing an instance every frame allocates nothing).
    record_scratch: Vec<[f32; 4]>,
    /// Tests: the (first instance, count) runs `write_instance_records`
    /// wrote since the batching began, by batch row.
    #[cfg(any(test, feature = "test-support"))]
    pub written_records: Vec<(u32, u32, u32)>,
}

/// The CPU path's cells of one mesh and level in one view, drawn together
/// by the first one's draw (the leader, the lowest batch row with
/// instances in the view): `runs` of `Batching::joined_runs`.
struct JoinedCells {
    slot: u32,
    leader: u32,
    level: u32,
    runs: (u32, u32),
}

/// One vertex buffer the CPU path's instance cells take ranges of: a cell
/// streamed in takes a range a freed one left, instead of a buffer of its
/// own, and consecutive cells' draws bind it once.
struct CellVertices {
    arena: Arena,
    /// Live ranges, and the frames it has had none (it is dropped after
    /// [`EMPTY_FRAMES`]).
    cells: u32,
    idle: u8,
}

impl Batching {
    /// A range of the cells' vertex buffer holding `vertices`: (start,
    /// bytes). `None` when it can't grow that far (the cell then takes a
    /// buffer of its own).
    fn cell_vertices(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, vertices: &[u8]) -> Option<(u64, u64)> {
        #[cfg(any(test, feature = "test-support"))]
        if self.separate_cells {
            return None;
        }
        let bytes = vertices.len() as u64;
        let shared = self.cell_vertices.get_or_insert_with(|| CellVertices {
            arena: Arena::new(
                device,
                "instance cell vertices",
                wgpu::BufferUsages::VERTEX,
                VERTEX,
                0,
                bytes,
            ),
            cells: 0,
            idle: 0,
        });
        let at = shared.arena.alloc(device, queue, bytes)?;
        queue
            .uploading(Upload::StaticBatches)
            .write_buffer(&shared.arena.buffer, at, vertices);
        shared.cells += 1;
        shared.idle = 0;
        Some((at, bytes))
    }

    /// Joins the visible runs of the CPU path's cells (their ranges of the
    /// shared vertex buffer) for every view slot, mesh and level: a run that
    /// ends where another cell's starts makes one draw with it. Cells are
    /// still culled one by one, into their own lists; this only joins what
    /// is left. Called once a frame, after every list is built.
    fn join_cell_runs(&mut self, batches: &[Option<StaticBatch>], slots: usize) {
        self.joined.clear();
        self.joined_runs.clear();
        if self.cell_vertices.is_none() {
            return;
        }
        let keys = &mut self.join_keys;
        keys.clear();
        for &(_, mesh, b, level) in &self.order {
            if let Some(batch) = batches[b as usize].as_ref().filter(|b| b.shared_vertices.is_some()) {
                keys.push((mesh, batch.level_facing(level as usize).0, level, b));
            }
        }
        keys.sort_unstable();
        let runs = &mut self.joined_runs;
        for slot in 0..slots {
            for same in keys.chunk_by(|a, b| (a.0, a.1, a.2) == (b.0, b.1, b.2)) {
                let start = runs.len();
                let mut leader = None;
                for &(_, _, level, b) in same {
                    let Some(batch) = batches[b as usize].as_ref() else {
                        continue;
                    };
                    let Some((at, _)) = batch.shared_vertices else { continue };
                    let base = (at / VERTEX) as u32;
                    let Some(list) = batch.visible.get(slot * batch.levels.len() + level as usize) else {
                        continue;
                    };
                    if !list.is_empty() {
                        leader.get_or_insert(b);
                        runs.extend(list.iter().map(|&(s, c)| (base + s, c)));
                    }
                }
                let Some(leader) = leader else { continue };
                // Ranges of different cells never overlap: sorted, a run
                // either follows the one before it or leaves a gap.
                runs[start..].sort_unstable_by_key(|r| r.0);
                let mut last = start;
                for i in start + 1..runs.len() {
                    if runs[last].0 + runs[last].1 == runs[i].0 {
                        runs[last].1 += runs[i].1;
                    } else {
                        last += 1;
                        runs[last] = runs[i];
                    }
                }
                runs.truncate(last + 1);
                self.joined.push(JoinedCells {
                    slot: slot as u32,
                    leader,
                    level: same[0].2,
                    runs: (start as u32, runs.len() as u32),
                });
            }
        }
        self.joined.sort_unstable_by_key(|j| (j.slot, j.leader, j.level));
    }

    /// The joined runs batch row `b` (a cell on the CPU path) draws for
    /// `level` in view `slot`; `None` when another cell's draw draws its.
    fn joined_runs(&self, slot: usize, b: usize, level: usize) -> Option<&[(u32, u32)]> {
        let key = (slot as u32, b as u32, level as u32);
        let i = self
            .joined
            .binary_search_by_key(&key, |j| (j.slot, j.leader, j.level))
            .ok()?;
        let (start, end) = self.joined[i].runs;
        Some(&self.joined_runs[start as usize..end as usize])
    }

    fn release_cell_vertices(&mut self, at: u64, bytes: u64) {
        if let Some(shared) = &mut self.cell_vertices {
            shared.arena.release(at, bytes);
            shared.cells -= 1;
        }
    }

    /// Drops the cells' vertex buffer once no cell used it for a while.
    fn retire_cell_vertices(&mut self) {
        if let Some(shared) = &mut self.cell_vertices
            && shared.cells == 0
        {
            shared.idle += 1;
            if shared.idle >= EMPTY_FRAMES {
                self.cell_vertices = None;
            }
        }
    }

    /// Counts the cells' vertex buffer as instance batches (see `memory.rs`).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        if let Some(shared) = &self.cell_vertices {
            t.buffer(
                crate::render::memory::MemoryClass::InstanceBatches,
                "instance cell vertices",
                &shared.arena.buffer,
            );
        }
    }
}

/// Global illumination off for this many prepared frames in a row counts
/// as off for good: batches of distance levels drop the radii its probes'
/// views cut by (see `Renderer3D::keep_probe_radii`). A game turning it
/// off for a moment (a menu, a cut) doesn't build them again after.
const PROBE_RADII_FRAMES: u32 = 120;

/// What `Batching::reported` flags.
const SKIPPED_VIEW: u32 = 1;
const GRID_TOO_BIG: u32 = 2;
const TOO_MANY_GROUPS: u32 = 4;
const TOO_MANY_VIEWS: u32 = 8;

/// Views the frame's buffer always has room for, whatever the occlusion
/// grid would like: the grid gives way first (batches then go without
/// occlusion culling, which only draws more).
const MIN_VIEWS: usize = 64;

/// The room in the frame's buffer, of the `most` floats one storage
/// binding takes: the floats before the views (the header and the
/// occlusion grid's depths, `grid` if they fit) and the most views after.
fn frame_room(most: u64, grid: u64) -> (u64, usize) {
    let grid = grid.min(most.saturating_sub((MIN_VIEWS * VIEW) as u64)).max(24);
    let views = most.saturating_sub(grid) / VIEW as u64;
    (grid, usize::try_from(views).unwrap_or(usize::MAX))
}

/// A buffer that hands out ranges, grows by doubling up to the device's
/// limit (keeping its contents), and takes ranges back.
struct Arena {
    buffer: wgpu::Buffer,
    label: &'static str,
    usage: wgpu::BufferUsages,
    capacity: u64,
    /// The most bytes it may grow to: a multiple of `align`.
    most: u64,
    /// Every range starts at a multiple of this and is a multiple long.
    align: u64,
    /// Everything at and after this is free.
    end: u64,
    /// Freed ranges below `end` as (start, bytes), sorted, never touching.
    free: Vec<(u64, u64)>,
    /// Bumped whenever `buffer` is replaced: bind groups made with an
    /// older one are stale.
    generation: u32,
}

impl Arena {
    /// `reserved`: bytes at the start that are never handed out.
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        align: u64,
        reserved: u64,
        first: u64,
    ) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let most = traffic::most_bytes(device, usage) as u64 / align * align;
        let end = reserved.div_ceil(align) * align;
        let capacity = FIRST_BYTES.max((end + first).next_power_of_two()).min(most).max(align);
        Self {
            buffer: Self::make(device, label, usage, capacity),
            label,
            usage,
            capacity,
            most,
            align,
            end,
            free: Vec::new(),
            generation: next_generation(),
        }
    }

    fn make(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, size: u64) -> wgpu::Buffer {
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    fn rounded(&self, bytes: u64) -> u64 {
        bytes.max(1).div_ceil(self.align) * self.align
    }

    /// A range of `bytes`, or `None` when the device's limit is reached.
    fn alloc(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: u64) -> Option<u64> {
        let size = self.rounded(bytes);
        if let Some(i) = self.free.iter().position(|&(_, s)| s >= size) {
            let (at, s) = self.free[i];
            if s == size {
                self.free.remove(i);
            } else {
                self.free[i] = (at + size, s - size);
            }
            return Some(at);
        }
        let at = self.end;
        let needed = at.checked_add(size)?;
        if needed > self.most {
            return None;
        }
        if needed > self.capacity {
            let capacity = needed.next_power_of_two().min(self.most);
            let bigger = Self::make(device, self.label, self.usage, capacity);
            if self.end > 0 {
                // Writes made to the old buffer land before this copy.
                traffic::submit_copy(device, queue, None, |encoder| {
                    encoder.copy_buffer_to_buffer(&self.buffer, 0, &bigger, 0, Some(self.end));
                });
            }
            self.buffer = bigger;
            self.capacity = capacity;
            self.generation = next_generation();
            traffic::reallocated();
        }
        self.end = needed;
        Some(at)
    }

    /// Takes the range `alloc(bytes)` returned as `at` back.
    fn release(&mut self, at: u64, bytes: u64) {
        let size = self.rounded(bytes);
        let i = self.free.partition_point(|&(start, _)| start < at);
        self.free.insert(i, (at, size));
        if i + 1 < self.free.len() && self.free[i].0 + self.free[i].1 == self.free[i + 1].0 {
            self.free[i].1 += self.free[i + 1].1;
            self.free.remove(i + 1);
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == self.free[i].0 {
            self.free[i - 1].1 += self.free[i].1;
            self.free.remove(i);
        }
        if let Some(&(start, s)) = self.free.last()
            && start + s == self.end
        {
            self.end = start;
            self.free.pop();
        }
    }
}

/// The records and cells of a group of GPU-driven batches, and the pages
/// their views' lists are in.
struct Pool {
    records: Arena,
    /// A pool of instance cells: blocks start on a record, not on a
    /// binding offset, and every view reads the whole records buffer (see
    /// `Culling::pool_align`).
    cells: bool,
    /// A pool of instance cells with custom values: their records are
    /// [`CUSTOM_RECORD`] bytes, and their blocks start on one.
    custom: bool,
    pages: Vec<Page>,
    /// Live batches in the pool.
    batches: u32,
    /// Whether it ever held a batch: an emptied pool gives its memory back.
    used: bool,
    idle: u8,
}

/// Bytes at the start of a page's visibility buffer kept for its root.
const ROOT: u64 = 32;

/// Visible lists and indirect draw arguments of batch views that one
/// dispatch culls together. A pool's views fill its pages one after
/// another: a view that doesn't fit the pages there are gets a new one.
struct Page {
    /// The root, this frame's jobs, and the views' visible lists.
    visibility: Arena,
    args: Arena,
    /// The culling pass's bind group, and the generations of the four
    /// buffers it was made with (records, visibility, arguments, frame).
    bind: Option<(wgpu::BindGroup, [u32; 4])>,
    /// The bind group every cell group of the page draws through (the
    /// pool's whole records buffer and this page's whole visibility
    /// buffer), and the generations (records, visibility) it was made with:
    /// one for the page, so its groups' draws needn't bind it again.
    group_read: Option<(wgpu::BindGroup, [u32; 2])>,
    /// This frame's jobs.
    table: Vec<u32>,
    /// Where the jobs are in `visibility`: (start, bytes). It always has
    /// room for a job per view of the page, so a frame never has to find
    /// room for it.
    table_at: (u64, u64),
    /// What the root and the jobs hold on the GPU, and the visibility
    /// generation and table start they were written to.
    root_mirror: Mirror,
    table_mirror: Mirror,
    mirrored: (u32, u64),
    /// This frame's jobs and the workgroups they take together.
    jobs: u32,
    groups: u32,
    scans: u32,
    /// The views that have their lists here.
    views: u32,
    /// Whether it ever held a view: an emptied page gives its memory back.
    used: bool,
    idle: u8,
}

impl Page {
    fn new(device: &wgpu::Device, align: u64, first: u64) -> Self {
        let storage = wgpu::BufferUsages::STORAGE;
        Self {
            visibility: Arena::new(device, "static batch visibility", storage, align, ROOT, first),
            args: Arena::new(
                device,
                "static batch indirect arguments",
                storage | wgpu::BufferUsages::INDIRECT,
                4,
                0,
                0,
            ),
            bind: None,
            group_read: None,
            table: Vec::new(),
            table_at: (0, 0),
            root_mirror: Mirror::default(),
            table_mirror: Mirror::default(),
            mirrored: (0, 0),
            jobs: 0,
            groups: 0,
            scans: 0,
            views: 0,
            used: false,
            idle: 0,
        }
    }

    /// Room for one more view: a visible list of `list` bytes, `arguments`
    /// bytes of draw arguments and a job in the table. (list start,
    /// arguments start), or `None` when the page is full.
    fn place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, list: u64, arguments: u64) -> Option<(u64, u64)> {
        let at = self.visibility.alloc(device, queue, list)?;
        let Some(args) = self.args.alloc(device, queue, arguments) else {
            self.visibility.release(at, list);
            return None;
        };
        if !self.fit_table(device, queue) {
            self.visibility.release(at, list);
            self.args.release(args, arguments);
            return None;
        }
        self.add_view();
        Some((at, args))
    }

    /// Room for one more view of a cell group here (see [`CellGroup`]):
    /// its visible list of `list` bytes and a job in the table; its draw
    /// arguments are in the group's. The list's start, or `None` when the
    /// page is full.
    fn place_list(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, list: u64) -> Option<u64> {
        let at = self.visibility.alloc(device, queue, list)?;
        if !self.fit_table(device, queue) {
            self.visibility.release(at, list);
            return None;
        }
        self.add_view();
        Some(at)
    }

    /// Makes the job table hold a job for one more view; false when the
    /// page has no room for that.
    fn fit_table(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let jobs = u64::from(self.views + 1) * (JOB as u64 * 4);
        if jobs > self.table_at.1 {
            // Room to spare, so a few more views don't move it; just
            // enough when the page is nearly full.
            let grown = [jobs.next_power_of_two().max(1024), jobs]
                .into_iter()
                .find_map(|size| self.visibility.alloc(device, queue, size).map(|at| (at, size)));
            let Some(grown) = grown else {
                return false;
            };
            if self.table_at.1 > 0 {
                self.visibility.release(self.table_at.0, self.table_at.1);
            }
            self.table_at = grown;
        }
        true
    }

    fn add_view(&mut self) {
        self.views += 1;
        self.used = true;
        self.idle = 0;
    }

    fn bytes(&self) -> u64 {
        self.visibility.capacity + self.args.capacity
    }
}

impl Pool {
    fn new(device: &wgpu::Device, align: u64, first: u64, cells: bool, custom: bool) -> Self {
        Self {
            records: Arena::new(
                device,
                "static batch records",
                wgpu::BufferUsages::STORAGE,
                align,
                0,
                first,
            ),
            cells,
            custom: cells && custom,
            pages: Vec::new(),
            batches: 0,
            used: false,
            idle: 0,
        }
    }

    fn bytes(&self) -> u64 {
        self.records.capacity + self.pages.iter().map(Page::bytes).sum::<u64>()
    }
}

/// One batch level in one view: where its visible list and its draw
/// arguments are in the pool, and the bind group its draws read through.
#[doc(hidden)]
pub struct BatchView {
    /// The batch's records and this view's visible list, and the buffer
    /// generations (records, visibility) it was made with.
    read: Option<(wgpu::BindGroup, [u32; 2])>,
    /// Which of the pool's pages holds the two ranges below.
    page: usize,
    /// (start, bytes) in the page's visibility buffer.
    visibility: (u64, u64),
    /// Start in the page's argument buffer, in bytes (a view of a cell
    /// group has its arguments in the group's instead).
    args: u64,
    /// For a cell's view drawn with its batch's other cells: the group
    /// (an index in `Culling::groups`) and its column there.
    group: Option<(usize, u32)>,
    /// The level's distance band this frame.
    band: (f32, f32),
    slot: usize,
    level: usize,
    active: bool,
}

/// The views of one batch's instance cells in one view slot and level,
/// drawn together: one bind group (the pool's whole records buffer and the
/// page's whole visibility buffer) and one multi-draw-indirect call per
/// material, however many cells. Only on devices with
/// `Features::INDIRECT_FIRST_INSTANCE`: each cell's draw arguments carry
/// the start of its visible list as their first instance, and its culling
/// job writes indices into the whole records buffer (its block, in a cell
/// pool, starts on a record, see `Culling::pool_align`).
///
/// Its draw arguments are part-major: for each mesh part, one draw per
/// column (a cell's place in the group), so the parts of one material are
/// one run of draws. A column without a live cell, or whose cell this
/// frame's culling left out, draws no instances.
struct CellGroup {
    /// The batch the cells belong to, the mesh they draw, and where.
    parent: u32,
    mesh: u32,
    pool: usize,
    page: usize,
    slot: usize,
    level: usize,
    /// Whether the cells' instances mirror the mesh.
    mirrored: bool,
    /// Start of its draw arguments in the page's argument buffer, in bytes:
    /// `columns` draws per mesh part.
    args: u64,
    columns: u32,
    /// The level's draw arguments for one cell (five words per part, as
    /// `StaticBatch::arguments`); cells whose differ draw on their own.
    template: Vec<u32>,
    /// Each column's visible list start, in words (`u32::MAX` when free).
    firsts: Vec<u32>,
    /// Live columns, and one past the last live one.
    members: u32,
    high: u32,
    /// The bind group its draws read through, and the buffer generations
    /// (records, visibility) it was made with.
    read: Option<(wgpu::BindGroup, [u32; 2])>,
    /// This frame: the batch row whose draw draws the whole group (the
    /// first with an active view in it), and whether a device limit left a
    /// cell's job out (then it isn't drawn: a count would be stale).
    leader: Option<usize>,
    broken: bool,
}

impl CellGroup {
    /// Draws a group of one cell starts with.
    const FIRST_COLUMNS: u32 = 8;

    fn parts(&self) -> u32 {
        (self.template.len() / 5) as u32
    }

    /// Bytes of draw arguments for `columns` columns.
    fn bytes(&self, columns: u32) -> u64 {
        u64::from(self.parts()) * u64::from(columns) * ARGS
    }

    /// Where column `column`'s arguments for part 0 start, in bytes.
    fn column_args(&self, column: u32) -> u64 {
        self.args + u64::from(column) * ARGS
    }

    /// The whole arguments region as it is now: each live column's
    /// template with its list start as the first instance, zeros elsewhere.
    fn region(&self) -> Vec<u32> {
        let mut words = vec![0u32; self.parts() as usize * self.columns as usize * 5];
        for (column, &first) in self.firsts.iter().enumerate() {
            if first != u32::MAX {
                for part in 0..self.parts() as usize {
                    let at = (part * self.columns as usize + column) * 5;
                    words[at..at + 5].copy_from_slice(&self.template[part * 5..part * 5 + 5]);
                    words[at + 4] = first;
                }
            }
        }
        words
    }
}

/// A GPU-driven batch's place in its pool.
struct Pooled {
    pool: usize,
    /// (start, bytes) of its records and cells.
    records: (u64, u64),
}

/// What a CPU-path list was built from (the view and the level's band;
/// `None` when it has to be built again), and whether this frame drew it.
type Seen = (Option<(SlotView, (f32, f32))>, bool);

#[doc(hidden)]
pub struct StaticBatch {
    /// The batch's distance levels; twice ([`BatchFacing::Mixed`]), first
    /// for the instances as made, then for those that mirror the mesh, if
    /// it has both (see [`StaticBatch::level_facing`]).
    pub levels: Vec<InstanceLevel>,
    facing: BatchFacing,
    /// Which instances mirror the mesh, a bit each, for a CPU-path batch
    /// with both kinds.
    mirrored: Vec<u32>,
    /// The CPU path's instance vertices. GPU-driven draws bind one
    /// zero-stride marker instead and read the pool.
    vertices: Option<wgpu::Buffer>,
    /// An instance cell's on the CPU path instead: (start, bytes) in the
    /// cells' shared vertex buffer (`Batching::cell_vertices`).
    shared_vertices: Option<(u64, u64)>,
    /// The CPU path's custom values, one vec4 an instance next to
    /// `vertices`, for a batch with custom values ([`Batch::custom`]).
    custom_vertices: Option<wgpu::Buffer>,
    /// Whether the batch has custom values: on the GPU-driven path its
    /// records are [`CUSTOM_RECORD`] bytes, the value last.
    custom: bool,
    /// A path batch on the GPU-driven path: its records end with the last
    /// frame's transform ([`PAST`]), and a compute pass places its
    /// instances each frame (see `instances/paths.rs`).
    travels: bool,
    #[doc(hidden)]
    pub paths: Option<Box<paths::GpuPaths>>,
    /// For an instance cell: the batch it belongs to.
    parent: Option<u32>,
    pooled: Option<Pooled>,
    pub views: Vec<BatchView>,
    /// By `slot * levels + level`: the index of the view in `views`, or
    /// `u32::MAX` (none yet). Views are only ever added.
    view_of: Vec<u32>,
    cells: Vec<Cell>,
    min: Vec3,
    max: Vec3,
    /// The CPU path's draws by view and level: runs of instances.
    pub visible: Vec<Vec<(u32, u32)>>,
    /// What each list of `visible` was culled for (a view and a band),
    /// when that alone decided it: an unchanged view keeps its list (a
    /// light's shadow views, a camera at rest). And whether the list is
    /// this frame's.
    seen: Vec<Seen>,
    /// Four centres/radii (legacy) or origins (levels) at a time. Prepared
    /// once; boundary cells evaluate exact distances with SIMD, without gathers.
    distances: Vec<DistanceQuad>,
    /// Batches of distance levels on the CPU path, whose `distances` hold
    /// origins: four radii at a time of a sphere around each origin that
    /// holds the instance (global illumination's probe views cut by size
    /// and view with them, see `keep_probe_visible`). 4 bytes an instance,
    /// only while global illumination is on (see `keep_probe_radii`).
    origin_radii: Vec<glam::Vec4>,
    /// What `origin_radii` are made from, for those batches: the
    /// instances' bounding spheres, shared with the engine's batch.
    spheres: Option<std::sync::Arc<Vec<[f32; 4]>>>,
    #[doc(hidden)]
    pub compute: bool,
    #[doc(hidden)]
    pub route: Route,
    arguments: Vec<Vec<u32>>,
    pub options: crate::render::InstanceBatchOptions,
    legacy_distance: bool,
    pub count: u32,
    /// CPU-path batches with a see-through material: their visible
    /// instances in the main view, far to near (see `blend_order.rs`).
    #[doc(hidden)]
    pub blend: Option<Box<BlendOrder>>,
}

struct DistanceQuad {
    x: glam::Vec4,
    y: glam::Vec4,
    z: glam::Vec4,
    radius: glam::Vec4,
}
impl DistanceQuad {
    fn distances(&self, eye: Vec3) -> glam::Vec4 {
        let x = self.x - glam::Vec4::splat(eye.x);
        let y = self.y - glam::Vec4::splat(eye.y);
        let z = self.z - glam::Vec4::splat(eye.z);
        (x * x + y * y + z * z).sqrt() - self.radius
    }
}

impl StaticBatch {
    /// Whether level `level` draws instances that mirror the mesh, and
    /// whether the batch also has others, which it must leave out.
    pub(super) fn level_facing(&self, level: usize) -> (bool, bool) {
        self.facing.of_level(level, self.levels.len())
    }
    /// Whether the CPU path draws it with a custom value per instance.
    pub(super) fn has_custom_vertices(&self) -> bool {
        self.custom_vertices.is_some()
    }
    /// Bytes of one of its records in its pool.
    fn record_bytes(&self) -> u64 {
        record_bytes_of(self.custom, self.travels)
    }
    #[doc(hidden)]
    pub fn view(&self, slot: usize, level: usize) -> Option<&BatchView> {
        self.view_index(slot, level)
            .map(|i| &self.views[i])
            .filter(|v| v.active && (v.read.is_some() || v.group.is_some()))
    }

    /// The index in `views` of the view for `slot` and `level`, if it has one.
    fn view_index(&self, slot: usize, level: usize) -> Option<usize> {
        let at = slot * self.levels.len() + level;
        self.view_of.get(at).filter(|&&i| i != u32::MAX).map(|&i| i as usize)
    }

    /// Adds `view`, for its slot and level, which have none yet.
    fn add_view(&mut self, view: BatchView) -> usize {
        let at = view.slot * self.levels.len() + view.level;
        if self.view_of.len() <= at {
            self.view_of.resize(at + 1, u32::MAX);
        }
        self.view_of[at] = self.views.len() as u32;
        self.views.push(view);
        self.views.len() - 1
    }
    #[doc(hidden)]
    pub fn casts(&self) -> bool {
        self.options.cast_shadows && self.levels.iter().any(|l| l.shadows)
    }
    #[doc(hidden)]
    pub fn shadow_distance(&self) -> bool {
        self.casts()
            && if self.legacy_distance {
                self.options.max_distance.is_finite()
            } else {
                self.levels
                    .iter()
                    .any(|l| l.shadows && (l.min_distance > 0.0 || l.max_distance.is_finite()))
            }
    }
    /// Builds `origin_radii` from the shared spheres (see the field),
    /// four at a time as `distances` holds the origins, and has every
    /// list made without them built again.
    fn make_origin_radii(&mut self) {
        let Some(spheres) = self.spheres.as_deref().filter(|s| !s.is_empty()) else {
            return;
        };
        let last = spheres.len() - 1;
        self.origin_radii = self
            .distances
            .iter()
            .enumerate()
            .map(|(quad, d)| {
                glam::Vec4::from_array(std::array::from_fn(|lane| {
                    let [x, y, z, radius] = spheres[(quad * 4 + lane).min(last)];
                    Vec3::new(x, y, z).distance(Vec3::new(d.x[lane], d.y[lane], d.z[lane])) + radius
                }))
            })
            .collect();
        for seen in &mut self.seen {
            seen.0 = None;
        }
    }

    /// Whether the level has anything to draw in the view.
    #[doc(hidden)]
    pub fn draws(&self, slot: usize, level: usize) -> bool {
        if self.compute {
            self.view(slot, level).is_some()
        } else {
            self.visible
                .get(slot * self.levels.len() + level)
                .is_some_and(|v| !v.is_empty())
        }
    }
}

#[doc(hidden)]
pub struct Culling {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    /// Prefixes cell counts and scatters instances in source order.
    scan: wgpu::ComputePipeline,
    prefix: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
    /// What every page's dispatch reads of the frame: the occlusion
    /// grid's header, its depths, then the views.
    occlusion: wgpu::Buffer,
    /// What `occlusion` holds (only what changed is uploaded).
    header_mirror: Mirror,
    grid_mirror: Mirror,
    views_mirror: Mirror,
    /// Floats of `occlusion` before the views (the header and the most
    /// depths), and how many views fit after them.
    grid_floats: u64,
    view_room: usize,
    /// The most views the buffer takes within one storage binding.
    max_views: usize,
    /// This frame's views, as the buffer holds them.
    views: Vec<f32>,
    /// Bumped whenever `occlusion` is replaced.
    frame_generation: u32,
    /// Attribute markers, shared by all batch draws with zero instance
    /// stride, one per record layout (see [`marker_at`]): a record's vec4s
    /// (six, a seventh with a custom value, and three more with the last
    /// frame's transform), whether it has a custom value, and where the
    /// last frame's transform starts (see `instance_vertex.wgsl`).
    #[doc(hidden)]
    pub marker: wgpu::Buffer,
    /// Places path batches' instances; made with the first one.
    paths: Option<paths::PathPass>,
    pools: Vec<Pool>,
    /// Whether the cells of one batch are drawn together (see
    /// [`CellGroup`]), and the groups, by index (`None` once emptied).
    shared: bool,
    groups: Vec<Option<CellGroup>>,
    /// What storage bindings start at multiples of.
    align: u64,
    /// Tests and benchmarks: instance cells in pools of their own (as
    /// always outside tests), or with the other batches, each block
    /// starting on a binding offset (`Batching::separate_cells`).
    cell_pools: bool,
    /// The most workgroups one dispatch dimension takes, and how many the
    /// culling dispatch lays out per row and layer.
    max_groups: u32,
    side: u32,
    /// Moves records for a world origin shift; made at the first.
    shift: Option<shift::ShiftPass>,
}

impl Culling {
    /// `shared`: draw the cells of one batch together where the device can
    /// (see [`CellGroup`]).
    pub fn new(device: &wgpu::Device, shared: bool, cell_pools: bool) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("static culling"),
            entries: &(0..4)
                .map(|i| wgpu::BindGroupLayoutEntry {
                    binding: i,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage {
                            read_only: i == 0 || i == 3,
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let module =
            crate::render::shader_code::ShaderCode::new(device, Some("static culling"), include_str!("instances.wgsl"));
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry_point| {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("static culling"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let limits = device.limits();
        // The whole buffer is one storage binding: it stays within the
        // device's limit, the grid giving way to the views.
        let most = traffic::most_bytes(device, wgpu::BufferUsages::STORAGE) as u64 / 4;
        let (grid_floats, max_views) = frame_room(most, (limits.max_texture_dimension_2d as u64 / 8 + 1) * 160 + 32);
        let view_room = MIN_VIEWS.min(max_views).max(1);
        let occlusion = Self::frame_buffer(device, grid_floats, view_room);
        let markers = [(false, false), (true, false), (false, true), (true, true)].map(|(custom, travels)| {
            let custom_vec4s = if custom { 1.0 } else { 0.0 };
            let mut marker = Instance3D::default();
            marker.model[0][0] = 6.0 + custom_vec4s + if travels { 3.0 } else { 0.0 };
            marker.model[0][1] = custom_vec4s;
            marker.model[0][2] = if travels { 6.0 + custom_vec4s } else { 0.0 };
            marker.model[0][3] = -2.0;
            marker
        });
        let marker = device
            .uploading(Upload::StaticBatches)
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("static instance marker"),
                contents: bytemuck::cast_slice(&markers),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let max_groups = limits.max_compute_workgroups_per_dimension;
        let align = u64::from(limits.min_storage_buffer_offset_alignment).max(16);
        Self {
            layout,
            pipeline: pipeline("main"),
            scan: pipeline("scan"),
            prefix: pipeline("prefix"),
            scatter: pipeline("scatter"),
            occlusion,
            header_mirror: Default::default(),
            grid_mirror: Default::default(),
            views_mirror: Default::default(),
            grid_floats,
            view_room,
            max_views,
            views: Vec::new(),
            frame_generation: 0,
            marker,
            pools: Vec::new(),
            shared,
            groups: Vec::new(),
            // Records are vec4s: their ranges start on one, too.
            align,
            cell_pools,
            max_groups,
            side: max_groups.min(256),
            shift: None,
            paths: None,
        }
    }

    fn frame_buffer(device: &wgpu::Device, grid_floats: u64, views: usize) -> wgpu::Buffer {
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("static culling frame"),
            size: (grid_floats + (views * VIEW) as u64) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | crate::render::traffic::MIRRORED,
            mapped_at_creation: false,
        })
    }

    /// Makes room for `views` views in the frame's buffer.
    fn fit_views(&mut self, device: &wgpu::Device, views: usize) {
        let views = views.min(self.max_views);
        if views > self.view_room {
            self.view_room = views.next_power_of_two().min(self.max_views);
            self.occlusion = Self::frame_buffer(device, self.grid_floats, self.view_room);
            self.header_mirror.forget();
            self.grid_mirror.forget();
            self.views_mirror.forget();
            self.frame_generation += 1;
            traffic::reallocated();
        }
    }

    /// What a block of records in a pool starts at multiples of. A batch's
    /// views bind its block as a range, so it starts on a binding offset
    /// (`align`, 256 bytes on many devices). An instance cell's views never
    /// do: they bind the pool's whole records buffer and their lists hold
    /// indices into it (job flag [`GROUPED`]), drawn with their batch's
    /// other cells or on their own. So cells take pools of their own whose
    /// blocks start on a record (96 bytes), where a block padded to a
    /// binding offset and a record both took up to 768 bytes more.
    fn pool_align(&self, cells: bool, custom: bool) -> u64 {
        match (cells, custom) {
            (true, true) => CUSTOM_RECORD,
            (true, false) => RECORD,
            (false, _) => self.align,
        }
    }

    /// Room for `bytes` of records in a pool of batches or (`cells`) of
    /// instance cells: (pool, start). Makes a pool when the others are
    /// full; `None` when no pool could ever hold it.
    fn place(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: u64,
        cells: bool,
        custom: bool,
    ) -> Option<(usize, u64)> {
        let custom = cells && custom;
        for (i, pool) in (self.pools.iter_mut().enumerate()).filter(|(_, p)| p.cells == cells && p.custom == custom) {
            if let Some(at) = pool.records.alloc(device, queue, bytes) {
                return Some((i, at));
            }
        }
        let mut pool = Pool::new(device, self.pool_align(cells, custom), bytes, cells, custom);
        let at = pool.records.alloc(device, queue, bytes)?;
        self.pools.push(pool);
        Some((self.pools.len() - 1, at))
    }

    /// Room for a view of a batch in `pool`: (page, list start, arguments
    /// start). The pool gets another page when the ones it has are full;
    /// `None` only when the view doesn't fit an empty page.
    fn place_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pool: usize,
        list: u64,
        arguments: u64,
    ) -> Option<(usize, u64, u64)> {
        let pool = &mut self.pools[pool];
        for (i, page) in pool.pages.iter_mut().enumerate() {
            if let Some((at, args)) = page.place(device, queue, list, arguments) {
                return Some((i, at, args));
            }
        }
        let mut page = Page::new(device, self.align, list);
        let (at, args) = page.place(device, queue, list, arguments)?;
        pool.pages.push(page);
        Some((pool.pages.len() - 1, at, args))
    }

    /// Room for a view of instance cell `cell` (a row whose batch is
    /// `parent`) in its batch's group for `slot` and `level` (see
    /// [`CellGroup`]): (page, list start, group, column). Makes the group,
    /// or gives it more columns, as needed. `None` when cells aren't drawn
    /// together here or the group's page is full: the view then has room
    /// of its own (`place_view`).
    #[allow(clippy::too_many_arguments)]
    fn place_cell_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (pool, parent, mesh): (usize, u32, u32),
        (slot, level, mirrored): (usize, usize, bool),
        list: u64,
        arguments: &[u32],
    ) -> Option<(usize, u64, usize, u32)> {
        if !self.shared || arguments.is_empty() {
            return None;
        }
        let found = self.groups.iter().position(|g| {
            g.as_ref().is_some_and(|g| {
                (g.parent, g.mesh, g.pool, g.slot, g.level) == (parent, mesh, pool, slot, level)
                    && g.mirrored == mirrored
                    && g.template == arguments
            })
        });
        let g = match found {
            Some(g) => g,
            None => {
                // A page with room for the group's first draws and the list.
                let mut group = CellGroup {
                    parent,
                    mesh,
                    pool,
                    page: 0,
                    slot,
                    level,
                    mirrored,
                    args: 0,
                    columns: CellGroup::FIRST_COLUMNS,
                    template: arguments.to_vec(),
                    firsts: vec![u32::MAX; CellGroup::FIRST_COLUMNS as usize],
                    members: 0,
                    high: 0,
                    read: None,
                    leader: None,
                    broken: false,
                };
                let bytes = group.bytes(group.columns);
                let pages = &mut self.pools[pool].pages;
                let page = pages.iter_mut().position(|page| {
                    page.args
                        .alloc(device, queue, bytes)
                        .map(|at| group.args = at)
                        .is_some()
                });
                let page = match page {
                    Some(page) => page,
                    None => {
                        let mut page = Page::new(device, self.align, list);
                        group.args = page.args.alloc(device, queue, bytes)?;
                        pages.push(page);
                        pages.len() - 1
                    }
                };
                group.page = page;
                queue.uploading(Upload::StaticBatches).write_buffer(
                    &pages[page].args.buffer,
                    group.args,
                    bytemuck::cast_slice(&group.region()),
                );
                let free = self.groups.iter().position(Option::is_none);
                let g = free.unwrap_or(self.groups.len());
                if g == self.groups.len() {
                    self.groups.push(None);
                }
                self.groups[g] = Some(group);
                g
            }
        };
        let group = self.groups[g]
            .as_mut()
            .expect("invariant: the group was found or made just above");
        let page = &mut self.pools[pool].pages[group.page];
        if group.members == group.columns {
            // Twice the columns, in the same page (its lists are there).
            // The job's flags carry the columns in 24 bits.
            let columns = group.columns * 2;
            if columns >= 1 << 24 {
                return None;
            }
            let bytes = group.bytes(columns);
            let at = page.args.alloc(device, queue, bytes)?;
            page.args.release(group.args, group.bytes(group.columns));
            (group.args, group.columns) = (at, columns);
            group.firsts.resize(columns as usize, u32::MAX);
            queue.uploading(Upload::StaticBatches).write_buffer(
                &page.args.buffer,
                group.args,
                bytemuck::cast_slice(&group.region()),
            );
        }
        let Some(at) = page.place_list(device, queue, list) else {
            if group.members == 0 {
                page.args.release(group.args, group.bytes(group.columns));
                self.groups[g] = None;
            }
            return None;
        };
        let column = group
            .firsts
            .iter()
            .position(|&f| f == u32::MAX)
            .expect("invariant: the group has fewer members than columns (it grew just above)")
            as u32;
        let first = u32::try_from(at / 4).ok()?;
        group.firsts[column as usize] = first;
        group.members += 1;
        group.high = group.high.max(column + 1);
        let mut words = [0u32; 5];
        for part in 0..group.parts() as usize {
            words.copy_from_slice(&arguments[part * 5..part * 5 + 5]);
            words[4] = first;
            let offset = group.column_args(column) + part as u64 * u64::from(group.columns) * ARGS;
            queue.uploading(Upload::StaticBatches).write_buffer(
                &page.args.buffer,
                offset,
                bytemuck::cast_slice(&words),
            );
        }
        Some((group.page, at, g, column))
    }

    /// Takes column `column` of group `g` back: it draws nothing from now
    /// on, and an emptied group gives its draws back to its page.
    fn leave_group(&mut self, queue: &wgpu::Queue, g: usize, column: u32) {
        let group = self.groups[g]
            .as_mut()
            .expect("invariant: a view in a group keeps it alive until the view is released");
        let page = &mut self.pools[group.pool].pages[group.page];
        group.firsts[column as usize] = u32::MAX;
        group.members -= 1;
        group.high = group
            .firsts
            .iter()
            .rposition(|&f| f != u32::MAX)
            .map_or(0, |c| c as u32 + 1);
        if group.members == 0 {
            page.args.release(group.args, group.bytes(group.columns));
            self.groups[g] = None;
            return;
        }
        for part in 0..u64::from(group.parts()) {
            let offset = group.column_args(column) + part * u64::from(group.columns) * ARGS;
            queue
                .uploading(Upload::StaticBatches)
                .write_buffer(&page.args.buffer, offset, &[0; ARGS as usize]);
        }
    }

    /// Where view `view`'s draw arguments start (part 0), in bytes, and
    /// how far apart its parts' are (tests read them back).
    #[cfg(any(test, feature = "test-support"))]
    fn view_args(&self, view: &BatchView) -> (u64, u64) {
        match view.group {
            Some((g, column)) => {
                let group = self.groups[g]
                    .as_ref()
                    .expect("invariant: a view in a group keeps it alive until the view is released");
                (group.column_args(column), u64::from(group.columns) * ARGS)
            }
            None => (view.args, ARGS),
        }
    }

    /// Gives a freed batch's ranges back to its pool.
    fn release(&mut self, queue: &wgpu::Queue, batch: &StaticBatch) {
        let Some(pooled) = &batch.pooled else { return };
        self.pools[pooled.pool]
            .records
            .release(pooled.records.0, pooled.records.1);
        for view in &batch.views {
            let page = &mut self.pools[pooled.pool].pages[view.page];
            page.visibility.release(view.visibility.0, view.visibility.1);
            page.views -= 1;
            match view.group {
                Some((g, column)) => self.leave_group(queue, g, column),
                None => page
                    .args
                    .release(view.args, batch.arguments[view.level].len() as u64 * 4),
            }
        }
        self.pools[pooled.pool].batches -= 1;
    }
}

/// `bytes` of `buffer` from `at`, as a binding.
fn range(buffer: &wgpu::Buffer, (at, bytes): (u64, u64)) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: at,
        size: std::num::NonZeroU64::new(bytes),
    })
}

#[doc(hidden)]
pub fn planes(matrix: Mat4) -> [glam::Vec4; 6] {
    let r = [matrix.row(0), matrix.row(1), matrix.row(2), matrix.row(3)];
    [r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1], r[2], r[3] - r[2]]
        .map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE))
}
#[doc(hidden)]
pub fn intersects(min: Vec3, max: Vec3, planes: &[glam::Vec4; 6], eye: Vec3, near: f32, far: f32) -> bool {
    let center = (min + max) * 0.5;
    let radius = (max - min).length() * 0.5;
    let distance = center.distance(eye);
    distance - radius <= far
        && distance + radius >= near
        && planes.iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
}

/// A probe's view (global illumination) on the CPU path: keeps of `runs`
/// (whole cells) only the instances whose bounding sphere is in the view
/// and at least one of its pixels wide, seen from `probe`. A view is 16
/// pixels across, so a cell holds many that aren't. Batches of distance
/// levels test a sphere around each origin that holds the instance
/// (`origin_radii`): never smaller than its own bounds, so never left out
/// where those bounds would be kept.
fn keep_probe_visible(
    batch: &StaticBatch,
    runs: &mut Vec<(u32, u32)>,
    scratch: &mut Vec<(u32, u32)>,
    view: &SlotView,
    probe: Vec3,
) {
    if !batch.legacy_distance && batch.origin_radii.is_empty() {
        return;
    }
    scratch.clear();
    for &(start, count) in runs.iter() {
        for i in start..start + count {
            let quad = &batch.distances[i as usize / 4];
            let lane = i as usize % 4;
            let center = Vec3::new(quad.x[lane], quad.y[lane], quad.z[lane]);
            let radius = if batch.legacy_distance {
                quad.radius[lane]
            } else {
                batch.origin_radii[i as usize / 4][lane]
            };
            if radius >= crate::three::gi::GI_SMALLEST * center.distance(probe)
                && view.planes.iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
            {
                push_run(scratch, i, 1);
            }
        }
    }
    std::mem::swap(runs, scratch);
}

/// Keeps the instances of `runs` that mirror the mesh (`mirrored`), or
/// those that don't, of a batch with both kinds.
fn keep_facing(batch: &StaticBatch, runs: &mut Vec<(u32, u32)>, scratch: &mut Vec<(u32, u32)>, mirrored: bool) {
    scratch.clear();
    for i in runs.iter().flat_map(|&(start, count)| start..start + count) {
        if (batch.mirrored[i as usize / 32] >> (i % 32) & 1 != 0) == mirrored {
            push_run(scratch, i, 1);
        }
    }
    std::mem::swap(runs, scratch);
}

/// Whether no instance of `cell` is a probe pixel wide (see
/// `GI_SMALLEST`) seen from any of `probes`: its widest one (`reach`) is
/// too small at the box's nearest point to each. A little margin keeps
/// rounding from leaving out a cell whose instance would be kept.
fn far_from_probes(cell: &Cell, probes: &[Vec3]) -> bool {
    let cut = crate::three::gi::GI_SMALLEST * (1.0 - 1e-3);
    probes.iter().all(|&probe| {
        let (near2, _) = box_distances(cell.min, cell.max, probe);
        cell.reach < cut * near2.sqrt()
    })
}

/// Adds instances `start..start + count` to a view's draws, joined to the
/// run before them when they follow it.
fn push_run(runs: &mut Vec<(u32, u32)>, start: u32, count: u32) {
    match runs.last_mut() {
        Some(last) if last.0 + last.1 == start => last.1 += count,
        _ => runs.push((start, count)),
    }
}

impl Renderer3D {
    /// Whether the instance batches whose shadows depend on the distance
    /// from the camera draw the same seen from `a` as from `b`: no band edge
    /// of a casting level lies between the distances from either eye to
    /// anything in one of their cells, whose box holds its instances'
    /// origins and bounds. One box test per cell of such a batch; a cell an
    /// edge passes through counts as changed (its instances aren't kept on
    /// the CPU for the GPU-driven path).
    pub(super) fn shadow_bands_hold(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let (a, b) = (Vec3::from(a), Vec3::from(b));
        self.static_batches
            .iter()
            .flatten()
            .filter(|batch| batch.shadow_distance())
            .all(|batch| {
                let edges = |edge: &mut dyn FnMut(f32) -> bool| {
                    if batch.legacy_distance {
                        edge(batch.options.max_distance)
                    } else {
                        batch
                            .levels
                            .iter()
                            .filter(|l| l.shadows)
                            .all(|l| edge(l.min_distance) && edge(l.max_distance))
                    }
                };
                // No edge within reach of the batch's whole box: none
                // within any of its cells either.
                let (near_a, far_a) = box_distances(batch.min, batch.max, a);
                let (near_b, far_b) = box_distances(batch.min, batch.max, b);
                let near = near_a.min(near_b) * (1.0 - 1e-3);
                let far = far_a.max(far_b) * (1.0 + 1e-3);
                if edges(&mut |e: f32| !(e > 0.0 && e.is_finite()) || e * e < near || e * e > far) {
                    return true;
                }
                batch.cells.iter().all(|cell| {
                    let (near_a, far_a) = box_distances(cell.min, cell.max, a);
                    let (near_b, far_b) = box_distances(cell.min, cell.max, b);
                    // Squared; a margin for the culler's own rounding.
                    let near = near_a.min(near_b) * (1.0 - 1e-3);
                    let far = far_a.max(far_b) * (1.0 + 1e-3);
                    edges(&mut |e: f32| !(e > 0.0 && e.is_finite()) || e * e < near || e * e > far)
                        // A cell across an edge: its instances, each by the
                        // distance the culler tests it by.
                        || instances_hold(batch, cell, a, b, &edges)
                })
            })
    }
}

/// Whether `batch` keeps the per-instance distances `shadow_bands_hold`
/// tests cells across a band edge with: it casts shadows cut by distance.
/// A GPU-driven batch's block in its pool: a header, its records (six
/// vec4s each, or seven with a custom value last), its cells.
fn pool_block(batch: &Batch) -> Vec<[f32; 4]> {
    let count = batch.instances.len() as u32;
    let vec4s = (record_bytes_of(batch.custom.is_some(), batch.paths.is_some()) / 16) as usize;
    let mut source = Vec::with_capacity(1 + vec4s * count as usize + 2 * batch.cells.len());
    source.push(pool_header(batch));
    for at in 0..batch.instances.len() {
        push_record(&mut source, batch, at);
    }
    for cell in &batch.cells {
        source.push(cell.min.extend(f32::from_bits(cell.start)).to_array());
        source.push(cell.max.extend(f32::from_bits(cell.count)).to_array());
    }
    source
}

/// A GPU-driven block's header: its instances, its cells, the widest reach
/// of any cell (the probes' size cut leaves out a cell only when even that
/// is too small), and how many vec4s its records have past the six every
/// record has (a custom value, and a path batch's last frame's transform).
fn pool_header(batch: &Batch) -> [f32; 4] {
    let reach = batch.cells.iter().fold(0.0f32, |most, cell| most.max(cell.reach));
    let extra = record_bytes_of(batch.custom.is_some(), batch.paths.is_some()) / 16 - 6;
    [
        batch.instances.len() as f32,
        batch.cells.len() as f32,
        reach,
        extra as f32,
    ]
}

/// Pushes the pool record of `batch`'s instance at `at`: the model matrix,
/// the tint, the bounding sphere, any custom value and, for a path batch,
/// the last frame's transform (here the same as now; the compute pass
/// writes it each frame).
fn push_record(out: &mut Vec<[f32; 4]>, batch: &Batch, at: usize) {
    let instance = &batch.instances[at];
    out.extend_from_slice(&instance.model);
    out.push(instance.color);
    out.push(batch.spheres[at]);
    if let Some(custom) = &batch.custom {
        out.push(custom[at]);
    }
    if batch.paths.is_some() {
        let m = &instance.model;
        out.extend((0..3).map(|axis| [m[axis][0], m[axis][1], m[axis][2], m[3][axis]]));
    }
}

/// The instances' centres (for a legacy batch, its spheres) four at a
/// time: the CPU path culls with them, and a batch whose shadows are cut by
/// distance keeps them on either path, for telling whether a moved camera
/// changes what its shadows draw (see `shadow_bands_hold`). 16 bytes an
/// instance.
fn distance_quads(batch: &Batch) -> Vec<DistanceQuad> {
    (0..batch.instances.len().div_ceil(4))
        .map(|quad| {
            let points: [[f32; 4]; 4] = std::array::from_fn(|lane| {
                let i = (quad * 4 + lane).min(batch.instances.len() - 1);
                if batch.legacy_distance {
                    batch.spheres[i]
                } else {
                    batch.instances[i].model[3]
                }
            });
            DistanceQuad {
                x: glam::Vec4::from_array(points.map(|p| p[0])),
                y: glam::Vec4::from_array(points.map(|p| p[1])),
                z: glam::Vec4::from_array(points.map(|p| p[2])),
                radius: if batch.legacy_distance {
                    glam::Vec4::from_array(points.map(|p| p[3]))
                } else {
                    glam::Vec4::ZERO
                },
            }
        })
        .collect()
}

fn shadow_bands(batch: &Batch) -> bool {
    batch.options.cast_shadows
        && if batch.legacy_distance {
            batch.levels.iter().any(|l| l.shadows) && batch.options.max_distance.is_finite()
        } else {
            batch
                .levels
                .iter()
                .any(|l| l.shadows && (l.min_distance > 0.0 || l.max_distance.is_finite()))
        }
}

/// Calls its test with every band edge of a batch; true when every call was.
type BandEdges<'a> = dyn Fn(&mut dyn FnMut(f32) -> bool) -> bool + 'a;

/// Whether no instance of `cell` is on the other side of a band edge seen
/// from `b` than from `a` (`edges` calls its test with every edge, and is
/// true when every call was). Each instance's distance is the one the
/// culler tests (`DistanceQuad`, the compute pass's `distance`), with a
/// margin for rounding. False when the batch keeps no distances.
fn instances_hold(batch: &StaticBatch, cell: &Cell, a: Vec3, b: Vec3, edges: &BandEdges<'_>) -> bool {
    if batch.distances.is_empty() || cell.count == 0 {
        return false;
    }
    let end = cell.start + cell.count;
    // Each lane's distance from either eye, nearest and farthest.
    let mut lo = [f32::INFINITY; 4];
    let mut hi = [f32::NEG_INFINITY; 4];
    (cell.start / 4..end.div_ceil(4)).all(|quad| {
        let Some(q) = batch.distances.get(quad as usize) else {
            return false;
        };
        let (da, db) = (q.distances(a), q.distances(b));
        let (near, far) = (da.min(db).to_array(), da.max(db).to_array());
        for lane in 0..4 {
            let i = quad * 4 + lane as u32;
            (lo[lane], hi[lane]) = if (cell.start..end).contains(&i) {
                (near[lane], far[lane])
            } else {
                (f32::INFINITY, f32::NEG_INFINITY)
            };
        }
        // The culler measures the same distance in f32 (a few roundings
        // of about 1e-7 each): 1e-5 of the edge keeps well clear of them.
        edges(&mut |e: f32| {
            let margin = e * 1e-5;
            !(e > 0.0 && e.is_finite()) || (0..4).all(|l| e < lo[l] - margin || e > hi[l] + margin)
        })
    })
}

/// The squared distances from `eye` to the nearest and the farthest point
/// of the box.
fn box_distances(min: Vec3, max: Vec3, eye: Vec3) -> (f32, f32) {
    let near = (min - eye).max(eye - max).max(Vec3::ZERO);
    let far = (min - eye).abs().max((max - eye).abs());
    (near.length_squared(), far.length_squared())
}

/// The CPU path: the instances of `batch` a view draws at one level, as
/// runs. A cell outside the view (or hidden) is left out whole; one wholly
/// inside the level's distance band is taken whole; in between, each
/// instance's distance decides, as the compute pass decides it.
fn cull_cells(
    batch: &StaticBatch,
    runs: &mut Vec<(u32, u32)>,
    view: &SlotView,
    (near, far): (f32, f32),
    hides: impl Fn(Vec3, Vec3) -> bool,
    probe: Option<Vec3>,
    far_cells: &mut u32,
) {
    let legacy = batch.legacy_distance;
    // A probe's view drops every instance under one of its pixels (see
    // `keep_probe_visible`): a cell none of whose instances can be that
    // wide from the probe is left out whole, before its instances are.
    let probe = probe.filter(|_| legacy || !batch.origin_radii.is_empty());
    for cell in &batch.cells {
        if let Some(probe) = probe
            && far_from_probes(cell, std::slice::from_ref(&probe))
        {
            *far_cells += 1;
            continue;
        }
        let (near2, far2) = box_distances(cell.min, cell.max, view.eye);
        if !legacy && (near2 >= far * far || far2 < near * near) {
            continue;
        }
        if !intersects(
            cell.min,
            cell.max,
            &view.planes,
            view.eye,
            0.0,
            if legacy { far } else { f32::INFINITY },
        ) || !view.in_cull_box(cell.min, cell.max)
            || hides(cell.min, cell.max)
        {
            continue;
        }
        let whole = if legacy {
            // Every sphere is inside the box: none is farther than it.
            far2 <= far * far
        } else {
            near2 >= near * near && far2 < far * far
        };
        if whole {
            push_run(runs, cell.start, cell.count);
            continue;
        }
        let end = cell.start + cell.count;
        for quad in cell.start / 4..end.div_ceil(4) {
            let d = batch.distances[quad as usize].distances(view.eye);
            let mask = if legacy {
                d.cmple(glam::Vec4::splat(far)).bitmask()
            } else {
                (d.cmpge(glam::Vec4::splat(near)) & d.cmplt(glam::Vec4::splat(far))).bitmask()
            };
            let start = (quad * 4).max(cell.start);
            let stop = (quad * 4 + 4).min(end);
            if mask == 15 {
                push_run(runs, start, stop - start);
            } else {
                for i in start..stop {
                    if mask & (1 << (i % 4)) != 0 {
                        push_run(runs, i, 1);
                    }
                }
            }
        }
    }
}

impl Renderer3D {
    pub fn set_instance_batch(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32, batch: Option<&Batch>) {
        // Its row of the per-frame view test is worked out again before the
        // next frame (see `refresh_hot`).
        self.batching.hot_rows.push(id);
        self.batching.noted.push(id);
        while self.static_batches.len() <= id as usize {
            self.static_batches.push(None);
        }
        // Where its shadows fall, before and after: only the shadow views
        // it reaches are drawn again (a streamed cell redraws the views
        // around it, not every view).
        let casting = |b: &StaticBatch| b.casts().then_some((b.min, b.max));
        let before = self.static_batches[id as usize].as_ref().and_then(casting);
        if let Some(batch) = batch.filter(|b| !b.instances.is_empty())
            && self.replace_in_place(device, queue, id, batch)
        {
            let after = self.static_batches[id as usize].as_ref().and_then(casting);
            self.note_shadow_boxes(before, after);
            return;
        }
        let old = self.static_batches[id as usize].take();
        if let Some((at, bytes)) = old.as_ref().and_then(|b| b.shared_vertices) {
            self.batching.release_cell_vertices(at, bytes);
        }
        if let (Some(old), Some(culling)) = (old, &mut self.static_culling) {
            culling.release(queue, &old);
        }
        match batch.filter(|b| !b.instances.is_empty()) {
            Some(batch) => self.static_batches[id as usize] = Some(self.make_batch(device, queue, id, batch)),
            None => self.batching.said.retain(|&said| said != id),
        }
        let after = self.static_batches[id as usize].as_ref().and_then(casting);
        self.note_shadow_boxes(before, after);
        self.batching.order_stale = true;
    }

    /// Writes the instances of batch row `id` at `changed` (positions in
    /// `batch.instances`, ascending) where this batch keeps them: its
    /// records in its pool on the GPU path, its vertices (and custom
    /// values) on the CPU path, and the copy a see-through batch sorts.
    /// Nothing else of the batch is uploaded again, and its cells, views
    /// and lists stay: only what the instances look like changed (their
    /// emissive strength or custom value), or where they are, which the
    /// caller then gives the cells of ([`Renderer3D::move_instances`]).
    /// Changed instances with up to `INSTANCE_BRIDGE` unchanged ones
    /// between are written together.
    pub fn write_instance_records(&mut self, queue: &wgpu::Queue, id: u32, batch: &Batch, changed: &[u32]) {
        let Some(made) = self.static_batches.get_mut(id as usize).and_then(Option::as_mut) else {
            return;
        };
        if made.count as usize != batch.instances.len()
            || made.route == Route::Dropped
            || made.custom != batch.custom.is_some()
            || (made.travels && batch.paths.is_none())
        {
            return;
        }
        if let Some(paths) = made.paths.as_mut() {
            // The engine's matrices are as of its last read: placed again.
            paths.refresh();
        }
        let mut scratch = std::mem::take(&mut self.batching.record_scratch);
        let mut i = 0;
        while i < changed.len() {
            let start = changed[i];
            let mut end = start + 1;
            i += 1;
            while i < changed.len() && changed[i] <= end + INSTANCE_BRIDGE as u32 {
                end = changed[i] + 1;
                i += 1;
            }
            let range = start as usize..end as usize;
            let instances = &batch.instances[range.clone()];
            let custom = batch.custom.as_ref().map(|c| &c[range.clone()]);
            if let (Some(pooled), Some(culling)) = (&made.pooled, &self.static_culling) {
                // A record: the model matrix, the tint, the bounding sphere
                // and any custom value (see `pool_block`).
                scratch.clear();
                for at in range.clone() {
                    push_record(&mut scratch, batch, at);
                }
                queue.uploading(Upload::StaticBatches).write_buffer(
                    &culling.pools[pooled.pool].records.buffer,
                    pooled.records.0 + 16 + u64::from(start) * made.record_bytes(),
                    bytemuck::cast_slice(&scratch),
                );
            } else if let Some(vertices) = &made.vertices {
                queue.uploading(Upload::StaticBatches).write_buffer(
                    vertices,
                    u64::from(start) * VERTEX,
                    bytemuck::cast_slice(instances),
                );
            } else if let (Some((at, _)), Some(shared)) = (made.shared_vertices, &self.batching.cell_vertices) {
                queue.uploading(Upload::StaticBatches).write_buffer(
                    &shared.arena.buffer,
                    at + u64::from(start) * VERTEX,
                    bytemuck::cast_slice(instances),
                );
            }
            if let (Some(buffer), Some(custom)) = (&made.custom_vertices, custom) {
                queue.uploading(Upload::StaticBatches).write_buffer(
                    buffer,
                    u64::from(start) * CUSTOM,
                    bytemuck::cast_slice(custom),
                );
            }
            if !made.mirrored.is_empty() {
                for (at, instance) in range.clone().zip(instances) {
                    let bit = 1 << (at % 32);
                    let word = &mut made.mirrored[at / 32];
                    *word = if instance.mirrored() { *word | bit } else { *word & !bit };
                }
            }
            if let Some(blend) = made.blend.as_mut() {
                blend.set(start as usize, instances, custom);
            }
            #[cfg(any(test, feature = "test-support"))]
            self.batching.written_records.push((id, start, end - start));
        }
        self.batching.record_scratch = scratch;
    }

    /// Runs `moves`, which hands this frame's moved instances to
    /// [`move_instances`](Self::move_instances) row by row, with their
    /// writes gathered into one upload (see `traffic::WriteBatch`): a
    /// thousand scattered instances are a thousand copies from one staging
    /// buffer, not a thousand staging buffers of their own (wgpu makes one
    /// a `write_buffer`, about 2 µs on an Apple M4 Max). The copies are
    /// submitted at once, so they land in the order a direct write would:
    /// before any later write into the same pools (a batch placed where a
    /// withdrawn one was, say).
    pub fn move_instances_gathered(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        moves: impl FnOnce(&mut dyn FnMut(u32, Moved<'_>)),
    ) {
        self.batch_writes(device, queue, |r| {
            moves(&mut |id, moved| r.move_instances(queue, id, moved))
        });
        self.submit_pending_writes(device, queue);
    }

    /// Instances of batch row `id` moved where they are (see
    /// `Graphics::set_instance_transforms`). `Releasing` comes first: the
    /// batch lets go of the spheres it shares with the engine's, which
    /// change in place. Then `Moved`, with the engine's batch as it is now
    /// (its `moved` instances' matrices and spheres, its cells' boxes) and
    /// the cells those are in: their records are written where they are,
    /// and on the GPU-driven path their cells' boxes and the block's
    /// header; the renderer's own boxes, distances and probe radii follow.
    /// Every CPU-path list of the batch is culled again and the shadow
    /// views its cells reach before and after are drawn again. Nothing of
    /// the batch is placed or made again.
    fn move_instances(&mut self, queue: &wgpu::Queue, id: u32, moved: Moved<'_>) {
        let Some(made) = self.static_batches.get_mut(id as usize).and_then(Option::as_mut) else {
            return;
        };
        let Moved::Moved(batch, cells) = moved else {
            made.spheres = None;
            return;
        };
        let cpu = made.vertices.is_some() || made.shared_vertices.is_some();
        if cpu && !made.legacy_distance {
            made.spheres = Some(batch.spheres.clone());
        }
        if made.count as usize != batch.instances.len()
            || made.route == Route::Dropped
            || made.cells.len() != batch.cells.len()
        {
            return;
        }
        let casting = made.casts();
        let boxes = |list: &[Cell]| {
            cells
                .iter()
                .map(|&c| &list[c as usize])
                .fold(None, |all: Option<(Vec3, Vec3)>, c| {
                    Some(all.map_or((c.min, c.max), |(min, max)| (min.min(c.min), max.max(c.max))))
                })
        };
        let before = boxes(&made.cells).filter(|_| casting);
        self.write_instance_records(queue, id, batch, &batch.moved);
        let made = self.static_batches[id as usize]
            .as_mut()
            .expect("invariant: checked to be live above");
        if let (Some(pooled), Some(culling)) = (&made.pooled, &self.static_culling) {
            let buffer = &culling.pools[pooled.pool].records.buffer;
            let at = pooled.records.0;
            let upload = queue.uploading(Upload::StaticBatches);
            upload.write_buffer(buffer, at, bytemuck::bytes_of(&pool_header(batch)));
            let first = at + 16 + u64::from(made.count) * made.record_bytes();
            let mut scratch = std::mem::take(&mut self.batching.record_scratch);
            let mut i = 0;
            while i < cells.len() {
                let start = cells[i];
                let mut end = start + 1;
                i += 1;
                while i < cells.len() && cells[i] == end {
                    end += 1;
                    i += 1;
                }
                scratch.clear();
                for cell in &batch.cells[start as usize..end as usize] {
                    scratch.push(cell.min.extend(f32::from_bits(cell.start)).to_array());
                    scratch.push(cell.max.extend(f32::from_bits(cell.count)).to_array());
                }
                upload.write_buffer(buffer, first + u64::from(start) * CELL, bytemuck::cast_slice(&scratch));
            }
            self.batching.record_scratch = scratch;
        }
        for &c in cells {
            made.cells[c as usize].clone_from(&batch.cells[c as usize]);
        }
        (made.min, made.max) = (batch.min, batch.max);
        // The distances the CPU path culls with (and a distance-cut
        // shadow's test), as `distance_quads` makes them; the last quad's
        // spare lanes repeat the last instance.
        if !made.distances.is_empty() {
            let last = batch.instances.len() - 1;
            for &at in &batch.moved {
                let at = at as usize;
                let lanes = if at == last { at % 4..4 } else { at % 4..at % 4 + 1 };
                let point = if made.legacy_distance {
                    batch.spheres[at]
                } else {
                    batch.instances[at].model[3]
                };
                let quad = &mut made.distances[at / 4];
                for lane in lanes {
                    quad.x[lane] = point[0];
                    quad.y[lane] = point[1];
                    quad.z[lane] = point[2];
                    quad.radius[lane] = if made.legacy_distance { point[3] } else { 0.0 };
                }
            }
        }
        if !made.origin_radii.is_empty() {
            for &at in &batch.moved {
                let quad = at as usize / 4;
                let (d, radii) = (&made.distances[quad], &mut made.origin_radii[quad]);
                for lane in 0..4 {
                    let [x, y, z, radius] = batch.spheres[(quad * 4 + lane).min(batch.instances.len() - 1)];
                    radii[lane] = Vec3::new(x, y, z).distance(Vec3::new(d.x[lane], d.y[lane], d.z[lane])) + radius;
                }
            }
        }
        for seen in &mut made.seen {
            seen.0 = None;
        }
        let after = boxes(&made.cells).filter(|_| casting);
        self.batching.hot_rows.push(id);
        self.note_shadow_boxes(before, after);
    }

    /// Remembers where a changed batch's shadows fell, before and after,
    /// for `flush_batch_shadows`.
    fn note_shadow_boxes(&mut self, before: Option<(Vec3, Vec3)>, after: Option<(Vec3, Vec3)>) {
        let boxes = &mut self.batching.shadow_boxes;
        boxes.extend([before, after].into_iter().flatten());
        // Many changes before a frame is planned (shadows off): one box
        // holding them all, which reaches every view any of them reaches.
        if boxes.len() > MAX_SHADOW_BOXES {
            let all = boxes
                .drain(..)
                .reduce(|(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)))
                .expect("boxes");
            boxes.push(all);
        }
    }

    /// Replaces a GPU-driven batch's instances where they are: when the new
    /// data has as many instances and cells, the same levels and options,
    /// and would take the GPU path again, its records and cells are written
    /// over the old ones in its pool, and its views (their visible lists,
    /// draw arguments and bind groups) stay: the culling pass rewrites what
    /// they draw every frame. That skips releasing and placing the batch's
    /// ranges and views, the fixed cost of a replacement. False when it
    /// can't; the caller then makes the batch anew.
    fn replace_in_place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32, batch: &Batch) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.batching.never_in_place {
            return false;
        }
        let Some(old) = self.static_batches.get(id as usize).and_then(Option::as_ref) else {
            return false;
        };
        let Some(pooled) = &old.pooled else { return false };
        let same_levels = old.facing == batch.facing()
            && old.levels.len() == batch.levels.len() * if old.facing == BatchFacing::Mixed { 2 } else { 1 }
            && old.levels.iter().zip(&batch.levels).all(|(a, b)| {
                a.mesh == b.mesh
                    && a.min_distance.to_bits() == b.min_distance.to_bits()
                    && a.max_distance.to_bits() == b.max_distance.to_bits()
                    && a.camera == b.camera
                    && a.shadows == b.shadows
            })
            // A mesh remade in its slot since may have other parts.
            && old.arguments.iter().zip(&batch.levels).all(|(args, l)| {
                let parts = &self.resources.meshes[l.mesh.slot() as usize].parts;
                args.len() == parts.len() * 5
                    && args.as_chunks::<5>().0.iter().zip(parts).all(|(a, (r, _))| a[0] == r.end - r.start && a[2] == r.start)
            });
        let (o, n) = (&old.options, &batch.options);
        let same_options = o.cell_size.to_bits() == n.cell_size.to_bits()
            && o.max_distance.to_bits() == n.max_distance.to_bits()
            && o.cast_shadows == n.cast_shadows
            && o.bounced_light == n.bounced_light
            && o.tint == n.tint
            && o.culling == n.culling;
        if old.route != Route::Gpu
            || old.travels
            || batch.paths.is_some()
            || old.custom != batch.custom.is_some()
            || old.count as usize != batch.instances.len()
            || old.cells.len() != batch.cells.len()
            || old.parent != batch.parent
            || old.legacy_distance != batch.legacy_distance
            || !same_levels
            || !same_options
            || !self.wants_gpu(device, batch)
        {
            return false;
        }
        let (pool, at) = (pooled.pool, pooled.records.0);
        let Some(culling) = &mut self.static_culling else {
            return false;
        };
        let source = pool_block(batch);
        queue.uploading(Upload::StaticBatches).write_buffer(
            &culling.pools[pool].records.buffer,
            at,
            bytemuck::cast_slice(&source),
        );
        let probe_radii = self.batching.probe_radii.is_some();
        let made = self.static_batches[id as usize]
            .as_mut()
            .expect("invariant: checked to be live above");
        made.cells.clone_from(&batch.cells);
        made.min = batch.min;
        made.max = batch.max;
        made.distances = if shadow_bands(batch) {
            distance_quads(batch)
        } else {
            Vec::new()
        };
        if probe_radii {
            made.make_origin_radii();
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.batching.replaced_in_place += 1;
        }
        true
    }

    /// Whether the renderer would draw `batch` on the GPU path (`make_batch`
    /// also needs room for it in a pool).
    fn wants_gpu(&self, device: &wgpu::Device, batch: &Batch) -> bool {
        let can_compute = self.resources.storage_read.is_some() && GpuLimits::of(device).compute_culling();
        can_compute && self.prefers_gpu(batch)
    }

    /// Which path `batch` should take, if the device can cull on the GPU:
    /// what the game asked for decides; without a wish, the crossover.
    fn prefers_gpu(&self, batch: &Batch) -> bool {
        let count = batch.instances.len() as u32;
        match (self.batching.path, batch.options.culling) {
            (BatchPath::Gpu, _) => true,
            (BatchPath::Cpu, _) => false,
            (BatchPath::Auto, BatchCulling::PreferGpu) => true,
            (BatchPath::Auto, BatchCulling::PreferCpu) => false,
            // A path batch's instances move every frame: on the GPU path
            // a compute pass places them, where the CPU path places and
            // uploads every one of them.
            (BatchPath::Auto, _) if batch.paths.is_some() => true,
            // See-through instances blend in the order they are drawn:
            // the CPU path's is the batch's own, the same every frame.
            // Several distance levels stay on the CPU path at any size: the
            // compute pass tests every instance for every level and view,
            // where the CPU skips whole cells out of view or out of a band,
            // and it measured slower at every size up to a million
            // (`crates/ponko_bench/LOD_SPLIT.md`). The crossover below was
            // measured for single-level batches.
            (BatchPath::Auto, _) if batch.levels.len() > 1 => false,
            (BatchPath::Auto, _) => {
                let blends = batch.levels.iter().any(|l| self.blends(l.mesh.slot()));
                let triangles = |l: &InstanceLevel| -> u64 {
                    let parts = &self.resources.meshes[l.mesh.slot() as usize].parts;
                    parts.iter().map(|(r, _)| u64::from(r.end - r.start) / 3).sum()
                };
                let heaviest = batch.levels.iter().map(triangles).max().unwrap_or(0);
                // An instance cell counts its whole batch.
                let count = batch.route_count.max(count);
                !blends && (count >= GPU_BATCH_MIN || u64::from(count) * heaviest >= GPU_BATCH_TRIANGLES)
            }
        }
    }

    /// Draws again the shadow views the batches set since the last frame
    /// reach (their boxes before and after the change), culled as the
    /// batch culler culls: a box against the view's planes. Each view's
    /// planes are made once, whatever the number of changes.
    pub(super) fn flush_batch_shadows(&mut self) {
        if self.batching.shadow_boxes.is_empty() {
            return;
        }
        let boxes = &self.batching.shadow_boxes;
        self.shadow_cache.batch_changed(|view_proj| {
            let planes = planes(view_proj);
            boxes
                .iter()
                .any(|&(min, max)| intersects(min, max, &planes, Vec3::ZERO, 0.0, f32::INFINITY))
        });
        self.batching.shadow_boxes.clear();
    }

    /// Puts every live batch level in the order they are drawn in: by what
    /// their first part draws with (pipeline, then material), then by mesh.
    /// Levels next to each other then share pipelines and materials: a
    /// population of many kinds of one shader switches pipeline about once
    /// per pass, not once per kind. Done when a frame is prepared after
    /// batches or materials changed, so changing many batches in one frame
    /// orders them once.
    fn order_batches(&mut self) {
        let (mut order, mut meshes, mut rank) = (
            std::mem::take(&mut self.batching.order),
            std::mem::take(&mut self.batching.order_meshes),
            std::mem::take(&mut self.batching.order_rank),
        );
        // The meshes the levels draw, each with its key: few, next to the
        // levels (every instance cell is a batch row of its own).
        meshes.clear();
        rank.clear();
        rank.resize(self.resources.meshes.len(), u32::MAX);
        for level in self.static_batches.iter().flatten().flat_map(|b| &b.levels) {
            let slot = level.mesh.slot();
            if rank.get(slot as usize).is_some_and(|&r| r == u32::MAX) {
                rank[slot as usize] = 0;
                let key = (self.resources.meshes[slot as usize].parts.first()).map_or((0, 0, 0), |&(_, own)| {
                    let material = self.part_material(slot, 0, own);
                    let m = self.resources.material(material);
                    (m.shader, u32::from(m.double_sided), material)
                });
                meshes.push((key, slot, 0));
            }
        }
        meshes.sort_unstable();
        // Then the levels by their mesh's place, a counting sort: the rows
        // are visited in order, so each mesh's levels stay in (batch,
        // level) order, as a sort of the whole tuple would put them.
        for (i, m) in meshes.iter().enumerate() {
            rank[m.1 as usize] = i as u32;
        }
        let place = |slot: u32| rank.get(slot as usize).copied().filter(|&r| r != u32::MAX);
        for level in self.static_batches.iter().flatten().flat_map(|b| &b.levels) {
            if let Some(r) = place(level.mesh.slot()) {
                meshes[r as usize].2 += 1;
            }
        }
        // A mesh slot past the table (not made yet) goes last.
        let mut at = 0;
        for m in &mut meshes {
            (m.2, at) = (at, at + m.2);
        }
        order.clear();
        order.resize(at as usize, ((0, 0, 0), 0, 0, 0));
        let mut late = Vec::new();
        for (b, batch) in self.static_batches.iter().enumerate() {
            for (l, level) in batch.iter().flat_map(|b| b.levels.iter().enumerate()) {
                let slot = level.mesh.slot();
                match place(slot) {
                    Some(r) => {
                        let m = &mut meshes[r as usize];
                        order[m.2 as usize] = (m.0, slot, b as u32, l as u32);
                        m.2 += 1;
                    }
                    None => late.push(((0, 0, 0), slot, b as u32, l as u32)),
                }
            }
        }
        order.extend(late);
        let batching = &mut self.batching;
        (batching.order, batching.order_meshes, batching.order_rank) = (order, meshes, rank);
        batching.order_stale = false;
    }

    /// Refresh the batches using a material whose blend mode changed: the
    /// automatic ones may take the other path, and those on the CPU path
    /// start or stop drawing far to near (see `blend_order.rs`).
    pub fn refresh_batch_material(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material: u32,
        batches: &[Option<Batch>],
    ) {
        for (id, batch) in batches.iter().enumerate() {
            let Some(batch) = batch else { continue };
            let cpu = self
                .static_batches
                .get(id)
                .and_then(Option::as_ref)
                .is_some_and(|b| b.vertices.is_some() || b.shared_vertices.is_some());
            if (batch.options.culling == BatchCulling::Auto || cpu)
                && batch.levels.iter().any(|level| {
                    self.resources.meshes[level.mesh.slot() as usize]
                        .parts
                        .iter()
                        .any(|(_, m)| *m == material)
                })
            {
                self.set_instance_batch(device, queue, id as u32, Some(batch));
            }
        }
    }

    /// Picks the batch's path and uploads it there.
    fn make_batch(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32, batch: &Batch) -> StaticBatch {
        let count = batch.instances.len() as u32;
        let can_compute = self.resources.storage_read.is_some() && GpuLimits::of(device).compute_culling();
        let gpu = self.prefers_gpu(batch);
        let mut route = if !can_compute {
            Route::CpuNoCompute
        } else if gpu {
            Route::Gpu
        } else {
            Route::CpuSmall
        };
        // Said once per batch, not again when the game updates it.
        let quiet = self.batching.said.contains(&id);
        let custom = batch.custom.is_some();
        let mut pooled = None;
        if route == Route::Gpu {
            // Cells drawn together need each draw's first instance.
            #[cfg(any(test, feature = "test-support"))]
            let separate = self.batching.separate_cells;
            #[cfg(not(any(test, feature = "test-support")))]
            let separate = false;
            #[cfg(any(test, feature = "test-support"))]
            let ungrouped = self.batching.ungrouped_cells;
            #[cfg(not(any(test, feature = "test-support")))]
            let ungrouped = false;
            let shared = !separate && !ungrouped && device.features().contains(wgpu::Features::INDIRECT_FIRST_INSTANCE);
            let culling = self
                .static_culling
                .get_or_insert_with(|| Culling::new(device, shared, !separate));
            let travels = batch.paths.is_some();
            let bytes = 16 + u64::from(count) * record_bytes_of(custom, travels) + batch.cells.len() as u64 * CELL;
            let cells = batch.parent.is_some() && culling.cell_pools;
            let align = culling.pool_align(cells, custom);
            let most = traffic::most_bytes(device, wgpu::BufferUsages::STORAGE) as u64 / align * align;
            let fits = bytes.div_ceil(align) * align;
            match (fits <= most)
                .then(|| culling.place(device, queue, bytes, cells, custom))
                .flatten()
            {
                Some((pool, at)) => {
                    let source = pool_block(batch);
                    let pool_buffers = &mut culling.pools[pool];
                    queue.uploading(Upload::StaticBatches).write_buffer(
                        &pool_buffers.records.buffer,
                        at,
                        bytemuck::cast_slice(&source),
                    );
                    pool_buffers.batches += 1;
                    pool_buffers.used = true;
                    pool_buffers.idle = 0;
                    pooled = Some(Pooled {
                        pool,
                        records: (at, bytes),
                    });
                }
                None => {
                    if !quiet {
                        traffic::too_big(
                            &format!("instance batch {id}'s records"),
                            bytes as usize,
                            most as usize,
                            "it is culled on the CPU",
                        );
                    }
                    route = Route::CpuOverLimit;
                }
            }
        }
        let mut vertices = None;
        let mut shared_vertices = None;
        // Cells with custom values take buffers of their own (the shared
        // one has no room for the values next to its instances).
        if pooled.is_none() && batch.parent.is_some() && !custom {
            shared_vertices = self
                .batching
                .cell_vertices(device, queue, bytemuck::cast_slice(&batch.instances));
        }
        if pooled.is_none() && shared_vertices.is_none() {
            let bytes = u64::from(count) * VERTEX;
            let most = traffic::most_bytes(device, wgpu::BufferUsages::VERTEX);
            if bytes as usize <= most {
                vertices = Some(device.uploading(Upload::StaticBatches).create_buffer_init(
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("static instance vertices"),
                        contents: bytemuck::cast_slice(&batch.instances),
                        // Written again where one instance's emissive changes.
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    },
                ));
            } else {
                if !quiet {
                    traffic::too_big(
                        &format!("instance batch {id}'s instances"),
                        bytes as usize,
                        most,
                        "it is NOT DRAWN (split it into smaller batches)",
                    );
                }
                route = Route::Dropped;
            }
        }
        // The CPU path's custom values: a vertex buffer next to the
        // instances', read by the shaders that read them.
        let custom_vertices = match &batch.custom {
            Some(values) if vertices.is_some() => Some(device.uploading(Upload::StaticBatches).create_buffer_init(
                &wgpu::util::BufferInitDescriptor {
                    label: Some("static instance custom values"),
                    contents: bytemuck::cast_slice(values),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                },
            )),
            _ => None,
        };
        let said = &mut self.batching.said;
        match route {
            Route::CpuOverLimit | Route::Dropped if !quiet => said.push(id),
            Route::CpuOverLimit | Route::Dropped => {}
            _ => said.retain(|&said| said != id),
        }
        let cpu = vertices.is_some() || shared_vertices.is_some();
        let blend = (cpu && batch.levels.iter().any(|l| self.blends(l.mesh.slot())))
            .then(|| Box::new(BlendOrder::new(&batch.instances, batch.custom.as_deref())));
        let facing = batch.facing();
        let mut levels = batch.levels.clone();
        if facing == BatchFacing::Mixed {
            levels.extend_from_slice(&batch.levels);
        }
        let mirrored = if cpu && facing == BatchFacing::Mixed {
            let bits = |some: &[Instance3D]| (some.iter().rev()).fold(0, |bits, i| bits << 1 | u32::from(i.mirrored()));
            batch.instances.chunks(32).map(bits).collect()
        } else {
            Vec::new()
        };
        let arguments = levels
            .iter()
            .map(|l| {
                self.resources.meshes[l.mesh.slot() as usize]
                    .parts
                    .iter()
                    .flat_map(|(r, _)| [r.end - r.start, 0, r.start, 0, 0])
                    .collect()
            })
            .collect();
        let travels = pooled.is_some() && batch.paths.is_some();
        let gpu_paths = match (&pooled, &batch.paths, self.static_culling.as_mut()) {
            (Some(pooled), Some(state), Some(culling)) if travels => Some(Box::new(paths::GpuPaths::new(
                device,
                queue,
                culling,
                batch,
                state,
                (pooled.pool, pooled.records.0),
            ))),
            _ => None,
        };
        let mut made = StaticBatch {
            levels,
            facing,
            mirrored,
            vertices,
            custom_vertices,
            custom,
            travels,
            paths: gpu_paths,
            shared_vertices,
            parent: batch.parent,
            compute: pooled.is_some(),
            pooled,
            views: Vec::new(),
            view_of: Vec::new(),
            cells: if route == Route::Dropped {
                Vec::new()
            } else {
                batch.cells.clone()
            },
            min: batch.min,
            max: batch.max,
            visible: Vec::new(),
            seen: Vec::new(),
            // The CPU path culls with them; a batch whose shadows are cut
            // by distance keeps them on either path too, for telling
            // whether a moved camera changes what its shadows draw (see
            // `shadow_bands_hold`). 16 bytes an instance.
            // A path batch's instances on the GPU path are where the
            // compute pass put them: without distances its shadows are
            // drawn again whenever the camera moves, never too few.
            distances: if cpu || (shadow_bands(batch) && !travels) {
                distance_quads(batch)
            } else {
                Vec::new()
            },
            origin_radii: Vec::new(),
            spheres: (cpu && !batch.legacy_distance).then(|| batch.spheres.clone()),
            route,
            arguments,
            options: batch.options,
            legacy_distance: batch.legacy_distance,
            count,
            blend,
        };
        if self.batching.probe_radii.is_some() {
            made.make_origin_radii();
        }
        made
    }

    /// How the live batches are routed, and what the GPU-driven ones hold.
    #[doc(hidden)]
    pub fn instance_batch_stats(&self) -> InstanceBatchStats {
        let mut stats = InstanceBatchStats::default();
        for batch in self.static_batches.iter().flatten() {
            stats.batches += 1;
            stats.instances += u64::from(batch.count);
            match batch.route {
                Route::Gpu => {
                    stats.gpu_driven += 1;
                    stats.gpu_instances += u64::from(batch.count);
                }
                Route::CpuSmall => stats.cpu_small += 1,
                Route::CpuNoCompute => stats.cpu_no_compute += 1,
                Route::CpuOverLimit => stats.cpu_over_limit += 1,
                Route::Dropped => stats.dropped += 1,
            }
        }
        if let Some(culling) = &self.static_culling {
            // Emptied pools and pages keep their slots; memory is retired
            // after the grace period, and is included in pool_bytes until then.
            stats.pools = culling.pools.iter().filter(|p| p.batches > 0).count() as u32;
            stats.pages = culling
                .pools
                .iter()
                .flat_map(|p| &p.pages)
                .filter(|p| p.views > 0)
                .count() as u32;
            stats.pool_bytes = culling.pools.iter().map(Pool::bytes).sum();
        }
        stats.cull_dispatches = self.batching.dispatches;
        stats.cull_jobs = self.batching.jobs;
        stats.views_skipped = self.batching.skipped;
        stats
    }

    /// Batches of distance levels on the CPU path keep the radii global
    /// illumination's probe views cut by only while it is on: built for
    /// every such batch the first frame it is on (and for those made while
    /// it is), dropped once it was off for [`PROBE_RADII_FRAMES`]. Off, a
    /// frame costs one comparison here and nothing per instance.
    fn keep_probe_radii(batching: &mut Batching, batches: &mut [Option<StaticBatch>], gi_on: bool) {
        match (gi_on, &mut batching.probe_radii) {
            (true, Some(off)) => *off = 0,
            (true, None) => {
                batching.probe_radii = Some(0);
                for batch in batches.iter_mut().flatten() {
                    batch.make_origin_radii();
                }
            }
            (false, Some(off)) if *off + 1 < PROBE_RADII_FRAMES => *off += 1,
            (false, Some(_)) => {
                batching.probe_radii = None;
                for batch in batches.iter_mut().flatten() {
                    batch.origin_radii = Vec::new();
                }
            }
            (false, None) => {}
        }
    }

    /// Says a limit was hit, once until `clear` is called for it.
    fn report(reported: &mut u32, flag: u32, what: &str, needed: usize, most: usize, then: &str) {
        if *reported & flag == 0 {
            *reported |= flag;
            traffic::too_big(what, needed, most, then);
        }
    }

    pub(super) fn prepare_static(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &crate::three::Frame3D,
        camera: Vec3,
        occlusion: bool,
    ) {
        // Tests count what preparing the batches allocates in a real frame.
        #[cfg(any(test, feature = "test-support"))]
        let _batch_code = crate::three::test_alloc::marked();
        if self.batching.order_stale {
            self.order_batches();
        }
        // Shadow maps drawn while a limit left batch views out lack those
        // batches: once every view fits again they are drawn anew.
        if self.batching.skipped > 0 {
            // Decide before planning this frame's shadows. This also redraws
            // on the very first frame that fits, including dispatch limits.
            self.shadow_cache.invalidate();
        }
        if self.static_shadowless != frame.static_shadowless {
            self.shadow_cache.invalidate();
            self.static_shadowless.clear();
            self.static_shadowless.extend_from_slice(&frame.static_shadowless);
            self.batching.hot_stale = true;
        }
        self.refresh_hot();
        let targets = 1 + MAX_CASCADES + frame.light_views;
        // Global illumination's probes after the target cameras: their sun
        // shadow map, six face directions and six views per probe updated
        // (a budgeted number).
        let gi_views = frame
            .gi
            .as_deref()
            .filter(|_| self.frame_sources.gi)
            .map_or(&[][..], |g| &g.batch_views[..]);
        let gi_slot = targets + frame.views.len();
        let slots = gi_slot + gi_views.len();
        let probe = |slot: usize| slot.checked_sub(gi_slot).and_then(|k| gi_views[k].1);
        self.lists.gi_batch_slot = (!gi_views.is_empty()).then_some(gi_slot);
        let gi_on = frame.gi.is_some() && self.frame_sources.gi;
        Self::keep_probe_radii(&mut self.batching, &mut self.static_batches, gi_on);
        let batching = &mut self.batching;
        batching.slots.clear();
        for slot in 0..slots {
            let target_view = (targets..gi_slot).contains(&slot).then(|| &frame.views[slot - targets]);
            let (matrix, eye) = if slot == 0 {
                (frame.view_proj, camera)
            } else if slot <= MAX_CASCADES {
                (frame.sun_view_proj[slot - 1], camera)
            } else if slot < targets {
                let i = slot - 1 - MAX_CASCADES;
                (frame.lights.shadow_views[i], frame.lights.shadow_positions[i])
            } else if slot < gi_slot {
                let v = &frame.views[slot - targets];
                (v.view_proj, v.camera)
            } else {
                // Distance bands as the camera's, as sun cascades do.
                (gi_views[slot - gi_slot].0, camera)
            };
            batching.slots.push(SlotView {
                planes: planes(matrix),
                eye,
                isolated: target_view.is_some_and(|view| view.isolated),
                cull_box: target_view.and_then(|view| view.cull_box),
            });
        }
        let grid = frame
            .occlusion
            .as_ref()
            .filter(|_| occlusion)
            .and_then(|g| g.base().map(|b| (g, b)));
        // Whether the compute pass has the grid (the CPU path reads it itself).
        let mut gpu_grid = false;
        if let Some(cull) = &mut self.static_culling {
            // Global illumination's probes updated this frame, after the
            // views: the probes' face views of GPU-culled batches leave out
            // what is under a pixel from all of them (see `instances.wgsl`).
            let probes = gi_views.iter().skip(GI_BATCH_FACES).step_by(6).filter_map(|v| v.1);
            let probe_floats = probes.clone().count() * 4;
            cull.fit_views(device, slots + probe_floats.div_ceil(VIEW));
            let views = slots.min(cull.max_views);
            let probes_fit = views * VIEW + probe_floats <= cull.view_room * VIEW;
            let mut header = [0.0f32; 24];
            // Where the views start, after the header and the grid's room.
            header[20] = f32::from_bits(cull.grid_floats as u32);
            // Where the probes start, how many, and the size cut.
            header[21] = f32::from_bits((cull.grid_floats as usize + views * VIEW) as u32);
            header[22] = f32::from_bits(if probes_fit { (probe_floats / 4) as u32 } else { 0 });
            header[23] = crate::three::gi::GI_SMALLEST;
            if let Some((g, (_, _, depth))) = grid {
                let picture = g.picture(0);
                let depth: &[u8] = bytemuck::cast_slice(depth);
                if 96 + depth.len() as u64 <= cull.grid_floats * 4 {
                    header[0..4].copy_from_slice(&[picture.x, picture.y, g.camera.distance(camera), 1.0]);
                    header[4..20].copy_from_slice(&g.view_proj.to_cols_array());
                    cull.grid_mirror
                        .upload(queue, Upload::StaticBatches, &cull.occlusion, 96, depth);
                    gpu_grid = true;
                    batching.reported &= !GRID_TOO_BIG;
                } else {
                    Self::report(
                        &mut batching.reported,
                        GRID_TOO_BIG,
                        "the occlusion grid's depths for instance batches",
                        96 + depth.len(),
                        (cull.grid_floats * 4) as usize,
                        "GPU-driven batches are not occlusion culled (they draw more, never less)",
                    );
                }
            }
            let header = bytemuck::cast_slice(&header);
            cull.header_mirror
                .upload(queue, Upload::StaticBatches, &cull.occlusion, 0, header);
            cull.views.clear();
            for view in batching.slots.iter().take(cull.max_views) {
                for plane in view.planes {
                    cull.views.extend(plane.to_array());
                }
                cull.views.extend(view.eye.extend(0.0).to_array());
            }
            if probes_fit {
                for probe in probes {
                    cull.views.extend(probe.extend(0.0).to_array());
                }
            }
            cull.views_mirror.upload(
                queue,
                Upload::StaticBatches,
                &cull.occlusion,
                cull.grid_floats * 4,
                bytemuck::cast_slice(&cull.views),
            );
            // Nothing is culled until `finish_static` says what.
            for page in cull.pools.iter_mut().flat_map(|p| &mut p.pages) {
                (page.jobs, page.groups, page.scans) = (0, 0, 0);
            }
        }
        // A limit that no longer bites may be reported when it does again.
        if batching.skipped == 0 {
            batching.reported &= !SKIPPED_VIEW;
        }
        if !batching.clamped {
            batching.reported &= !TOO_MANY_GROUPS;
        }
        batching.clamped = false;
        if !batching.capped {
            batching.reported &= !TOO_MANY_VIEWS;
        }
        batching.capped = false;
        let max_views = self.static_culling.as_ref().map_or(usize::MAX, |c| c.max_views);
        (batching.skipped, batching.dispatches, batching.jobs, batching.far_cells) = (0, 0, 0, 0);
        let mut level_kinds = std::mem::take(&mut batching.level_kinds);
        let mut passing = std::mem::take(&mut batching.passing);
        let mut touched = std::mem::take(&mut batching.touched);
        for (row, slot_batch) in self.static_batches.iter_mut().enumerate() {
            let Some(batch) = slot_batch.as_mut() else {
                // A free row draws nothing and has nothing left to clear.
                touched[row] = false;
                continue;
            };
            // The whole-row test first, on the packed rows only: in which
            // views the row's sphere is, within its farthest band.
            let h = batching.hot[row];
            passing.clear();
            if h.live && !h.dropped {
                for (slot, view) in batching.slots.iter().enumerate() {
                    if view.isolated || (slot >= gi_slot && !h.in_probes) {
                        continue;
                    }
                    // The probes' sun shadow map is a shadow view too. Their
                    // faces' views: batches culled on the GPU take one per
                    // face direction (each of their views keeps a list as
                    // long as the batch), the others one per probe face.
                    if let Some(k) = slot.checked_sub(gi_slot)
                        && k > 0
                        && (k < GI_BATCH_FACES) != h.compute
                    {
                        continue;
                    }
                    let shadow = (slot > 0 && slot < targets) || slot == gi_slot;
                    if shadow && (!h.casts || (slot <= MAX_CASCADES && slot > frame.cascades)) {
                        continue;
                    }
                    let kind = usize::from(shadow);
                    let distance = h.center.distance(view.eye);
                    // Nothing farther than its light's range casts into a
                    // light's shadow view.
                    let light_range = (slot > MAX_CASCADES && slot < targets)
                        .then(|| frame.lights.shadow_ranges.get(slot - 1 - MAX_CASCADES).copied())
                        .flatten()
                        .unwrap_or(f32::INFINITY);
                    if h.kinds & (1 << kind) == 0
                        || distance - h.radius > h.reach[kind].min(light_range)
                        || !view
                            .planes
                            .iter()
                            .all(|p| p.truncate().dot(h.center) + p.w >= -h.radius)
                        || !view.in_cull_box(h.min, h.max)
                    {
                        continue;
                    }
                    passing.push(slot as u32);
                }
            }
            // In no view now and in none last frame: nothing to draw and
            // nothing left to clear.
            let seen_before = std::mem::replace(&mut touched[row], !passing.is_empty());
            if passing.is_empty() && !seen_before {
                continue;
            }
            for view in &mut batch.views {
                view.active = false;
            }
            if batch.route == Route::Dropped {
                continue;
            }
            if !batch.compute {
                while batch.visible.len() < slots * batch.levels.len() {
                    batch.visible.push(Vec::new());
                    batch.seen.push((None, false));
                }
            }
            for seen in &mut batch.seen {
                seen.1 = false;
            }
            // The batch's bounds as a sphere (as `intersects` takes them),
            // which levels the camera and the shadow views draw (bit 0 and
            // bit 1 by level), and how far each reaches: worked out once for
            // all its views.
            let center = (batch.min + batch.max) * 0.5;
            let radius = (batch.max - batch.min).length() * 0.5;
            level_kinds.clear();
            let mut reach = [0.0f32; 2];
            for l in &batch.levels {
                // Ascending (see `Frame3D::static_shadowless`).
                let shadows = l.shadows && frame.static_shadowless.binary_search(&l.mesh.slot()).is_err();
                level_kinds.push(u8::from(l.camera) | u8::from(shadows) << 1);
                for (kind, on) in [l.camera, shadows].into_iter().enumerate() {
                    if on {
                        reach[kind] = reach[kind].max(l.max_distance);
                    }
                }
            }
            for &slot in &passing {
                let slot = slot as usize;
                let shadow = (slot > 0 && slot < targets) || slot == gi_slot;
                let view = batching.slots[slot];
                // Whole-batch rejection precedes jobs, cell tests and draws.
                let kind = usize::from(shadow);
                let enabled = |level: usize| level_kinds[level] & (1 << kind) != 0;
                let far = if batch.legacy_distance {
                    batch.options.max_distance
                } else {
                    reach[kind]
                };
                // In the view and within the farthest band: each level's
                // band is then a test of the distance alone.
                let distance = center.distance(view.eye);
                let within = |(near, far): (f32, f32)| distance - radius <= far && distance + radius >= near;
                if !(0..batch.levels.len()).any(enabled)
                    || !within((0.0, far))
                    || !view.planes.iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
                    || !view.in_cull_box(batch.min, batch.max)
                {
                    continue;
                }
                for level in 0..batch.levels.len() {
                    let l = &batch.levels[level];
                    if !enabled(level) {
                        continue;
                    }
                    let band = if batch.legacy_distance {
                        (0.0, batch.options.max_distance)
                    } else {
                        (l.min_distance, l.max_distance)
                    };
                    // `intersects` with the view already passed above.
                    if !within(band) {
                        continue;
                    }
                    if batch.pooled.is_some() && slot >= max_views {
                        // The culling pass has no room for this view.
                        batching.skipped += 1;
                        batching.capped = true;
                        if batching.reported & TOO_MANY_VIEWS == 0 {
                            batching.reported |= TOO_MANY_VIEWS;
                            traffic::too_many(
                                "views (cameras and shadow views) culling instance batches in one frame",
                                slots as u64,
                                max_views as u64,
                                "GPU-driven batches are NOT DRAWN in the views past it",
                            );
                        }
                        continue;
                    }
                    if let (Some(culling), Some(pooled)) = (&mut self.static_culling, &batch.pooled) {
                        let index = match batch.view_index(slot, level) {
                            Some(index) => Some(index),
                            None => {
                                let visibility = (2 * u64::from(batch.count)
                                    + batch.cells.len() as u64
                                    + batch.cells.len().div_ceil(64) as u64
                                    + 1)
                                    * 4;
                                let arguments: &[u8] = bytemuck::cast_slice(&batch.arguments[level]);
                                // A cell's view joins its batch's other cells'.
                                let grouped = batch.parent.and_then(|parent| {
                                    let mesh = batch.levels[level].mesh.slot();
                                    culling.place_cell_view(
                                        device,
                                        queue,
                                        (pooled.pool, parent, mesh),
                                        (slot, level, batch.level_facing(level).0),
                                        visibility,
                                        &batch.arguments[level],
                                    )
                                });
                                let placed = match grouped {
                                    Some(_) => None,
                                    None => culling.place_view(
                                        device,
                                        queue,
                                        pooled.pool,
                                        visibility,
                                        arguments.len() as u64,
                                    ),
                                };
                                if let Some((page, at, g, column)) = grouped {
                                    let index = batch.add_view(BatchView {
                                        read: None,
                                        page,
                                        visibility: (at, visibility),
                                        args: 0,
                                        group: Some((g, column)),
                                        band,
                                        slot,
                                        level,
                                        active: false,
                                    });
                                    Some(index)
                                } else {
                                    match placed {
                                        Some((page, at, args)) => {
                                            queue.uploading(Upload::StaticBatches).write_buffer(
                                                &culling.pools[pooled.pool].pages[page].args.buffer,
                                                args,
                                                arguments,
                                            );
                                            Some(batch.add_view(BatchView {
                                                read: None,
                                                page,
                                                visibility: (at, visibility),
                                                args,
                                                group: None,
                                                band,
                                                slot,
                                                level,
                                                active: false,
                                            }))
                                        }
                                        None => {
                                            // Its records fit a buffer, so its list
                                            // does: only a mesh of a million parts
                                            // gets here.
                                            batching.skipped += 1;
                                            Self::report(
                                                &mut batching.reported,
                                                SKIPPED_VIEW,
                                                "an instance batch's visible list and draw arguments for one view",
                                                (visibility + arguments.len() as u64) as usize,
                                                traffic::most_bytes(device, wgpu::BufferUsages::STORAGE),
                                                "the batch is NOT DRAWN in that view",
                                            );
                                            None
                                        }
                                    }
                                }
                            }
                        };
                        if let Some(index) = index {
                            let view = &mut batch.views[index];
                            view.active = true;
                            view.band = band;
                        }
                    } else {
                        let index = slot * batch.levels.len() + level;
                        // The depth grid changes every frame; without it
                        // the view and the band decide the list alone.
                        let key = (slot != 0 || grid.is_none()).then_some((view, band));
                        if key.is_none() || batch.seen[index].0 != key {
                            let mut runs = std::mem::take(&mut batch.visible[index]);
                            runs.clear();
                            let hides = |min: Vec3, max: Vec3| {
                                slot == 0 && grid.is_some_and(|(g, _)| g.hides(min, max, camera))
                            };
                            #[cfg(any(test, feature = "test-support"))]
                            let probe_cells = probe(slot).filter(|_| !batching.no_far_cells);
                            #[cfg(not(any(test, feature = "test-support")))]
                            let probe_cells = probe(slot);
                            cull_cells(
                                batch,
                                &mut runs,
                                &view,
                                band,
                                hides,
                                probe_cells,
                                &mut batching.far_cells,
                            );
                            if let Some(probe) = probe(slot) {
                                keep_probe_visible(batch, &mut runs, &mut batching.probe_runs, &view, probe);
                            }
                            if let (mirrored, true) = batch.level_facing(level) {
                                keep_facing(batch, &mut runs, &mut batching.probe_runs, mirrored);
                            }
                            batch.visible[index] = runs;
                            batching.built = batching.built.wrapping_add(1);
                            if slot == 0
                                && let Some(order) = &mut batch.blend
                            {
                                order.invalidate();
                            }
                        }
                        batch.seen[index] = (key, true);
                    }
                }
            }
            // A view that draws nothing this frame has an empty list.
            for (index, (runs, seen)) in batch.visible.iter_mut().zip(&mut batch.seen).enumerate() {
                if !seen.1 {
                    if index < batch.levels.len()
                        && !runs.is_empty()
                        && let Some(order) = &mut batch.blend
                    {
                        order.invalidate();
                    }
                    runs.clear();
                    seen.0 = None;
                }
            }
            // See-through instances in the main view, far to near.
            if let (Some(order), Some(eye)) = (&mut batch.blend, batching.slots.first().map(|s| s.eye)) {
                let levels = batch.levels.len().min(batch.visible.len());
                order.prepare(device, queue, &batch.visible[..levels], eye);
            }
        }
        batching.level_kinds = level_kinds;
        batching.passing = passing;
        batching.touched = touched;
        batching.occlusion = occlusion && gpu_grid;
        batching.join_cell_runs(&self.static_batches, slots);
        // Also runs on an entirely empty scene, which can return before
        // finish_static (there are then no passes to record).
        self.retire_static(device);
    }

    /// Writes the culling pass's work for this frame: each page's jobs,
    /// and the bind groups the pass and the draws use. After the shadow
    /// views to redraw are known.
    pub(super) fn finish_static(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.finish_static_culling(device, queue);
        self.bind_instance_paths(device);
        self.list_static_draws();
    }

    /// Brings `Batching::hot` up to date: every row when it is stale, else
    /// the rows set since the last frame. A row worked out again counts as
    /// seen last frame, so its old lists and views are cleared.
    fn refresh_hot(&mut self) {
        let batching = &mut self.batching;
        let rows = self.static_batches.len();
        let shadowless = &self.static_shadowless;
        let of = |b: &Option<StaticBatch>| b.as_ref().map_or(HotRow::default(), |b| HotRow::of(b, shadowless));
        if batching.hot_stale || batching.hot.len() > rows {
            batching.hot.clear();
            batching.hot.extend(self.static_batches.iter().map(of));
            batching.touched.clear();
            batching.touched.resize(rows, true);
            batching.hot_stale = false;
        } else {
            batching.hot.resize(rows, HotRow::default());
            batching.touched.resize(rows, true);
            for &id in &batching.hot_rows {
                if let Some(b) = self.static_batches.get(id as usize) {
                    batching.hot[id as usize] = of(b);
                    batching.touched[id as usize] = true;
                }
            }
        }
        batching.hot_rows.clear();
    }

    /// Lists, per view slot, the batch levels that draw anything there this
    /// frame, in draw order (see `order_batches`). A view's passes then go
    /// through those alone: with many instance cells most levels of most
    /// batch rows draw nothing in a view (out of it, or another cell of
    /// their group draws them), and looking at each of them again in every
    /// pass cost more than drawing.
    fn list_static_draws(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        let _batch_code = crate::three::test_alloc::marked();
        let slots = self.batching.slots.len();
        let mut lists = std::mem::take(&mut self.batching.draw_lists);
        for list in &mut lists {
            list.clear();
        }
        if lists.len() < slots {
            lists.resize_with(slots, Vec::new);
        }
        let culling = self.static_culling.as_ref();
        for &(_, _, b, level) in &self.batching.order {
            // A row in no view this frame draws nothing (see `prepare_static`).
            if !self.batching.touched.get(b as usize).copied().unwrap_or(true) {
                continue;
            }
            let Some(batch) = self.static_batches.get(b as usize).and_then(Option::as_ref) else {
                continue;
            };
            let l = level as usize;
            if l >= batch.levels.len() {
                continue;
            }
            if batch.compute {
                // A batch has one view per slot and level (see `prepare_static`):
                // those `StaticBatch::view` finds.
                for v in &batch.views {
                    if v.level != l || v.slot >= slots || !v.active || (v.read.is_none() && v.group.is_none()) {
                        continue;
                    }
                    // A cell group is drawn whole, by its leader's draw.
                    if let (Some((g, _)), Some(_), Some(culling)) = (v.group, &batch.pooled, culling) {
                        let drawn = culling.groups[g].as_ref().is_some_and(|group| {
                            group.leader == Some(b as usize) && !group.broken && group.read.is_some()
                        });
                        if !drawn {
                            continue;
                        }
                    }
                    lists[v.slot].push((b, level));
                }
            } else {
                for (slot, list) in lists.iter_mut().enumerate().take(slots) {
                    // The CPU path's cells of one mesh and level are drawn
                    // by the first one's draw (see `join_cell_runs`).
                    let joined =
                        batch.shared_vertices.is_none() || self.batching.joined_runs(slot, b as usize, l).is_some();
                    if batch.draws(slot, l) && joined {
                        list.push((b, level));
                    }
                }
            }
        }
        self.batching.draw_lists = lists;
    }

    /// The culling half of [`finish_static`](Self::finish_static): the
    /// GPU-driven batches' jobs for this frame's views.
    fn finish_static_culling(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        #[cfg(any(test, feature = "test-support"))]
        let _batch_code = crate::three::test_alloc::marked();
        let batching = &mut self.batching;
        batching.dispatches = 0;
        batching.jobs = 0;
        let (Some(culling), Some(storage_read)) = (&mut self.static_culling, &self.resources.storage_read) else {
            return;
        };
        for page in culling.pools.iter_mut().flat_map(|p| &mut p.pages) {
            page.table.clear();
            (page.jobs, page.groups, page.scans) = (0, 0, 0);
        }
        let targets = 1 + MAX_CASCADES + self.lists.light_views;
        let (redrawn, light_kept) = (self.lists.redrawn, self.shadow_cache.light_kept);
        // A shadow view kept from an earlier frame draws nothing: no job.
        let culled = |slot: usize| {
            slot == 0
                || slot >= targets
                || if slot <= MAX_CASCADES {
                    redrawn & (1 << (slot - 1)) != 0
                } else {
                    light_kept & (1 << (slot - 1 - MAX_CASCADES)) == 0
                }
        };
        // What one dispatch's three dimensions reach, and the reset's one.
        let (side, max_groups) = (culling.side, culling.max_groups);
        let most_groups = u64::from(side) * u64::from(side) * u64::from(max_groups);
        let most_jobs = u64::from(max_groups) * 64;
        let occlusion = batching.occlusion;
        // The probes' face views (global illumination) cut by size.
        let probe_faces = self.lists.gi_batch_slot.map_or(0..0, |gi| gi + 1..gi + GI_BATCH_FACES);
        #[cfg(any(test, feature = "test-support"))]
        let probe_faces = if batching.no_probe_cut { 0..0 } else { probe_faces };
        #[cfg(any(test, feature = "test-support"))]
        let far_cells = !batching.no_far_cells;
        #[cfg(not(any(test, feature = "test-support")))]
        let far_cells = true;
        // Each cell group is drawn by the first batch row with an active
        // view in it (see `CellGroup`).
        for group in culling.groups.iter_mut().flatten() {
            (group.leader, group.broken) = (None, false);
        }
        for (b, batch) in self.static_batches.iter().enumerate() {
            for view in batch.iter().flat_map(|batch| &batch.views) {
                if let (true, Some((g, _))) = (view.active, view.group) {
                    let group = culling.groups[g]
                        .as_mut()
                        .expect("invariant: a view in a group keeps it alive until the view is released");
                    group.leader.get_or_insert(b);
                }
            }
        }
        for batch in self.static_batches.iter_mut().flatten() {
            let Some(pooled) = &batch.pooled else { continue };
            let pool = &mut culling.pools[pooled.pool];
            let block = (pooled.records.0 / 16) as u32;
            let cells = batch.cells.len() as u32;
            let (facing, own_levels) = (batch.facing, batch.levels.len());
            for view in batch.views.iter_mut() {
                let page = &mut pool.pages[view.page];
                let group = view.group.map(|(g, column)| {
                    (
                        culling.groups[g]
                            .as_mut()
                            .expect("invariant: a view in a group keeps it alive until the view is released"),
                        column,
                    )
                });
                if !view.active {
                    // A cell left out of a drawn group's view this frame
                    // draws nothing in it: a job of no cells zeroes its
                    // instance counts.
                    if let Some((group, column)) = group
                        && group.leader.is_some()
                        && culled(view.slot)
                    {
                        if u64::from(page.jobs) >= most_jobs {
                            group.broken = true;
                            batching.skipped += 1;
                            batching.clamped = true;
                            continue;
                        }
                        let flags = GROUPED | (group.columns << 8);
                        page.table.extend([
                            block,
                            (view.visibility.0 / 4) as u32,
                            (group.column_args(column) / 4) as u32,
                            group.parts(),
                            page.groups,
                            0,
                            view.slot as u32,
                            flags,
                            0,
                            0,
                            page.scans,
                            0,
                        ]);
                        page.jobs += 1;
                    }
                    continue;
                }
                let generations = [pool.records.generation, page.visibility.generation];
                if group.is_none() && view.read.as_ref().is_none_or(|(_, made)| *made != generations) {
                    // A cell's block in a cell pool needn't start on a
                    // binding offset: its list indexes the whole buffer.
                    let records = if pool.cells {
                        pool.records.buffer.as_entire_binding()
                    } else {
                        range(&pool.records.buffer, pooled.records)
                    };
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: None,
                        layout: storage_read,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: records,
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: range(&page.visibility.buffer, view.visibility),
                            },
                        ],
                    });
                    view.read = Some((group, generations));
                }
                if !culled(view.slot) {
                    continue;
                }
                if u64::from(page.groups) + u64::from(cells) > most_groups || u64::from(page.jobs) >= most_jobs {
                    // Not culled, so not drawn: its counts would be stale.
                    view.active = false;
                    if let Some((group, _)) = group {
                        group.broken = true;
                    }
                    batching.skipped += 1;
                    batching.clamped = true;
                    if batching.reported & TOO_MANY_GROUPS == 0 {
                        batching.reported |= TOO_MANY_GROUPS;
                        traffic::too_many(
                            "instance batches' cells to cull in one dispatch",
                            u64::from(page.groups) + u64::from(cells),
                            most_groups,
                            "the batch views past it are NOT DRAWN (use bigger cells or fewer batches)",
                        );
                    }
                    continue;
                }
                let mut flags = u32::from(batch.legacy_distance)
                    | (u32::from(view.slot == 0 && occlusion) << 1)
                    | (u32::from(probe_faces.contains(&view.slot)) << 2)
                    | (u32::from(probe_faces.contains(&view.slot) && far_cells) << 3);
                flags |= match facing.of_level(view.level, own_levels) {
                    (true, true) => ONLY_MIRRORED,
                    (false, true) => ONLY_PLAIN,
                    _ => 0,
                };
                let mut args = view.args;
                if let Some((group, column)) = group {
                    flags |= GROUPED | (group.columns << 8);
                    args = group.column_args(column);
                } else if pool.cells {
                    flags |= GROUPED | (1 << 8);
                }
                page.table.extend([
                    block,
                    (view.visibility.0 / 4) as u32,
                    (args / 4) as u32,
                    (batch.arguments[view.level].len() / 5) as u32,
                    page.groups,
                    cells,
                    view.slot as u32,
                    flags,
                    view.band.0.to_bits(),
                    view.band.1.to_bits(),
                    page.scans,
                    cells.div_ceil(64),
                ]);
                page.jobs += 1;
                page.groups += cells;
                page.scans += cells.div_ceil(64);
            }
        }
        // The groups drawn this frame read the whole records and
        // visibility buffers: one bind group per page, which its groups share.
        for group in culling.groups.iter_mut().flatten().filter(|g| g.leader.is_some()) {
            let pool = &mut culling.pools[group.pool];
            let records = (&pool.records.buffer, pool.records.generation);
            let page = &mut pool.pages[group.page];
            let generations = [records.1, page.visibility.generation];
            if page.group_read.as_ref().is_none_or(|(_, made)| *made != generations) {
                let group_read = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("instance cell groups"),
                    layout: storage_read,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: records.0.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: page.visibility.buffer.as_entire_binding(),
                        },
                    ],
                });
                page.group_read = Some((group_read, generations));
            }
            if group.read.as_ref().is_none_or(|(_, made)| *made != generations) {
                group.read = page.group_read.clone();
            }
        }
        let frame_generation = culling.frame_generation;
        for pool in &mut culling.pools {
            for page in pool.pages.iter_mut().filter(|p| p.jobs > 0) {
                let at = page.table_at.0;
                if page.mirrored != (page.visibility.generation, at) {
                    page.mirrored = (page.visibility.generation, at);
                    page.root_mirror.forget();
                    page.table_mirror.forget();
                }
                let root = [page.jobs, (at / 4) as u32, page.groups, side, page.scans, 0, 0, 0];
                let buffer = &page.visibility.buffer;
                page.root_mirror
                    .upload(queue, Upload::StaticBatches, buffer, 0, bytemuck::cast_slice(&root));
                page.table_mirror.upload(
                    queue,
                    Upload::StaticBatches,
                    buffer,
                    at,
                    bytemuck::cast_slice(&page.table),
                );
                let generations = [
                    pool.records.generation,
                    page.visibility.generation,
                    page.args.generation,
                    frame_generation,
                ];
                if page.bind.as_ref().is_none_or(|(_, made)| *made != generations) {
                    let buffers = [
                        &pool.records.buffer,
                        &page.visibility.buffer,
                        &page.args.buffer,
                        &culling.occlusion,
                    ];
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: None,
                        layout: &culling.layout,
                        entries: &[0, 1, 2, 3].map(|i| wgpu::BindGroupEntry {
                            binding: i as u32,
                            resource: buffers[i].as_entire_binding(),
                        }),
                    });
                    page.bind = Some((group, generations));
                }
                batching.dispatches += 1;
                batching.jobs += page.jobs;
            }
        }
    }

    fn retire_static(&mut self, device: &wgpu::Device) {
        self.batching.retire_cell_vertices();
        let Some(culling) = &mut self.static_culling else {
            return;
        };
        // After a short grace period, return memory nothing uses any more:
        // a page whose views are all gone and a pool whose batches are. The slots stay (views and
        // batches hold their indices) with buffers of the smallest size.
        // Here, not when a batch is freed: an updated batch has taken its
        // place again by now.
        let align = culling.align;
        let aligns = [false, true].map(|custom| culling.pool_align(true, custom));
        for pool in &mut culling.pools {
            if pool.batches == 0 {
                if pool.used {
                    pool.idle += 1;
                    if pool.idle >= EMPTY_FRAMES {
                        let (cells, custom) = (pool.cells, pool.custom);
                        let at = if cells { aligns[usize::from(custom)] } else { align };
                        *pool = Pool::new(device, at, 0, cells, custom);
                    }
                }
                continue;
            }
            for page in &mut pool.pages {
                if page.views == 0 && page.used {
                    page.idle += 1;
                    if page.idle >= EMPTY_FRAMES {
                        *page = Page::new(device, align, 0);
                    }
                }
            }
        }
    }

    pub(super) fn cull_static<'t>(&self, encoder: &mut wgpu::CommandEncoder, time: &PassTimer<'_, 't>) {
        let Some(cull) = &self.static_culling else {
            return;
        };
        super::passes::mark("static cull");
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("static instance cull"),
            timestamp_writes: time("static instance cull").map(|t| wgpu::ComputePassTimestampWrites {
                query_set: t.query_set,
                beginning_of_pass_write_index: t.beginning_of_pass_write_index,
                end_of_pass_write_index: t.end_of_pass_write_index,
            }),
        });
        // Path batches' instances where they are this frame, first.
        if let Some(pass_paths) = &cull.paths {
            for batch in self.static_batches.iter().flatten() {
                if let Some(paths) = &batch.paths {
                    paths.dispatch(&mut pass, pass_paths);
                }
            }
        }
        for page in cull.pools.iter().flat_map(|p| &p.pages) {
            let Some((bind, _)) = page.bind.as_ref().filter(|_| page.jobs > 0) else {
                continue;
            };
            pass.set_bind_group(0, bind, &[]);
            let side = cull.side;
            let rows = page.groups.div_ceil(side);
            pass.set_pipeline(&cull.pipeline);
            pass.dispatch_workgroups(page.groups.min(side), rows.min(side), rows.div_ceil(side));
            pass.set_pipeline(&cull.scan);
            let scan_rows = page.scans.div_ceil(side);
            pass.dispatch_workgroups(page.scans.min(side), scan_rows.min(side), scan_rows.div_ceil(side));
            pass.set_pipeline(&cull.prefix);
            pass.dispatch_workgroups(page.jobs.div_ceil(64), 1, 1);
            pass.set_pipeline(&cull.scatter);
            pass.dispatch_workgroups(page.groups.min(side), rows.min(side), rows.div_ceil(side));
        }
    }

    /// Draws every batch's levels that `view` sees, for one pass. Batches
    /// of one mesh are drawn together, so the mesh's buffers, pipeline
    /// and material are bound once for all of them; the transparent pass
    /// keeps the batches' own order.
    pub(super) fn draw_static(&self, pass: &mut wgpu::RenderPass<'_>, kind: Kind, view: usize) {
        let n = self.draw_static_counted(pass, kind, view, true);
        self.state_counters.add(&n);
    }

    /// [`Self::draw_static`], returning what it recorded uncounted; with
    /// `sorted` false the main view's see-through batches drawn far to
    /// near are left out (the see-through list draws them, see
    /// `draw_order.rs`).
    pub(super) fn draw_static_counted(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        kind: Kind,
        view: usize,
        sorted: bool,
    ) -> StateChanges {
        if self.batching.order.is_empty() {
            return StateChanges::default();
        }
        crate::profile_scope!("render/record/batches");
        // Tests count what this code allocates itself (see `gpu!`).
        #[cfg(any(test, feature = "test-support"))]
        let _batch_code = crate::three::test_alloc::marked();
        let mut state = BatchDraws::default();
        if kind.see_through() {
            for (b, batch) in self.static_batches.iter().enumerate() {
                // The main view draws a see-through batch far to near.
                if view == 0
                    && let Some(order) = batch
                        .as_ref()
                        .filter(|b| b.sorted_see_through())
                        .and_then(|b| b.blend.as_ref())
                {
                    if sorted {
                        for &(level, start, count) in &order.runs {
                            let sorted = Some((start, count));
                            self.draw_batch_level(pass, &mut state, kind, view, b, level as usize, sorted);
                        }
                    }
                    continue;
                }
                for level in 0..batch.as_ref().map_or(0, |b| b.levels.len()) {
                    self.draw_batch_level(pass, &mut state, kind, view, b, level, None);
                }
            }
        } else {
            let draws = self.batching.draw_lists.get(view).map_or(&[][..], Vec::as_slice);
            for &(b, level) in draws {
                self.draw_batch_level(pass, &mut state, kind, view, b as usize, level as usize, None);
            }
        }
        self.shaders.cache.counters.looked_up(u64::from(state.lookups));
        state.n
    }

    /// Instances `start..start + count` of see-through batch `b`'s
    /// far-to-near copy, all of level `level`, in the main view: a stretch
    /// of the see-through list (see `draw_order.rs`), with what the list's
    /// earlier batch draws left bound in `binds`. Returns what it recorded.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_see_through_stretch(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        binds: &mut BatchBinds,
        kind: Kind,
        b: usize,
        level: usize,
        (start, count): (u32, u32),
    ) -> StateChanges {
        (binds.n, binds.lookups) = (StateChanges::default(), 0);
        self.draw_batch_level(pass, binds, kind, 0, b, level, Some((start, count)));
        self.shaders.cache.counters.looked_up(u64::from(binds.lookups));
        binds.n
    }

    /// Draws level `level` of batch `b` in view `slot`: its visible
    /// instances, or with `sorted` that (start, count) of its far-to-near
    /// copy (see `blend_order.rs`).
    #[allow(clippy::too_many_arguments)]
    fn draw_batch_level(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        state: &mut BatchDraws,
        kind: Kind,
        slot: usize,
        b: usize,
        level: usize,
        sorted: Option<(u32, u32)>,
    ) {
        let Some(batch) = &self.static_batches[b] else { return };
        // A batch replaced since the frame's order was made may have fewer levels.
        let Some(run_level) = batch.levels.get(level) else {
            return;
        };
        let run_mesh = run_level.mesh.slot();
        let Some(mesh) = self.resources.meshes.get(run_mesh as usize) else {
            return;
        };
        let Some((vertices, indices)) = mesh.buffers(&self.resources.mesh_arena) else {
            return;
        };
        if !batch.draws(slot, level) {
            return;
        }
        // The CPU path's cells of one mesh and level are drawn together, by
        // the first one's draw (see `join_cell_runs`); the transparent pass
        // keeps each batch's own order.
        let joined = if batch.shared_vertices.is_some() && sorted.is_none() && !kind.see_through() {
            match self.batching.joined_runs(slot, b, level) {
                Some(runs) => Some(runs),
                None => return,
            }
        } else {
            None
        };
        let n = &mut state.n;
        let pooled = batch
            .view(slot, level)
            .zip(batch.pooled.as_ref())
            .zip(self.static_culling.as_ref());
        // A cell group is drawn whole, by its leader's draw.
        let group = pooled.and_then(|((v, _), culling)| {
            v.group.map(|(g, _)| {
                culling.groups[g]
                    .as_ref()
                    .expect("invariant: a view in a group keeps it alive until the view is released")
            })
        });
        if let Some(group) = group
            && (group.leader != Some(b) || group.broken || group.read.is_none())
        {
            return;
        }
        // Set once per level, whatever its parts and materials.
        let mut level_bound = false;
        // The CPU path's custom values, next to the instances it draws.
        let custom_values = match sorted {
            Some(_) => batch.blend.as_ref().and_then(|o| o.custom_buffer.as_ref()),
            None => batch.custom_vertices.as_ref(),
        };
        for (part, (range, material)) in mesh.parts.iter().enumerate() {
            let material = self.part_material(run_mesh, part, *material);
            let m = self.resources.material(material);
            let Some(role) = self.draw_role(kind, material, m) else {
                continue;
            };
            let shader = &self.shaders.sets[m.shader as usize];
            // Batches have no buffer of the game's: only time moves them,
            // and a path batch's compute pass (its records hold where its
            // instances were in the last frame).
            if kind == Kind::VelocityStill
                && !super::record::still_moves(shader, false)
                && !batch.paths.as_ref().is_some_and(|p| p.moving)
            {
                continue;
            }
            // CPU-path instances with custom values draw with the shader's
            // variant that reads them from their buffer, where it has one.
            let shared = mesh.gpu_buffer.is_some() || batch.compute;
            let instancing = if !shared && custom_values.is_some() && shader.builder.custom {
                Instancing::Custom
            } else {
                Instancing::of(false, shared)
            };
            let variant = ShaderVariant::new(Sides::of(m.double_sided), instancing).facing(batch.level_facing(level).0);
            let variant = Self::seen_variant(shader, kind, role, variant);
            state.lookups += 1;
            let Some(pipeline) = self.draw_pipeline(shader, material, variant, kind, role) else {
                continue;
            };
            if state.pipeline != Some(pipeline as *const _) {
                gpu!(pass.set_pipeline(pipeline));
                n.pipelines += 1;
                state.pipeline = Some(pipeline as *const _);
            }
            if let Some(reference) = self.stencil.reference(material) {
                // Batches draw after the models, whose last reference is unknown here.
                gpu!(pass.set_stencil_reference(reference));
            }
            let buffer_key = if mesh.allocation.is_some() {
                0
            } else {
                self.base(run_mesh) + 1
            };
            if state.mesh != buffer_key {
                gpu!(pass.set_vertex_buffer(0, vertices.slice(..)));
                gpu!(pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32));
                n.vertex_buffers += 1;
                n.index_buffers += 1;
                state.mesh = buffer_key;
            }
            if state.material != material {
                gpu!(pass.set_bind_group(1, m.bind_group_for(shader.height_slot), &[]));
                n.bind_groups += 1;
                state.material = material;
            }
            if let Some(((v, pooled), culling)) = pooled {
                if !level_bound {
                    // Records of six vec4s, seven with custom values, three
                    // more with the last frame's transform.
                    let marker = marker_at(batch.custom, batch.travels);
                    if state.marker != Some(marker) {
                        let at = marker * VERTEX;
                        gpu!(pass.set_vertex_buffer(1, culling.marker.slice(at..at + VERTEX)));
                        n.vertex_buffers += 1;
                        (state.marker, state.instances) = (Some(marker), None);
                    }
                    if let Some((read, _)) = group.map_or(v.read.as_ref(), |g| g.read.as_ref())
                        && state.read.as_ref() != Some(read)
                    {
                        gpu!(pass.set_bind_group(3, read, &[]));
                        n.bind_groups += 1;
                        state.dummy = false;
                        state.read = Some(read.clone());
                    }
                    level_bound = true;
                }
                // Neighbouring parts of one material: one multi-draw.
                if part > 0 && mesh.parts[part - 1].1 == mesh.parts[part].1 {
                    continue;
                }
                let parts = mesh.parts[part..]
                    .iter()
                    .take_while(|(_, m)| *m == mesh.parts[part].1)
                    .count();
                let args = &culling.pools[pooled.pool].pages[v.page].args.buffer;
                let (at, draws) = match group {
                    // Part-major: the parts of one material are one run of
                    // draws, a column (cell) each; one part draws only up
                    // to the last live column.
                    Some(group) => (
                        group.args + part as u64 * u64::from(group.columns) * ARGS,
                        if parts > 1 {
                            parts as u32 * group.columns
                        } else {
                            group.high
                        },
                    ),
                    None => (v.args + part as u64 * ARGS, parts as u32),
                };
                if draws > 1 {
                    gpu!(pass.multi_draw_indexed_indirect(args, at, draws));
                } else {
                    gpu!(pass.draw_indexed_indirect(args, at));
                }
                n.draws += 1;
            } else if let Some((instances, bound, base)) = match sorted {
                // The far-to-near copy is told apart by the top bit.
                Some(_) => batch
                    .blend
                    .as_ref()
                    .and_then(|o| o.buffer.as_ref())
                    .map(|v| (v, b | SORTED, 0)),
                None => batch.vertices.as_ref().map(|v| (v, b, 0)).or_else(|| {
                    // A cell's range of the cells' shared buffer: bound
                    // once for all of them, its instances from its start.
                    let (at, _) = batch.shared_vertices?;
                    let shared = self.batching.cell_vertices.as_ref()?;
                    Some((&shared.arena.buffer, CELL_VERTICES, (at / VERTEX) as u32))
                }),
            } {
                if !level_bound {
                    if state.instances != Some(bound) {
                        gpu!(pass.set_vertex_buffer(1, instances.slice(..)));
                        n.vertex_buffers += 1;
                        (state.marker, state.instances) = (None, Some(bound));
                    }
                    if let Some(values) = custom_values
                        && state.custom != Some(bound)
                    {
                        gpu!(pass.set_vertex_buffer(2, values.slice(..)));
                        n.vertex_buffers += 1;
                        state.custom = Some(bound);
                    }
                    if let Some(dummy) = self.resources.storage_dummy.as_ref().filter(|_| !state.dummy) {
                        gpu!(pass.set_bind_group(3, dummy, &[]));
                        n.bind_groups += 1;
                        state.dummy = true;
                        state.read = None;
                    }
                    level_bound = true;
                }
                if let Some((start, count)) = sorted {
                    gpu!(pass.draw_indexed(range.clone(), 0, start..start + count));
                    n.draws += 1;
                    continue;
                }
                let (runs, base) = match joined {
                    // Already instances of the shared buffer.
                    Some(runs) => (runs, 0),
                    None => (&batch.visible[slot * batch.levels.len() + level][..], base),
                };
                for &(start, count) in runs {
                    let start = base + start;
                    gpu!(pass.draw_indexed(range.clone(), 0, start..start + count));
                    n.draws += 1;
                }
            }
        }
    }
}

/// Which of [`Culling::marker`]'s records tells the shader the layout of a
/// batch's records: with or without custom values, and with or without the
/// last frame's transform.
fn marker_at(custom: bool, travels: bool) -> u64 {
    u64::from(custom) + 2 * u64::from(travels)
}

/// Marks a batch's far-to-near copy in [`BatchDraws::instances`].
const SORTED: usize = 1 << (usize::BITS - 1);
/// Marks the CPU path's cells' shared vertex buffer there.
const CELL_VERTICES: usize = SORTED - 1;

/// What the batch draws of one pass have bound, so only changes are set
/// again: each `set_*` costs wgpu validation and a backend call.
pub(super) struct BatchDraws {
    n: StateChanges,
    lookups: u32,
    pipeline: Option<*const wgpu::RenderPipeline>,
    mesh: u32,
    material: u32,
    /// Whether vertex slot 1 holds a marker (which, see [`marker_at`]), or
    /// else which batch's instances.
    marker: Option<u64>,
    instances: Option<usize>,
    /// Which batch's custom values vertex slot 2 holds (as `instances`).
    custom: Option<usize>,
    /// Whether group 3 holds the dummy storage group.
    dummy: bool,
    /// The read bind group group 3 holds, if not the dummy.
    read: Option<wgpu::BindGroup>,
}

impl Default for BatchDraws {
    fn default() -> Self {
        Self {
            n: StateChanges::default(),
            lookups: 0,
            pipeline: None,
            mesh: u32::MAX,
            material: u32::MAX,
            marker: None,
            instances: None,
            custom: None,
            dummy: false,
            read: None,
        }
    }
}

/// What the see-through list's batch stretches have bound (see
/// `Renderer3D::draw_see_through`).
pub(super) type BatchBinds = BatchDraws;

impl BatchDraws {
    /// Models were drawn since: they set the pipeline, group 1, vertex
    /// slots 0 and 1, the index buffer and group 3.
    pub(super) fn after_models(&mut self) {
        let n = self.n;
        *self = Self { n, ..Self::default() };
    }

    /// Particles, ribbons, lines or text were drawn since: they set the
    /// pipeline, group 1 and vertex slot 0.
    pub(super) fn after_effects(&mut self) {
        (self.pipeline, self.mesh, self.material) = (None, u32::MAX, u32::MAX);
    }
}

impl StaticBatch {
    /// Whether the main view draws it far to near from its own sorted
    /// copy (see `blend_order.rs`): a CPU-path see-through batch whose
    /// visible instances fit one buffer.
    pub(super) fn sorted_see_through(&self) -> bool {
        self.blend
            .as_ref()
            .is_some_and(|o| o.buffer.is_some() && !o.runs.is_empty())
    }

    /// Counts the batch's instance records as instance batches (see `memory.rs`).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        if let Some(vertices) = &self.vertices {
            t.buffer(
                crate::render::memory::MemoryClass::InstanceBatches,
                "static batch vertices",
                vertices,
            );
        }
        if let Some(custom) = &self.custom_vertices {
            t.buffer(
                crate::render::memory::MemoryClass::InstanceBatches,
                "static batch custom values",
                custom,
            );
        }
        if let Some(order) = &self.blend {
            order.tally_memory(t);
        }
        if let Some(paths) = &self.paths {
            paths.tally_memory(t);
        }
    }
}

impl Culling {
    /// Counts the culling pools (records, visible lists, draw arguments)
    /// and the culling's own buffers as instance batches (see `memory.rs`).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        t.buffer(C::InstanceBatches, "culling occlusion", &self.occlusion);
        t.buffer(C::InstanceBatches, "culling marker", &self.marker);
        for pool in &self.pools {
            t.buffer(C::InstanceBatches, "static batch records", &pool.records.buffer);
            for page in &pool.pages {
                t.buffer(C::InstanceBatches, "static batch visibility", &page.visibility.buffer);
                t.buffer(C::InstanceBatches, "static batch draw arguments", &page.args.buffer);
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Renderer3D {
    /// See [`PROBE_RADII_FRAMES`].
    #[doc(hidden)]
    pub const PROBE_RADII_FRAMES: u32 = PROBE_RADII_FRAMES;

    /// Instances batch `id` (on the CPU path) draws in this frame's probe
    /// views (global illumination), summed over the views and levels.
    #[doc(hidden)]
    pub fn probe_view_instances(&self, id: u32) -> u32 {
        let (Some(first), Some(Some(batch))) = (self.lists.gi_batch_slot, self.static_batches.get(id as usize)) else {
            return 0;
        };
        let levels = batch.levels.len();
        let first = first + crate::three::gi::GI_BATCH_FACES;
        batch
            .visible
            .iter()
            .skip(first * levels)
            .flatten()
            .map(|&(_, count)| count)
            .sum()
    }

    /// Instances GPU-driven batch `id` drew in the last frame's probe face
    /// views (global illumination), summed over the views and levels: read
    /// back from their indirect draw arguments.
    #[doc(hidden)]
    pub fn gpu_probe_view_instances(&self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32) -> u32 {
        let (Some(gi), Some(Some(batch))) = (self.lists.gi_batch_slot, self.static_batches.get(id as usize)) else {
            return 0;
        };
        let faces = gi + 1..gi + crate::three::gi::GI_BATCH_FACES;
        let (Some(culling), Some(pooled)) = (&self.static_culling, &batch.pooled) else {
            return 0;
        };
        let pool = &culling.pools[pooled.pool];
        batch
            .views
            .iter()
            .filter(|v| v.active && faces.contains(&v.slot))
            .map(|v| {
                let at = culling.view_args(v).0;
                let count = traffic::read_back(device, queue, &pool.pages[v.page].args.buffer, at + 4, 4);
                u32::from_ne_bytes(count.try_into().expect("4 bytes"))
            })
            .sum()
    }

    /// Bytes batch `id` keeps for global illumination's probe views on the
    /// CPU path (its `origin_radii`), and whether it shares the engine's
    /// bounding spheres instead of holding a copy.
    #[doc(hidden)]
    pub fn probe_radii_bytes(&self, id: u32) -> (usize, bool) {
        let Some(Some(batch)) = self.static_batches.get(id as usize) else {
            return (0, false);
        };
        (
            batch.origin_radii.capacity() * size_of::<glam::Vec4>(),
            batch
                .spheres
                .as_ref()
                .is_some_and(|s| std::sync::Arc::strong_count(s) > 1),
        )
    }

    /// Of every live batch row: how many views (GPU path) and per-view lists
    /// (CPU path) it keeps, and the most kept by one row.
    #[doc(hidden)]
    pub fn batch_view_lists(&self) -> (usize, usize, usize) {
        let live = self.static_batches.iter().flatten();
        let lists = |b: &StaticBatch| b.views.len() + b.visible.len();
        (
            live.clone().map(|b| b.views.len()).sum(),
            live.clone().map(|b| b.visible.len()).sum(),
            live.map(lists).max().unwrap_or(0),
        )
    }

    /// Bytes of the pools' records buffers handed out to batches and cells,
    /// with the padding of each block to its pool's alignment, and the bytes
    /// the pools' buffers (records, lists, draw arguments) take.
    #[doc(hidden)]
    pub fn pool_records(&self) -> (u64, u64) {
        let Some(culling) = &self.static_culling else {
            return (0, 0);
        };
        let used = culling
            .pools
            .iter()
            .map(|p| p.records.end - p.records.free.iter().map(|&(_, s)| s).sum::<u64>())
            .sum();
        (used, culling.pools.iter().map(Pool::bytes).sum())
    }

    #[doc(hidden)]
    pub fn batch_generations(&self) -> Vec<u32> {
        self.static_culling
            .iter()
            .flat_map(|c| &c.pools)
            .flat_map(|p| {
                std::iter::once(p.records.generation).chain(
                    p.pages
                        .iter()
                        .flat_map(|p| [p.visibility.generation, p.args.generation]),
                )
            })
            .collect()
    }
    #[cfg(any(test, feature = "test-support"))]
    /// Whether the batches' draw order and every row's view data are to
    /// be worked out again at the next frame.
    #[doc(hidden)]
    pub fn batch_rows_stale(&self) -> (bool, bool) {
        (self.batching.order_stale, self.batching.hot_stale)
    }
    #[doc(hidden)]
    pub fn check_batch_order(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        for batch in self.static_batches.iter().flatten() {
            let Some(pooled) = &batch.pooled else { continue };
            let culling = self.static_culling.as_ref().unwrap();
            let pool = &culling.pools[pooled.pool];
            // A cell pool's lists index the whole records buffer.
            let first = if pool.cells {
                (pooled.records.0 / record_bytes(batch.custom)) as u32
            } else {
                0
            };
            for view in batch.views.iter().filter(|v| v.active) {
                let page = &pool.pages[view.page];
                let at = culling.view_args(view).0;
                let count = traffic::read_back(device, queue, &page.args.buffer, at + 4, 4);
                let count = u32::from_ne_bytes(count.try_into().unwrap());
                if count == 0 {
                    continue;
                }
                let bytes = traffic::read_back(
                    device,
                    queue,
                    &page.visibility.buffer,
                    view.visibility.0 + 4,
                    u64::from(count) * 4,
                );
                let indices: Vec<u32> = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_ne_bytes(*b) - first)
                    .collect();
                assert!(
                    indices.windows(2).all(|p| p[0] < p[1]),
                    "visible indices must stay in source order: {indices:?}"
                );
                assert!(indices.last().unwrap() < &batch.count);
            }
        }
    }
    /// The static batches' and their culling's part of `check_mirrors`.
    pub(super) fn check_batch_mirrors(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if let Some(cull) = &self.static_culling {
            cull.header_mirror
                .check(device, queue, &cull.occlusion, 0, "static culling header");
            cull.grid_mirror
                .check(device, queue, &cull.occlusion, 96, "static culling depth grid");
            cull.views_mirror.check(
                device,
                queue,
                &cull.occlusion,
                cull.grid_floats * 4,
                "static culling views",
            );
            for page in cull.pools.iter().flat_map(|p| &p.pages) {
                let at = page.table_at.0;
                if page.mirrored == (page.visibility.generation, at) {
                    page.root_mirror
                        .check(device, queue, &page.visibility.buffer, 0, "static culling root");
                    page.table_mirror
                        .check(device, queue, &page.visibility.buffer, at, "static culling jobs");
                }
            }
        }
    }

    /// The batches' whole per-frame preparation, again, for the frame
    /// last prepared: what a test counts allocations of.
    #[doc(hidden)]
    pub fn prepare_batches(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &crate::three::Frame3D,
        camera: Vec3,
        occlusion: bool,
    ) {
        self.prepare_static(device, queue, frame, camera, occlusion);
        self.finish_static(device, queue);
    }

    /// Makes the culling pass take at most `views` views a frame, as a
    /// device with a small storage binding would.
    #[doc(hidden)]
    pub fn limit_batch_views(&mut self, views: usize) {
        if let Some(culling) = &mut self.static_culling {
            culling.max_views = views;
        }
    }

    /// How many batch rows the last prepared frame's views saw (the others
    /// were skipped whole, see `Batching::touched`).
    #[doc(hidden)]
    pub fn batch_rows_seen(&self) -> usize {
        self.batching.touched.iter().filter(|&&seen| seen).count()
    }

    /// How often a CPU-path list was built so far.
    #[doc(hidden)]
    pub fn batch_lists_built(&self) -> u32 {
        self.batching.built
    }

    /// Which path batch `id` is on, and why.
    #[doc(hidden)]
    pub fn batch_route(&self, id: u32) -> Option<Route> {
        Some(self.static_batches.get(id as usize)?.as_ref()?.route)
    }

    /// The indirect draw arguments of a GPU-driven batch's `view`th view:
    /// the buffer and where they start.
    #[doc(hidden)]
    pub fn batch_view_args(&self, id: u32, view: usize) -> Option<(&wgpu::Buffer, u64)> {
        let batch = self.static_batches.get(id as usize)?.as_ref()?;
        let culling = self.static_culling.as_ref()?;
        let pool = &culling.pools[batch.pooled.as_ref()?.pool];
        let view = batch.views.get(view)?;
        Some((&pool.pages[view.page].args.buffer, culling.view_args(view).0))
    }

    /// The CPU path's cells' shared vertex buffer: (its capacity, bytes
    /// handed out, live ranges), if made.
    #[doc(hidden)]
    pub fn cell_vertices_use(&self) -> Option<(u64, u64, u32)> {
        let shared = self.batching.cell_vertices.as_ref()?;
        let arena = &shared.arena;
        let free: u64 = arena.free.iter().map(|f| f.1).sum();
        Some((arena.capacity, arena.end - free, shared.cells))
    }

    /// Whether row `id` (a cell on the CPU path) has its vertices in the
    /// cells' shared buffer.
    #[doc(hidden)]
    pub fn batch_shares_vertices(&self, id: u32) -> bool {
        self.static_batches
            .get(id as usize)
            .and_then(Option::as_ref)
            .is_some_and(|b| b.shared_vertices.is_some())
    }

    /// The draws the CPU path's cells make in view `slot` this frame, over
    /// every mesh and level: their visible runs joined across cells.
    #[doc(hidden)]
    pub fn joined_cell_draws(&self, slot: usize) -> usize {
        self.batching
            .joined
            .iter()
            .filter(|j| j.slot as usize == slot)
            .map(|j| (j.runs.1 - j.runs.0) as usize)
            .sum()
    }

    /// Where a GPU-driven batch's block of records starts in its pool, and
    /// whether that is a pool of instance cells.
    #[doc(hidden)]
    pub fn batch_record_start(&self, id: u32) -> Option<(u64, bool)> {
        let batch = self.static_batches.get(id as usize)?.as_ref()?;
        let pooled = batch.pooled.as_ref()?;
        Some((pooled.records.0, self.static_culling.as_ref()?.pools[pooled.pool].cells))
    }

    /// What storage bindings start at multiples of on this device.
    #[doc(hidden)]
    pub fn storage_alignment(&self) -> Option<u64> {
        Some(self.static_culling.as_ref()?.align)
    }

    /// Live cell groups (cells of one batch drawn together in one view and
    /// level), and the cell views in them.
    #[doc(hidden)]
    pub fn cell_groups(&self) -> (usize, u32) {
        self.static_culling.as_ref().map_or((0, 0), |c| {
            let live = c.groups.iter().flatten();
            (live.clone().count(), live.map(|g| g.members).sum())
        })
    }

    /// A GPU-driven batch's block in its pool, read back: its header, its
    /// records, then its cells, in vec4s.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn read_batch_block(&self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32) -> Option<Vec<[f32; 4]>> {
        let batch = self.static_batches.get(id as usize)?.as_ref()?;
        let pooled = batch.pooled.as_ref()?;
        let pool = &self.static_culling.as_ref()?.pools[pooled.pool];
        let bytes = traffic::read_back(device, queue, &pool.records.buffer, pooled.records.0, pooled.records.1);
        Some(bytemuck::pod_collect_to_vec(&bytes))
    }

    /// The bytes of a GPU-driven batch's records and cells in its pool.
    #[doc(hidden)]
    pub fn batch_record_bytes(&self, id: u32) -> Option<u64> {
        let batch = self.static_batches.get(id as usize)?.as_ref()?;
        Some(batch.pooled.as_ref()?.records.1)
    }

    /// (pools, pages, bytes handed out of all their buffers).
    #[doc(hidden)]
    pub fn batch_pool_use(&self) -> (usize, usize, u64) {
        self.static_culling.as_ref().map_or((0, 0, 0), |c| {
            let used = |a: &Arena| a.end - a.free.iter().map(|f| f.1).sum::<u64>();
            let pages = c.pools.iter().flat_map(|p| &p.pages);
            (
                c.pools.iter().filter(|p| p.batches > 0).count(),
                pages.clone().filter(|p| p.views > 0).count(),
                c.pools.iter().map(|p| used(&p.records)).sum::<u64>()
                    + pages.map(|p| used(&p.visibility) + used(&p.args)).sum::<u64>(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_views_culling_box_keeps_boxes_that_touch_it() {
        let open = SlotView {
            planes: [glam::Vec4::ZERO; 6],
            eye: Vec3::ZERO,
            isolated: false,
            cull_box: None,
        };
        assert!(
            open.in_cull_box(Vec3::splat(100.0), Vec3::splat(101.0)),
            "no box: everything"
        );
        let boxed = SlotView {
            cull_box: Some((Vec3::ZERO, Vec3::ONE)),
            ..open
        };
        assert!(boxed.in_cull_box(Vec3::splat(0.5), Vec3::splat(2.0)), "overlapping");
        assert!(
            boxed.in_cull_box(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 1.0, 1.0)),
            "sharing a face"
        );
        assert!(
            !boxed.in_cull_box(Vec3::new(1.1, 0.0, 0.0), Vec3::new(2.0, 1.0, 1.0)),
            "beside it"
        );
        assert!(
            !boxed.in_cull_box(Vec3::new(0.0, -3.0, 0.0), Vec3::new(1.0, -2.0, 1.0)),
            "below it"
        );
    }

    #[test]
    fn packed_distances_preserve_scalar_distance_and_boundary_selection() {
        // The SIMD path must retain sqrt/subtraction semantics at exact band
        // edges, rather than approximate them with squared-distance comparisons.
        for n in 0..1024 {
            let p: [Vec3; 4] =
                std::array::from_fn(|i| Vec3::new((n as f32 - 512.0) * 0.13, i as f32 * 1.37, (n % 31) as f32 * -2.11));
            let radii = [0.0, 0.125, 3.0, 20.0];
            let quad = DistanceQuad {
                x: glam::Vec4::from_array(p.map(|v| v.x)),
                y: glam::Vec4::from_array(p.map(|v| v.y)),
                z: glam::Vec4::from_array(p.map(|v| v.z)),
                radius: glam::Vec4::from_array(radii),
            };
            for eye in [Vec3::ZERO, Vec3::new(0.123, -4.5, 7.0), p[0]] {
                let actual = quad.distances(eye).to_array();
                for i in 0..4 {
                    let expected = p[i].distance(eye) - radii[i];
                    assert_eq!(actual[i].to_bits(), expected.to_bits());
                }
            }
        }
    }

    #[test]
    fn replaced_pages_keep_new_buffer_generations() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        // Pages belong to the compute-culling path. WebGL2 has no storage
        // bindings (Metal reports a zero binding limit), so its renderer uses
        // CPU batches and cannot exercise storage-buffer growth here.
        if !crate::render::render_test_support::needs(&gpu.device, crate::render::GpuFeature::ComputeCulling) {
            return;
        }
        let mut page = Page::new(&gpu.device, 16, 0);
        let old = [page.visibility.generation, page.args.generation];
        page = Page::new(&gpu.device, 16, 0);
        assert!(page.visibility.generation > *old.iter().max().unwrap());
        assert!(page.args.generation > page.visibility.generation);
        let generation = page.visibility.generation;
        page.visibility.alloc(&gpu.device, &gpu.queue, FIRST_BYTES * 2).unwrap();
        assert!(page.visibility.generation > generation, "growth also advances identity");
    }

    #[test]
    fn the_frames_buffer_fits_one_binding_and_the_grid_gives_way_to_the_views() {
        // Room for all: the grid as asked, views in what is left.
        assert_eq!(frame_room(1 << 20, 164_032), (164_032, ((1 << 20) - 164_032) / VIEW));
        // A small binding: the grid shrinks, 64 views keep their room.
        let (grid, views) = frame_room(65_536, 164_032);
        assert_eq!((grid, views), (65_536 - (MIN_VIEWS * VIEW) as u64, MIN_VIEWS));
        assert!(grid + (views * VIEW) as u64 <= 65_536);
        // Smaller than the views' room: the header alone, and what fits.
        assert_eq!(frame_room(1_024, 164_032), (24, 1_000 / VIEW));
        assert_eq!(frame_room(0, 164_032), (24, 0));
    }

    #[test]
    fn runs_of_neighbouring_instances_join() {
        let mut runs = Vec::new();
        push_run(&mut runs, 0, 4);
        push_run(&mut runs, 4, 2);
        push_run(&mut runs, 9, 1);
        push_run(&mut runs, 10, 1);
        assert_eq!(runs, [(0, 6), (9, 2)]);
    }

    #[test]
    fn box_distances_bound_every_point_inside() {
        let (min, max) = (Vec3::new(1.0, -1.0, -1.0), Vec3::new(3.0, 1.0, 1.0));
        // Outside: the nearest face and the farthest corner.
        let (near, far) = box_distances(min, max, Vec3::ZERO);
        assert_eq!(near, 1.0);
        assert_eq!(far, 9.0 + 1.0 + 1.0);
        // Inside: nothing is nearer than the eye itself.
        let (near, far) = box_distances(min, max, Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(near, 0.0);
        assert_eq!(far, 3.0);
    }
}
