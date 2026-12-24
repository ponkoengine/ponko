//! Holding only the 2D physics step (the `physics` feature) or the 3D one
//! (`physics3d`): a pause screen whose own systems keep running. Without
//! the feature, its calls fail with an error naming it.
use crate::PonkoStatus;

/// Holds the 2D physics step until `ponko_ctx_resume_physics`, while every
/// other system keeps running and the tick counter goes on. While held, bodies
/// keep their transforms and velocities, no collision events are sent, and ray
/// and overlap queries see the last step's state.
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_pause_physics(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_pause_physics(ctx: *mut crate::PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::set_paused(ctx, true) }
}

/// Lets the 2D physics step run again after `ponko_ctx_pause_physics`.
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_resume_physics(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_resume_physics(ctx: *mut crate::PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::set_paused(ctx, false) }
}

/// Whether `ponko_ctx_pause_physics` holds the 2D physics step.
/// # Safety
/// `ctx` must be null or live, outside query callbacks; `out_paused` writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_is_physics_paused(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_is_physics_paused(ctx: *mut crate::PonkoCtx, out_paused: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::is_paused(ctx, out_paused) }
}

#[cfg(feature = "physics")]
mod imp {
    use crate::ctx::{ctx_access, out};
    use crate::{PonkoCtx, PonkoStatus, boundary};

    pub(super) unsafe fn set_paused(ctx: *mut PonkoCtx, paused: bool) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        boundary(|| unsafe {
            ctx_access(ctx, |c| {
                if paused {
                    c.physics.pause();
                } else {
                    c.physics.resume();
                }
                Ok(())
            })
        })
    }

    pub(super) unsafe fn is_paused(ctx: *mut PonkoCtx, out_paused: *mut bool) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        boundary(|| unsafe { ctx_access(ctx, |c| out(out_paused, c.physics.is_paused())) })
    }
}

#[cfg(not(feature = "physics"))]
mod imp {
    //! Without the feature: every call fails, saying why.
    use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

    fn off() -> Result<(), crate::Failure> {
        Err(invalid("ponko_ffi was built without the `physics` feature"))
    }
    pub(super) unsafe fn set_paused(_: *mut PonkoCtx, _: bool) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn is_paused(_: *mut PonkoCtx, _: *mut bool) -> PonkoStatus {
        boundary(off)
    }
}

/// Holds the 3D physics step until `ponko_ctx_resume_physics3d`, while every
/// other system keeps running and the tick counter goes on. While held, bodies
/// keep their transforms and velocities, no collision events are sent, and ray
/// and overlap queries see the last step's state.
/// The same call as `ponko_ctx_pause_physics`, on the 3D world (the
/// `physics3d` feature): characters keep their velocity too, but don't move.
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_pause_physics3d(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_pause_physics3d(ctx: *mut crate::PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp3d::set_paused(ctx, true) }
}

/// Lets the 3D physics step run again after `ponko_ctx_pause_physics3d`.
/// # Safety
/// `ctx` must be null or live, outside query callbacks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_resume_physics3d(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_resume_physics3d(ctx: *mut crate::PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp3d::set_paused(ctx, false) }
}

/// Whether `ponko_ctx_pause_physics3d` holds the 3D physics step.
/// # Safety
/// `ctx` must be null or live, outside query callbacks; `out_paused` writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_is_physics3d_paused(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_is_physics3d_paused(
    ctx: *mut crate::PonkoCtx,
    out_paused: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp3d::is_paused(ctx, out_paused) }
}

#[cfg(feature = "physics3d")]
mod imp3d {
    use crate::ctx::{ctx_access, out};
    use crate::{PonkoCtx, PonkoStatus, boundary};

    pub(super) unsafe fn set_paused(ctx: *mut PonkoCtx, paused: bool) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        boundary(|| unsafe {
            ctx_access(ctx, |c| {
                if paused {
                    c.physics3d.pause();
                } else {
                    c.physics3d.resume();
                }
                Ok(())
            })
        })
    }

    pub(super) unsafe fn is_paused(ctx: *mut PonkoCtx, out_paused: *mut bool) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        boundary(|| unsafe { ctx_access(ctx, |c| out(out_paused, c.physics3d.is_paused())) })
    }
}

#[cfg(not(feature = "physics3d"))]
mod imp3d {
    //! Without the feature: every call fails, saying why.
    use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

    fn off() -> Result<(), crate::Failure> {
        Err(invalid("ponko_ffi was built without the `physics3d` feature"))
    }
    pub(super) unsafe fn set_paused(_: *mut PonkoCtx, _: bool) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn is_paused(_: *mut PonkoCtx, _: *mut bool) -> PonkoStatus {
        boundary(off)
    }
}
