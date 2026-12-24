//! What the renderer's pipeline cache did since the game started:
//! [`Graphics::pipeline_stats`](crate::gfx::Graphics::pipeline_stats).

use std::sync::{Mutex, PoisonError};

use crate::gfx::Graphics;

/// The render pipeline cache's counters and timings, for debugging hitches
/// and shader reloads ([`Graphics::pipeline_stats`](crate::gfx::Graphics::pipeline_stats)).
///
/// Material shaders are built into a set of pipelines per variant (one-
/// or double-sided, plain, crossfading or buffer-driven instances), and in
/// each set one pipeline per pass (depth prepass, opaque, transparent,
/// shadow, motion vectors, and the alpha-to-coverage ones with
/// multisampling). The cache keys them by the shader's code, the GPU
/// features it is composed with, the target formats and the sample count:
/// shaders with the same code share one set, a frame that needs a variant
/// not built yet builds it once (a miss, and a hitch inside that frame),
/// and a hot reload replaces only the reloaded shader's sets.
///
/// Counts are totals since the renderer started; times are milliseconds
/// of CPU time spent in the calls that build pipelines (drivers that
/// compile later, on first use, hide part of their cost from it). All zero
/// in headless runs and without the `3d` feature.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct PipelineStats {
    /// Material shaders with pipelines now: the built-in one and the
    /// game's, those with the same code counted once.
    pub material_shaders: usize,
    /// Pipeline variant sets built and in use now, across those shaders.
    pub variant_sets: usize,
    /// Render pipelines in those sets.
    pub pipelines: usize,
    /// Draws whose pipelines were already built.
    pub hits: u64,
    /// Draws that had to build their variant first, inside a frame (see
    #[cfg_attr(
        feature = "3d",
        doc = " [`Graphics::warm_render_pipelines`](crate::gfx::Graphics::warm_render_pipelines))."
    )]
    #[cfg_attr(not(feature = "3d"), doc = " `Graphics::warm_render_pipelines`).")]
    pub misses: u64,
    /// Material shaders made or reloaded with the same code (and variant)
    /// as one already built: they share its pipelines, nothing is compiled.
    pub shared: u64,
    /// Variant sets built: with their shader, by warming, or on a miss.
    pub builds: u64,
    /// Total time building them, in ms.
    pub build_ms: f32,
    /// The slowest one, in ms.
    pub slowest_build_ms: f32,
    /// The game's shaders compiled (material shaders, screen effects and
    /// compute passes; made or reloaded, failed ones too).
    pub compiles: u64,
    /// Total time of those compiles, in ms: checking the WGSL, making the
    /// module and the pipelines built with it.
    pub compile_ms: f32,
    /// The slowest compile, in ms: the longest stall a create or a hot
    /// reload caused.
    pub slowest_compile_ms: f32,
    /// The last compile, in ms.
    pub last_compile_ms: f32,
    /// Variant sets thrown away because the shader they belonged to was
    /// reloaded (and no other shader shared them).
    pub invalidated: u64,
    /// Bytes of game WGSL the cache keeps to recognise identical shaders.
    /// GPU memory of the pipelines themselves is not visible to the engine.
    pub key_bytes: usize,
}

/// What opening the driver's pipeline cache found
/// (`Graphics::open_pipeline_cache` (with the `3d` feature)).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PipelineDiskCache {
    /// The backend keeps no pipeline cache the engine can save (Metal,
    /// OpenGL, WebGPU in a browser, headless runs, Direct3D 12 with FXC
    /// or with `PONKO_DX12_SHADER_CACHE=0`): their drivers may keep their
    /// own. Nothing is written. (Vulkan keeps the driver's pipeline cache,
    /// Direct3D 12 with DXC the engine's compiled shaders.)
    Unsupported,
    /// No usable cache file yet (the first launch, another GPU or a new
    /// driver): pipelines compile in full and the cache starts empty.
    Empty,
    /// A cache file of this many bytes was loaded.
    Loaded(usize),
}

/// How far warming the render pipelines is
/// (`Graphics::warm_render_pipelines_for` (with the `3d` feature)):
/// pipeline variant sets built of those to build. For a loading bar.
///
/// New fields may be added in any release: read the ones you need.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PipelineWarmup {
    /// Variant sets built so far.
    pub built: usize,
    /// Variant sets to build in all.
    pub total: usize,
}

impl PipelineWarmup {
    /// `built` of `total`.
    pub(crate) fn of(built: usize, total: usize) -> Self {
        Self { built, total }
    }
}

impl PipelineWarmup {
    /// Whether every one is built (also when there is nothing to build).
    #[must_use]
    pub fn done(&self) -> bool {
        self.built >= self.total
    }

    /// Built of total, from 0 to 1 (1 when there is nothing to build).
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            1.0
        } else {
            self.built as f32 / self.total as f32
        }
    }
}

/// The render pipelines a run's frames drew beyond each material shader's
/// plain ones (crossfading and buffer-driven instances), recorded with
/// `Graphics::pipeline_manifest` (with the `3d` feature)
/// and replayed at the next launch with
/// `Graphics::warm_render_pipelines_from` (with the `3d` feature),
/// which builds only those instead of every variant of every shader.
/// Shaders are named by a hash of their code, so a changed shader's
/// entries no longer match (they are skipped, not an error).
///
/// The text form (`to_text`, `from_text`) is a header line and one line
/// per entry: the code's hash in hex and the variant's number.
///
/// ```
/// use ponko::render::PipelineManifest;
/// let m = PipelineManifest::from_text("ponko-pipelines 1\n00000000000000ab 3\n").unwrap();
/// assert_eq!(m.len(), 1);
/// assert_eq!(PipelineManifest::from_text(&m.to_text()), Some(m));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PipelineManifest {
    entries: Vec<(u64, u8)>,
}

impl PipelineManifest {
    const HEADER: &'static str = "ponko-pipelines 1";

    pub(crate) fn new(mut entries: Vec<(u64, u8)>) -> Self {
        entries.sort_unstable();
        entries.dedup();
        Self { entries }
    }

    #[cfg(feature = "3d")]
    pub(crate) fn entries(&self) -> &[(u64, u8)] {
        &self.entries
    }

    /// The number of distinct shader and variant pairs in this manifest.
    ///
    /// ```
    /// use ponko::render::PipelineManifest;
    ///
    /// let manifest = PipelineManifest::from_text(
    ///     "ponko-pipelines 1\n00000000000000ab 3\n00000000000000ab 3\n",
    /// ).unwrap();
    /// assert_eq!(manifest.len(), 1);
    /// ```
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether it lists none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Adds `other`'s entries (two runs that went different ways).
    pub fn merge(&mut self, other: &PipelineManifest) {
        self.entries.extend_from_slice(&other.entries);
        self.entries.sort_unstable();
        self.entries.dedup();
    }

    /// The text to save.
    #[must_use]
    pub fn to_text(&self) -> String {
        use std::fmt::Write;
        let mut out = String::with_capacity(Self::HEADER.len() + 1 + self.entries.len() * 20);
        out.push_str(Self::HEADER);
        out.push('\n');
        for (hash, variant) in &self.entries {
            let _ = writeln!(out, "{hash:016x} {variant}");
        }
        out
    }

    /// Reads [`PipelineManifest::to_text`]'s text; `None` if it is not one.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()?.trim() != Self::HEADER {
            return None;
        }
        let mut entries = Vec::new();
        for line in lines.map(str::trim).filter(|l| !l.is_empty()) {
            let (hash, variant) = line.split_once(' ')?;
            entries.push((u64::from_str_radix(hash, 16).ok()?, variant.trim().parse().ok()?));
        }
        Some(Self::new(entries))
    }

    /// The hash a shader's code is listed by (FNV-1a, the same on every
    /// platform and run).
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub(crate) fn hash_code(code: &str) -> u64 {
        code.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }
}

impl PipelineStats {
    /// Share of draws whose pipelines were already built, from 0 to 1 (1
    /// before anything is drawn).
    #[must_use]
    pub fn hit_rate(&self) -> f64 {
        let lookups = self.hits + self.misses;
        if lookups == 0 {
            1.0
        } else {
            self.hits as f64 / lookups as f64
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_rate_is_one_before_any_lookup() {
        assert_eq!(PipelineStats::default().hit_rate(), 1.0);
        let p = PipelineStats {
            hits: 3,
            misses: 1,
            ..Default::default()
        };
        assert_eq!(p.hit_rate(), 0.75);
    }
}

/// The game's shader whose pipelines were built last, on any thread.
static SHADER: Mutex<String> = Mutex::new(String::new());

/// The pipelines of the shader called `name` were just built.
pub(crate) fn shader_built(name: &str) {
    // The engine's own, which no game chose to use.
    if name == "built-in" {
        return;
    }
    let mut last = SHADER.lock().unwrap_or_else(PoisonError::into_inner);
    last.clear();
    last.push_str(name);
}

/// Puts the name [`shader_built`] was last given into `into`, and `into`,
/// which is empty, where the next one goes.
pub(crate) fn take_shader_built(into: &mut String) {
    let mut last = SHADER.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::swap(into, &mut last);
}
