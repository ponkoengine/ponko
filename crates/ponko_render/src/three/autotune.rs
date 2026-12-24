//! GPU-only scene quality controller.

use serde::Serialize;

use super::SceneSettings;

/// Opt-in GPU quality policy for one scene. Off until passed to
/// [`SceneSettings::set_quality_autotune`]. Only render scale and sun shadow
/// resolution are controlled; every other setting stays game-owned.
///
/// # Defaults and cost
///
/// [`Default`] aims at 16.667 ms of GPU time (60 Hz), with a render scale
/// from 0.5 to 1 and a sun shadow resolution from 512 to 2048. The policy
/// itself is a few numbers and costs nothing while it is off. Running, it
/// reads the GPU frame times (which need
/// [`GpuFeature::Timestamps`](crate::render::GpuFeature::Timestamps)), and
/// every change of render scale or shadow resolution makes new render
/// targets or shadow maps.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct QualityAutotune {
    /// GPU frame budget in milliseconds. Default 16.667 (60 Hz).
    pub target_gpu_ms: f32,
    /// Inclusive scale floor, clamped to 0.25..=2. Default 0.5.
    pub min_render_scale: f32,
    /// Inclusive scale ceiling. Default 1.
    pub max_render_scale: f32,
    /// Sun shadow resolution floor, clamped to 256..=4096. Default 512.
    pub min_shadow_resolution: u32,
    /// Sun shadow resolution ceiling. Default 2048.
    pub max_shadow_resolution: u32,
}

impl Default for QualityAutotune {
    fn default() -> Self {
        Self {
            target_gpu_ms: 1000.0 / 60.0,
            min_render_scale: 0.5,
            max_render_scale: 1.0,
            min_shadow_resolution: 512,
            max_shadow_resolution: 2048,
        }
    }
}

impl QualityAutotune {
    fn clamped(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let min = finite(self.min_render_scale, 0.5).clamp(0.25, 2.0);
        let shadow = self.min_shadow_resolution.clamp(256, 4096);
        Self {
            target_gpu_ms: finite(self.target_gpu_ms, 1000.0 / 60.0).clamp(1.0, 1000.0),
            min_render_scale: min,
            max_render_scale: finite(self.max_render_scale, 1.0).clamp(min, 2.0),
            min_shadow_resolution: shadow,
            max_shadow_resolution: self.max_shadow_resolution.clamp(shadow, 4096),
        }
    }
}

/// Why the controller is waiting, or why its last decision was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum QualityAutotuneReason {
    /// No distinct, valid, recent GPU timestamp sample is available.
    GpuUnavailable,
    /// Capture, headless, paused execution, or explicit freeze.
    Frozen,
    /// Waiting for enough consecutive evidence outside the dead band.
    Observing,
    /// Waiting after a quality decision.
    Cooldown,
    /// Sustained GPU time above 110% of the budget.
    OverBudget,
    /// Sustained GPU time below 75% of the budget.
    UnderBudget,
    /// No permitted setting can move further in this direction.
    BoundsOrPinned,
    /// A quadratic pixel/map-size estimate would exceed 90% of the budget.
    InsufficientHeadroom,
}
use QualityAutotuneReason as Reason;

/// One decision. History retains the last 16 decisions, oldest first.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct QualityChange {
    /// Monotonic GPU readback sequence, not CPU frame time.
    pub sample: u64,
    /// Measured unsmoothed GPU milliseconds that completed the evidence run.
    pub gpu_ms: f32,
    /// Reason for the adjustment.
    pub reason: QualityAutotuneReason,
    /// Previous render scale.
    pub previous_render_scale: f32,
    /// New render scale.
    pub render_scale: f32,
    /// Previous sun shadow resolution.
    pub previous_shadow_resolution: u32,
    /// New sun shadow resolution.
    pub shadow_resolution: u32,
}

/// Read-only controller diagnostics. Constructed on request, never per frame.
#[derive(Debug, Clone, Serialize)]
pub struct QualityAutotuneStatus {
    /// Sanitized scene policy.
    pub config: QualityAutotune,
    /// Current render scale.
    pub render_scale: f32,
    /// Current sun shadow resolution.
    pub shadow_resolution: u32,
    /// Explicit settings take precedence for the remainder of the scene.
    pub render_scale_pinned: bool,
    /// Whether sun shadow resolution is game-owned.
    pub shadow_resolution_pinned: bool,
    /// Whether the game explicitly froze the controller.
    pub frozen: bool,
    /// Current waiting/decision reason.
    pub reason: QualityAutotuneReason,
    /// Number of decisions since this policy was enabled.
    pub changes: u64,
    /// Last 16 decisions, oldest first.
    pub history: Vec<QualityChange>,
}

#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Sample {
    pub sequence: u64,
    pub ms: f32,
    pub fresh: bool,
}

#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct Controller {
    config: QualityAutotune,
    /// Which `set_quality_autotune` call this controller runs
    /// ([`AutotuneSettings::policy`]).
    #[doc(hidden)]
    pub token: u64,
    #[doc(hidden)]
    pub scale: f32,
    #[doc(hidden)]
    pub shadow: u32,
    #[doc(hidden)]
    pub scale_pinned: bool,
    #[doc(hidden)]
    pub shadow_pinned: bool,
    #[doc(hidden)]
    pub frozen: bool,
    #[doc(hidden)]
    pub reason: Reason,
    last_sample: u64,
    #[doc(hidden)]
    pub over: u32,
    #[doc(hidden)]
    pub under: u32,
    cooldown: u32,
    #[doc(hidden)]
    pub changes: u64,
    history: [Option<QualityChange>; 16],
}

impl Controller {
    #[doc(hidden)]
    pub fn new(config: QualityAutotune, scale: f32, shadow: u32, scale_pinned: bool, shadow_pinned: bool) -> Self {
        let config = config.clamped();
        let scale_pinned = scale_pinned || !(config.min_render_scale..=config.max_render_scale).contains(&scale);
        let shadow_pinned =
            shadow_pinned || !(config.min_shadow_resolution..=config.max_shadow_resolution).contains(&shadow);
        Self {
            config,
            token: 0,
            scale,
            shadow,
            scale_pinned,
            shadow_pinned,
            frozen: false,
            reason: Reason::GpuUnavailable,
            last_sample: 0,
            over: 0,
            under: 0,
            cooldown: 0,
            changes: 0,
            history: [None; 16],
        }
    }

    #[doc(hidden)]
    pub fn status(&self) -> QualityAutotuneStatus {
        QualityAutotuneStatus {
            config: self.config,
            render_scale: self.scale,
            shadow_resolution: self.shadow,
            render_scale_pinned: self.scale_pinned,
            shadow_resolution_pinned: self.shadow_pinned,
            frozen: self.frozen,
            reason: self.reason,
            changes: self.changes,
            history: self.history.iter().flatten().copied().collect(),
        }
    }

    // No allocation, CPU timing input, or GPU polling. Called once before scene preparation.
    #[doc(hidden)]
    pub fn update(&mut self, sample: Option<Sample>, frozen: bool, scale: f32, shadow: u32) {
        if scale != self.scale {
            self.scale_pinned = true;
            self.scale = scale;
        }
        if shadow != self.shadow {
            self.shadow_pinned = true;
            self.shadow = shadow;
        }
        let sample = sample
            .filter(|s| s.fresh && s.sequence > self.last_sample && s.ms.is_finite() && s.ms > 0.0 && s.ms < 10_000.0);
        if let Some(s) = sample {
            self.last_sample = s.sequence;
        }
        if frozen || self.frozen || sample.is_none() {
            self.over = 0;
            self.under = 0;
            self.reason = if frozen || self.frozen {
                Reason::Frozen
            } else {
                Reason::GpuUnavailable
            };
            return;
        }
        let s = sample.unwrap();
        if self.cooldown > 0 {
            self.cooldown -= 1;
            self.reason = Reason::Cooldown;
            return;
        }
        self.over = if s.ms > self.config.target_gpu_ms * 1.10 {
            self.over + 1
        } else {
            0
        };
        self.under = if s.ms < self.config.target_gpu_ms * 0.75 {
            self.under + 1
        } else {
            0
        };
        let down = self.over >= 30;
        if !down && self.under < 180 {
            self.reason = Reason::Observing;
            return;
        }
        self.over = 0;
        self.under = 0;
        let old_scale = self.scale;
        let old_shadow = self.shadow;
        let q = self.config;
        // One dimension per decision. Reduce pixels first, then sun maps;
        // restore sun maps first, then pixels. Never toggle effects/features.
        if down {
            if !self.scale_pinned && self.scale > q.min_render_scale {
                self.scale = (self.scale - 0.05).max(q.min_render_scale).min(q.max_render_scale);
            } else if !self.shadow_pinned && self.shadow > q.min_shadow_resolution {
                self.shadow = (self.shadow / 2)
                    .max(q.min_shadow_resolution)
                    .min(q.max_shadow_resolution);
            }
        } else if !self.shadow_pinned && self.shadow < q.max_shadow_resolution {
            let next = (self.shadow * 2)
                .min(q.max_shadow_resolution)
                .max(q.min_shadow_resolution);
            let ratio = next as f32 / self.shadow as f32;
            if s.ms * ratio * ratio > q.target_gpu_ms * 0.9 {
                self.reason = Reason::InsufficientHeadroom;
                return;
            }
            self.shadow = next;
        } else if !self.scale_pinned && self.scale < q.max_render_scale {
            let next = (self.scale + 0.05).min(q.max_render_scale).max(q.min_render_scale);
            let ratio = next / self.scale;
            if s.ms * ratio * ratio > q.target_gpu_ms * 0.9 {
                self.reason = Reason::InsufficientHeadroom;
                return;
            }
            self.scale = next;
        }
        if self.scale == old_scale && self.shadow == old_shadow {
            self.reason = Reason::BoundsOrPinned;
            return;
        }
        self.reason = if down { Reason::OverBudget } else { Reason::UnderBudget };
        self.history.rotate_left(1);
        self.history[15] = Some(QualityChange {
            sample: s.sequence,
            gpu_ms: s.ms,
            reason: self.reason,
            previous_render_scale: old_scale,
            render_scale: self.scale,
            previous_shadow_resolution: old_shadow,
            shadow_resolution: self.shadow,
        });
        self.changes += 1;
        self.cooldown = 120;
    }
}

/// Automatic quality's settings on [`SceneSettings`]: plain values, so
/// copying or replacing the settings is safe. The running controller (its
/// choices, evidence and history) lives on the context and follows them.
#[derive(Debug, Clone, Copy, Default)]
#[doc(hidden)]
pub struct AutotuneSettings {
    /// The policy, with a token naming the `set_quality_autotune` call that
    /// set it: a different token starts a fresh controller.
    #[doc(hidden)]
    pub policy: Option<(QualityAutotune, u64)>,
    /// `freeze_quality_autotune(true)`.
    #[doc(hidden)]
    pub frozen: bool,
    /// The game owns render scale (`set_quality` or `pin_render_scale`).
    #[doc(hidden)]
    pub scale_pinned: bool,
    /// The game owns the sun's shadow resolution (`set_quality` or
    /// `pin_shadow_resolution`).
    #[doc(hidden)]
    pub shadow_pinned: bool,
    /// Somebody chose a graphics quality (`set_quality`,
    /// `Game::graphics_quality`, the project file): the engine's own choice
    /// (`auto_quality.rs`) is over.
    #[doc(hidden)]
    pub chosen: bool,
    /// The level the engine's own choice put into these settings (`None`:
    /// the defaults, which are `High`).
    #[doc(hidden)]
    pub level: Option<super::GraphicsQuality>,
    /// The preset last put into these settings, whoever chose it (`None`:
    /// the defaults, which are `High`).
    #[doc(hidden)]
    pub written: Option<super::GraphicsQuality>,
    /// The last `set_auto_quality` call (0: none).
    #[doc(hidden)]
    pub auto: u64,
}

/// A token for each `set_quality_autotune` call, unique in the process.
pub(super) fn next_token() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl SceneSettings {
    /// Turns automatic quality on with `policy`, or off with `None`. Off by
    /// default. Only [`Post::render_scale`](super::Post::render_scale) and [`Lighting::shadow_resolution`](super::Lighting::shadow_resolution)
    /// are controlled; every other setting stays the game's. The controller
    /// starts at the next frame;
    /// `Ctx::quality_autotune_status`
    /// shows what it does.
    ///
    /// Values the game set itself stay: non-default values,
    /// values set by [`set_quality`](Self::set_quality) and those pinned with
    /// [`pin_render_scale`](Self::pin_render_scale) or
    /// [`pin_shadow_resolution`](Self::pin_shadow_resolution) (use those for
    /// same-value writes). Opting in hands untouched defaults to the
    /// controller. A direct write that differs from the controller's last
    /// value pins that setting, as do values outside the policy's bounds.
    /// Calling it again starts over with a fresh history. Replacing the world
    /// turns the policy off; turn it on again for the new scene. Turning it
    /// off keeps the last choices. Headless runs, pending screenshots, paused
    /// time and scenario runs freeze it.
    ///
    /// The policy is one of these settings: replacing them (`ctx.scene3d =
    /// SceneSettings::default()`) turns it off and forgets the pins, and
    /// restoring a copy restores its policy, started fresh unless it is the
    /// one already running.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("autotune", 64, 64).run_headless_with(0, |ctx| {
    ///     ctx.scene3d.set_quality_autotune(Some(ponko::render::QualityAutotune::default()));
    ///     assert!(ctx.quality_autotune_status().is_some());
    /// });
    /// ```
    pub fn set_quality_autotune(&mut self, policy: Option<QualityAutotune>) {
        self.autotune.policy = policy.map(|q| (q, next_token()));
        self.autotune.frozen = false;
    }

    /// Freezes or unfreezes automatic quality, keeping its choices and
    /// history. Use it before a deterministic capture sequence, including
    /// its warm-up. Does nothing while automatic quality is off.
    pub fn freeze_quality_autotune(&mut self, frozen: bool) {
        if self.autotune.policy.is_some() {
            self.autotune.frozen = frozen;
        }
    }

    /// Sets [`Post::render_scale`](super::Post::render_scale) and takes it from automatic quality,
    /// even when it equals the automatic value.
    pub fn pin_render_scale(&mut self, scale: f32) {
        self.post.render_scale = scale;
        self.autotune.scale_pinned = true;
    }

    /// Sets [`Lighting::shadow_resolution`](super::Lighting::shadow_resolution) and takes it from automatic
    /// quality, even when it equals the automatic value.
    pub fn pin_shadow_resolution(&mut self, resolution: u32) {
        self.lighting.shadow_resolution = resolution;
        self.autotune.shadow_pinned = true;
    }

    /// A controller for `policy`, starting from the current values. Values
    /// the game set (pinned or not the defaults) stay the game's.
    #[doc(hidden)]
    pub fn new_controller(&self, policy: QualityAutotune, token: u64) -> Controller {
        let a = &self.autotune;
        // As the engine's own quality left them, they aren't the game's.
        let mut own = SceneSettings::default();
        if let Some(level) = a.level {
            own.write_quality(level);
        }
        let mut c = Controller::new(
            policy,
            self.post.render_scale,
            self.lighting.shadow_resolution,
            a.scale_pinned || self.post.render_scale != own.post.render_scale,
            a.shadow_pinned || self.lighting.shadow_resolution != own.lighting.shadow_resolution,
        );
        c.token = token;
        c.frozen = a.frozen;
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(times: impl IntoIterator<Item = Option<f32>>) -> Controller {
        let mut c = Controller::new(QualityAutotune::default(), 1.0, 2048, false, false);
        for (i, ms) in times.into_iter().enumerate() {
            c.update(
                ms.map(|ms| Sample {
                    sequence: i as u64 + 1,
                    ms,
                    fresh: true,
                }),
                false,
                c.scale,
                c.shadow,
            );
        }
        c
    }

    #[test]
    fn sustained_load_steps_to_bounds_without_reversing() {
        let over = run([Some(30.0); 4000]);
        assert_eq!(over.scale, 0.5);
        assert_eq!(over.shadow, 512);
        assert!(over.history.iter().flatten().all(|h| h.reason == Reason::OverBudget));
        let under = run([Some(4.0); 4000]);
        assert_eq!(under.scale, 1.0);
        assert_eq!(under.shadow, 2048);
        assert_eq!(under.changes, 0);
    }

    #[test]
    fn noise_spikes_and_missing_data_never_cause_decisions() {
        for times in [
            (0..4000)
                .map(|i| Some(if i % 2 == 0 { 15.0 } else { 18.0 }))
                .collect::<Vec<_>>(),
            (0..4000).map(|i| Some(if i % 20 == 0 { 80.0 } else { 16.0 })).collect(),
            vec![None; 4000],
        ] {
            assert_eq!(run(times).changes, 0);
        }
    }

    #[test]
    fn stale_repeated_invalid_and_frozen_samples_do_not_accumulate_evidence() {
        let mut c = run([None]);
        for i in 1..500 {
            for sample in [
                None,
                Some(Sample {
                    sequence: i,
                    ms: 99.0,
                    fresh: false,
                }),
                Some(Sample {
                    sequence: i,
                    ms: f32::NAN,
                    fresh: true,
                }),
            ] {
                c.update(sample, false, 1.0, 2048);
            }
            c.update(
                Some(Sample {
                    sequence: i,
                    ms: 99.0,
                    fresh: true,
                }),
                true,
                1.0,
                2048,
            );
        }
        assert_eq!(c.changes, 0);
        let sample = Some(Sample {
            sequence: 1000,
            ms: 99.0,
            fresh: true,
        });
        for _ in 0..500 {
            c.update(sample, false, 1.0, 2048);
        }
        assert_eq!(c.changes, 0);
    }
}

#[cfg(test)]
mod regressions {
    use super::*;

    #[test]
    fn overload_cycles_do_not_reverse_and_recovery_is_slow_and_bounded() {
        let mut c = Controller::new(QualityAutotune::default(), 1.0, 2048, false, false);
        let mut seq = 0;
        for i in 0..6000 {
            seq += 1;
            c.update(
                Some(Sample {
                    sequence: seq,
                    ms: if i % 240 < 120 { 30.0 } else { 4.0 },
                    fresh: true,
                }),
                false,
                c.scale,
                c.shadow,
            );
        }
        assert_eq!((c.scale, c.shadow), (0.5, 512));
        assert!(c.history.iter().flatten().all(|h| h.reason == Reason::OverBudget));
        let count = c.changes;
        for _ in 0..6000 {
            seq += 1;
            c.update(
                Some(Sample {
                    sequence: seq,
                    ms: 2.0,
                    fresh: true,
                }),
                false,
                c.scale,
                c.shadow,
            );
        }
        assert_eq!((c.scale, c.shadow), (1.0, 2048));
        assert!(c.changes > count);
        for h in c.history.iter().flatten() {
            assert!((h.render_scale - h.previous_render_scale).abs() <= 0.05001);
        }
        let entries: Vec<_> = c.history.iter().flatten().collect();
        for pair in entries.windows(2) {
            assert!(pair[1].sample - pair[0].sample >= 150);
        }
    }

    #[test]
    fn direct_writes_and_invalid_bounds_remain_safe() {
        let mut c = Controller::new(
            QualityAutotune {
                min_render_scale: f32::NAN,
                max_render_scale: -4.0,
                target_gpu_ms: f32::INFINITY,
                min_shadow_resolution: 8192,
                max_shadow_resolution: 0,
            },
            1.0,
            2048,
            false,
            false,
        );
        for i in 1..4000 {
            c.update(
                Some(Sample {
                    sequence: i,
                    ms: 80.0,
                    fresh: true,
                }),
                false,
                0.8,
                1024,
            );
        }
        assert_eq!((c.scale, c.shadow), (0.8, 1024));
        assert!(c.scale_pinned && c.shadow_pinned);
        assert_eq!(c.changes, 0);
        assert_eq!(c.config.min_render_scale, c.config.max_render_scale);
        assert_eq!(c.config.min_shadow_resolution, c.config.max_shadow_resolution);
    }

    #[test]
    fn shadow_feedback_does_not_ping_pong_when_doubling_would_exceed_budget() {
        let mut c = Controller::new(QualityAutotune::default(), 1.0, 2048, true, false);
        for i in 1..6000 {
            // Shadow-dominated synthetic GPU: each dimension doubles cost.
            let ms = 80.0 * (c.shadow as f32 / 2048.0).powi(2);
            c.update(
                Some(Sample {
                    sequence: i,
                    ms,
                    fresh: true,
                }),
                false,
                c.scale,
                c.shadow,
            );
        }
        assert_eq!(c.shadow, 512);
        assert_eq!(c.changes, 2, "failed shadow upgrades must not repeat forever");
    }
}
