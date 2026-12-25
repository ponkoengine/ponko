//! Going back in time from C (Rust `ctx.rewind`).
use std::ffi::{CStr, c_char};

use crate::ctx::{ctx_access, out};
use crate::{PonkoCtx, PonkoStatus, PonkoWorld, access, boundary, invalid, write_text};

/// What `ponko_ctx_rewind_state` tells.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoRewindState {
    /// Whether there is a tick to go back to; `oldest` and `newest` are 0 else.
    pub any: bool,
    /// Time runs backwards: this tick follows a `ponko_ctx_rewind_back`.
    pub rewinding: bool,
    /// How much is kept, from `ponko_ctx_rewind_keep`; 0 while it is off.
    pub seconds: f32,
    /// The first tick it can go to.
    pub oldest: u64,
    /// The last tick it can go to.
    pub newest: u64,
    /// The memory it takes, about.
    pub bytes: u64,
}

/// Keeps the last `seconds` of the game (at most 600) from the next tick on,
/// to go back to; 0 stops it and frees the memory. It costs a copy of the
/// world and the physics with every tick.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_rewind_keep(std::ptr::null_mut(), 10.0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_keep(ctx: *mut PonkoCtx, seconds: f32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if seconds.is_nan() || seconds < 0.0 {
                return Err(invalid("seconds must be 0 or more"));
            }
            c.rewind.keep_seconds(seconds);
            Ok(())
        })
    })
}

/// How much memory it may take (256 MB unless set). With less than the
/// seconds need, older ticks are kept further apart.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_rewind_memory_limit(std::ptr::null_mut(), 1 << 26) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_memory_limit(ctx: *mut PonkoCtx, bytes: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.rewind.memory_limit(usize::try_from(bytes).unwrap_or(usize::MAX));
            Ok(())
        })
    })
}

/// Goes back `ticks` ticks: from a simulation system when its tick is over,
/// from a frame system at the start of the next frame, also while the game is
/// paused. Called in every tick, time runs backwards at `ticks` times the
/// speed. Nothing happens when nothing is kept.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_rewind_back(std::ptr::null_mut(), 2) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_back(ctx: *mut PonkoCtx, ticks: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.rewind.back(ticks);
            Ok(())
        })
    })
}

/// Goes to the state before tick `tick` (see `ponko_ctx_sim_tick`), or to the
/// last one kept before it. When: as for `ponko_ctx_rewind_back`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_rewind_to(std::ptr::null_mut(), 60) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_to(ctx: *mut PonkoCtx, tick: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.rewind.to(tick);
            Ok(())
        })
    })
}

/// Which ticks there are to go back to, and what they take.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_rewind_state(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks; `out_state` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_state(ctx: *mut PonkoCtx, out_state: *mut PonkoRewindState) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let ticks = c.rewind.ticks();
            let state = PonkoRewindState {
                any: ticks.is_some(),
                rewinding: c.rewind.is_rewinding(),
                seconds: c.rewind.seconds(),
                oldest: ticks.as_ref().map_or(0, |ticks| *ticks.start()),
                newest: ticks.as_ref().map_or(0, |ticks| *ticks.end()),
                bytes: c.rewind.bytes() as u64,
            };
            out(out_state, state)
        })
    })
}

/// Why nothing is kept though it is on, such as a component that can't be
/// copied; empty when all is well. `*out_len` is always the length; the text
/// is copied only when it fits in `capacity`.
/// ```
/// let status = unsafe { ponko_ffi::ponko_ctx_rewind_problem(std::ptr::null_mut(), std::ptr::null_mut(), 0, std::ptr::null_mut()) };
/// assert_eq!(status as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks; `buffer` writable for
/// `capacity` bytes (or null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_problem(
    ctx: *mut PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            write_text(buffer, capacity, out_len, c.rewind.problem().unwrap_or_default())
        })
    })
}

/// The names of the game's resources that kept their values when it last went
/// back, one to a line: `ponko_world_snapshot_resource` takes one along.
/// `*out_len` is always the length; the text is copied only when it fits in
/// `capacity`.
/// ```
/// let status = unsafe { ponko_ffi::ponko_ctx_rewind_left_out(std::ptr::null_mut(), std::ptr::null_mut(), 0, std::ptr::null_mut()) };
/// assert_eq!(status as u32, 1);
/// ```
/// # Safety
/// `ctx` must be null or live, outside query callbacks; `buffer` writable for
/// `capacity` bytes (or null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_rewind_left_out(
    ctx: *mut PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            write_text(buffer, capacity, out_len, &c.rewind.left_out().join("\n"))
        })
    })
}

/// Has the resource called `name` go back too, in a rewind, in a rollback
/// session and with `ponko_world_restore_snapshot` (Rust
/// `World::snapshot_resource_dynamic`). The world needn't have it yet. Its
/// bytes are copied, so it should own nothing by pointer.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     assert_eq!(ponko_world_snapshot_resource(w, c"Score".as_ptr()), PonkoStatus::PONKO_OK);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `name` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_snapshot_resource(world: *mut PonkoWorld, name: *const c_char) -> PonkoStatus {
    boundary(|| {
        if name.is_null() {
            return Err(invalid("name is null"));
        }
        // SAFETY: caller supplies a NUL-terminated name.
        let name = unsafe { CStr::from_ptr(name) };
        let name = name.to_str().map_err(|_| invalid("name is not UTF-8"))?;
        // SAFETY: access validates null and guards the live handle.
        unsafe {
            access(world, |w, _| {
                w.snapshot_resource_dynamic(name);
                Ok(())
            })
        }
    })
}
