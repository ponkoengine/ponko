//! The loop of a game drawn inside another program's window
//! (`ponko::embed`): the host asks for each frame.

use std::time::Duration;

use web_time::Instant;

use super::{Game, run_setups};
use crate::ctx::Ctx;
use crate::embed::{Embedded, Gpu};
use crate::error::Error;
use crate::render::Renderer;
use crate::time::FrameTiming;

impl Game {
    /// Runs the game inside another program: its stored setups run now, and
    /// [`Embedded::frame`] draws it at `width` by `height` pixels on the
    /// host's device. See the [`embed`](crate::embed) module.
    ///
    /// # Errors
    /// If a setup callback or plugin fails.
    pub fn embed(mut self, gpu: &Gpu, width: u32, height: u32) -> Result<Embedded, Error> {
        let size = (width.max(1), height.max(1));
        (self.width, self.height) = size;
        // Only the window and the audio device are absent: assets made in
        // setup are real GPU assets.
        let mut ctx = self.build_ctx(true);
        ctx.gfx.renderer = Some(Renderer::embedded(gpu, size));
        ctx.gfx.headless = false;
        ctx.set_in_setup(true);
        let frame_fns = run_setups(std::mem::take(&mut self.setups), &mut ctx)?;
        frame_fns.into_iter().for_each(|f| self.add_setup_closure(f));
        ctx.set_in_setup(false);
        ctx.apply_commands();
        ctx.gfx.discard_draws();
        Ok(Embedded { game: self, ctx })
    }

    /// One frame of an embedded game, as the window's loop runs its frames.
    pub(crate) fn embedded_frame(&mut self, ctx: &mut Ctx, dt: f32, ticks: u32) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 1.0) } else { 0.0 };
        ctx.debug.keep_for_next_frame();
        ctx.begin_frame(FrameTiming {
            dt,
            seconds: f64::from(dt),
            fixed_steps: ticks,
            alpha: 0.0,
        });
        ctx.frame_prepare_services(Instant::now());
        #[cfg(feature = "3d")]
        ctx.gfx.apply_shader_checks();
        self.run_systems_within(ctx, ticks, Duration::MAX);
        ctx.input.end_frame();
        ctx.render_frame();
        ctx.debug.forget_frame();
        ctx.notice_gpu_loss();
    }
}
