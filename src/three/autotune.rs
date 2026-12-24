//! What `src/three/autotune.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::autotune::*;

use QualityAutotuneReason as Reason;

/// # Automatic quality
impl crate::ctx::Ctx {
    /// Automatic quality's policy, its current choices and its last
    /// decisions, or `None` while it is off (see
    /// [`ctx.scene3d.set_quality_autotune`](crate::three::SceneSettings::set_quality_autotune)).
    /// The reason is
    /// `Frozen` while it can't decide: frozen by the game, a headless run,
    /// or a screenshot waiting to be taken.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("autotune", 64, 64).run_headless_with(0, |ctx| {
    ///     assert!(ctx.quality_autotune_status().is_none(), "off by default");
    ///     ctx.scene3d.set_quality_autotune(Some(ponko::render::QualityAutotune::default()));
    ///     let status = ctx.quality_autotune_status().unwrap();
    ///     assert_eq!(status.reason, ponko::render::QualityAutotuneReason::Frozen, "headless");
    /// });
    /// ```
    #[must_use]
    pub fn quality_autotune_status(&self) -> Option<QualityAutotuneStatus> {
        let (settings, gfx) = (&self.scene3d, &self.gfx);
        let (policy, token) = settings.autotune.policy?;
        let mut status = match &gfx.autotune {
            Some(c) if c.token == token => c.status(),
            // Turned on (or restored) since the last frame: as it will start.
            _ => settings.new_controller(policy, token).status(),
        };
        let a = &settings.autotune;
        status.render_scale_pinned |= a.scale_pinned || settings.post.render_scale != status.render_scale;
        status.shadow_resolution_pinned |=
            a.shadow_pinned || settings.lighting.shadow_resolution != status.shadow_resolution;
        status.render_scale = settings.post.render_scale;
        status.shadow_resolution = settings.lighting.shadow_resolution;
        status.frozen = a.frozen;
        if gfx.headless || a.frozen || !gfx.screenshots.is_empty() {
            status.reason = Reason::Frozen;
        }
        Some(status)
    }

    /// Runs automatic quality for this frame: follows the policy in
    /// `scene3d` (starting, replacing or dropping the controller), then lets
    /// it change render scale and shadow resolution.
    pub(crate) fn update_quality_autotune(&mut self, sample: Option<Sample>, frozen: bool) {
        let frozen = frozen || self.headless || self.time.is_paused() || self.input.scenarios.run.is_some();
        let s = &mut self.scene3d;
        let Some((policy, token)) = s.autotune.policy else {
            self.gfx.autotune = None;
            return;
        };
        if self.gfx.autotune.as_ref().is_none_or(|c| c.token != token) {
            self.gfx.autotune = Some(s.new_controller(policy, token));
        }
        let Some(c) = &mut self.gfx.autotune else {
            return;
        };
        c.scale_pinned |= s.autotune.scale_pinned;
        c.shadow_pinned |= s.autotune.shadow_pinned;
        if c.frozen != s.autotune.frozen {
            c.frozen = s.autotune.frozen;
            c.over = 0;
            c.under = 0;
        }
        c.update(sample, frozen, s.post.render_scale, s.lighting.shadow_resolution);
        let rescaled = !c.scale_pinned && c.scale != s.post.render_scale;
        if rescaled {
            s.post.render_scale = c.scale;
        }
        if !c.shadow_pinned {
            s.lighting.shadow_resolution = c.shadow;
        }
        if rescaled {
            // The same central reset contract as teleports and scene changes.
            // prepare_view also invalidates targets when dimensions change.
            self.gfx.reset_temporal_history();
        }
    }
}

#[cfg(test)]
mod regressions {
    use super::*;
    use crate::prelude::*;

    #[test]
    fn explicit_settings_freeze_and_headless_win_even_with_gpu_samples() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        assert!(ctx.quality_autotune_status().is_none());
        ctx.scene3d.set_quality(crate::render::GraphicsQuality::High);
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        let q = ctx.scene3d.quality();
        for i in 1..4000 {
            ctx.update_quality_autotune(
                Some(Sample {
                    sequence: i,
                    ms: 80.0,
                    fresh: true,
                }),
                false,
            );
        }
        assert_eq!(ctx.scene3d.quality(), q);
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 0);
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        ctx.scene3d.pin_render_scale(1.0);
        ctx.scene3d.pin_shadow_resolution(2048);
        for i in 1..4000 {
            ctx.update_quality_autotune(
                Some(Sample {
                    sequence: i,
                    ms: 80.0,
                    fresh: true,
                }),
                false,
            );
        }
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 0);
        for headless in [false, true] {
            let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
            ctx.set_headless(headless);
            ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
            for i in 1..4000 {
                ctx.update_quality_autotune(
                    Some(Sample {
                        sequence: i,
                        ms: 80.0,
                        fresh: true,
                    }),
                    !headless,
                );
            }
            assert_eq!(ctx.quality_autotune_status().unwrap().changes, 0);
        }
    }

    #[test]
    fn cpu_load_and_old_gpu_statistics_are_never_gpu_evidence() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        ctx.perf.last_render_stats.cpu_ms = 500.0;
        ctx.perf.last_render_stats.gpu_ms = Some(80.0); // stale smoothed statistic
        for _ in 0..4000 {
            ctx.update_quality_autotune(None, false);
        }
        assert_eq!(ctx.scene3d.post.render_scale, 1.0);
        assert_eq!(ctx.scene3d.lighting.shadow_resolution, 2048);
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 0);
        ctx.scene3d.freeze_quality_autotune(true);
        for i in 1..4000 {
            ctx.update_quality_autotune(
                Some(Sample {
                    sequence: i,
                    ms: 80.0,
                    fresh: true,
                }),
                false,
            );
        }
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 0);
        ctx.scene3d.freeze_quality_autotune(false);
        for i in 4000..4030 {
            ctx.update_quality_autotune(
                Some(Sample {
                    sequence: i,
                    ms: 80.0,
                    fresh: true,
                }),
                false,
            );
        }
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 1);
    }

    #[test]
    fn scene_replacement_discards_the_old_scene_policy() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        let save = ctx.world.save().unwrap();
        ctx.replace_world(&save).unwrap();
        assert!(ctx.quality_autotune_status().is_none());
    }

    fn over_budget(ctx: &mut Ctx, frames: std::ops::Range<u64>) {
        for i in frames {
            let sample = Sample {
                sequence: i,
                ms: 80.0,
                fresh: true,
            };
            ctx.update_quality_autotune(Some(sample), false);
        }
    }

    #[test]
    fn the_status_is_frozen_as_soon_as_a_screenshot_is_waiting() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        over_budget(&mut ctx, 1..10);
        assert_eq!(ctx.quality_autotune_status().unwrap().reason, Reason::Observing);
        ctx.gfx.save_screenshot("shot.png");
        let status = ctx.quality_autotune_status().unwrap();
        assert_eq!(status.reason, Reason::Frozen, "before the next frame");
        assert!(!status.frozen, "not frozen by the game");
        ctx.gfx.screenshots.clear();
        assert_eq!(ctx.quality_autotune_status().unwrap().reason, Reason::Observing);
    }

    #[test]
    fn replacing_or_restoring_the_scene_settings_is_safe() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        over_budget(&mut ctx, 1..40);
        let running = ctx.scene3d.clone();
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 1);

        // A copy of the running policy carries on with its history.
        ctx.scene3d = running.clone();
        over_budget(&mut ctx, 40..41);
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 1);

        // Defaults turn it off, and the next frame drops the controller.
        ctx.scene3d = crate::render::SceneSettings::default();
        assert!(ctx.quality_autotune_status().is_none());
        over_budget(&mut ctx, 41..42);
        assert!(ctx.gfx.autotune.is_none());

        // A policy set again starts fresh; restoring the older copy does too.
        ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
        assert_eq!(ctx.quality_autotune_status().unwrap().changes, 0);
        ctx.scene3d = running;
        over_budget(&mut ctx, 42..43);
        let status = ctx.quality_autotune_status().unwrap();
        assert_eq!((status.changes, status.reason), (0, Reason::Observing));
    }

    /// Run explicitly in release; this measures controller dispatch only,
    /// excluding GPU polling and target/map recreation on a decision.
    #[test]
    #[ignore = "release microbenchmark, not a timing assertion"]
    fn quality_autotune_overhead() {
        use std::hint::black_box;
        const N: u64 = 2_000_000;
        for enabled in [false, true] {
            let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ONE);
            if enabled {
                ctx.scene3d.set_quality_autotune(Some(QualityAutotune::default()));
            }
            for i in 1..10_000 {
                ctx.update_quality_autotune(
                    Some(Sample {
                        sequence: i,
                        ms: 16.0,
                        fresh: true,
                    }),
                    false,
                );
            }
            let start = std::time::Instant::now();
            for i in 10_000..N + 10_000 {
                black_box(&mut ctx).update_quality_autotune(
                    black_box(Some(Sample {
                        sequence: i,
                        ms: 16.0,
                        fresh: true,
                    })),
                    false,
                );
            }
            eprintln!(
                "autotune enabled={enabled}: {:.2} ns/frame ({N} iterations after 9999 warm-up)",
                start.elapsed().as_nanos() as f64 / N as f64
            );
            black_box(ctx);
        }
    }
}
