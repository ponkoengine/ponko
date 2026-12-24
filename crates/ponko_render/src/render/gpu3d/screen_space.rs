//! The screen-space passes that read the scene's depth and motion before
//! or after it is lit: temporal antialiasing (`../taa.rs`), ambient
//! occlusion with contact shadows (`../screen.rs`) and reflections
//! (`../ssr.rs`).
//!
//! [`ScreenSpace`] owns their pipelines (made the first frame each is on)
//! and which of them run this frame. `Renderer3D::prepare` decides the
//! flags from the game's `Post` settings and the device (step 1), the
//! scene's images are made for the ones that are on (`targets.rs`), and
//! recording reads them. Their histories are their own, dropped with the
//! frame's (`History::decide`).

use crate::render::screen::Ao;
use crate::render::ssr::Ssr;
use crate::render::taa::Taa;

#[doc(hidden)]
pub struct ScreenSpace {
    /// Temporal antialiasing: the resolve pass (made when first used).
    #[doc(hidden)]
    pub taa: Option<Taa>,
    /// Whether this device can run it (WebGL2 can't: FXAA stands in).
    pub(super) taa_supported: bool,
    /// Whether this frame is resolved by it.
    #[doc(hidden)]
    pub taa_on: bool,
    /// Whether the temporal upscaler (`Upscaler::Temporal`) stands in for
    /// the resolve this frame: `taa_on` holds too (the frame is jittered and
    /// has motion vectors), but nothing is resolved at the render size;
    /// the tone mapped frame is accumulated into a window-sized history.
    pub(super) upscale_on: bool,
    /// Whether the platform's temporal upscaler (`Upscaler::MetalFxTemporal`)
    /// scales this frame: `upscale_on` holds too (jitter, motion vectors,
    /// mip bias), but neither the engine's resolve nor its upscale runs.
    pub(super) platform_temporal: bool,
    /// The render scales the platform's temporal upscaler supports, asked
    /// of the device when first wanted; `None` where it can't run (or
    /// failed to start: the engine's temporal upscaler stands in).
    /// Kept for the upscaler it was asked for.
    pub(super) platform_temporal_range: Option<(crate::render::Upscaler, Option<(f32, f32)>)>,
    /// Whether the frame makes a reactive mask for that upscaler (with
    /// `platform_temporal`; `reactive.rs`): the transparent pass then
    /// always runs on its own, after a scene copy.
    pub(super) reactive_on: bool,
    /// Whether moved models are drawn again for their motion vectors
    /// (temporal antialiasing or temporal ambient occlusion).
    pub(super) velocity_on: bool,
    /// Whether the motion pass also draws the models a shader's `vertex`
    /// moves while they hold still (see `vertex_motion.rs`).
    #[doc(hidden)]
    pub still_motion: bool,
    /// Whether this frame skips the motion pass: nothing moved, and the
    /// motion image (kept from frame to frame) holds only zeros.
    pub(super) motion_kept: bool,
    /// Whether the motion image holds only zeros: set when a motion pass
    /// is recorded (by whether it drew anything), read by the next
    /// `prepare`. A new image is zeros too, but counts only once a pass
    /// cleared it.
    pub(super) motion_clear: std::sync::atomic::AtomicBool,
    /// Ambient occlusion and contact shadows (made when first used), and
    /// whether this frame has them.
    #[doc(hidden)]
    pub ao: Option<Ao>,
    #[doc(hidden)]
    pub ao_enabled: bool,
    /// Screen-space reflections: the passes (made when first used), and
    /// whether this frame has them.
    #[doc(hidden)]
    pub ssr: Option<Ssr>,
    #[doc(hidden)]
    pub ssr_on: bool,
    /// Whether this frame's reflections trace thin objects
    /// (`Post::ssr_thin_objects`, see `ssr_thin.wgsl`).
    pub(super) ssr_thin: bool,
    /// Screen-space reflections on transparent surfaces this frame
    /// (`Post::ssr_transparent`, with `ssr_on`): any transparent surface
    /// then draws in the split transparent pass, which reads the scene.
    #[doc(hidden)]
    pub ssr_transparent: bool,
    /// The light shafts' own pass (`LightShaftMode::Half`, `Quarter`): the
    /// side of the block of pixels each of its rays stands for, while it is
    /// on (and this device can run it); `None` while the shafts are off or
    /// marched in the materials. The view's targets have its image then.
    #[doc(hidden)]
    pub shafts: Option<u32>,
    /// Whether this frame records the pass: the shafts can show (fog, its
    /// sun glow and the sun's shadows). Without it the image is left as it
    /// was, and nothing reads it (see `ponko_light_shaft_read`).
    pub(super) shafts_run: bool,
    /// Tests: no mip bias while upscaling (the negative control).
    #[cfg(any(test, feature = "test-support"))]
    pub(super) mip_bias_off: bool,
    /// Tests: the motion pass runs every frame, as before it was skipped
    /// (the control of the skipped pass's tests).
    #[cfg(any(test, feature = "test-support"))]
    pub(super) motion_always: bool,
}

impl ScreenSpace {
    /// Whether the motion pass runs even when it could be skipped (tests only).
    pub(super) fn motion_pass_always(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        return self.motion_always;
        #[cfg(not(any(test, feature = "test-support")))]
        false
    }

    /// Whether the temporal upscaler's mip bias is off (tests only).
    pub(super) fn no_mip_bias(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        return self.mip_bias_off;
        #[cfg(not(any(test, feature = "test-support")))]
        false
    }

    /// `taa_supported`: whether the device has compute-class limits.
    #[doc(hidden)]
    pub fn new(taa_supported: bool) -> Self {
        Self {
            taa: None,
            taa_supported,
            taa_on: false,
            upscale_on: false,
            platform_temporal: false,
            platform_temporal_range: None,
            reactive_on: false,
            velocity_on: false,
            still_motion: false,
            motion_kept: false,
            motion_clear: std::sync::atomic::AtomicBool::new(false),
            #[cfg(any(test, feature = "test-support"))]
            mip_bias_off: false,
            #[cfg(any(test, feature = "test-support"))]
            motion_always: false,
            ao: None,
            ao_enabled: false,
            ssr: None,
            ssr_on: false,
            ssr_thin: false,
            ssr_transparent: false,
            shafts: None,
            shafts_run: false,
        }
    }
}
