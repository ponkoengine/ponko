//! Whether a sound still plays, and the sounds that ended (Rust
//! `Audio::state` and the event `SoundEnded`), headless runs included.

use ponko::audio::{SoundEnded, SoundState};

use crate::ctx::{ctx_access, events_kept, out};
use crate::media::{PonkoPlaying, PonkoSound, playing_from_c, playing_to_c, sound_to_c};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// What became of a sound that was started (Rust `SoundState`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoSoundState {
    /// Played to its end or stopped.
    PONKO_SOUND_ENDED = 0,
    /// Playing, also while it fades out or its bus is paused. Every sound of
    /// a headless run plays like this, in silence.
    PONKO_SOUND_PLAYING = 1,
    /// Followed but not heard: over the voice limits, too quiet or far away,
    /// or there is no output device.
    PONKO_SOUND_VIRTUAL = 2,
    /// Waiting for the player's first click in a browser.
    PONKO_SOUND_WAITING = 3,
}

/// What became of `playing` (Rust `Audio::state`; `Audio::is_playing` is
/// "not `PONKO_SOUND_ENDED`").
/// ```
/// let mut state = ponko_ffi::PonkoSoundState::PONKO_SOUND_ENDED;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_sound_state(std::ptr::null_mut(), Default::default(), &mut state) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_state` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_sound_state(
    ctx: *mut PonkoCtx,
    playing: PonkoPlaying,
    out_state: *mut PonkoSoundState,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let state = match c.audio.state(playing_from_c(playing)) {
                SoundState::Ended => PonkoSoundState::PONKO_SOUND_ENDED,
                SoundState::Virtual => PonkoSoundState::PONKO_SOUND_VIRTUAL,
                SoundState::Waiting => PonkoSoundState::PONKO_SOUND_WAITING,
                _ => PonkoSoundState::PONKO_SOUND_PLAYING,
            };
            out(out_state, state)
        })
    })
}

/// A sound that is over (Rust `SoundEnded`), from `ponko_ctx_sounds_ended`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoSoundEnded>(), 24);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoSoundEnded {
    /// Its handle, as the play call returned it.
    pub playing: PonkoPlaying,
    /// The sound it played.
    pub sound: PonkoSound,
    /// False if it played to its end, true if it was cut off (stopped, faded
    /// out, its sound freed, its entity gone).
    pub stopped: bool,
}

/// The sounds that ended since this system last read them (Rust
/// `ctx.events.read::<SoundEnded>()`), oldest first: `out_count` of them at
/// `*out_ended`. Each is told once, at the start of the frame after it ended
/// (the next tick in a headless run). Read once per system, as a second read
/// gives only newer ones; not in `ponko_query_par`.
///
/// Ownership: `out_ended` receives a borrowed view of an array the engine
/// owns, valid until the system returns; never free it.
/// ```
/// let (mut e, mut n) = (std::ptr::null(), 0usize);
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_sounds_ended(std::ptr::null_mut(), &mut e, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_sounds_ended(
    ctx: *mut PonkoCtx,
    out_ended: *mut *const PonkoSoundEnded,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_ended.is_null() || out_count.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; the array holds plain values.
        unsafe {
            let (ptr, len) = events_kept(ctx, |events| {
                Ok(events
                    .read::<SoundEnded>()
                    .iter()
                    .map(|e| PonkoSoundEnded {
                        playing: playing_to_c(e.playing),
                        sound: sound_to_c(e.sound),
                        stopped: e.stopped,
                    })
                    .collect())
            })?;
            out(out_ended, ptr)?;
            out(out_count, len)
        }
    })
}
