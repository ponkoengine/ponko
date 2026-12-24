//! Motion from C: drawing entities between two ticks (Rust `SmoothMotion`),
//! letting them go on in real time during a pause (Rust `RealTime`), and dropping one model's motion vectors for a frame (Rust
//! `Graphics::reset_motion`).
use ponko::prelude::{Entity, RealTime, SmoothMotion};

use crate::ctx::ctx_access;
use crate::{PonkoCtx, PonkoStatus, PonkoWorld, access, boundary, error, invalid};

/// Draws `entity` between where the last two ticks left it (Rust
/// `SmoothMotion`), so what your own simulation systems move by its transform
/// moves evenly on a display faster than the simulation; false draws it where
/// the last tick left it. Physics bodies need no call. Ticks and saves have
/// the exact transform, and saves and scene files keep the setting.
/// `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_set_smooth_motion(w, 42, true), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_set_smooth_motion(world: *mut PonkoWorld, entity: u64, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        access(world, |w, _| {
            let e = Entity::from_bits(entity);
            if !w.is_alive(e) {
                return Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"));
            }
            if on {
                w.insert(e, SmoothMotion);
            } else {
                w.remove::<SmoothMotion>(e);
            }
            Ok(())
        })
    })
}

/// Writes whether `entity` is drawn between two ticks (see
/// `ponko_world_set_smooth_motion`). `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut on = false; assert_eq!(ponko_world_is_smooth_motion(w, 42, &mut on), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_on` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_is_smooth_motion(
    world: *mut PonkoWorld,
    entity: u64,
    out_on: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        if out_on.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; `out_on` checked non-null.
        unsafe {
            access(world, |w, _| {
                let e = Entity::from_bits(entity);
                if !w.is_alive(e) {
                    return Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"));
                }
                *out_on = w.has::<SmoothMotion>(e);
                Ok(())
            })
        }
    })
}

/// Lets `entity`'s animation, particles, trail and 3D sound go on in real
/// time while the game is paused or slowed down (Rust `RealTime`): the
/// character in a pause menu. False has them follow the game's clock, as
/// everything does at first. Its children aren't meant. Saves and scene
/// files keep the setting.
/// `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_set_real_time(w, 42, true), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_set_real_time(world: *mut PonkoWorld, entity: u64, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        access(world, |w, _| {
            let e = Entity::from_bits(entity);
            if !w.is_alive(e) {
                return Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"));
            }
            if on {
                w.insert(e, RealTime);
            } else {
                w.remove::<RealTime>(e);
            }
            Ok(())
        })
    })
}

/// Writes whether `entity` goes on in real time (see
/// `ponko_world_set_real_time`). `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut on = false; assert_eq!(ponko_world_is_real_time(w, 42, &mut on), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_on` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_is_real_time(
    world: *mut PonkoWorld,
    entity: u64,
    out_on: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        if out_on.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; `out_on` checked non-null.
        unsafe {
            access(world, |w, _| {
                let e = Entity::from_bits(entity);
                if !w.is_alive(e) {
                    return Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"));
                }
                *out_on = w.has::<RealTime>(e);
                Ok(())
            })
        }
    })
}

/// Gives `entity`'s model no motion on the next drawn frame (Rust
/// `Graphics::reset_motion`), keeping the rest of the picture's temporal
/// history: call it after teleporting one object, or when its animation
/// snaps to another pose with no blend, so TAA and temporal AO don't smear
/// it along a path it never took. For a LOD group pass the group's entity;
/// for a mesh posed through another entity's skeleton, the mesh's. A stale
/// entity is an error.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_reset_motion(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_reset_motion(ctx: *mut PonkoCtx, entity: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let entity = Entity::from_bits(entity);
            if !c.world.is_alive(entity) {
                return Err(invalid("no such entity"));
            }
            c.gfx.reset_motion(entity);
            Ok(())
        })
    })
}
