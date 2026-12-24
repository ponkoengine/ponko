//! The world origin from C (Rust `ponko::origin`): where the game's 3D
//! coordinates sit in a larger world, and shifting it so the player stays
//! near zero.
use ponko::math::DVec3;

use crate::ctx::{ctx_access, out};
use crate::three::PonkoVec3;
use crate::types::to_c;
use crate::{PonkoCtx, PonkoStatus, boundary};

/// An absolute position in a large world, in doubles (Rust `DVec3`).
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoDVec3>(), 24);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoDVec3 {
    /// Right.
    pub x: f64,
    /// Up.
    pub y: f64,
    /// Towards the viewer.
    pub z: f64,
}

impl From<DVec3> for PonkoDVec3 {
    fn from(v: DVec3) -> Self {
        Self { x: v.x, y: v.y, z: v.z }
    }
}

impl From<PonkoDVec3> for DVec3 {
    fn from(v: PonkoDVec3) -> Self {
        DVec3::new(v.x, v.y, v.z)
    }
}

fn vec3(v: PonkoVec3) -> ponko::prelude::Vec3 {
    ponko::prelude::vec3(v.x, v.y, v.z)
}

/// Where local zero is in the world (`out_origin`), and how many times the
/// origin has moved (`out_shifts`, may be null): a count that changed since
/// you last looked means positions you keep yourself moved by the
/// difference of the origins.
/// # Safety
/// `ctx` null or live; `out_origin` writable; `out_shifts` null or writable.
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_ctx_world_origin(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_world_origin(
    ctx: *mut PonkoCtx,
    out_origin: *mut PonkoDVec3,
    out_shifts: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let origin = c.gfx.world_origin();
            out(out_origin, origin.position().into())?;
            if !out_shifts.is_null() {
                out(out_shifts, origin.shifts())?;
            }
            Ok(())
        })
    })
}

/// Moves local zero by `delta` (Rust `ponko::origin::shift`): every 3D position
/// the engine holds (entity transforms, cameras, physics, positional sound,
/// particles, trails, instance batches and cells, the terrain height map)
/// becomes `position - delta` at once. A zero or non-finite delta does
/// nothing.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_shift_origin(std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_shift_origin(ctx: *mut PonkoCtx, delta: PonkoVec3) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            ponko::origin::shift(c, vec3(delta));
            Ok(())
        })
    })
}

/// Keeps `focus` within `radius` of local zero (Rust
/// `ponko::origin::keep_near`): once an axis of it is farther, shifts the
/// origin by whole steps toward it. `out_shift` (may be null) gets the
/// shift, zero when there was none.
/// # Safety
/// `ctx` null or live; `out_shift` null or writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_keep_origin_near(std::ptr::null_mut(), Default::default(), 1.0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_keep_origin_near(
    ctx: *mut PonkoCtx,
    focus: PonkoVec3,
    radius: f32,
    out_shift: *mut PonkoVec3,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let shift = ponko::origin::keep_near(c, vec3(focus), radius).unwrap_or_default();
            if !out_shift.is_null() {
                out(out_shift, to_c(shift))?;
            }
            Ok(())
        })
    })
}

/// Whether every view is drawn from a render origin near its camera instead
/// of from zero (Rust `Graphics::set_camera_relative`): a scene hundreds of
/// kilometres out then looks as steady as at zero. Off by default; game
/// coordinates are the same either way.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_camera_relative(std::ptr::null_mut(), true) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_camera_relative(ctx: *mut PonkoCtx, on: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.gfx.set_camera_relative(on);
            Ok(())
        })
    })
}

/// Whether views are drawn camera-relative (see
/// `ponko_ctx_set_camera_relative`).
/// # Safety
/// `ctx` null or live; `out_on` writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_camera_relative(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_camera_relative(ctx: *mut PonkoCtx, out_on: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_on, c.gfx.camera_relative())) })
}
