//! Fades and wipes between screens from C (Rust `ScreenWipe`,
//! `Ctx::set_state_with`, `Ctx::wipe`).

use std::ffi::c_void;

use ponko::prelude::*;
use ponko::state::State;
use ponko::wipe::ScreenWipe;
use ponko_ecs::Entity;

use crate::ctx::{ctx_access, out, with_ctx};
use crate::states::ExitCall;
use crate::types::{PonkoColor, PonkoTexture, PonkoVec2, texture_from_c};
use crate::{Failure, PonkoCtx, PonkoStatus, PonkoSystemFn, boundary, invalid};

/// The whole screen turns into one color (Rust `ScreenWipe::fade`).
pub const PONKO_WIPE_FADE: u32 = 0;
/// A round hole closes and opens (Rust `ScreenWipe::circle`).
pub const PONKO_WIPE_CIRCLE: u32 = 1;
/// An edge moves across the window (Rust `ScreenWipe::side`).
pub const PONKO_WIPE_SIDE: u32 = 2;
/// In the order of a picture's brightness, its dark parts first (Rust
/// `ScreenWipe::image`).
pub const PONKO_WIPE_IMAGE: u32 = 3;

/// How the screen is covered and shown again around a change (Rust
/// `ScreenWipe`). Make it with `ponko_screen_wipe` and change what you need.
/// ```
/// assert_eq!(ponko_ffi::ponko_screen_wipe(ponko_ffi::PONKO_WIPE_CIRCLE, 0.4).seconds, 0.4);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoScreenWipe {
    /// One of the `PONKO_WIPE_*` values.
    pub shape: u32,
    /// Seconds until everything is covered, and as many to show it again.
    pub seconds: f32,
    /// What the screen is covered with. Default black.
    pub color: PonkoColor,
    /// How soft the edge is, 0 (sharp) to 1.
    pub softness: f32,
    /// `PONKO_WIPE_SIDE`: where the edge moves to. Default to the right.
    pub direction: PonkoVec2,
    /// `PONKO_WIPE_IMAGE`: the picture.
    pub image: PonkoTexture,
    /// `PONKO_WIPE_CIRCLE`: it closes around `center` instead of the middle
    /// of the window.
    pub has_center: bool,
    /// The entity it closes around; ignored unless `has_center`.
    pub center: u64,
}

/// A black wipe of `shape` (a `PONKO_WIPE_*` value) that closes in `seconds`
/// and opens in as many. A picture still needs its `image`.
/// ```
/// assert!(!ponko_ffi::ponko_screen_wipe(ponko_ffi::PONKO_WIPE_FADE, 0.4).has_center);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_screen_wipe(shape: u32, seconds: f32) -> PonkoScreenWipe {
    PonkoScreenWipe {
        shape,
        seconds,
        color: PonkoColor {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        },
        softness: if shape == PONKO_WIPE_IMAGE { 0.05 } else { 0.0 },
        direction: PonkoVec2 { x: 1.0, y: 0.0 },
        image: PonkoTexture {
            id: 0,
            width: 0,
            height: 0,
        },
        has_center: false,
        center: 0,
    }
}

/// # Safety
/// `wipe` null or readable.
unsafe fn wipe_from_c(wipe: *const PonkoScreenWipe) -> Result<ScreenWipe, Failure> {
    // SAFETY: the caller's contract.
    let w = unsafe { wipe.as_ref() }.ok_or_else(|| invalid("wipe is null"))?;
    let made = match w.shape {
        PONKO_WIPE_FADE => ScreenWipe::fade(w.seconds),
        PONKO_WIPE_CIRCLE => ScreenWipe::circle(w.seconds),
        PONKO_WIPE_SIDE => ScreenWipe::side(vec2(w.direction.x, w.direction.y), w.seconds),
        PONKO_WIPE_IMAGE => ScreenWipe::image(texture_from_c(w.image), w.seconds),
        other => return Err(crate::invalid_owned(format!("{other} is no PONKO_WIPE_* shape"))),
    };
    let color = Color::rgba(w.color.r, w.color.g, w.color.b, w.color.a);
    let made = made.color(color).softness(w.softness);
    Ok(if w.has_center {
        made.centered_on(Entity::from_bits(w.center))
    } else {
        made
    })
}

/// Covers the screen with `wipe`, enters `state` while nothing can be seen,
/// and shows the screen again once it is ready (Rust's
/// `Ctx::set_state_with`): a level change with a fade in one call. The game
/// gets no input until the screen opens again; another call meanwhile
/// replaces the state asked for. Without `ponko_game_state` first:
/// `PONKO_INVALID_ARGUMENT`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_state_with(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live, outside query callbacks; `wipe` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_state_with(
    ctx: *mut PonkoCtx,
    state: u32,
    wipe: *const PonkoScreenWipe,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let wipe = wipe_from_c(wipe)?;
            if c.world.get_resource::<State<u32>>().is_none() {
                return Err(crate::states::no_state());
            }
            c.set_state_with(state, wipe);
            Ok(())
        })
    })
}

/// Covers the screen with `wipe`, runs `work` once while nothing can be seen,
/// between two ticks, and shows the screen again (Rust's `Ctx::wipe`): for a
/// change that isn't a state. Called again before the screen is covered (a
/// door touched for several ticks), the new `work` takes the place of the one
/// before.
///
/// Ownership: on success the engine owns `user`: it calls `free_user(user)`
/// (if not null) once, after the call or when the game is freed. On an error
/// it stays the caller's.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_wipe(std::ptr::null_mut(), std::ptr::null(), None, std::ptr::null_mut(), None) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live, outside query callbacks; `wipe` null or readable;
/// `work` and `user` valid until `free_user` is called or the game is freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_wipe(
    ctx: *mut PonkoCtx,
    wipe: *const PonkoScreenWipe,
    work: PonkoSystemFn,
    user: *mut c_void,
    free_user: crate::PonkoFreeUserFn,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let wipe = wipe_from_c(wipe)?;
            let run = work.ok_or_else(|| invalid("work is null"))?;
            let call = ExitCall { run, user, free_user };
            c.wipe(wipe, move |ctx: &mut Ctx| {
                let call = call;
                // SAFETY: the caller promised `run` and `user` stay valid until `free_user`.
                with_ctx(ctx, |c| (call.run)(c, call.user));
            });
            Ok(())
        })
    })
}

/// Whether a wipe closes or covers the screen (Rust's `Ctx::wipe_covers`):
/// the game gets no input meanwhile.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_wipe_covers(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live, outside query callbacks; `out_covers` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_wipe_covers(ctx: *mut PonkoCtx, out_covers: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_covers, c.wipe_covers())) })
}

/// Moves the middle of the running wipe's circle to `entity` (Rust's
/// `Ctx::center_wipe`): from the new level's setup, so that it opens around
/// the player there.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_center_wipe(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live, outside query callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_center_wipe(ctx: *mut PonkoCtx, entity: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.center_wipe(crate::particles::entity(c, entity)?);
            Ok(())
        })
    })
}
