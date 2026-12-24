//! What `src/render/hdr.rs` in `crates/ponko_render` leaves to the engine.

use crate::gfx::Graphics;
#[allow(unused_imports)]
pub use ponko_render::render::hdr::*;

/// # Screen and quality settings: HDR
impl Graphics {
    /// The HDR output settings ([`HdrOutput`]): what
    /// [`Game::hdr_output`](crate::game::Game::hdr_output) or
    /// [`set_hdr_output`](Self::set_hdr_output) set last.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("hdr", 64, 64).run_headless_with(1, |ctx| {
    ///     assert!(!ctx.gfx.hdr_output().enabled);
    /// });
    /// ```
    #[must_use]
    pub fn hdr_output(&self) -> crate::render::HdrOutput {
        self.hdr_output
    }

    /// Changes the HDR output settings from the next frame: paper white,
    /// peak and HDR10 metadata, and `enabled` switches the window between
    /// HDR and SDR output while the game runs. Switching reconfigures the
    /// surface and rebuilds the pipelines that target it. In SDR the
    /// renderer releases the HDR frame image and output pass.
    /// [`hdr_status`](Self::hdr_status) says what the window does.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("hdr", 64, 64).run_headless_with(1, |ctx| {
    ///     let mut hdr = ctx.gfx.hdr_output();
    ///     hdr.paper_white_nits = 300.0;
    ///     ctx.gfx.set_hdr_output(hdr);
    ///     assert_eq!(ctx.gfx.hdr_output().paper_white_nits, 300.0);
    /// });
    /// ```
    pub fn set_hdr_output(&mut self, settings: crate::render::HdrOutput) {
        self.hdr_output = settings;
        #[cfg(feature = "window")]
        if let Some(renderer) = &mut self.renderer {
            renderer.set_hdr_output(settings);
        }
    }

    /// What the window does with the HDR settings: whether HDR is active,
    /// the encoding, the paper white and peak in use, what the display
    /// reports, and why HDR is off when it is. See [`HdrStatus`].
    #[must_use]
    pub fn hdr_status(&self) -> crate::render::HdrStatus {
        #[cfg(feature = "window")]
        if let Some(renderer) = &self.renderer {
            return renderer.hdr_status();
        }
        HdrStatus::sdr(false, HdrOffReason::Headless)
    }
}
