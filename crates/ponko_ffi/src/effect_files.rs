//! Particle effects from files, as the editor makes them (Rust
//! `Ctx::play_effect` with a path): every setting of an emitter is in the
//! file, also those that the settings structs of C don't have.
use std::ffi::c_char;

use ponko::prelude::{Vec2, Vec3};

use crate::ctx::{ctx_access, text};
use crate::particles::entity;
use crate::types::{PonkoVec2, to_c};
use crate::{PonkoCtx, PonkoStatus, PonkoVec3, boundary, invalid_owned};

/// Reads the particle effect `assets/<path>` ahead, so that the first time
/// it plays doesn't wait for its images (Rust `Ctx::load_effect`). Fails for
/// a file that is missing, broken or without an emitter.
/// # Safety
/// `ctx` null or live; `path` null or NUL-terminated.
/// ```
/// let s = unsafe { ponko_ffi::ponko_ctx_load_effect_file(std::ptr::null_mut(), c"effects/dust.json".as_ptr()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_effect_file(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.load_effect(text(path)?).map_err(invalid_owned)) })
}

/// Plays the 2D particle effect `assets/<path>` once at `at`; its entities go
/// away by themselves (Rust `Ctx::play_effect`). `facing`, if not null, is
/// where the effect's "up" points. `attached_to`, if not null, is an entity
/// the effect follows, with `at` in its space. `out_entity`, if not null,
/// gets the effect's first entity. For a file that can't be played nothing
/// happens, `out_entity` gets an entity that is never alive, and the console
/// says once why.
/// # Safety
/// `ctx` null or live; `path` null or NUL-terminated; the other pointers null
/// or valid.
/// ```
/// use std::ptr::{null, null_mut};
/// let (path, at) = (c"effects/dust.json".as_ptr(), Default::default());
/// let s = unsafe { ponko_ffi::ponko_ctx_play_effect_file2d(null_mut(), path, at, null(), null(), null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_play_effect_file2d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec2,
    facing: *const PonkoVec2,
    attached_to: *const u64,
    out_entity: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let path = text(path)?;
            let to = attached_to.as_ref().map(|&bits| entity(c, bits)).transpose()?;
            let mut effect = c.play_effect(path, to_c::<_, Vec2>(at));
            if let Some(&direction) = facing.as_ref() {
                effect = effect.facing(to_c::<_, Vec2>(direction));
            }
            if let Some(to) = to {
                effect = effect.attached_to(to);
            }
            if let Some(out) = out_entity.as_mut() {
                *out = effect.entity().to_bits();
            }
            Ok(())
        })
    })
}

/// `ponko_ctx_play_effect_file2d` for a 3D effect, whose +Y points along
/// `facing`, such as a wall's normal.
/// # Safety
/// As for `ponko_ctx_play_effect_file2d`.
/// ```
/// use std::ptr::{null, null_mut};
/// let (path, at) = (c"effects/dust.json".as_ptr(), Default::default());
/// let s = unsafe { ponko_ffi::ponko_ctx_play_effect_file3d(null_mut(), path, at, null(), null(), null_mut()) };
/// assert_eq!(s, ponko_ffi::PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_play_effect_file3d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec3,
    facing: *const PonkoVec3,
    attached_to: *const u64,
    out_entity: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let path = text(path)?;
            let to = attached_to.as_ref().map(|&bits| entity(c, bits)).transpose()?;
            let mut effect = c.play_effect(path, to_c::<_, Vec3>(at));
            if let Some(&direction) = facing.as_ref() {
                effect = effect.facing(to_c::<_, Vec3>(direction));
            }
            if let Some(to) = to {
                effect = effect.attached_to(to);
            }
            if let Some(out) = out_entity.as_mut() {
                *out = effect.entity().to_bits();
            }
            Ok(())
        })
    })
}
