//! What `src/three/auto_quality.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::auto_quality::*;
use serde::{Deserialize, Serialize};

#[cfg(any(test, feature = "window"))]
use super::GraphicsQuality;
#[cfg(test)]
use super::SceneSettings;
use crate::ctx::Ctx;
#[cfg(test)]
use crate::render::{GpuCapabilities, GpuTier};

/// Where the result is kept in the player's storage: what this GPU was found
/// to draw well, so the next start begins there without measuring again.
const FILE: &str = "graphics-quality.json";

/// Whether one of the frame rate `limits` can be why a frame took `ms`.
fn waited_for(limits: [Option<f32>; 2], ms: f32) -> bool {
    limits
        .into_iter()
        .flatten()
        .any(|rate| ms > 900.0 / rate && 1000.0 / rate > FRAME_MS)
}

#[derive(Serialize, Deserialize)]
struct Kept {
    gpu: String,
    quality: String,
}

impl Ctx {
    /// Once the window has its renderer, before the game's setup: the first
    /// guess, or what an earlier run found for this GPU.
    #[cfg(feature = "window")]
    pub(crate) fn begin_auto_quality(&mut self) {
        if self.perf.profiler.benchmarking() {
            return;
        }
        let Some(caps) = self.gfx.gpu_capabilities() else {
            return;
        };
        let mut auto = AutoQuality::new(caps);
        if let Ok(kept) = self.storage.read_json::<Kept>(FILE)
            && kept.gpu == auto.gpu
            && let Some(level) = GraphicsQuality::from_name(&kept.quality)
        {
            auto.level = level;
            auto.measuring = false;
        }
        if !self.scene3d.autotune.chosen && auto.level != START {
            ponko_base::say!(Warn, "graphics quality: {} ({})", auto.level.name(), auto.gpu);
        }
        self.gfx.auto_quality = Some(auto);
        self.follow_auto_quality();
        // Before anything in 3D is made: this is when multisampling can go.
        self.follow_msaa();
    }

    /// Before each frame is drawn: counts the last one, and puts the level
    /// into `scene3d` (which the game may have replaced).
    pub(crate) fn follow_auto_quality(&mut self) {
        let Some(mut auto) = self.gfx.auto_quality.take() else {
            return;
        };
        if !self.scene3d.autotune.chosen {
            self.time_auto_quality(&mut auto);
            let was = self.scene3d.autotune.level.unwrap_or(START);
            if was != auto.level {
                self.scene3d.move_quality(was, auto.level);
                self.scene3d.autotune.level = Some(auto.level);
            }
        }
        self.gfx.auto_quality = Some(auto);
    }

    fn time_auto_quality(&mut self, auto: &mut AutoQuality) {
        let asked = self.scene3d.autotune.auto;
        if asked != auto.asked {
            // "Auto" again: from the start, whatever was found before.
            let first = auto.first;
            *auto = AutoQuality {
                asked,
                level: first,
                steps: 0,
                measuring: true,
                warm_up: WARM_UP,
                times: Vec::new(),
                ..auto.clone()
            };
        }
        // `QualityAutotune` moves the render scale to hold a frame rate.
        if !auto.measuring || self.scene3d.autotune.policy.is_some() || self.input.scenarios.run.is_some() {
            return;
        }
        let stats = &self.perf.last_render_stats;
        let Some(detail) = &self.perf.last_render_detail else {
            return;
        };
        let sample = self
            .gfx
            .renderer
            .as_ref()
            .and_then(crate::render::Renderer::quality_sample)
            .filter(|s| s.fresh && s.sequence > auto.last_sample);
        if let Some(s) = sample {
            auto.last_sample = s.sequence;
        }
        let cpu = self.perf.profiler.stats();
        let whole_ms = self.time.frame_dt() * 1000.0;
        // A frame that waited for the game's own frame rate limit says
        // nothing, unless the GPU itself is timed.
        let limits = [self.gfx.frame_limit(), self.gfx.background_frame_limit()];
        let waited = !detail.gpu_timestamps && waited_for(limits, whole_ms);
        let frame = Frame {
            counts: stats.triangles > 0 && detail.pipelines_created == 0 && !waited,
            gpu: detail.gpu_timestamps.then(|| sample.map(|s| s.ms)),
            whole_ms,
            cpu_ms: cpu.systems_ms + cpu.render_cpu_ms,
        };
        let was = auto.level;
        let Some(ms) = auto.count(frame) else { return };
        if was != auto.level {
            ponko_base::say!(
                Warn,
                "graphics quality: {} ({}, {ms:.1} ms on {})",
                auto.level.name(),
                auto.gpu,
                was.name()
            );
        }
        if !auto.measuring && self.storage.is_available() {
            let kept = Kept {
                gpu: auto.gpu.clone(),
                quality: auto.level.name().to_owned(),
            };
            if let Err(e) = self.storage.write_json(FILE, &kept) {
                ponko_base::say!(Warn, "the graphics quality isn't kept for the next start: {e}");
            }
        }
    }

    /// Whether the first frames are being timed: every one of them then.
    pub(crate) fn times_auto_quality(&self) -> bool {
        self.scene3d.is_auto_quality() && self.gfx.auto_quality.as_ref().is_some_and(|a| a.measuring)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GraphicsQuality as Q;

    fn gpu(name: &str, kind: &str, backend: &str, tier: GpuTier) -> GpuCapabilities {
        let mut caps = tier.report();
        caps.adapter.name = name.into();
        caps.adapter.device_type = kind.into();
        caps.adapter.backend = backend.into();
        caps
    }

    #[test]
    fn a_frame_rate_limit_isnt_taken_for_a_slow_gpu() {
        assert!(waited_for([Some(30.0), None], 33.4), "held at 30 frames a second");
        assert!(waited_for([None, Some(15.0)], 66.7), "in the background");
        assert!(!waited_for([None, Some(15.0)], 33.4), "slow in front");
        assert!(!waited_for([Some(60.0), None], 33.4), "slower than the limit asks");
        assert!(!waited_for([None, None], 33.4));
    }

    #[test]
    fn the_level_reaches_the_settings_until_somebody_chooses() {
        crate::prelude::Game::new("auto", 64, 64).run_headless_with(0, |ctx| {
            ctx.follow_auto_quality();
            assert_eq!(ctx.scene3d.quality(), Some(Q::High), "headless: nothing moves");

            let iris = gpu("Iris", "integrated_gpu", "vulkan", GpuTier::Desktop);
            ctx.gfx.auto_quality = Some(AutoQuality::new(&iris));
            ctx.scene3d.lighting.shadow_distance = 100.0;
            ctx.follow_auto_quality();
            assert_eq!(
                (ctx.scene3d.post.msaa, ctx.scene3d.lighting.shadow_distance),
                (1, 100.0)
            );
            ctx.scene3d.lighting.shadow_distance = 50.0;
            assert_eq!(ctx.scene3d.quality(), Some(Q::Medium));

            // A game that starts its settings over gets the level again.
            ctx.scene3d = SceneSettings::default();
            ctx.follow_auto_quality();
            assert_eq!(ctx.scene3d.quality(), Some(Q::Medium));

            // The player's choice stays, also where the engine would go lower.
            ctx.scene3d.set_quality(Q::Ultra);
            ctx.gfx.auto_quality.as_mut().unwrap().level = Q::Low;
            ctx.follow_auto_quality();
            assert_eq!(ctx.scene3d.quality(), Some(Q::Ultra));

            // "Auto" again starts over from the guess.
            ctx.scene3d.set_auto_quality();
            ctx.follow_auto_quality();
            assert_eq!(ctx.scene3d.quality(), Some(Q::Medium));
            assert!(ctx.times_auto_quality());
        });
    }
}
