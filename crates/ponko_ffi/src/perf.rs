//! Profiling from C: frame-time statistics, the performance overlay and
//! traces (Rust `Perf::frame_stats`, `set_perf_hud`, `record_trace`).

use std::ffi::c_char;

use ponko::perf::Budget;
use ponko::perf::GpuTiming;
use ponko::perf::PerfReport;
use ponko::perf::ProfileScope;

use crate::ctx::{ctx_access, out, text};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid, invalid_owned};

/// Frame timing over the last few seconds (Rust `FrameStats`), in ms.
/// ```
/// let s = ponko_ffi::PonkoFrameStats::default();
/// assert_eq!((s.frames, s.gpu_ms), (0, -1.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoFrameStats {
    /// How many frames these numbers cover (0 before the first frame).
    pub frames: u64,
    /// Frames per second.
    pub fps: f32,
    /// Average frame time.
    pub avg_ms: f32,
    /// Half the frames were faster than this.
    pub p50_ms: f32,
    /// The slowest 5% took at least this.
    pub p95_ms: f32,
    /// The slowest 1% took at least this.
    pub p99_ms: f32,
    /// The slowest frame.
    pub max_ms: f32,
    /// CPU time in systems.
    pub systems_ms: f32,
    /// CPU time drawing, waiting on the display included.
    pub render_cpu_ms: f32,
    /// Of that, waiting for the display (or the GPU) to take a frame.
    pub display_wait_ms: f32,
    /// GPU time per frame; -1 where the GPU can't time itself.
    pub gpu_ms: f32,
}

impl Default for PonkoFrameStats {
    fn default() -> Self {
        Self {
            frames: 0,
            fps: 0.0,
            avg_ms: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            p99_ms: 0.0,
            max_ms: 0.0,
            systems_ms: 0.0,
            render_cpu_ms: 0.0,
            display_wait_ms: 0.0,
            gpu_ms: -1.0,
        }
    }
}

/// Writes frame timing over the last few seconds to `*out_stats` (all zero
/// in headless runs).
/// ```
/// let mut s = ponko_ffi::PonkoFrameStats::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_frame_stats(std::ptr::null(), &mut s) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `out_stats` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_frame_stats(ctx: *const PonkoCtx, out_stats: *mut PonkoFrameStats) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let s = ctx_access(ctx, |c| Ok(c.perf.frame_stats()))?;
        out(
            out_stats,
            PonkoFrameStats {
                frames: s.frames as u64,
                fps: s.fps,
                avg_ms: s.avg_ms,
                p50_ms: s.p50_ms,
                p95_ms: s.p95_ms,
                p99_ms: s.p99_ms,
                max_ms: s.max_ms,
                systems_ms: s.systems_ms,
                render_cpu_ms: s.render_cpu_ms,
                display_wait_ms: s.display_wait_ms,
                gpu_ms: s.gpu_ms.unwrap_or(-1.0),
            },
        )
    })
}

/// What the renderer sent to the GPU over the last drawn frame (Rust
/// `RenderStats::uploads`, `GpuUploads`): bytes uploaded by kind, buffers
/// made, and the buffers and textures replaced because they were outgrown.
/// All zero in headless runs and before the first frame. In a scene where
/// nothing changes, nothing is uploaded and no buffer is made.
/// ```
/// let u = ponko_ffi::PonkoGpuUploads::default();
/// assert_eq!((u.bytes, u.reallocations), (0, 0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoGpuUploads {
    /// Every byte uploaded, all kinds together.
    pub bytes: u64,
    /// 3D models' per-frame records (transforms, colors, motion).
    pub instances: u64,
    /// 2D sprites' records.
    pub sprites: u64,
    /// Instance batches and their culling data.
    pub static_batches: u64,
    /// Small per-frame uniforms: cameras, post-processing, effect settings.
    pub uniforms: u64,
    /// Lights and decals.
    pub lights: u64,
    /// Material parameters.
    pub materials: u64,
    /// Skinned models: joint matrices and morph weights.
    pub skins: u64,
    /// Mesh vertices and indices, and GPU buffers the game made.
    pub meshes: u64,
    /// Texture pixels.
    pub textures: u64,
    /// Everything else: particles, 3D text, occlusion grids.
    pub other: u64,
    /// The bytes of the buffers made.
    pub buffer_bytes_created: u64,
    /// Buffers made.
    pub buffers_created: u32,
    /// Buffers and textures replaced by bigger ones because they were
    /// outgrown (the new buffers are also in `buffers_created`, the
    /// textures not).
    pub reallocations: u32,
}

impl From<ponko::render::GpuUploads> for PonkoGpuUploads {
    fn from(u: ponko::render::GpuUploads) -> Self {
        Self {
            bytes: u.bytes(),
            instances: u.instances,
            sprites: u.sprites,
            static_batches: u.static_batches,
            uniforms: u.uniforms,
            lights: u.lights,
            materials: u.materials,
            skins: u.skins,
            meshes: u.meshes,
            textures: u.textures,
            other: u.other,
            buffer_bytes_created: u.buffer_bytes_created,
            buffers_created: u.buffers_created,
            reallocations: u.reallocations,
        }
    }
}

/// Writes what the renderer uploaded over the last drawn frame to
/// `*out_uploads` (see `PonkoGpuUploads`).
/// ```
/// let mut u = ponko_ffi::PonkoGpuUploads::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_gpu_uploads(std::ptr::null(), &mut u) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `out_uploads` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gpu_uploads(ctx: *const PonkoCtx, out_uploads: *mut PonkoGpuUploads) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let u = ctx_access(ctx, |c| Ok(c.perf.render_stats().uploads))?;
        out(out_uploads, u.into())
    })
}

/// Shows or hides the on-screen performance overlay (fps, frame-time
/// percentiles, CPU and GPU time, the slowest GPU passes).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_perf_hud(std::ptr::null_mut(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_perf_hud(ctx: *mut PonkoCtx, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.perf.set_hud(on);
            Ok(())
        })
    })
}

/// Records the next `frames` frames as a Chrome/Perfetto trace at `path`
/// (open it in <https://ui.perfetto.dev>). Does nothing in headless runs.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_record_trace(std::ptr::null_mut(), c"t.json".as_ptr(), 60) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `path` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_record_trace(ctx: *mut PonkoCtx, path: *const c_char, frames: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.perf.record_trace(text(path)?, frames as usize);
            Ok(())
        })
    })
}

/// Copies `s` into `buffer` (NUL-terminated if it fits) and writes its
/// length to `out_len`.
///
/// # Safety
/// `buffer` holds `capacity` bytes (or is null with capacity 0); `out_len` is writable.
pub(crate) unsafe fn write_text(buffer: *mut c_char, capacity: usize, out_len: *mut usize, s: &str) {
    // SAFETY: forwarded caller contract.
    unsafe {
        out_len.write(s.len());
        if s.len() < capacity {
            std::ptr::copy_nonoverlapping(s.as_ptr(), buffer.cast::<u8>(), s.len());
            buffer.add(s.len()).write(0);
        } else if capacity > 0 {
            buffer.write(0);
        }
    }
}

thread_local! {
    /// The report of this thread's last `ponko_game_profile_headless`.
    static LAST_REPORT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub(crate) fn keep_report(json: String) {
    LAST_REPORT.with(|r| *r.borrow_mut() = json);
}

/// Writes the report of this thread's last `ponko_game_profile_headless`
/// (JSON) to `buffer` (NUL-terminated if it fits in `capacity`) and its
/// length to `*out_len`; call with a null buffer and capacity 0 first to
/// learn the size. The length is 0 if there was none.
/// ```
/// let mut len = 1usize;
/// let s = unsafe { ponko_ffi::ponko_last_perf_report(std::ptr::null_mut(), 0, &mut len) };
/// assert_eq!(s as u32, 0);
/// ```
/// # Safety
/// `buffer` holds `capacity` bytes (or is null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_last_perf_report(
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_len.is_null() {
            return Err(invalid("output is null"));
        }
        if buffer.is_null() && capacity > 0 {
            return Err(invalid("buffer is null"));
        }
        LAST_REPORT.with(|r| write_text(buffer, capacity, out_len, &r.borrow()));
        Ok(())
    })
}

/// Something to time: made once per place in your code with
/// `ponko_profile_scope`. Opaque.
pub struct PonkoProfileScope {
    _private: [u8; 0],
}

/// The profiling scope called `name`, to time with `ponko_profile_begin` and
/// `ponko_profile_end`. Keep the pointer (it lives as long as the process):
/// `PONKO_PROFILE_SCOPE` in `ponko.hpp` keeps it in a `static`. Null if
/// `name` is null or not UTF-8.
///
/// Ownership: the returned scope is the engine's and lives as long as the
/// process; never free it.
///
/// ```
/// let a = unsafe { ponko_ffi::ponko_profile_scope(c"ai".as_ptr()) };
/// let b = unsafe { ponko_ffi::ponko_profile_scope(c"ai".as_ptr()) };
/// assert!(!a.is_null() && a == b);
/// ```
/// # Safety
/// `name` must be null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_profile_scope(name: *const c_char) -> *const PonkoProfileScope {
    // SAFETY: forwarded caller contract.
    match unsafe { text(name) } {
        Ok(name) => std::ptr::from_ref(ponko::perf::scope_named(name)).cast(),
        Err(_) => std::ptr::null(),
    }
}

/// The most scopes one thread keeps open at once while counting their
/// allocations; deeper ones are timed only.
const OPEN_SCOPES: usize = 256;

std::thread_local! {
    /// The scopes open on this thread: the scope, its token and the
    /// thread's allocation count when it began.
    static OPEN: std::cell::RefCell<Vec<(usize, u64, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Starts timing `scope`; hand the result to `ponko_profile_end`. Costs one
/// atomic load (and returns 0) while profiling is off, and is safe to call
/// from any thread. While profiling is on it also notes the thread's
/// allocation count, so the scope counts the allocations made on this
/// thread until `ponko_profile_end` (on the same thread) as Rust's
/// `profile_scope!` does.
/// ```
/// let scope = unsafe { ponko_ffi::ponko_profile_scope(c"work".as_ptr()) };
/// let token = unsafe { ponko_ffi::ponko_profile_begin(scope) };
/// unsafe { ponko_ffi::ponko_profile_end(scope, token) };
/// ```
/// # Safety
/// `scope` must be null or from `ponko_profile_scope`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_profile_begin(scope: *const PonkoProfileScope) -> u64 {
    // SAFETY: scopes come from `scope_named`, which leaks them: they are `'static`.
    let Some(s) = (unsafe { scope.cast::<ProfileScope>().as_ref() }) else {
        return 0;
    };
    let token = s.begin();
    if token != 0 {
        let _ = OPEN.try_with(|open| {
            if let Ok(mut open) = open.try_borrow_mut()
                && open.len() < OPEN_SCOPES
            {
                // Grown before the count is read, so the stack's own
                // allocation isn't the scope's.
                open.reserve(1);
                let allocs = ponko::perf::thread_alloc_counts().count;
                open.push((scope as usize, token, allocs));
            }
        });
    }
    token
}

/// Stops timing `scope`, started by `ponko_profile_begin` (which returned
/// `token`), and counts the allocations made on this thread since then.
/// Ended on another thread than the one that began it, the scope counts its
/// time only.
/// # Safety
/// `scope` must be null or from `ponko_profile_scope`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_profile_end(scope: *const PonkoProfileScope, token: u64) {
    // SAFETY: as in `ponko_profile_begin`.
    let Some(s) = (unsafe { scope.cast::<ProfileScope>().as_ref() }) else {
        return;
    };
    let began = (token != 0)
        .then(|| {
            OPEN.try_with(|open| {
                let mut open = open.try_borrow_mut().ok()?;
                let at = open
                    .iter()
                    .rposition(|&(sc, t, _)| sc == scope as usize && t == token)?;
                Some(open.remove(at).2)
            })
            .ok()
            .flatten()
        })
        .flatten();
    match began {
        Some(allocs) => s.end_counting(token, allocs),
        None => s.end(token),
    }
}

/// Heap allocations counted while profiling was on (Rust `AllocCounts`).
/// ```
/// let a = ponko_ffi::PonkoAllocCounts::default();
/// assert_eq!((a.count, a.bytes), (0, 0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoAllocCounts {
    /// Allocations (and reallocations).
    pub count: u64,
    /// Bytes requested by them.
    pub bytes: u64,
}

/// The allocations counted so far on the calling thread while profiling was
/// on (Rust `perf::thread_alloc_counts`). Take two readings on the same
/// thread and subtract to count what the code between them allocated there,
/// without what other threads did meanwhile. All zero unless the library
/// counts its allocations (`CountingAllocator`) or the game reports its own
/// (`ponko_note_allocation`, `PONKO_COUNT_CPP_ALLOCATIONS`).
/// ```
/// let before = ponko_ffi::ponko_thread_alloc_counts();
/// let after = ponko_ffi::ponko_thread_alloc_counts();
/// assert_eq!(after.count - before.count, 0, "nothing ran in between");
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_thread_alloc_counts() -> PonkoAllocCounts {
    let a = ponko::perf::thread_alloc_counts();
    PonkoAllocCounts {
        count: a.count,
        bytes: a.bytes,
    }
}

/// Counts one heap allocation of `bytes`, made by something other than Rust's
/// allocator (`PONKO_COUNT_CPP_ALLOCATIONS` in `ponko.hpp` calls this from
/// `operator new`). Counted only while profiling is on.
/// ```
/// ponko_ffi::ponko_note_allocation(64);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_note_allocation(bytes: usize) {
    ponko::perf::note_allocation(bytes);
}

/// Counts the free of `bytes` that `ponko_note_allocation` counted, so
/// `ponko_net_alloc_bytes` sees what the game gives back
/// (`PONKO_COUNT_CPP_ALLOCATIONS` in `ponko.hpp` calls this from
/// `operator delete`). Counted only while profiling is on.
/// ```
/// ponko_ffi::ponko_note_allocation(64);
/// ponko_ffi::ponko_note_deallocation(64);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_note_deallocation(bytes: usize) {
    ponko::perf::note_deallocation(bytes);
}

/// Bytes allocated minus bytes freed while profiling was on, for the whole
/// process (Rust `perf::net_alloc_bytes`): the library's own memory, and the
/// game's where it reports it (`ponko_note_allocation` and
/// `ponko_note_deallocation`, which `PONKO_COUNT_CPP_ALLOCATIONS` calls).
/// Read it twice with profiling on and subtract: what the code between
/// still holds. A loop that gives back what it takes reads (close to) zero
/// however long it runs; a leak grows with every pass. Memory allocated
/// before profiling was turned on and freed after counts as a negative.
/// ```
/// let before = ponko_ffi::ponko_net_alloc_bytes();
/// let after = ponko_ffi::ponko_net_alloc_bytes();
/// assert_eq!(after - before, 0, "nothing ran in between");
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_net_alloc_bytes() -> i64 {
    ponko::perf::net_alloc_bytes()
}

/// `ponko_net_alloc_bytes` for the calling thread (Rust
/// `perf::thread_net_alloc_bytes`): bytes allocated minus bytes freed on it
/// while profiling was on, with what the workers of the parallel queries it
/// started did for it. Two readings on one thread, subtracted, are what the
/// code between them still holds, whatever other threads take or give back
/// meanwhile. Memory freed on another thread than the one that allocated it
/// counts on the freeing thread.
/// ```
/// let before = ponko_ffi::ponko_thread_net_alloc_bytes();
/// let after = ponko_ffi::ponko_thread_net_alloc_bytes();
/// assert_eq!(after - before, 0, "nothing ran in between");
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_thread_net_alloc_bytes() -> i64 {
    ponko::perf::thread_net_alloc_bytes()
}

/// Turns the deeper profiling on or off: scopes are timed and allocations
/// counted (the overlay switches it on by itself).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_profiling(std::ptr::null_mut(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_profiling(ctx: *mut PonkoCtx, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.perf.set_profiling(on);
            Ok(())
        })
    })
}

/// `ponko_ctx_set_gpu_timing` kind: the engine decides how often the GPU
/// passes are timed (Rust `GpuTiming::Auto`).
pub const PONKO_GPU_TIMING_AUTO: u32 = 0;
/// `ponko_ctx_set_gpu_timing` kind: time every `every`th frame (Rust
/// `GpuTiming::Every`; 1 is every frame, 0 counts as 1).
pub const PONKO_GPU_TIMING_EVERY: u32 = 1;
/// `ponko_ctx_set_gpu_timing` kind: never time the GPU (Rust `GpuTiming::Off`).
pub const PONKO_GPU_TIMING_OFF: u32 = 2;

/// Chooses how often the GPU passes are timed (Rust `Perf::set_gpu_timing`):
/// `kind` is `PONKO_GPU_TIMING_AUTO` (the default: one frame in 16, every
/// frame while profiling is on), `PONKO_GPU_TIMING_EVERY` (every `every`th
/// frame, also while profiling is on) or `PONKO_GPU_TIMING_OFF` (no GPU times
/// at all). `every` is read only for `EVERY`. The overlay, traces, benchmark
/// runs and automatic quality still get every frame's times while they are
/// on. Any other `kind` is `PONKO_INVALID_ARGUMENT` and changes nothing.
/// ```
/// use ponko_ffi::*;
/// let null = std::ptr::null_mut();
/// assert_eq!(unsafe { ponko_ctx_set_gpu_timing(null, PONKO_GPU_TIMING_OFF, 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_gpu_timing(ctx: *mut PonkoCtx, kind: u32, every: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let timing = match kind {
            PONKO_GPU_TIMING_AUTO => GpuTiming::Auto,
            PONKO_GPU_TIMING_EVERY => GpuTiming::Every(every),
            PONKO_GPU_TIMING_OFF => GpuTiming::Off,
            _ => {
                return Err(invalid(
                    "kind must be PONKO_GPU_TIMING_AUTO, PONKO_GPU_TIMING_EVERY or PONKO_GPU_TIMING_OFF",
                ));
            }
        };
        ctx_access(ctx, |c| {
            c.perf.set_gpu_timing(timing);
            Ok(())
        })
    })
}

/// What `ponko_ctx_set_gpu_timing` chose (Rust `Perf::gpu_timing`; not what
/// the engine did for the frame): `*out_kind` is a `PONKO_GPU_TIMING_*` value
/// and `*out_every` the `every` that was set (0 unless the kind is `EVERY`).
/// ```
/// use ponko_ffi::*;
/// let null = std::ptr::null_mut();
/// let (mut kind, mut every) = (9u32, 9u32);
/// assert_eq!(unsafe { ponko_ctx_gpu_timing(null, &mut kind, &mut every) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `out_kind` and `out_every` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gpu_timing(
    ctx: *const PonkoCtx,
    out_kind: *mut u32,
    out_every: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let timing = ctx_access(ctx, |c| Ok(c.perf.gpu_timing()))?;
        let (kind, every) = match timing {
            GpuTiming::Auto => (PONKO_GPU_TIMING_AUTO, 0),
            GpuTiming::Every(n) => (PONKO_GPU_TIMING_EVERY, n),
            GpuTiming::Off => (PONKO_GPU_TIMING_OFF, 0),
            // A mode newer than the C constants: the engine picks, as with auto.
            _ => (PONKO_GPU_TIMING_AUTO, 0),
        };
        out(out_kind, kind)?;
        out(out_every, every)
    })
}

/// `ponko_ctx_gpu_untimed`: the latest frame's GPU time is usable.
pub const PONKO_GPU_UNTIMED_NONE: u32 = 0;
/// `ponko_ctx_gpu_untimed`: no GPU (a headless run, or before the renderer
/// opened one).
pub const PONKO_GPU_UNTIMED_NO_GPU: u32 = 1;
/// `ponko_ctx_gpu_untimed`: the GPU or its backend can't write timestamps.
pub const PONKO_GPU_UNTIMED_NO_TIMESTAMPS: u32 = 2;
/// `ponko_ctx_gpu_untimed`: the timer was refused a timestamp query set (the
/// process holds as many as the engine takes on this backend).
pub const PONKO_GPU_UNTIMED_QUERY_SET_BUDGET: u32 = 3;
/// `ponko_ctx_gpu_untimed`: GPU timing is off (`PONKO_GPU_TIMING_OFF`) and
/// nothing else reads GPU times.
pub const PONKO_GPU_UNTIMED_OFF: u32 = 4;
/// `ponko_ctx_gpu_untimed`: no timed frame's timestamps have come back yet.
pub const PONKO_GPU_UNTIMED_NOT_READY: u32 = 5;
/// `ponko_ctx_gpu_untimed`: the GPU device was lost.
pub const PONKO_GPU_UNTIMED_DEVICE_LOST: u32 = 6;

/// Why the latest frame has no usable GPU time (Rust `Perf::gpu_untimed`):
/// `*out_reason` is a `PONKO_GPU_UNTIMED_*` value, `PONKO_GPU_UNTIMED_NONE`
/// when it has one. More reasons may be added: treat an unknown value as
/// "not timed, for a reason this header doesn't name".
/// ```
/// use ponko_ffi::*;
/// let mut why = 9u32;
/// assert_eq!(unsafe { ponko_ctx_gpu_untimed(std::ptr::null(), &mut why) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `out_reason` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gpu_untimed(ctx: *const PonkoCtx, out_reason: *mut u32) -> PonkoStatus {
    use ponko::perf::GpuUntimed;
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let why = ctx_access(ctx, |c| Ok(c.perf.gpu_untimed()))?;
        let code = match why {
            None => PONKO_GPU_UNTIMED_NONE,
            Some(GpuUntimed::NoGpu) => PONKO_GPU_UNTIMED_NO_GPU,
            Some(GpuUntimed::NoTimestamps) => PONKO_GPU_UNTIMED_NO_TIMESTAMPS,
            Some(GpuUntimed::QuerySetBudget) => PONKO_GPU_UNTIMED_QUERY_SET_BUDGET,
            Some(GpuUntimed::Off) => PONKO_GPU_UNTIMED_OFF,
            Some(GpuUntimed::NotReady) => PONKO_GPU_UNTIMED_NOT_READY,
            Some(GpuUntimed::DeviceLost) => PONKO_GPU_UNTIMED_DEVICE_LOST,
            // A reason newer than this binding: not timed all the same.
            Some(_) => PONKO_GPU_UNTIMED_NOT_READY,
        };
        out(out_reason, code)
    })
}

/// Writes the performance report of the last frames as JSON to `buffer`
/// (NUL-terminated if it fits in `capacity`) and its length to `*out_len`;
/// call with a null buffer and capacity 0 first to learn the size. Needs
/// `ponko_ctx_set_profiling` (or the overlay) to have been on for a while.
/// Print it with `ponko_perf_report_text`.
/// ```
/// let mut len = 0usize;
/// let s = unsafe { ponko_ffi::ponko_ctx_perf_report(std::ptr::null(), std::ptr::null_mut(), 0, &mut len) };
/// assert_eq!(s as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live; `buffer` holds `capacity` bytes (or is null
/// with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_perf_report(
    ctx: *const PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_len.is_null() {
            return Err(invalid("output is null"));
        }
        if buffer.is_null() && capacity > 0 {
            return Err(invalid("buffer is null"));
        }
        let json = ctx_access(ctx, |c| {
            // Count the world as it is now, as this function always has:
            // the service's count is from the last command flush.
            let mut report = c.perf.report();
            report.entities = c.world.len();
            Ok(report.to_json())
        })?;
        write_text(buffer, capacity, out_len, &json);
        Ok(())
    })
}

/// Runs `f` on the report in `json`, writes its text to `buffer`.
///
/// # Safety
/// As the public functions below.
unsafe fn report_text(
    json: *const c_char,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
    f: impl FnOnce(PerfReport) -> Result<String, String>,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_len.is_null() {
            return Err(invalid("output is null"));
        }
        if buffer.is_null() && capacity > 0 {
            return Err(invalid("buffer is null"));
        }
        let report = PerfReport::from_json(text(json)?).map_err(invalid_owned)?;
        let out = f(report).map_err(invalid_owned)?;
        write_text(buffer, capacity, out_len, &out);
        Ok(())
    })
}

/// Formats a report from `ponko_ctx_perf_report` or
/// `ponko_game_profile_headless` for people to read: frame times, systems,
/// scopes, allocations, the slowest frames and warnings with advice.
/// Writes into `buffer` as `ponko_ctx_perf_report` does.
/// ```
/// let mut len = 0usize;
/// let s = unsafe { ponko_ffi::ponko_perf_report_text(c"nope".as_ptr(), std::ptr::null_mut(), 0, &mut len) };
/// assert_ne!(s as u32, 0, "not a report");
/// ```
/// # Safety
/// `report_json` NUL-terminated; `buffer` holds `capacity` bytes (or is null
/// with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_perf_report_text(
    report_json: *const c_char,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { report_text(report_json, buffer, capacity, out_len, |r| Ok(r.to_string())) }
}

/// Checks a report against a budget, for tests and CI. `budget_json` is
/// like `{"frame_p99_ms": 2, "allocs_per_frame": 0, "systems": {"movement":
/// 0.5}, "scopes": {"ai/pathing": 1}}` (every key is optional). Writes what
/// is over budget, one line each, to `buffer`: an empty string (length 0)
/// means every limit holds. `PONKO_INVALID_ARGUMENT` if either is not JSON
/// of that shape.
/// ```
/// let mut len = 1usize;
/// let s = unsafe { ponko_ffi::ponko_perf_check(c"not json".as_ptr(), c"{}".as_ptr(), std::ptr::null_mut(), 0, &mut len) };
/// assert_ne!(s as u32, 0, "text that is not JSON is not a report");
/// ```
/// # Safety
/// Both strings NUL-terminated; `buffer` holds `capacity` bytes (or is null
/// with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_perf_check(
    report_json: *const c_char,
    budget_json: *const c_char,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        let budget = text(budget_json)
            .map_err(|_| ())
            .and_then(|j| Budget::from_json(j).map_err(|_| ()));
        report_text(report_json, buffer, capacity, out_len, |r| {
            let budget = budget.map_err(|()| "the budget is not valid JSON of the budget's shape".to_string())?;
            Ok(r.check(&budget).iter().map(|v| format!("{v}\n")).collect())
        })
    }
}

/// What got slower between two reports, one line each (empty: nothing did):
/// `report_json` is today's, `baseline_json` an earlier one you saved.
/// Values count when they grew by more than `tolerance` (0.2 is 20%). Writes
/// into `buffer` as `ponko_perf_check` does.
/// ```
/// let mut len = 1usize;
/// let s = unsafe { ponko_ffi::ponko_perf_compare(c"x".as_ptr(), c"y".as_ptr(), 0.2, std::ptr::null_mut(), 0, &mut len) };
/// assert_ne!(s as u32, 0);
/// ```
/// # Safety
/// As `ponko_perf_check`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_perf_compare(
    report_json: *const c_char,
    baseline_json: *const c_char,
    tolerance: f32,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        let baseline = text(baseline_json)
            .map_err(|_| ())
            .and_then(|j| PerfReport::from_json(j).map_err(|_| ()));
        report_text(report_json, buffer, capacity, out_len, |r| {
            let baseline = baseline.map_err(|()| "the baseline is not a performance report".to_string())?;
            Ok(r.regressions(&baseline, tolerance)
                .iter()
                .map(|v| format!("{v}\n"))
                .collect())
        })
    }
}
