//! What the renderer says of itself: its GPU memory, the times of its passes
//! (or why it has none), what it holds and how it can present. Reachable from
//! `ponko::perf`, `ponko::inventory` and `ponko::gfx`.

use std::fmt;

use serde::{Deserialize, Serialize};

const MIB: f64 = 1024.0 * 1024.0;

/// The GPU memory the engine holds, in bytes, by what it is for: part of a
/// windowed game's [`PerfReport`] ([`PerfReport::gpu_memory`]), its budget
/// ([`Budget::gpu_memory_mb`]), the profiling overlay and the control
/// endpoint's `perf.get`.
///
/// Counted from the textures and buffers the renderer holds, each once
/// (a texture several passes read is counted under the first class that
/// owns it), at the sizes the engine asked for: mipmaps, array layers and
/// samples included, without the driver's own padding and alignment. Where
/// the platform reports its own figure ([`adapter_bytes`](Self::adapter_bytes)),
/// compare the two: the driver's adds what wgpu keeps for itself (staging
/// for uploads, query sets) and its alignment.
///
/// Headless runs open no GPU: their report has no `GpuMemory` at all
/// rather than zeros.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct GpuMemory {
    /// Images: the game's textures and render targets, texture arrays,
    /// and the engine's own images (glyph atlases, UI images, stand-ins).
    pub textures: u64,
    /// 3D mesh vertex and index buffers.
    pub meshes: u64,
    #[cfg_attr(feature = "3d", doc = " The game's 3D [`GpuBuffer`](crate::render::GpuBuffer)s.")]
    #[cfg_attr(not(feature = "3d"), doc = " The game's 3D `GpuBuffer`s.")]
    pub gpu_buffers: u64,
    /// What a frame is drawn into: scene color and depth (multisampled),
    /// post-processing (bloom, antialiasing, scaling), ambient occlusion,
    /// reflections, temporal history and motion vectors, depth copies,
    /// target cameras' own color and depth, and the 2D light map. These
    /// follow the window's size, the render scale and the quality settings.
    pub frame_targets: u64,
    /// The sun's shadow map (one layer per cascade) and its passes' uniforms.
    pub shadows: u64,
    /// The point and spot lights' shadow atlas.
    pub atlases: u64,
    /// Skinning and morph targets: per-mesh influences and deltas, joint
    /// matrices and the posed vertices of this frame's skinned models.
    pub skinning: u64,
    /// Light probes: the global illumination probe atlas and its capture
    /// views, and the image-based lighting (sky and reflection probe
    /// cubemaps, their filtered levels and harmonics).
    pub probes: u64,
    /// Instances: the per-frame 3D model and 2D sprite records, and the
    /// static instance batches' pools and culling buffers.
    pub instance_batches: u64,
    /// Everything else the engine owns: per-frame uniforms, light and decal
    /// grids, particles, occlusion culling, the sky's lookup tables,
    /// timestamp queries, screenshots and small stand-in textures.
    pub other: u64,
    /// All of the above.
    pub total: u64,
    /// The platform's own figure for the memory this device holds, where it
    /// reports one: Vulkan and DirectX 12 (wgpu's allocator: the bytes of
    /// its live allocations) and Metal (the device's allocated size for
    /// this process). `None` elsewhere (OpenGL, WebGPU and WebGL in a
    /// browser), never a guess; [`adapter_note`](Self::adapter_note) says
    /// which.
    pub adapter_bytes: Option<u64>,
    /// Where [`adapter_bytes`](Self::adapter_bytes) comes from, or why
    /// there is none.
    pub adapter_note: String,
}

/// What the operating system says about the GPU's own memory (VRAM), for
/// this game: [`Graphics::video_memory`](crate::gfx::Graphics::video_memory).
///
/// Past [`budget`](Self::budget), the system moves some of the game's
/// textures and buffers to system memory, and every frame that reads them
/// waits on the bus: a game that ran at 60 fps can drop to a few frames a
/// second. Settings screens can compare an estimate against it.
///
/// What the figures mean depends on the GPU: [`shared`](Self::shared) says
/// whether it has memory of its own or shares the computer's, so a screen
/// can word it right ("of 24 GB shared" rather than "24 GB card").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VideoMemory {
    /// The memory the GPU draws on, in bytes. With its own memory (a
    /// discrete card), what the card is sold with. When
    /// [`shared`](Self::shared), the computer's memory the GPU and the
    /// processor split. Metal doesn't report a discrete card's size: there
    /// this is the working-set size, the same as `budget`.
    pub total: u64,
    /// How much of it the system lets this process use now, in bytes. It
    /// is less than `total` where the desktop and other programs hold some
    /// and the system keeps a share back (on Metal, the device's
    /// recommended working set).
    pub budget: u64,
    /// How much of it this process uses now, in bytes, by the system's
    /// count (all of the game's GPU memory, the driver's included).
    pub used: u64,
    /// `true` when the GPU shares the computer's memory (an integrated
    /// GPU, Apple silicon) instead of having its own: `total` and `budget`
    /// are then memory the rest of the system uses too, and what a game
    /// takes there leaves less for everything else.
    #[serde(default)]
    pub shared: bool,
}

impl GpuMemory {
    /// Each class with its name as reports print it (`"frame_targets"`),
    /// in a fixed order; `total` is not in it.
    pub fn classes(&self) -> [(&'static str, u64); 10] {
        [
            ("textures", self.textures),
            ("meshes", self.meshes),
            ("gpu_buffers", self.gpu_buffers),
            ("frame_targets", self.frame_targets),
            ("shadows", self.shadows),
            ("atlases", self.atlases),
            ("skinning", self.skinning),
            ("probes", self.probes),
            ("instance_batches", self.instance_batches),
            ("other", self.other),
        ]
    }

    /// The total in mebibytes (2^20 bytes), as budgets count it.
    pub fn total_mb(&self) -> f32 {
        (self.total as f64 / MIB) as f32
    }
}

impl fmt::Display for GpuMemory {
    /// One line: the total, the adapter's figure, then every class that
    /// holds anything, largest first.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1} MB", self.total_mb())?;
        match self.adapter_bytes {
            Some(b) => write!(f, " (adapter {:.1} MB)", b as f64 / MIB)?,
            None => write!(f, " (adapter n/a)")?,
        }
        let mut classes = self.classes();
        classes.sort_by_key(|c| std::cmp::Reverse(c.1));
        let mut sep = ":";
        for (name, bytes) in classes.into_iter().filter(|c| c.1 > 0) {
            write!(f, "{sep} {name} {:.1}", bytes as f64 / MIB)?;
            sep = ",";
        }
        Ok(())
    }
}

/// Why the profiler has no usable GPU time for the latest frame
/// ([`Perf::gpu_untimed`](crate::perf::Perf::gpu_untimed)): `gpu_ms` is
/// `None`, or the GPU times shown are from an earlier frame.
///
/// More reasons may be added; match with a `_` arm.
///
/// ```
/// use ponko::perf::GpuUntimed;
/// assert_eq!(GpuUntimed::QuerySetBudget.name(), "query_set_budget");
/// assert!(GpuUntimed::DeviceLost.message().contains("lost"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GpuUntimed {
    /// No GPU: a headless run, or before the renderer opened one.
    NoGpu,
    /// The GPU or its backend can't write timestamps (WebGL2, some GPUs).
    NoTimestamps,
    /// The timer was refused a timestamp query set: the process already
    /// holds as many as the engine takes on this backend (Metal allows 32
    /// per process). Dropping another device's renderer frees one.
    QuerySetBudget,
    /// GPU timing is off ([`GpuTiming::Off`](crate::perf::GpuTiming::Off))
    /// and nothing else reads GPU times.
    Off,
    /// No timed frame's timestamps have come back yet: the first ones are
    /// a few frames away, or every readback is still in flight.
    NotReady,
    /// The GPU device was lost (a driver reset, the GPU removed): nothing
    /// is timed from then on.
    DeviceLost,
}

impl GpuUntimed {
    /// Its name in JSON (`perf.get`, the render-pass inspector, reports):
    /// `"no_gpu"`, `"no_timestamps"`, `"query_set_budget"`, `"off"`,
    /// `"not_ready"` or `"device_lost"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::NoGpu => "no_gpu",
            Self::NoTimestamps => "no_timestamps",
            Self::QuerySetBudget => "query_set_budget",
            Self::Off => "off",
            Self::NotReady => "not_ready",
            Self::DeviceLost => "device_lost",
        }
    }

    /// Why, in a sentence, for people.
    pub fn message(self) -> &'static str {
        match self {
            Self::NoGpu => "there is no GPU (a headless run, or the renderer hasn't opened one yet)",
            Self::NoTimestamps => "the GPU adapter doesn't support timestamp queries, so GPU time can't be measured",
            Self::QuerySetBudget => {
                "the GPU timer was refused a timestamp query set: this process already holds as many as the engine takes on this backend (drop another device's renderer to free one)"
            }
            Self::Off => {
                "the game turned GPU timing off (Perf::set_gpu_timing(GpuTiming::Off)), and nothing else is reading GPU times"
            }
            Self::NotReady => "no timed frame's GPU timestamps have come back yet",
            Self::DeviceLost => "the GPU device was lost, so nothing is timed any more",
        }
    }
}

impl fmt::Display for GpuUntimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

/// One GPU pass of a frame, from [`Perf::gpu_passes`](crate::perf::Perf::gpu_passes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuPass {
    /// What the pass draws ("shadows 0", "opaque", "bloom", ...). Passes
    /// with the same name in one frame are added together.
    pub name: &'static str,
    /// Its GPU time in milliseconds, smoothed over recent frames.
    pub ms: f32,
}

/// A pass in one frame's raw GPU timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PassSpan {
    pub name: &'static str,
    /// Start, in ms after the frame's first timestamp.
    pub start_ms: f32,
    pub ms: f32,
}

/// What the renderer actually holds on the GPU, counted from its own
/// tables rather than from handles: a handle freed while its GPU memory
/// stays behind shows up here. `None` in headless runs, which have no GPU.
/// The game's assets only: all the GPU memory the engine holds, frame
/// targets, shadow maps and skinning included, is in
/// [`PerfReport::gpu_memory`](crate::perf::PerfReport::gpu_memory).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct GpuResidency {
    /// 2D textures, render targets included, and the renderer's own
    /// (such as its 1x1 white texture).
    pub textures: usize,
    /// Their bytes, mipmaps included.
    pub texture_bytes: u64,
    /// 3D meshes with vertex and index buffers.
    pub meshes: usize,
    /// Those buffers' bytes (skinning buffers not counted).
    pub mesh_bytes: u64,
    /// CPU memory the renderer holds for those meshes: geometry made since
    /// the last frame, waiting for its upload, and on WebGL2 a copy of the
    /// shared index buffer (which it can't copy on the GPU when it grows).
    /// Elsewhere it drops to (nearly) zero once a frame has drawn.
    pub mesh_cpu_bytes: u64,
    /// 3D GPU buffers.
    pub gpu_buffers: usize,
    /// Their bytes.
    pub gpu_buffer_bytes: u64,
}

/// The CPU memory the renderer keeps about textures' alpha, from
/// [`AssetInventory::texture_alpha`]. Every texture uploaded from pixels
/// keeps a small summary (size, fully opaque, a hash) so uploads that leave
/// alpha alone keep cached cutout shadows; only a texture a cutout material
/// reads as its base map also keeps a mask, one byte per texel, and only
/// once a region upload to it needs one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct TextureAlphaMemory {
    /// Textures with an alpha summary.
    pub summaries: usize,
    /// Textures that also keep a full alpha mask.
    pub masks: usize,
    /// The masks' bytes.
    pub mask_bytes: u64,
    /// Everything together: masks and summaries.
    pub bytes: u64,
}

/// Which presentation modes the window's surface offers
/// ([`Graphics::present_support`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PresentSupport {
    /// Adaptive vsync (relaxed FIFO): see [`Graphics::set_adaptive_vsync`].
    pub adaptive: bool,
    /// Frames shown at once, tearing (immediate): what vsync off uses.
    pub immediate: bool,
    /// The newest frame replaces a waiting one without tearing (mailbox).
    pub mailbox: bool,
}

/// A display's variable refresh range ([`Monitor::variable_refresh`](crate::window::Monitor::variable_refresh)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshRange {
    /// The lowest refresh rate, in millihertz.
    pub min_millihertz: u32,
    /// The highest refresh rate, in millihertz.
    pub max_millihertz: u32,
}

impl RefreshRange {
    /// A frame cap that keeps frames inside the range with vsync on: a
    /// little under the highest rate (`3600 max / (3600 + max)`: 138 at
    /// 144 Hz, 116 at 120 Hz, 59 at 60 Hz), so a frame never
    /// waits for the next refresh as it would at the top of the range.
    ///
    /// ```
    /// # use ponko::window::RefreshRange;
    /// let range = RefreshRange { min_millihertz: 48_000, max_millihertz: 144_000 };
    /// assert_eq!(range.frame_cap_hz().round(), 138.0);
    /// ```
    pub fn frame_cap_hz(&self) -> f32 {
        let max = self.max_millihertz as f32 / 1000.0;
        3600.0 * max / (3600.0 + max)
    }
}
