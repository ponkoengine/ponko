//! Automatic quality from C (Rust `SceneSettings::set_quality_autotune` and
//! the calls beside it): the render scale and the sun's shadow resolution
//! follow the measured GPU time.
use ponko::render::{QualityAutotune, QualityAutotuneReason as Reason};

use crate::ctx::{PonkoCtx, ctx_access, out};
use crate::{PonkoStatus, boundary, invalid};

/// What automatic quality aims at and what it may choose (Rust
/// `QualityAutotune`). Start from `ponko_quality_autotune_default`.
/// ```
/// assert_eq!(ponko_ffi::ponko_quality_autotune_default().max_render_scale, 1.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoQualityAutotune {
    /// GPU time a frame may take, in milliseconds. Default 16.667 (60 Hz).
    pub target_gpu_ms: f32,
    /// The smallest render scale, 0.25 to 2. Default 0.5.
    pub min_render_scale: f32,
    /// The largest render scale. Default 1.
    pub max_render_scale: f32,
    /// The smallest sun shadow resolution, 256 to 4096. Default 512.
    pub min_shadow_resolution: u32,
    /// The largest sun shadow resolution. Default 2048.
    pub max_shadow_resolution: u32,
}

/// Why automatic quality waits, or why it last changed something (Rust
/// `QualityAutotuneReason`).
/// ```
/// assert_eq!(ponko_ffi::PonkoQualityAutotuneReason::PONKO_QUALITY_FROZEN as u32, 1);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoQualityAutotuneReason {
    /// No recent GPU time to go by.
    PONKO_QUALITY_GPU_UNAVAILABLE = 0,
    /// Frozen by the game, a headless run, a screenshot or a pause.
    PONKO_QUALITY_FROZEN = 1,
    /// Watching until the time has been off target for long enough.
    PONKO_QUALITY_OBSERVING = 2,
    /// Waiting after a change.
    PONKO_QUALITY_COOLDOWN = 3,
    /// The GPU took too long.
    PONKO_QUALITY_OVER_BUDGET = 4,
    /// The GPU had time to spare.
    PONKO_QUALITY_UNDER_BUDGET = 5,
    /// Nothing it may change goes further that way.
    PONKO_QUALITY_BOUNDS_OR_PINNED = 6,
    /// The next step up would likely take too long.
    PONKO_QUALITY_INSUFFICIENT_HEADROOM = 7,
}

/// What automatic quality does now (Rust `QualityAutotuneStatus`, without its
/// history).
/// ```
/// let status = std::mem::size_of::<ponko_ffi::PonkoQualityAutotuneStatus>();
/// assert!(status >= 40);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoQualityAutotuneStatus {
    /// The policy, its values in range.
    pub policy: PonkoQualityAutotune,
    /// The render scale now.
    pub render_scale: f32,
    /// The sun shadow resolution now.
    pub shadow_resolution: u32,
    /// Whether the game chose the render scale itself, so it is left alone.
    pub render_scale_pinned: bool,
    /// The same for the shadow resolution.
    pub shadow_resolution_pinned: bool,
    /// Whether the game froze it.
    pub frozen: bool,
    /// Why it waits, or why it last changed something.
    pub reason: PonkoQualityAutotuneReason,
    /// How many times it has changed something.
    pub changes: u64,
}

fn policy_to_c(q: QualityAutotune) -> PonkoQualityAutotune {
    PonkoQualityAutotune {
        target_gpu_ms: q.target_gpu_ms,
        min_render_scale: q.min_render_scale,
        max_render_scale: q.max_render_scale,
        min_shadow_resolution: q.min_shadow_resolution,
        max_shadow_resolution: q.max_shadow_resolution,
    }
}

/// The default policy: 60 frames a second, a render scale from 0.5 to 1 and a
/// shadow resolution from 512 to 2048.
/// ```
/// assert_eq!(ponko_ffi::ponko_quality_autotune_default().min_shadow_resolution, 512);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_quality_autotune_default() -> PonkoQualityAutotune {
    policy_to_c(QualityAutotune::default())
}

/// Turns automatic quality on with `policy`, or off with null, which keeps its
/// last choices (Rust `SceneSettings::set_quality_autotune`). It changes the
/// render scale and the sun's shadow resolution to hold the GPU time, needs a
/// GPU that measures time, and leaves alone what the game set itself.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_quality_autotune(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `policy` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_quality_autotune(
    ctx: *mut PonkoCtx,
    policy: *const PonkoQualityAutotune,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let policy = policy.as_ref().map(|q| QualityAutotune {
            target_gpu_ms: q.target_gpu_ms,
            min_render_scale: q.min_render_scale,
            max_render_scale: q.max_render_scale,
            min_shadow_resolution: q.min_shadow_resolution,
            max_shadow_resolution: q.max_shadow_resolution,
        });
        if policy.is_some_and(|q| !(q.target_gpu_ms.is_finite() && q.target_gpu_ms > 0.0)) {
            return Err(invalid("target_gpu_ms must be above 0"));
        }
        ctx_access(ctx, |c| {
            c.scene3d.set_quality_autotune(policy);
            Ok(())
        })
    })
}

/// Holds automatic quality where it is, or lets it go on (Rust
/// `SceneSettings::freeze_quality_autotune`), for a recording that must look
/// the same each time. Does nothing while it is off.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_freeze_quality_autotune(std::ptr::null_mut(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_freeze_quality_autotune(ctx: *mut PonkoCtx, frozen: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.scene3d.freeze_quality_autotune(frozen);
            Ok(())
        })
    })
}

/// Sets the render scale (0.25 to 2) and takes it from automatic quality
/// (Rust `SceneSettings::pin_render_scale`): the player chose it.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_pin_render_scale(std::ptr::null_mut(), 1.0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_pin_render_scale(ctx: *mut PonkoCtx, scale: f32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if !(0.25..=2.0).contains(&scale) {
            return Err(invalid("the render scale must be 0.25 to 2"));
        }
        ctx_access(ctx, |c| {
            c.scene3d.pin_render_scale(scale);
            Ok(())
        })
    })
}

/// Sets the sun's shadow resolution (256 to 4096) and takes it from automatic
/// quality (Rust `SceneSettings::pin_shadow_resolution`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_pin_shadow_resolution(std::ptr::null_mut(), 2048) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_pin_shadow_resolution(ctx: *mut PonkoCtx, resolution: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if !(256..=4096).contains(&resolution) {
            return Err(invalid("the shadow resolution must be 256 to 4096"));
        }
        ctx_access(ctx, |c| {
            c.scene3d.pin_shadow_resolution(resolution);
            Ok(())
        })
    })
}

/// What automatic quality does now (Rust `Ctx::quality_autotune_status`), or
/// `PONKO_NOT_FOUND` while it is off.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_quality_autotune_status(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; output writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_quality_autotune_status(
    ctx: *mut PonkoCtx,
    out_status: *mut PonkoQualityAutotuneStatus,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let Some(s) = c.quality_autotune_status() else {
                return Err(crate::error(PonkoStatus::PONKO_NOT_FOUND, "automatic quality is off"));
            };
            use PonkoQualityAutotuneReason::*;
            let reason = match s.reason {
                Reason::Frozen => PONKO_QUALITY_FROZEN,
                Reason::Observing => PONKO_QUALITY_OBSERVING,
                Reason::Cooldown => PONKO_QUALITY_COOLDOWN,
                Reason::OverBudget => PONKO_QUALITY_OVER_BUDGET,
                Reason::UnderBudget => PONKO_QUALITY_UNDER_BUDGET,
                Reason::BoundsOrPinned => PONKO_QUALITY_BOUNDS_OR_PINNED,
                Reason::InsufficientHeadroom => PONKO_QUALITY_INSUFFICIENT_HEADROOM,
                _ => PONKO_QUALITY_GPU_UNAVAILABLE,
            };
            out(
                out_status,
                PonkoQualityAutotuneStatus {
                    policy: policy_to_c(s.config),
                    render_scale: s.render_scale,
                    shadow_resolution: s.shadow_resolution,
                    render_scale_pinned: s.render_scale_pinned,
                    shadow_resolution_pinned: s.shadow_resolution_pinned,
                    frozen: s.frozen,
                    reason,
                    changes: s.changes,
                },
            )
        })
    })
}
