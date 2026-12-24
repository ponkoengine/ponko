//! `PonkoLifetime` and the clock of the timers from C. A cooldown is one
//! line there (compare `ponko_ctx_sim_time`); an entity that goes away by
//! itself isn't.
use ponko::timers::Lifetime;

use crate::ctx::ctx_access;
use crate::{PonkoCtx, PonkoStatus, PonkoWorld, boundary, builtin};

/// Despawns its entity after `seconds`, with everything attached to it
/// (Rust `Lifetime`): a bullet, a corpse. The engine does it at the end of
/// a tick. Same layout as in Rust, so it works as a query column.
/// `{2.0f, 0.3f}` in C is 2 seconds with the sprite fading over the last 0.3.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoLifetime>(), 16);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoLifetime {
    /// How long it stays.
    pub seconds: f32,
    /// The last seconds over which its sprite fades out; 0 for none.
    pub fade: f32,
    /// The engine's: when it ends. Leave it 0.
    pub until: f64,
}

const _: () = {
    assert!(size_of::<PonkoLifetime>() == size_of::<Lifetime>());
    assert!(align_of::<PonkoLifetime>() == align_of::<Lifetime>());
};

/// The id of the built-in `Lifetime` component (`PonkoLifetime` in C),
/// registering it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_lifetime_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_lifetime_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { builtin::<Lifetime>(world, out_id) }
}

/// Holds the clock every `PonkoLifetime` runs on, or lets it go on (Rust
/// `Ctx::hold_timers`): for a pause menu that is a state of the game, under
/// which the simulation goes on.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_hold_timers(std::ptr::null_mut(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_hold_timers(ctx: *mut PonkoCtx, hold: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.hold_timers(hold);
            Ok(())
        })
    })
}
