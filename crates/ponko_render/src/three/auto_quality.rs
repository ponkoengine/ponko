//! The graphics quality of a game that chooses none: guessed from the GPU
//! before the first frame, then checked once against how long the first
//! frames take. Only in a real window: pictures drawn offscreen, tests and
//! benchmarks keep `GraphicsQuality::High`, the same on every machine.

use super::{GraphicsQuality, SceneSettings};
use crate::render::{GpuCapabilities, GpuTier};
/// The level the settings are at before anything is chosen.
#[doc(hidden)]
pub const START: GraphicsQuality = GraphicsQuality::High;
/// Frames with 3D in them left out first: shaders are built and assets
/// uploaded in them.
#[doc(hidden)]
pub const WARM_UP: u32 = 30;
/// Frames whose median counts.
const FRAMES: usize = 60;
/// The most a frame may take on the GPU: a 60 Hz frame with a little room.
const GPU_MS: f32 = 14.0;
/// The most a whole frame may take where the GPU can't be timed: clearly
/// missing 60 Hz.
#[doc(hidden)]
pub const FRAME_MS: f32 = 22.0;
/// How often it steps down.
const STEPS: u8 = 2;

/// The quality the GPU in `caps` can be expected to draw. The table is at
/// [`SceneSettings::set_recommended_quality`].
pub(super) fn first_guess(caps: &GpuCapabilities) -> GraphicsQuality {
    let gpu = &caps.adapter;
    if gpu.device_type == "cpu" {
        return GraphicsQuality::Minimal;
    }
    match caps.tier {
        GpuTier::WebGl2 | GpuTier::Baseline => return GraphicsQuality::Low,
        _ if gpu.backend == "gl" => return GraphicsQuality::Low,
        _ => {}
    }
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return GraphicsQuality::Medium;
    }
    match gpu.device_type.as_str() {
        "discrete_gpu" => GraphicsQuality::High,
        // Apple's laptop and desktop chips say they are integrated too.
        _ if gpu.name.starts_with("Apple M") => GraphicsQuality::High,
        // A tier's report without a GPU (`GpuTier::report`).
        "" => GraphicsQuality::High,
        _ => GraphicsQuality::Medium,
    }
}

/// One frame, as far as it says how fast the GPU is.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Frame {
    /// It drew something in 3D and built no shaders.
    #[doc(hidden)]
    pub counts: bool,
    /// The GPU can be timed, and what the newest timed frame took, once.
    #[doc(hidden)]
    pub gpu: Option<Option<f32>>,
    /// The time since the last frame, and the part of it the CPU worked.
    #[doc(hidden)]
    pub whole_ms: f32,
    #[doc(hidden)]
    pub cpu_ms: f32,
}

/// The engine's choice while a window game runs (`Graphics::auto_quality`).
#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct AutoQuality {
    #[doc(hidden)]
    pub gpu: String,
    #[doc(hidden)]
    pub level: GraphicsQuality,
    /// The `set_auto_quality` call it works for ([`AutotuneSettings::auto`](super::autotune::AutotuneSettings)).
    #[doc(hidden)]
    pub asked: u64,
    #[doc(hidden)]
    pub first: GraphicsQuality,
    #[doc(hidden)]
    pub steps: u8,
    #[doc(hidden)]
    pub measuring: bool,
    #[doc(hidden)]
    pub warm_up: u32,
    #[doc(hidden)]
    pub times: Vec<f32>,
    #[doc(hidden)]
    pub last_sample: u64,
}

impl AutoQuality {
    #[doc(hidden)]
    pub fn new(caps: &GpuCapabilities) -> Self {
        let first = first_guess(caps);
        Self {
            gpu: caps.adapter.name.clone(),
            level: first,
            asked: 0,
            first,
            steps: 0,
            measuring: true,
            warm_up: WARM_UP,
            times: Vec::new(),
            last_sample: 0,
        }
    }

    /// Counts `frame`; with enough of them, the time that decided: `Some` once,
    /// when the measuring is over or the level went down.
    #[doc(hidden)]
    pub fn count(&mut self, frame: Frame) -> Option<f32> {
        if !self.measuring || !frame.counts {
            return None;
        }
        if self.warm_up > 0 {
            self.warm_up -= 1;
            return None;
        }
        let (ms, most) = match frame.gpu {
            Some(ms) => (ms?, GPU_MS),
            None => (frame.whole_ms, FRAME_MS),
        };
        // A frame the CPU holds up is no reason to draw less.
        if frame.gpu.is_none() && frame.cpu_ms > frame.whole_ms * 0.5 {
            return None;
        }
        self.times.push(ms);
        if self.times.len() < FRAMES {
            return None;
        }
        self.times.sort_unstable_by(f32::total_cmp);
        let median = self.times[FRAMES / 2];
        self.times.clear();
        self.warm_up = WARM_UP;
        match self.level.lighter() {
            Some(lighter) if median > most => {
                self.level = lighter;
                self.steps += 1;
                self.measuring = self.steps < STEPS;
            }
            _ => self.measuring = false,
        }
        Some(median)
    }
}

impl SceneSettings {
    /// Gives the choice of the graphics quality back to the engine, as every
    /// game starts: for the "Auto" entry of an options menu, after
    /// [`set_quality`](Self::set_quality) or
    /// `Game::graphics_quality` took it.
    ///
    /// The engine guesses a preset from the graphics card (the table at
    /// [`set_recommended_quality`](Self::set_recommended_quality)), times 60
    /// frames with 3D in them once the shaders are built, and goes one
    /// preset lower when the GPU needs more than 14 ms for them (where it
    /// can't be timed: when frames take more than 22 ms and the CPU isn't
    /// why), at most twice. Then it stops, for good: the result is kept with
    /// the GPU's name in the player's storage
    /// (`ctx.storage`), where the next start
    /// begins. It never goes up, and it says on stderr what it chose. A
    /// field of the preset the game changed by hand keeps its value.
    ///
    /// Only in a game's window: a headless run, a picture drawn offscreen
    /// and a benchmark stay at [`GraphicsQuality::High`], so they are the
    /// same on every machine.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::render::GraphicsQuality;
    /// Game::new("quality", 64, 64).run_headless_with(0, |ctx| {
    ///     assert!(ctx.scene3d.is_auto_quality());
    ///     ctx.scene3d.set_quality(GraphicsQuality::Low); // the player picked one
    ///     assert!(!ctx.scene3d.is_auto_quality());
    ///     ctx.scene3d.set_auto_quality(); // and "Auto" again
    ///     assert_eq!(ctx.scene3d.quality(), Some(GraphicsQuality::High), "no GPU to measure here");
    /// });
    /// ```
    pub fn set_auto_quality(&mut self) {
        self.write_quality(START);
        self.autotune = super::autotune::AutotuneSettings {
            policy: self.autotune.policy,
            frozen: self.autotune.frozen,
            auto: super::autotune::next_token(),
            ..Default::default()
        };
    }

    /// Ends the engine's own choice of the graphics quality and keeps the
    /// settings as they are: for a game with settings of its own that no
    /// preset has. [`set_quality`](Self::set_quality) does it too.
    pub fn end_auto_quality(&mut self) {
        self.autotune.chosen = true;
    }

    /// Whether the engine chooses the graphics quality
    /// ([`set_auto_quality`](Self::set_auto_quality)), as it does until
    /// somebody else did.
    #[must_use]
    pub fn is_auto_quality(&self) -> bool {
        !self.autotune.chosen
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
    fn the_first_guess_goes_by_the_kind_of_gpu() {
        for (name, kind, backend, tier, quality) in [
            ("ANGLE", "other", "gl", GpuTier::WebGl2, Q::Low),
            ("Mesa Intel UHD 620", "integrated_gpu", "gl", GpuTier::Desktop, Q::Low),
            ("llvmpipe", "cpu", "vulkan", GpuTier::Desktop, Q::Minimal),
            ("old", "integrated_gpu", "vulkan", GpuTier::Baseline, Q::Low),
            ("Intel Iris Xe", "integrated_gpu", "vulkan", GpuTier::Desktop, Q::Medium),
            ("Apple M2", "integrated_gpu", "metal", GpuTier::Desktop, Q::High),
            ("GeForce GTX 1650", "discrete_gpu", "dx12", GpuTier::Desktop, Q::High),
            ("", "other", "webgpu", GpuTier::Desktop, Q::Medium),
        ] {
            assert_eq!(
                first_guess(&gpu(name, kind, backend, tier)),
                quality,
                "{name} on {backend}"
            );
        }
    }

    fn drawn(gpu: Option<f32>, whole_ms: f32, cpu_ms: f32) -> Frame {
        Frame {
            counts: true,
            gpu: gpu.map(Some),
            whole_ms,
            cpu_ms,
        }
    }

    /// Plays `frame` until the measuring is over; how many frames it took.
    fn play(auto: &mut AutoQuality, frame: impl Fn(Q) -> Frame) -> usize {
        (1..10_000)
            .find(|_| {
                let level = auto.level;
                auto.count(frame(level));
                !auto.measuring
            })
            .unwrap_or(0)
    }

    #[test]
    fn a_slow_gpu_goes_down_twice_at_most_and_a_fast_one_never_moves() {
        let iris = gpu("Iris", "integrated_gpu", "vulkan", GpuTier::Desktop);
        let mut auto = AutoQuality::new(&iris);
        assert!(play(&mut auto, |_| drawn(Some(90.0), 90.0, 1.0)) > 0);
        assert_eq!((auto.level, auto.steps), (Q::Minimal, 2));

        let card = gpu("RTX", "discrete_gpu", "vulkan", GpuTier::Desktop);
        let mut auto = AutoQuality::new(&card);
        let frames = play(&mut auto, |q| {
            drawn(Some(if q == Q::High { 17.8 } else { 9.0 }), 16.7, 1.0)
        });
        assert_eq!((auto.level, auto.steps), (Q::Medium, 1));
        assert_eq!(frames, 2 * (WARM_UP as usize + FRAMES));

        // With vsync a frame takes 16.7 ms however fast the GPU is.
        let mut auto = AutoQuality::new(&card);
        play(&mut auto, |_| drawn(Some(3.0), 33.0, 1.0));
        assert_eq!((auto.level, auto.steps), (Q::High, 0));
    }

    #[test]
    fn without_gpu_times_only_frames_the_cpu_doesnt_hold_up_count() {
        let web = gpu("ANGLE", "other", "gl", GpuTier::WebGl2);
        let mut auto = AutoQuality::new(&web);
        play(&mut auto, |_| drawn(None, 40.0, 5.0));
        assert_eq!(auto.level, Q::Minimal);
        let mut auto = AutoQuality::new(&web);
        assert_eq!(play(&mut auto, |_| drawn(None, 40.0, 35.0)), 0, "never decided");
        assert_eq!(auto.level, Q::Low);
    }

    #[test]
    fn frames_without_3d_or_with_new_shaders_dont_count() {
        let mut auto = AutoQuality::new(&gpu("RTX", "discrete_gpu", "vulkan", GpuTier::Desktop));
        let menu = Frame {
            counts: false,
            ..drawn(Some(90.0), 90.0, 1.0)
        };
        assert_eq!(play(&mut auto, |_| menu), 0);
        assert_eq!((auto.level, auto.warm_up), (Q::High, WARM_UP));
    }
}
