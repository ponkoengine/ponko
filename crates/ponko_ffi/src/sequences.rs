//! Sequences from C (Rust `Sequence`, `ctx.sequences`), given as JSON: the
//! form a file holds them in, with numbers where the game's code comes in.
use std::ffi::{c_char, c_void};

use ponko::prelude::{Ctx, Sequence};

use crate::ctx::{ctx_access, text, with_ctx};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// The game's code in a sequence: `step` is the number a `{"host": 3}`, an
/// `{"until_host": 3}` or the `until_host` of a `repeat` gave. For the last
/// two it returns whether the condition is true.
pub type PonkoSequenceFn = Option<unsafe extern "C" fn(ctx: *mut PonkoCtx, step: u32, user: *mut c_void) -> bool>;

struct Host {
    run: unsafe extern "C" fn(*mut PonkoCtx, u32, *mut c_void) -> bool,
    user: *mut c_void,
    free_user: crate::PonkoFreeUserFn,
}
// SAFETY: the engine calls it only on the simulation thread; the caller of
// ponko_ctx_play_sequence promised that `free_user` may run on any.
unsafe impl Send for Host {}
// SAFETY: as above, never from two threads at a time.
unsafe impl Sync for Host {}

impl Host {
    fn call(&self, ctx: &mut Ctx, step: u32) -> bool {
        // SAFETY: the caller promised `run` and `user` stay valid until `free_user`.
        with_ctx(ctx, |c| unsafe { (self.run)(c, step, self.user) })
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(free) = self.free_user {
            // SAFETY: called once; the engine owns `user`.
            unsafe { free(self.user) }
        }
    }
}

/// Plays a sequence under `name` (Rust `ctx.sequences.play`): steps that
/// follow each other. `json` is the list of steps as a file holds it (the
/// guide's "Sequences"). For the game's own code, `{"host": n}` calls
/// `host_fn` with `n`, and `{"until_host": n}` asks it every tick until it
/// returns true. `PONKO_INVALID_ARGUMENT` for JSON that isn't a sequence.
///
/// Ownership: on success the engine owns `user`: it calls `free_user(user)`
/// (if not null) once, when the sequence is over or the game is freed. On an
/// error it stays the caller's.
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_ctx_play_sequence(std::ptr::null_mut(), c"x".as_ptr(), c"[]".as_ptr(), None, std::ptr::null_mut(), None) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` and `json` null or C strings; `host_fn` and
/// `user` valid until `free_user` is called or the game is freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_play_sequence(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    json: *const c_char,
    host_fn: PonkoSequenceFn,
    user: *mut c_void,
    free_user: crate::PonkoFreeUserFn,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            let mut sequence: Sequence =
                serde_json::from_str(text(json)?).map_err(|e| crate::invalid_owned(format!("not a sequence: {e}")))?;
            if let Some(run) = host_fn {
                let host = Host { run, user, free_user };
                sequence = sequence.hosted(move |ctx, step| host.call(ctx, step));
            } else if let Some(free) = free_user {
                free(user);
            }
            c.sequences.play(name, &sequence);
            Ok(())
        })
    })
}

/// What `ponko_ctx_control_sequence` does (Rust `Sequences`).
/// ```
/// assert_eq!(ponko_ffi::PonkoSequenceControl::PONKO_SEQUENCE_SKIP as u32, 3);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoSequenceControl {
    /// Holds it where it is, with what it is moving.
    PONKO_SEQUENCE_PAUSE = 0,
    /// Goes on after a pause.
    PONKO_SEQUENCE_RESUME = 1,
    /// Ends it here: what it is moving stays where it is.
    PONKO_SEQUENCE_STOP = 2,
    /// Does everything that is left at once: moves jump to their end, the
    /// game's code runs, waits are left out.
    PONKO_SEQUENCE_SKIP = 3,
}

/// Pauses, resumes, stops or skips the sequence called `name`; does nothing
/// if none of that name plays. `control` is a `PonkoSequenceControl`.
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_ctx_control_sequence(std::ptr::null_mut(), c"x".as_ptr(), 3) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_control_sequence(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    control: u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let name = text(name)?;
            match control {
                0 => c.sequences.pause(name),
                1 => c.sequences.resume(name),
                2 => c.sequences.stop(name),
                3 => c.sequences.skip(name),
                _ => return Err(invalid("not a PonkoSequenceControl")),
            }
            Ok(())
        })
    })
}

/// Writes whether a sequence of that name plays, paused or not (Rust
/// `is_playing`).
/// ```
/// use ponko_ffi::*;
/// let mut plays = false;
/// assert_eq!(unsafe { ponko_ctx_is_sequence_playing(std::ptr::null_mut(), c"x".as_ptr(), &mut plays) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `name` null or a C string; `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_is_sequence_playing(
    ctx: *mut PonkoCtx,
    name: *const c_char,
    out: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out.is_null() {
                return Err(invalid("out is null"));
            }
            *out = c.sequences.is_playing(text(name)?);
            Ok(())
        })
    })
}
