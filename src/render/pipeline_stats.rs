//! What `src/render/pipeline_stats.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::render::pipeline_stats::*;

use crate::gfx::Graphics;

/// # Budgets and diagnostics: render pipelines
impl Graphics {
    /// What the render pipeline cache did since the game started: shaders
    /// and pipelines alive, hits and misses, how long building them took,
    /// and how many a hot reload threw away. All zero in headless runs.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let p = ctx.gfx.pipeline_stats();
    /// if p.misses > 0 {
    ///     eprintln!("{} pipeline builds inside frames; warm them while loading", p.misses);
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn pipeline_stats(&self) -> PipelineStats {
        match &self.renderer {
            Some(renderer) if !self.headless => renderer.pipeline_stats(),
            _ => PipelineStats::default(),
        }
    }
}
