//! Levels that begin from C: the work of `Game::on_level`.
use std::ffi::{CString, c_char, c_void};

use ponko::level_began::{LevelBegan, LevelWhy};

use crate::ctx::{PonkoCtx, with_ctx};
use crate::game::{PonkoGame, build, ok};
use crate::{PonkoStatus, invalid};

/// How a level came (Rust `LevelWhy`).
/// ```
/// assert_eq!(ponko_ffi::PonkoLevelWhy::PONKO_LEVEL_LOADED as u32, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoLevelWhy {
    /// As its file has it, with `ponko_ctx_load_scene` or as the first level
    /// of a project.
    PONKO_LEVEL_LOADED = 0,
    /// Entered for the first time.
    PONKO_LEVEL_ENTERED = 1,
    /// Entered again: it is as it was left.
    PONKO_LEVEL_CAME_BACK = 2,
    /// Part of a save that was loaded.
    PONKO_LEVEL_FROM_SAVE = 3,
    /// Part of the world this machine got when it joined a lockstep game.
    PONKO_LEVEL_JOINED = 4,
    /// It was there, and its file changed while the game runs.
    PONKO_LEVEL_RELOADED = 5,
}

/// A level that began (Rust `LevelBegan`).
/// ```
/// let why = ponko_ffi::PonkoLevelWhy::PONKO_LEVEL_ENTERED;
/// let level = ponko_ffi::PonkoLevelBegan { path: c"levels/a.json".as_ptr(), root: 1, has_root: true, why };
/// assert_eq!(level.why, why);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLevelBegan {
    /// The level's file. Empty for a save of a world that no level was
    /// entered in. Valid until the function returns.
    pub path: *const c_char,
    /// The level's root, if it was entered.
    pub root: u64,
    /// Whether `root` is one.
    pub has_root: bool,
    /// How it came.
    pub why: PonkoLevelWhy,
}

/// Work for a level that begins. `ctx` and `level` are valid until it
/// returns.
/// ```
/// let none: ponko_ffi::PonkoLevelFn = None;
/// assert!(none.is_none());
/// ```
pub type PonkoLevelFn =
    Option<unsafe extern "C" fn(ctx: *mut PonkoCtx, level: *const PonkoLevelBegan, user: *mut c_void)>;

fn why_to_c(why: LevelWhy) -> PonkoLevelWhy {
    match why {
        LevelWhy::Entered => PonkoLevelWhy::PONKO_LEVEL_ENTERED,
        LevelWhy::CameBack => PonkoLevelWhy::PONKO_LEVEL_CAME_BACK,
        LevelWhy::FromSave => PonkoLevelWhy::PONKO_LEVEL_FROM_SAVE,
        LevelWhy::Joined => PonkoLevelWhy::PONKO_LEVEL_JOINED,
        LevelWhy::Reloaded => PonkoLevelWhy::PONKO_LEVEL_RELOADED,
        _ => PonkoLevelWhy::PONKO_LEVEL_LOADED,
    }
}

/// Runs `work` for every level that begins, whichever way it came (Rust
/// `Game::on_level`): loaded, entered, part of a save, or its file changed.
/// It is done once the system that loaded the level returns, before any other
/// system sees the level; for a level that a setup loaded, when all setups
/// are done. Call it more than once for more work.
///
/// Ownership: `user` stays the caller's; the engine passes it to `work` and
/// never frees it. It must stay valid until the game is freed (or its run
/// returns).
///
/// # Safety
/// Live game; `work` and `user` must stay valid while the game runs.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_game_on_level(std::ptr::null_mut(), None, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_game_on_level(
    game: *mut PonkoGame,
    work: PonkoLevelFn,
    user: *mut c_void,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        build(game, |g| {
            let Some(f) = work else {
                return (g, Err(invalid("work is null")));
            };
            ok(g.on_level(move |ctx, level: &LevelBegan| {
                let path = CString::new(level.path.as_str()).unwrap_or_default();
                let level = PonkoLevelBegan {
                    path: path.as_ptr(),
                    root: level.root.map_or(0, |root| root.to_bits()),
                    has_root: level.root.is_some(),
                    why: why_to_c(level.why),
                };
                // SAFETY: the caller of ponko_game_on_level promised `f` and `user` stay valid while the game runs.
                with_ctx(ctx, |c| f(c, &level, user));
            }))
        })
    }
}
