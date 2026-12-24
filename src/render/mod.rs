//! Rendering: GPU capabilities and frame statistics, and with the `3d`
//! feature the home of the 3D rendering types: meshes, materials, models,
//! shaders and effects, levels of detail, instancing and render settings.
//!
//! See [3D rendering](https://ponko.dev/guide/3d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `3d.md`. Game: Shard Grove, played headless by
//! `tests/shard_grove.rs`; its package is played headless in the list of checks. Tests:
//! `tests/three.rs`, `tests/lights.rs`, `tests/morph3d.rs` and the 3D render tests. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics:
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: Shard Grove's frame-time baseline for the
//! `baseline` and `webgl2` tiers (`desktop` is recorded on Windows and macOS), and its web build
//! and window played by a person on a real GPU of each OS (#454).
#![cfg_attr(feature = "3d", doc = " [`d3`](crate::d3) re-exports them for `use ponko::d3::*;`.")]
#![cfg_attr(not(feature = "3d"), doc = " `d3` re-exports them for `use ponko::d3::*;`.")]
#![deny(missing_docs)]

// The GPU side (wgpu setup, textures, the instanced sprite pass) lives in
// `gpu`, behind the `window` feature; without it, `none` stands in.

#[cfg(feature = "window")]
mod acquire;
pub(crate) mod batch;
// Only the rule for sizes is used without the feature.
#[cfg_attr(not(feature = "compressed-textures"), allow(dead_code))]
pub(crate) mod block_format;
#[cfg(all(feature = "window", feature = "compressed-textures"))]
pub(crate) mod blocks;
pub(crate) mod capabilities;
#[cfg(all(feature = "window", feature = "3d"))]
mod cloud_noise;
#[cfg(all(feature = "window", feature = "3d"))]
mod clouds;
#[cfg(feature = "window")]
mod compile_hold;
#[cfg(all(feature = "window", feature = "3d"))]
mod debug_lines;
#[cfg(feature = "dlss")]
pub(crate) mod dlss;
#[cfg(feature = "window")]
pub(crate) mod dx12_compiler;
#[cfg(all(feature = "window", windows))]
pub(crate) mod dx12_shaders;
#[cfg(feature = "inspector")]
pub(crate) mod egui_overlay;
#[cfg(all(feature = "window", feature = "3d"))]
mod frame_gen;
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) mod fsr;
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) mod fsr_fg;
#[cfg(all(feature = "window", feature = "3d"))]
mod gi;
#[cfg(feature = "window")]
mod gpu;
#[cfg(all(feature = "window", feature = "3d"))]
mod gpu3d;
#[cfg(feature = "window")]
pub(crate) mod gpu_loss;
#[cfg(feature = "window")]
mod gpu_textures;
pub(crate) mod hdr;
#[cfg(feature = "window")]
mod hdr_metadata;
#[cfg(feature = "window")]
mod hdr_output;
#[cfg(all(feature = "window", feature = "3d"))]
mod lights;
#[cfg(feature = "window")]
mod lights2d;
#[cfg(all(
    feature = "window",
    not(target_arch = "wasm32"),
    any(test, feature = "bench-internals")
))]
mod lights2d_bench;
pub(crate) mod line_lists;
pub(crate) mod masks;
#[cfg(feature = "window")]
pub(crate) mod memory;
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) mod metalfx;
#[cfg(all(feature = "window", feature = "3d"))]
mod mips;
#[cfg(not(feature = "window"))]
mod none;
#[cfg(all(feature = "window", feature = "3d"))]
mod occlusion;
#[cfg(all(feature = "window", feature = "3d", target_os = "macos"))]
mod paced_present;
#[cfg(all(feature = "window", feature = "3d"))]
mod particles;
mod pipeline_stats;
mod pixels;
#[cfg(feature = "window")]
mod post2d;
#[cfg(all(feature = "window", feature = "3d"))]
mod precipitation;
#[cfg(feature = "window")]
mod query_sets;
#[cfg(all(feature = "window", feature = "3d"))]
mod readback;
#[cfg(feature = "window")]
pub(crate) mod refresh_range;
pub(crate) mod report;
#[cfg(all(feature = "window", feature = "3d"))]
mod screen;
#[cfg(feature = "window")]
pub(crate) mod shader_code;
#[cfg(feature = "window")]
mod shader_diagnostics;
#[cfg(feature = "window")]
mod shader_edit;
#[cfg_attr(not(feature = "window"), allow(dead_code))]
mod shader_rules;
mod shader_status;
pub(crate) mod shader_values;
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
mod shared_gpu;
#[cfg(all(feature = "window", feature = "3d"))]
mod smaa;
#[cfg(feature = "window")]
mod sprite_masks;
#[cfg(feature = "window")]
mod sprite_pipelines;
#[cfg(feature = "window")]
mod srgb_output;
#[cfg(all(feature = "window", feature = "3d"))]
mod ssr;
#[cfg(feature = "window")]
pub(crate) mod surface_lifecycle;
#[cfg(all(feature = "window", feature = "3d"))]
mod taa;
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) mod texture_alpha;
#[cfg(feature = "window")]
mod timer;
#[cfg(feature = "window")]
pub(crate) mod traffic;
#[cfg(feature = "window")]
pub(crate) mod upload_timer;
pub(crate) mod viewport;
// A video frame's planes to RGBA on the GPU (the browser's decoder gives
// RGBA itself).
#[cfg(all(feature = "window", feature = "video", not(target_arch = "wasm32")))]
mod video_yuv;
#[cfg(feature = "window")]
mod views;

pub use crate::sprite_material::{BlendMode, SpriteMaterial, SpriteMaterialDesc, SpriteShader};
#[cfg(feature = "3d")]
pub use crate::three::{QualityAutotune, QualityAutotuneReason, QualityAutotuneStatus, QualityChange};
pub use capabilities::{
    GpuAdapter, GpuBatchLimits, GpuCapabilities, GpuFeature, GpuFeatureStatus, GpuLimits, GpuTier, RenderScaleRange,
};
#[cfg(feature = "window")]
pub(crate) use gpu::Renderer;
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
pub(crate) use gpu::device_descriptor;
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) use gpu3d::{
    COMPUTE_VARIANT, EFFECT_VARIANT, FULL_MATERIAL_VARIANT, SKY_VARIANT, compose_compute, compose_effect,
    compose_shader, compose_sky,
};
pub(crate) use pixels::screen_projection;
#[cfg(feature = "window")]
pub(crate) use pixels::surface_size;
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
pub use shared_gpu::Gpu;
#[cfg(all(feature = "window", not(feature = "embed"), not(target_arch = "wasm32")))]
pub(crate) use shared_gpu::Gpu;

#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) fn material_shader_stand_in(source: &str) -> &'static str {
    gpu3d::material_input_rules::MaterialInputMode::of(source).directive()
}
/// Unstable benchmark drivers for `ponko_bench` (feature `bench-internals`).
#[doc(hidden)]
#[cfg(all(
    feature = "window",
    feature = "3d",
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
pub use gpu3d::{
    LodBench, LodFrame, LodMemory, LodPath, LodScene, RecordBench, RecordScene, SceneBench, SceneFrame, SceneKind,
    SceneSetup,
};
pub use hdr::{HdrEncoding, HdrMetadata, HdrOffReason, HdrOutput, HdrStatus};
/// Unstable 2D lighting benchmark driver for `ponko_bench` (feature `bench-internals`).
#[doc(hidden)]
#[cfg(all(
    feature = "window",
    not(target_arch = "wasm32"),
    any(test, feature = "bench-internals")
))]
pub use lights2d_bench::{Lights2DBench, Lights2DFrame, Lights2DScene};
#[cfg(not(feature = "window"))]
pub(crate) use none::Renderer;
pub use pipeline_stats::{PipelineDiskCache, PipelineManifest, PipelineStats, PipelineWarmup};

/// The 3D materials' anisotropic filtering until the game sets another
/// (`Post::anisotropic_filtering`).
#[cfg(feature = "3d")]
pub(crate) const DEFAULT_ANISOTROPY: u16 = 8;
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) use shader_diagnostics::require_texel_portable;
#[cfg(feature = "window")]
pub(crate) use shader_diagnostics::{diagnose, without_location};
/// Whether game shader `source` defines function `name` (comments aside).
#[cfg(all(feature = "window", feature = "3d"))]
pub(crate) fn defines_function(source: &str, name: &str) -> bool {
    shader_diagnostics::contract_tokens(source)
        .windows(3)
        .any(|t| t[0].0 == "fn" && t[1].0 == name && t[2].0 == "(")
}
pub use crate::shader_api::{DeclaresValues, HasShaderValues};
#[cfg(feature = "window")]
#[doc(hidden)]
pub use shader_edit::ShownValue;
#[cfg(feature = "window")]
pub(crate) use shader_edit::{all_errors, guarded, shown};
pub(crate) use shader_values::Place as ValuePlace;

/// A whole shader, with the images that its game part declares called what
/// they are there.
pub(crate) fn with_image_names(composed: String) -> String {
    let names = shader_values::image_names(&composed);
    shader_values::renamed(composed, &names)
}
pub use shader_status::{ShaderDiagnostic, ShaderKind, ShaderOutcome, ShaderStatus};
pub use shader_values::{ShaderImage, ShaderValue, ShaderValues, ValueKind};

/// Frame generation's counts (`Graphics::frame_generation_stats`).
///
/// New fields may be added in any release: read the ones you need.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameGenerationStats {
    /// Frames drawn since frame generation was turned on.
    pub drawn: u64,
    /// Frames shown in that time, the generated ones included.
    pub shown: u64,
    /// Whether the last frame showed a generated frame.
    pub generating: bool,
    /// The intervals between the last images shown, in milliseconds, oldest
    /// first (up to about two seconds' worth): on macOS (paced presentation)
    /// when they really reached the screen; elsewhere when they were handed
    /// to the swap chain, which shows them on the following refreshes.
    pub shown_intervals_ms: Vec<f32>,
    /// The generator's GPU time per generated frame, in milliseconds,
    /// averaged since the stats were last read (0 where unknown).
    pub generation_gpu_ms: f32,
}

/// What drawing the last frame cost, from [`Perf::render_stats`](crate::perf::Perf::render_stats).
///
/// Compare `cpu_ms` and `gpu_ms` with the frame time to see what limits the
/// frame rate: if `gpu_ms` is close to the frame time, the GPU is the
/// bottleneck (too many pixels or sprites); if neither is, the time goes
/// into your systems or into waiting for the display.
///
/// ```
/// # use ponko::prelude::*;
/// fn check(ctx: &mut Ctx) {
///     let stats: ponko::render::RenderStats = ctx.perf.render_stats();
///     // Headless runs draw nothing: every count is zero and there is no GPU time.
///     assert_eq!((stats.sprites, stats.draw_calls), (0, 0));
///     assert_eq!(stats.gpu_ms, None);
/// }
/// # Game::new("t", 1, 1).system(check).run_headless(1);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct RenderStats {
    /// Sprites drawn.
    pub sprites: usize,
    /// GPU draw calls: one per run of sprites sharing a texture, and with
    /// the `3d` feature, one per mesh part drawn (all its models at once).
    pub draw_calls: usize,
    /// CPU time spent sorting, batching, uploading and submitting, in ms.
    pub cpu_ms: f32,
    /// GPU time of the frame in ms (smoothed), from the start of its first
    /// pass to the end of its last, 3D and shadows included, measured with
    /// timestamp queries. It includes any time the GPU waits between
    /// passes, so it's an upper bound. `None` when the GPU doesn't support them, and in headless runs.
    pub gpu_ms: Option<f32>,
    /// 3D: of `cpu_ms`, the time spent finding what the camera and the
    /// shadow maps see (culling every model), in ms.
    pub collect_ms: f32,
    /// Of `cpu_ms`, the time turning the frame's draws into GPU command
    /// buffers (recording, on all cores), in ms.
    pub record_ms: f32,
    /// Of `cpu_ms`, the time handing the command buffers to the GPU, in ms.
    pub submit_ms: f32,
    /// 3D models the camera draws (one per drawn `Model`).
    pub instances: usize,
    /// Triangles the camera's passes draw (each once, though the depth
    /// prepass draws the solid ones a second time).
    pub triangles: usize,
    /// 3D models drawn into the shadow maps, all cascades together.
    pub shadow_instances: usize,
    /// Triangles drawn into the shadow maps, all cascades together.
    pub shadow_triangles: usize,
    /// 3D models in the camera's view that weren't drawn because something
    /// hid them (see `Camera3D::occlusion_culling`).
    pub occluded: usize,
    /// Pipelines the frame built, or waited for, because something in it
    /// needed them: a material shader's variant (counted once with all its
    /// passes), a screen effect's pass turned on for the first time. Each
    /// costs several milliseconds inside its frame. The engine builds what
    /// the loaded content needs in the background, so this is 0 once a scene
    /// has loaded; on the web, which has no thread for that, call
    #[cfg_attr(
        feature = "3d",
        doc = " [`Graphics::warm_render_pipelines`](crate::gfx::Graphics::warm_render_pipelines)"
    )]
    #[cfg_attr(not(feature = "3d"), doc = " `Graphics::warm_render_pipelines`")]
    /// while loading to build them up front. Always 0 without the `3d` feature.
    pub pipelines_built: usize,
    /// What the renderer sent to the GPU since the frame before: bytes
    /// uploaded, by kind, and buffers created. In a scene where nothing
    /// changes, only a few small per-frame uniforms should be uploaded and
    /// no buffers created.
    pub uploads: GpuUploads,
    /// How the instance batches are culled and drawn: how many take the
    /// GPU-driven path, how many the CPU path and why, and what the
    /// culling pass did last frame. All zero without the `3d` feature.
    pub instance_batches: InstanceBatchStats,
}

/// How the instance batches (`InstanceBatch`) are culled and drawn:
/// [`RenderStats::instance_batches`].
///
/// A batch is *GPU-driven* (culled per instance by one compute dispatch
/// shared with all other such batches, drawn with indirect draws) where
/// the device has compute culling ([`GpuFeature::ComputeCulling`]) and the
/// batch has at least [`GpuBatchLimits::min_gpu_instances`] instances.
/// Every other batch is culled on the CPU, cell by cell, and drawn with
/// direct draws; both paths draw the same picture. The counts say which
/// batches are on which path and why.
///
/// `#[non_exhaustive]`: new counts can arrive in a minor release. Read the
/// fields; to make one (in a test), start from `InstanceBatchStats::default()`.
///
/// ```
/// # use ponko::prelude::*;
/// fn report(ctx: &mut Ctx) {
///     let b = ctx.perf.render_stats().instance_batches;
///     if b.cpu_over_limit + b.dropped + b.views_skipped > 0 {
///         println!("instance batches hit a device limit: {b:?}");
///     }
/// }
/// # Game::new("t", 1, 1).system(report).run_headless(1);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstanceBatchStats {
    /// Live batches with at least one instance.
    pub batches: u32,
    /// Their instances, all together.
    pub instances: u64,
    /// Batches on the GPU-driven path.
    pub gpu_driven: u32,
    /// The instances of the GPU-driven batches.
    pub gpu_instances: u64,
    /// Batches culled on the CPU by choice: below the measured crossover
    /// (CPU culling of a few cells costs less than the GPU path's fixed
    /// cost per batch), or because the game asked with
    /// `BatchCulling::PreferCpu`.
    pub cpu_small: u32,
    /// Batches culled on the CPU because the device has no compute
    /// culling (WebGL2 and other devices below the baseline tier).
    pub cpu_no_compute: u32,
    /// Batches culled on the CPU because their records are more than one
    /// storage buffer binding holds
    /// ([`GpuBatchLimits::max_gpu_instances`]). Logged once per batch.
    pub cpu_over_limit: u32,
    /// Batches not drawn at all: their instances are more than one GPU
    /// buffer holds ([`GpuBatchLimits::max_cpu_instances`]). Logged
    /// once per batch; split such a batch.
    pub dropped: u32,
    /// Buffer pools the GPU-driven batches' records share. More than one
    /// only past a storage binding's size.
    pub pools: u32,
    /// GPU memory of the pools' buffers (records, visible lists and draw
    /// arguments), in bytes.
    pub pool_bytes: u64,
    /// Culling pages recorded for the last frame: one per page with
    /// anything to cull. Each records four compute stages.
    pub cull_dispatches: u32,
    /// What the last frame culled: one job per batch, view and distance
    /// level that could be in sight.
    pub cull_jobs: u32,
    /// Batch views not drawn last frame because of a device limit (more
    /// cells than one culling dispatch takes; logged once). 0 in a
    /// healthy scene: a view always has room for its visible list.
    pub views_skipped: u32,
    /// Buffers of visible lists the GPU-driven batches' views fill: each
    /// records one culling job table. More than one when the views' lists
    /// and stable compaction scratch (about 8 bytes an instance, per view
    /// and level, plus cell counters) outgrow one buffer.
    pub pages: u32,
}

/// Bytes the renderer uploaded to the GPU, by kind, and the buffers it
/// created, over one frame: [`RenderStats::uploads`].
///
/// `#[non_exhaustive]`: new counts can arrive in a minor release. Read the
/// fields; to make one (in a test), start from `GpuUploads::default()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GpuUploads {
    /// 3D models' per-frame records (transforms and colors), for the
    /// camera, target cameras and probe views.
    pub instances: u64,
    /// 2D sprites' records.
    pub sprites: u64,
    /// Instance batches (`Ctx::set_instance_batch`) and their culling data.
    pub static_batches: u64,
    /// Small per-frame uniforms: cameras, post-processing and effect settings.
    pub uniforms: u64,
    /// Lights and decals.
    pub lights: u64,
    /// Material parameters.
    pub materials: u64,
    /// Skinned models: joint matrices and weights.
    pub skins: u64,
    /// Mesh vertices and indices, and GPU buffers the game made.
    pub meshes: u64,
    /// Texture pixels.
    pub textures: u64,
    /// Everything else: particles, 3D text, occlusion grids.
    pub other: u64,
    /// Buffers created (a buffer outgrown is replaced by a new one).
    pub buffers_created: u32,
    /// Buffers and textures replaced by bigger ones because they were
    /// outgrown (instances, sprites, particles, skinning, light grids and
    /// the like). The new buffers are also in `buffers_created`; the
    /// textures are not. They grow to the next power of two, so a scene
    /// that keeps growing reallocates a logarithmic number of times, and a
    /// steady one none.
    pub reallocations: u32,
    /// The bytes of the buffers created.
    pub buffer_bytes_created: u64,
}

impl GpuUploads {
    pub(crate) const ZERO: Self = Self {
        instances: 0,
        sprites: 0,
        static_batches: 0,
        uniforms: 0,
        lights: 0,
        materials: 0,
        skins: 0,
        meshes: 0,
        textures: 0,
        other: 0,
        buffers_created: 0,
        reallocations: 0,
        buffer_bytes_created: 0,
    };

    /// The counts as JSON, for benchmark reports and the control endpoint.
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "bytes": self.bytes(),
            "instances": self.instances,
            "sprites": self.sprites,
            "static_batches": self.static_batches,
            "uniforms": self.uniforms,
            "lights": self.lights,
            "materials": self.materials,
            "skins": self.skins,
            "meshes": self.meshes,
            "textures": self.textures,
            "other": self.other,
            "buffers_created": self.buffers_created,
            "reallocations": self.reallocations,
            "buffer_bytes_created": self.buffer_bytes_created,
        })
    }

    /// Every byte uploaded, all kinds together.
    pub fn bytes(&self) -> u64 {
        self.instances
            + self.sprites
            + self.static_batches
            + self.uniforms
            + self.lights
            + self.materials
            + self.skins
            + self.meshes
            + self.textures
            + self.other
    }
}

/// Renderer facts behind the render-pass inspector (`perf.get`'s
/// `render_inspector`) that [`RenderStats`] doesn't carry. Read once per
/// drawn frame; a plain copy, so it costs nothing when nobody asks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct RenderDetail {
    /// The device has timestamp queries, so GPU times can be measured.
    pub gpu_timestamps: bool,
    /// Frames whose GPU timestamps have come back so far.
    pub gpu_frames_timed: u64,
    /// CPU time preparing the 3D frame (collecting models and uploading
    /// their data) in ms; includes `RenderStats::collect_ms`.
    pub prepare_ms: f32,
    pub state_changes: Option<[u32; 5]>,
    /// The part of `state_changes` the main view's see-through list
    /// recorded (models, batches, crowds, particles, ribbons, lines and
    /// 3D text, drawn far to near together).
    pub see_through_changes: Option<[u32; 5]>,
    /// The newest frame whose GPU timestamps came back: its own GPU ms and
    /// how many drawn frames ago it was drawn (see
    /// `GpuTimer::latest_frame`). `None` without timestamps or before the
    /// first came back.
    pub gpu_latest: Option<(f32, u64)>,
    /// Why the latest frame has no usable GPU time, if it has none.
    pub gpu_untimed: Option<report::GpuUntimed>,
    /// Shadow maps the frame drew: sun cascades and point and spot light
    /// views whose maps couldn't be kept from an earlier frame. A still
    /// scene draws none.
    pub shadow_views_drawn: u32,
    /// Render pipelines made since the frame before, of every kind the
    /// pipeline cache counts: variant sets built (inside a frame, by
    /// warming, or for a new shader) and the game's shaders compiled
    /// (material shaders, screen effects, compute passes). Zero during play
    /// once everything is warmed up.
    pub pipelines_created: usize,
    /// CPU milliseconds spent making them.
    pub pipeline_ms: f32,
}

/// What happened when we tried to draw a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameStatus {
    Presented,
    /// The window is hidden or minimized; try again later.
    Occluded,
    /// Transient problem (timeout, outdated surface); just try the next frame.
    Skipped,
    /// The window couldn't take the frame, so it was drawn offscreen
    /// instead (benchmark runs, which must measure every frame).
    Offscreen,
}

impl FrameStatus {
    /// Whether the renderer drew the frame (to the window or offscreen):
    /// what the render inspector's history keeps.
    pub(crate) fn drew(self) -> bool {
        matches!(self, Self::Presented | Self::Offscreen)
    }
}

/// A captured frame: RGBA8 sRGB pixels, row by row from the top.
pub(crate) struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What `cargo test render_test` finds without the `gpu-tests` feature, so
/// that a run without the GPU tests says why.
#[cfg(all(test, not(feature = "gpu-tests")))]
mod render_test {
    #[test]
    #[ignore = "the GPU tests are not in this build: add `--features gpu-tests`"]
    fn gpu_tests_need_their_feature() {}
}

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod animation_pointer_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod area_lights_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod atlas_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod auto_exposure_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod baked_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod bloom_halo_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod buffer_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod compressed_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod compressed_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod compute_fragment_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod contact_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod coverage_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crash_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crowd_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crowd_look_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crowd_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod debug_lines_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod draw_order_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod drawn_position_render_test;
#[cfg(all(test, windows, feature = "window", feature = "gpu-tests"))]
mod dx12_shaders_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod effect_shadow_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod far_terrain_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod first_frame_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod fog_limit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod frame_alloc_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod frame_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gi_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gpu_loss_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gpu_memory_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod handle_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod icon_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod in_front_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod large_terrain_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod legions_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod light_shadow_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lights2d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lights_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lod_motion_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lod_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod material_inputs_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_shader_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_shader_proto;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_shader_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mip_refresh_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod model_material_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod model_textures_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod occlusion_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod oit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod packaged_normals_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod particle_kinds_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod pass_timing_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod planet_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod precipitation_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod readback_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod regression_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod regression_sequence_render_test;
#[cfg(all(test, feature = "window", feature = "3d"))]
mod regression_stage;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod removed_pass_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod render_target_frame_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod reverse_z_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod stereo_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod target_camera_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod translucency_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod vertex_color_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "video"))]
mod video_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod view_model_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod views2d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod views_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_features_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_views_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod far_cells_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gltf_extensions_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gltf_sharing_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod hdr_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod hud_root_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_cells_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_cells_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_custom_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_emissive_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_moves_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_paths_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_paths_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod known_content_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod material_layers_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_levels_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mirrored_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod model_fade_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod normal_map_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod path_levels_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod pipelines_ahead_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod prompt_row_render_test;
#[cfg(all(test, feature = "window", feature = "3d"))]
pub(crate) mod render_test_support;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod rich_text_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod scene_levels_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod see_through_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shadow_cache_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shadow_filter_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shafts_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod single_sample_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod skeleton2d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod skin_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod sprite_material_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod srgb_output_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ssr_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod static_batch_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod static_batch_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod sun_penumbra_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod target_effect_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod text3d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "text-shaping"))]
mod text_shaping_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod tile_seams_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod touch_controls_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod transparency_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod transparency_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_animation_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_data_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_group_fade_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_widgets_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_windows_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod upload_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod upload_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod upscale_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod variant_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod water_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod write_batch_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod aa_edge_grading_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ao_aa_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod taa_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod environment_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod sky_kit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod terrain_example_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod water_kit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod water_look_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod decal_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shader_namespace_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shader_noise_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod terrain_height_render_test;

#[cfg(all(feature = "window", feature = "3d"))]
mod environment;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod material_inputs_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod quality_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod render_options_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod residency_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod asset_lifetime_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod asset_group_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod long_run_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_arena_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_update_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ray_query_prototype_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ray_tracing_probe_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod texture_resize_render_test;

#[cfg(feature = "3d")]
pub use crate::three::Upscaler;
#[cfg(all(feature = "3d", feature = "window", not(target_arch = "wasm32")))]
pub use crate::three::bake_lighting_gpu;
// Layers over a material's surface (glTF's material extensions).
#[cfg(feature = "3d")]
pub use crate::three::{
    AmbientOcclusion, AntiAliasing, AutoExposure, AutoExposureResponse, BatchCulling, Blend, Compute, ComputePass,
    Crowd, CrowdAnimation, CrowdClip, CrowdInstance, CrowdLevel, CrowdOptions, DepthOfField, EnvironmentMap,
    FarCellBuilder, GlobalIllumination, GpuBuffer, GraphicsQuality, Icon, IconPart, InFront, InstanceBatch,
    InstanceBatchOptions, InstanceLevel, InstancePath, LightShaftMode, Lighting, LodFadeTime, LodGroup, LodHysteresis,
    LodLevel, LodPick, LodRenderer, LodSettings, LodShadow, MAX_CROWD_INSTANCES, MAX_CROWD_LEVELS, MAX_INSTANCE_PATHS,
    Material, MaterialDesc, MaterialInputs, Mesh, MeshCost, MeshData, MeshLevel, MeshLevels, Model, ModelCamera,
    ModelEmissive, ModelFade, ModelLight, ModelLightKind, ModelMaterial, ModelMaterials, ModelPart, ModelProjection,
    PathMotion, PostVolume, Readback, ReceivesDecals, RenderPasses, RenderTarget, SceneSettings, Shader, ShadowFilter,
    ShadowMesh, ShadowOnly, Sky, SkyShader, SplitToning, Stencil, StencilCompare, StencilFace, StencilOp, StreamedLod,
    SweepFrame, SweepOptions, TargetCamera, TargetEffect, TextureMap, TextureTransform, TextureTransformOverrides,
    Tonemap,
};
#[cfg(feature = "3d")]
pub use crate::three::{
    BakeModel, BakeStats, BakeTexture, BakedLighting, GltfBake, LightBakeScene, LightBakeSettings, LightmapRect,
    Lightmapped, MAX_LIGHTMAP_PAGES, Unbaked, WorldBake, bake_lighting,
};
#[cfg(feature = "3d")]
pub use crate::three::{CloudQuality, Clouds, DayNight, KitSun, Moon, SkyKit};
/// Unstable extraction benchmark driver for `ponko_bench` (feature `bench-internals`).
#[doc(hidden)]
#[cfg(all(feature = "3d", any(test, feature = "bench-internals")))]
pub use crate::three::{ExtractionBench, ExtractionSample};
#[cfg(feature = "3d")]
pub use crate::three::{InstanceCell, InstanceCellData};
#[cfg(feature = "3d")]
pub use crate::three::{
    MAX_PRECIPITATION_COUNT, Precipitation, PrecipitationCover, PrecipitationKind, PrecipitationMap, Weather,
};
#[cfg(feature = "3d")]
pub use crate::three::{MaterialLayers, Transmission};
#[cfg(all(feature = "mesh-simplify", not(target_arch = "wasm32")))]
pub use crate::three::{SimplifiedMesh, SimplifyOptions};

/// Shared additive JSON shape for the inspector and frame benchmarks.
pub(crate) fn state_changes_json(changes: Option<[u32; 5]>) -> serde_json::Value {
    changes.map_or(
        serde_json::Value::Null,
        |[pipelines, bind_groups, vertex_buffers, index_buffers, draws]| {
            serde_json::json!({
                "pipelines": pipelines, "bind_groups": bind_groups,
                "vertex_buffers": vertex_buffers, "index_buffers": index_buffers, "draws": draws,
            })
        },
    )
}
