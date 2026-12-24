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
        // Made without a window or crash reporter, which stay the host's, and
        // without sound until the host opens it. The GPU is there: assets
        // made in setup are real ones, and what draws only for a screen draws.
        let mut ctx = self.build_ctx(true);
        ctx.gfx.renderer = Some(Renderer::embedded(gpu, size));
        ctx.gfx.headless = false;
        ctx.perf.headless = false;
        ctx.headless = false;
        ctx.wipes.timed = true;
        ctx.start_settings(self.player_part.take(), self.own_folder());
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
        let (start, start_ns) = (Instant::now(), crate::scope::now_ns());
        let since_start = |t: Instant| t.duration_since(start).as_secs_f32() * 1000.0;
        let dt = if dt.is_finite() { dt.clamp(0.0, 1.0) } else { 0.0 };
        ctx.debug.keep_for_next_frame();
        ctx.begin_frame(FrameTiming {
            dt,
            seconds: f64::from(dt),
            fixed_steps: ticks,
            // The host runs whole ticks: the picture is of the last one, not
            // of a moment before it.
            alpha: 1.0,
            // Also without a tick: an editor shows a level's particles.
            game: f64::from(dt) * ctx.effective_sim_speed(),
        });
        ctx.frame_prepare_services(start);
        #[cfg(feature = "3d")]
        ctx.gfx.apply_shader_checks();
        let systems_start = Instant::now();
        self.run_systems_within(ctx, ticks, Duration::MAX);
        let systems_ms = systems_start.elapsed().as_secs_f32() * 1000.0;
        ctx.input.end_frame();
        ctx.draw_perf_hud();
        let render_start = Instant::now();
        ctx.render_frame();
        ctx.debug.forget_frame();
        ctx.notice_gpu_loss();
        ctx.record_frame(crate::profiler::FrameSample {
            frame_ms: dt * 1000.0,
            systems_start_ms: since_start(systems_start),
            systems_ms,
            render_start_ms: since_start(render_start),
            render_ms: render_start.elapsed().as_secs_f32() * 1000.0,
            wait_ms: 0.0,
            gpu_ms: ctx.perf.last_render_stats.gpu_ms,
            presented: true,
            start_ns,
        });
    }
}
