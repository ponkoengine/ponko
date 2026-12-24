//! Pausing by itself when the player is away (Rust `Game::pause_when_away`).
use ponko::prelude::{PauseWhenAway, PlayerAway};

use crate::ctx::ctx_access;
use crate::game::{build, ok};
use crate::{PonkoCtx, PonkoGame, PonkoStatus, boundary, invalid};

/// For `ponko_game_pause_when_away`: goes on playing without the focus.
pub const PONKO_AWAY_IGNORE_FOCUS: u32 = 1;
/// Holds the music too.
pub const PONKO_AWAY_HOLD_MUSIC: u32 = 2;
/// Goes on by itself when the player is back.
pub const PONKO_AWAY_GO_ON_BY_ITSELF: u32 = 4;
/// Pauses in a network session too.
pub const PONKO_AWAY_ALSO_ONLINE: u32 = 8;

/// Why the game paused by itself: `ponko_ctx_paused_because`.
/// ```
/// assert_eq!(ponko_ffi::PonkoPlayerAway::PONKO_PLAYER_AWAY_CONTROLLER as u32, 2);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoPlayerAway {
    /// It isn't paused by itself.
    PONKO_PLAYER_AWAY_NONE = 0,
    /// Another window has the focus.
    PONKO_PLAYER_AWAY_FOCUS = 1,
    /// The controller they played with is gone.
    PONKO_PLAYER_AWAY_CONTROLLER = 2,
    /// The Steam overlay is open.
    PONKO_PLAYER_AWAY_OVERLAY = 3,
    /// The app is in the background, or the browser's tab is hidden.
    PONKO_PLAYER_AWAY_SUSPENDED = 4,
}

/// Pauses the game by itself when the player is away (Rust
/// `Game::pause_when_away`): the window loses the focus, the controller they
/// play with is unplugged, the Steam overlay opens, the app goes to the
/// background. `playing` and `paused` are both null, to hold the simulation
/// until the player presses something, or both states of the game
/// (`ponko_game_state` first): then `paused` is pushed over `playing`.
/// `flags`: `PONKO_AWAY_*`, or 0.
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_game_pause_when_away(std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), 0) } as u32, 1);
/// ```
/// # Safety
/// Live game; `playing` and `paused` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_game_pause_when_away(
    game: *mut PonkoGame,
    playing: *const u32,
    paused: *const u32,
    flags: u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        let states = playing.as_ref().copied().zip(paused.as_ref().copied());
        if states.is_none() && !(playing.is_null() && paused.is_null()) {
            return boundary(|| Err(invalid("give both states, or neither")));
        }
        build(game, |g| {
            let mut away = PauseWhenAway::default();
            if let Some((playing, paused)) = states {
                if !g.has_state::<u32>() {
                    return (
                        g,
                        Err(invalid("the game has no state machine: call ponko_game_state first")),
                    );
                }
                away = away.state(playing, paused);
            }
            if flags & PONKO_AWAY_IGNORE_FOCUS != 0 {
                away = away.ignore_focus();
            }
            if flags & PONKO_AWAY_HOLD_MUSIC != 0 {
                away = away.hold_music();
            }
            if flags & PONKO_AWAY_GO_ON_BY_ITSELF != 0 {
                away = away.go_on_by_itself();
            }
            if flags & PONKO_AWAY_ALSO_ONLINE != 0 {
                away = away.also_online();
            }
            ok(g.pause_when_away(away))
        })
    }
}

/// Writes why the game paused by itself (a `PonkoPlayerAway`) until it goes
/// on, and the controller's slot if that was the reason (Rust
/// `Ctx::paused_because`). `out_slot` may be null.
/// ```
/// let mut why = 9;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_paused_because(std::ptr::null_mut(), &mut why, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_why` null or writable; `out_slot` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_paused_because(
    ctx: *mut PonkoCtx,
    out_why: *mut u32,
    out_slot: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_why.is_null() {
                return Err(invalid("out_why is null"));
            }
            let mut slot = 0;
            let why = match c.paused_because() {
                None => PonkoPlayerAway::PONKO_PLAYER_AWAY_NONE,
                Some(PlayerAway::Controller(pad)) => {
                    slot = u8::from(pad).into();
                    PonkoPlayerAway::PONKO_PLAYER_AWAY_CONTROLLER
                }
                Some(PlayerAway::Overlay) => PonkoPlayerAway::PONKO_PLAYER_AWAY_OVERLAY,
                Some(PlayerAway::Suspended) => PonkoPlayerAway::PONKO_PLAYER_AWAY_SUSPENDED,
                Some(_) => PonkoPlayerAway::PONKO_PLAYER_AWAY_FOCUS,
            };
            *out_why = why as u32;
            if let Some(out) = out_slot.as_mut() {
                *out = slot;
            }
            Ok(())
        })
    })
}
