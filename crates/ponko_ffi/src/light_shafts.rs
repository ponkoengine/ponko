//! Where the light shafts are marched (Rust `Sky::light_shaft_mode`): in
//! every material, the default, or in a pass of their own at half or a
//! quarter of the resolution. `PonkoSky` is frozen in ABI 2, so the mode
//! has calls of its own beside `ponko_ctx_set_sky`.
use ponko::render::LightShaftMode;

use crate::ctx::{ctx_access, out};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// Where the light shafts are marched (Rust's `LightShaftMode`), for
/// `ponko_ctx_set_light_shaft_mode`.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoLightShaftMode {
    /// In each surface's material, every see-through layer too. The
    /// default.
    PONKO_LIGHT_SHAFT_MODE_IN_MATERIAL = 0,
    /// In a pass of their own, one ray per block of 2 x 2 pixels, which
    /// the materials read.
    PONKO_LIGHT_SHAFT_MODE_HALF = 1,
    /// The same with blocks of 4 x 4 pixels.
    PONKO_LIGHT_SHAFT_MODE_QUARTER = 2,
}

/// Sets where the light shafts are marched (Rust's
/// `scene3d.sky.light_shaft_mode`), a `PonkoLightShaftMode` value. Their
/// own pass needs more texture slots than WebGL2 and the baseline tier
/// have: there, and in target cameras, the materials march them as with
/// `PONKO_LIGHT_SHAFT_MODE_IN_MATERIAL`. Another value is an error and
/// changes nothing.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_light_shaft_mode(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_light_shaft_mode(ctx: *mut PonkoCtx, mode: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let mode = match mode {
                m if m == PonkoLightShaftMode::PONKO_LIGHT_SHAFT_MODE_IN_MATERIAL as u32 => LightShaftMode::InMaterial,
                m if m == PonkoLightShaftMode::PONKO_LIGHT_SHAFT_MODE_HALF as u32 => LightShaftMode::Half,
                m if m == PonkoLightShaftMode::PONKO_LIGHT_SHAFT_MODE_QUARTER as u32 => LightShaftMode::Quarter,
                _ => return Err(invalid("not a PonkoLightShaftMode value")),
            };
            c.scene3d.sky.light_shaft_mode = mode;
            Ok(())
        })
    })
}

/// Where the light shafts are marched (Rust's
/// `scene3d.sky.light_shaft_mode`), as a `PonkoLightShaftMode` value.
/// ```
/// let mut m = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_light_shaft_mode(std::ptr::null_mut(), &mut m) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_mode` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_light_shaft_mode(ctx: *mut PonkoCtx, out_mode: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let mode = match c.scene3d.sky.light_shaft_mode {
                LightShaftMode::Half => PonkoLightShaftMode::PONKO_LIGHT_SHAFT_MODE_HALF,
                LightShaftMode::Quarter => PonkoLightShaftMode::PONKO_LIGHT_SHAFT_MODE_QUARTER,
                // InMaterial; a mode added later gets its own value with
                // its binding.
                _ => PonkoLightShaftMode::PONKO_LIGHT_SHAFT_MODE_IN_MATERIAL,
            };
            out(out_mode, mode as u32)
        })
    })
}
