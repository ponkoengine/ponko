//! The 3D passes: instanced meshes with a depth buffer and 4x multisampling,
//! drawn before sprites. Made the first time a game creates a mesh or
//! material.
//!
//! The frame, in order:
//! 0. **sky texture**: with an atmosphere, the sky in every direction;
//! 1. **shadows**: one pass per cascade of the sun's shadow map;
//! 2. **depth prepass**: the nearest depth of every pixel, so the next pass
//!    lights each pixel once, and later passes can read the depth; GTAO and
//!    screen-space reflections (see `screen.rs`, `ssr.rs`) trace it here;
//! 3. **opaque**: lit models into an HDR (16-bit float) target, keeping only
//!    the fragments the prepass found nearest, then the sky behind them and
//!    the transparent models over them;
//! 4. **bloom**: bright light is blurred through a chain of ever smaller
//!    images and back up (skipped when bloom is off);
//! 5. **post**: exposure, bloom, color grading and tone mapping, onto the
//!    screen.
//!
//! With temporal antialiasing, the camera also jitters by a sub-pixel amount
//! each frame, the lit frame goes into its own image, models that moved
//! since the last frame are drawn again for their motion vectors (after the
//! depth prepass, shared with temporal AO), and the post pass starts by resolving the frame with the
//! history into the HDR target (see `taa.rs`).
//!
//! Sprites and UI are drawn on top afterwards, without tone mapping.
//!
//! # Who owns what
//!
//! [`Renderer3D`] is the frame's coordinator: it holds the subsystems
//! below, hands each what it needs (never itself), and decides the order.
//! Each subsystem owns its pipelines, GPU objects and state, in its own
//! file; the fields are private to it unless another one reads them.
//!
//! | Responsibility | Owner | File | Lives |
//! |---|---|---|---|
//! | Meshes, materials, texture arrays, GPU buffers | `Resources` | `resources.rs` | until the game frees them |
//! | Material shaders: composing, variants, pipelines, warming | `Shaders`, `PipelineCache` | `shaders.rs`, `variants.rs`, `pipeline_cache.rs` | until the shader is freed or replaced |
//! | The GPU's answers about game shaders | `PendingCheck` | `shader_checks.rs` | until answered |
//! | The game's render targets, target cameras' images, compute state | `RenderTargets` | `targets.rs` | until freed |
//! | The scene's images (depth, HDR, resolves) and frame bind groups | `Targets`, `FrameSources` | `targets.rs` | until the size or the passes change |
//! | The sun's shadow map, the lights' atlas, what each view keeps | `ShadowMaps`, `ShadowCache` | `shadows.rs`, `shadow_cache.rs` | the map: until resized; the cache: frame to frame |
//! | Static and instanced batches, GPU culling | `StaticBatch`, `Batching`, `Culling` | `instances.rs` | until the batch is freed |
//! | Pass preparation: the frame's steps, in order | `Renderer3D::prepare` | `prepare.rs`, `frame.rs` | one frame |
//! | This frame's draw lists | `FrameLists` | `lists.rs`, `draw_order.rs` | one frame (cleared, capacity kept) |
//! | The frame's description: each pass's steps, the resources they use, their formats, and the order | `FRAME_PASSES` | `passes.rs` | constant |
//! | Holding a drawn frame to that description, in debug builds | `FrameChecks` | `frame_checks.rs` | one frame |
//! | Pass encoding: the frame's parts, recorded in parallel | `Renderer3D::draw` | `record.rs` | one frame |
//! | Temporal history: the jitter index, last frame's matrices, cuts | `History` | `history.rs` | frame to frame, until a reset |
//! | Game effects: screen and target effects | `Effects` | `effects.rs` | pipelines: until freed; lists: one frame |
//! | The game's passes as declared reads and writes, checked for hazards | `CustomPasses` | `custom_passes.rs` | one frame (warnings: for good) |
//! | The post chain: bloom, tone mapping, antialiasing, scaling | `PostChain`, `PostTargets` | `post.rs` | pipelines: for good; images: with the scene's |
//! | Screen-space passes (temporal antialiasing, ambient occlusion, reflections) and which run this frame | `ScreenSpace` over `Taa`, `Ao`, `Ssr` | `screen_space.rs`, `../taa.rs`, `../screen.rs`, `../ssr.rs` | pipelines: made when first used; flags: one frame |
//! | Global illumination's probes, the sky, particles, skinning, occlusion culling | the renderer's own fields, each a type of its own | `../gi.rs`, `../environment.rs`, `../particles.rs`, `skinning.rs`, `../occlusion.rs` | made when first used |
//!
//! A frame crosses them in two calls. `prepare` (`&mut self`) uploads and
//! decides everything: after it nothing changes. `draw` (`&self`) only
//! records, so the frame's parts are encoded on several threads. What must
//! outlive the frame is in `History` and the passes' own histories, and is
//! dropped together when the frame's history is no longer valid
//! (`History::decide`).
//!
//! Adding a post effect touches `post.rs` and its declaration in
//! `passes.rs` alone (plus `frame_checks.rs` when it brings an image of
//! its own); its module documentation walks through one. The screen-space
//! passes are not that separate yet:
//! `ScreenSpace` holds their state, but `prepare` decides its flags and
//! `targets.rs` makes their images, so a new one of those still touches
//! pass preparation, the targets and `passes.rs`.

use crate::render::shader_code::ShaderDevice as _;
mod compute_fragment;
mod crowds;
mod custom_passes;
mod depth_copy;
#[doc(hidden)]
pub mod draw_order;
#[doc(hidden)]
pub mod effects;
#[doc(hidden)]
pub mod frame;
#[doc(hidden)]
pub mod frame_checks;
#[doc(hidden)]
pub mod history;
#[doc(hidden)]
pub mod instances;
#[doc(hidden)]
pub mod lists;
#[doc(hidden)]
pub mod material_input_rules;
mod material_inputs;
mod mesh_arena;
#[doc(hidden)]
pub mod outline;
#[doc(hidden)]
pub mod passes;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use frame_checks::{depth_after_opaque, last_features};
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use passes::Features as FrameFeatures;
#[doc(hidden)]
pub use passes::mark as mark_step;
#[cfg(test)]
mod cook_shader_parts_test;
mod origin_shift;
#[doc(hidden)]
pub mod pipeline_cache;
#[doc(hidden)]
pub mod post;
mod prepare;
mod reactive;
#[doc(hidden)]
pub mod record;
#[doc(hidden)]
pub mod resources;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod shader_namespace_test;
#[cfg(test)]
mod shader_parts_test;
/// The bytes of one mesh corner on the GPU, for cost reports.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub const VERTEX_SIZE: usize = size_of::<resources::Vertex>();
#[doc(hidden)]
pub mod screen_space;
#[doc(hidden)]
pub mod shader_checks;
#[doc(hidden)]
pub mod shaders;
#[doc(hidden)]
pub mod shadow_cache;
#[doc(hidden)]
pub mod shadows;
mod shafts;
#[doc(hidden)]
pub mod sky_shaders;
mod terrain_height;
#[doc(hidden)]
pub use sky_shaders::{SKY_VARIANT, compose_sky};
#[doc(hidden)]
pub mod stencil;
mod target_mips;
#[doc(hidden)]
pub mod targets;
#[doc(hidden)]
pub mod variants;
#[doc(hidden)]
pub mod vertex_motion;
mod view_model;
mod views;
use super::capabilities::GpuLimits;
use crate::render::gpu3d::material_input_rules::MaterialInputMode;
use crate::render::traffic::{self, Counted, MAX_WRITES, MIRRORED, Mirror, NewBuffer, Synced, Upload};
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use draw_order::SeeThrough;
#[doc(hidden)]
pub use draw_order::StateChanges;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use draw_order::place_particles;
use effects::{EffectPass, Effects};
use frame::*;
use history::History;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use history::HistoryReset;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub use instances::{BatchPath, Route};
use instances::{Batching, Culling, StaticBatch};
use lists::FrameLists;
use pipeline_cache::Features;
use ponko_base::slots::{INDEX_MASK, write_slot};
use post::{PostChain, PostTargets};
use record::*;
use resources::*;
use screen_space::ScreenSpace;
#[doc(hidden)]
pub use shader_checks::LateShaderError;
use shader_checks::{Swap, end_scope, rejected};
#[doc(hidden)]
pub use shaders::*;
use shadow_cache::ShadowCache;
use shadows::ShadowMaps;
use std::ops::Range;
use std::sync::atomic::Ordering;
#[doc(hidden)]
pub use targets::*;
#[doc(hidden)]
pub use variants::{Instancing, Pass, PipelineRole, ShaderVariant, Sides};

use glam::{Mat4, Vec3};

use super::gpu_textures::TextureTable;
use super::lights::LightTextures;
use super::taa::{self, Taa};
use super::timer::GpuTimer;

use crate::render::Material;
use crate::three::gi::GI_SHADOW_SIZE;
use crate::three::motion::MovedInstance;
use crate::three::{
    FADED, GpuMaterialDesc, INSTANCE_BRIDGE, Instance3D, MAX_CASCADES, MAX_LIGHT_SHADOW_VIEWS, MAX_SHADOW_VIEWS,
    MeshData, RUN_FLAGS, linear, scaled_size_with_cap, shadow_views,
};
use crate::three::{Frame3D, MaterialOverride, Scene3D};
use crate::three::{ShaderDiagnostic, ShaderKind};

#[doc(hidden)]
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The scene depth is reverse-Z (`three::reverse_z_perspective`): the near
/// plane at 1, the far plane (and the sky) at 0, so it starts cleared to 0
/// and nearer means greater. Shadow maps keep standard depth (cleared to 1,
/// `Less`), as their samplers compare.
const SCENE_DEPTH_CLEAR: f32 = 0.0;
/// The scene depth's test for what writes it: nearer is greater.
const SCENE_DEPTH_NEARER: wgpu::CompareFunction = wgpu::CompareFunction::Greater;
/// The scene depth's test for what only reads it (the sky at the far
/// plane, particles): as near or nearer.
#[doc(hidden)]
pub const SCENE_DEPTH_NEARER_OR_EQUAL: wgpu::CompareFunction = wgpu::CompareFunction::GreaterEqual;
/// What [`SCENE_DEPTH_NEARER`] leaves out.
const SCENE_DEPTH_HIDDEN: wgpu::CompareFunction = wgpu::CompareFunction::LessEqual;
/// The usage the sun's shadow map adds in tests, so they can read it back
/// (`Renderer3D::shadow_map_bytes`); otherwise none.
const SHADOW_READBACK: wgpu::TextureUsages = if cfg!(any(test, feature = "test-support")) {
    wgpu::TextureUsages::COPY_SRC
} else {
    wgpu::TextureUsages::empty()
};
/// The lit frame before tone mapping: light brighter than white survives.
#[doc(hidden)]
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Samples per pixel: smooth edges.
/// Whether this GPU can multisample scene color, depth and velocity `samples`
/// times (nonstandard counts also require adapter-specific format features). 4 always works (WebGPU guarantees it).
#[doc(hidden)]
pub fn multisamples(adapter: &wgpu::Adapter, samples: u32) -> bool {
    [DEPTH_FORMAT, HDR_FORMAT, taa::VELOCITY_FORMAT].iter().all(|&f| {
        adapter
            .get_texture_format_features(f)
            .flags
            .sample_count_supported(samples)
    })
}

/// Whether `backend` is wgpu's OpenGL backend, which can't make the 3D
/// frame's multisampled textures: in a browser `texStorage2DMultisample` is
/// missing from WebGL2 (glow's browser binding panics on it), and on native
/// OpenGL wgpu gives a multisampled texture that is more than a render
/// attachment the `TEXTURE_2D` target, which `glTexStorage2DMultisample`
/// refuses (`GL_INVALID_ENUM`): its depth attachment is then incomplete and
/// every 3D draw into it fails, leaving the frame black. The 3D frame uses
/// one sample there.
pub(crate) fn gl_has_no_multisampled_textures(backend: wgpu::Backend) -> bool {
    backend == wgpu::Backend::Gl
}

/// The layers to make a texture with that is read through a `D2Array` view
/// (the sun's shadow cascades, the 1x1 stand-ins of arrays). wgpu's GL
/// backend (WebGL2, `gl`) makes a one-layer 2D texture an ordinary
/// `TEXTURE_2D`, which a shader's array sampler can't read: WebGL2 refuses
/// every draw that binds it ("Mismatch between texture format and sampler
/// type"), so a scene without shadows drew nothing. There such an array gets
/// a second layer that nothing reads, as `stored_layers` in `gpu.rs` does
/// for texture arrays made from data. (A sun with one shadow cascade so
/// costs a second, unused map on GL; every preset has two or more.)
pub(super) fn array_layers(backend: wgpu::Backend, layers: u32) -> u32 {
    if backend == wgpu::Backend::Gl {
        layers.max(2)
    } else {
        layers
    }
}

#[cfg(test)]
mod array_layer_tests {
    use super::array_layers;

    #[test]
    fn one_layer_arrays_get_a_second_layer_on_gl_only() {
        assert_eq!(array_layers(wgpu::Backend::Gl, 1), 2);
        assert_eq!(
            array_layers(wgpu::Backend::Gl, 4),
            4,
            "more than one layer is an array already"
        );
        assert_eq!(array_layers(wgpu::Backend::Metal, 1), 1);
        assert_eq!(array_layers(wgpu::Backend::Vulkan, 1), 1);
    }
}

#[path = "skinning.rs"]
#[doc(hidden)]
pub mod skinning;

#[doc(hidden)]
pub const SKY: &str = include_str!("sky.wgsl");
/// The sky texture: every direction around the camera.
const SKY_SIZE: (u32, u32) = (256, 128);

/// Whether `device` runs compute passes: WebGL2 has no compute shaders
/// or storage textures.
pub(super) fn can_compute(device: &wgpu::Device) -> bool {
    GpuLimits::of(device).compute()
}

use super::DEFAULT_ANISOTROPY;

/// Most bloom steps: the smallest image is 1/128 of the screen.
const BLOOM_MIPS: u32 = 7;
/// How much each bloom step keeps of the wider glow below it.
const BLOOM_SCATTER: f64 = 0.7;

/// (mesh, first instance, count): one instanced draw of a mesh.
#[doc(hidden)]
pub type Run = (u32, u32, u32);

/// What `Renderer3D::prepare` needs for a frame.
#[doc(hidden)]
pub struct Prepare3D<'a> {
    pub scene: &'a Scene3D<'a>,
    /// The lookup table's texture and its size, when there is one.
    pub lut: Option<(u32, u32)>,
    pub size: (u32, u32),
}

#[doc(hidden)]
pub struct Renderer3D {
    // ---- Made once, for the renderer's life ----
    /// Samples per pixel of the frame and target cameras (2 or 4).
    #[doc(hidden)]
    pub samples: u32,
    texture_layout: wgpu::BindGroupLayout,
    sky_module: crate::render::shader_code::ShaderCode,
    #[doc(hidden)]
    pub sky_layout: wgpu::PipelineLayout,
    /// Whether solid surfaces go through the depth prepass too. GPUs that
    /// draw in tiles (Apple's) drop hidden solid fragments themselves, so
    /// there they skip it and write their depth while lit; only cut-out
    /// ones, which those GPUs can't drop early, are laid down first.
    #[doc(hidden)]
    pub solid_prepass: bool,
    /// Whether shaders read the scene depth as a float texture (the GL
    /// backend: see [`shaders::reads_depth_as_float`]).
    #[doc(hidden)]
    pub float_depth: bool,
    /// With `float_depth`, or once a see-through material writes the
    /// stencil in a split transparent pass: the copy of the scene depth
    /// that transparent surfaces read (see `depth_copy.rs`).
    depth_copy: Option<depth_copy::DepthCopy>,
    /// The pipelines of materials with a stencil state (see `stencil.rs`).
    #[doc(hidden)]
    pub stencil: stencil::StencilPipelines,
    /// Whether this frame's transparent pass is split off (a transparent
    /// surface reads the scene) with stencil materials and no depth copy
    /// to sample: it then reads the stencil without writing it (see
    /// `settle_stencil_pass`).
    #[doc(hidden)]
    pub stencil_read_only: bool,
    /// With `float_depth` and one sample: the sampler the scene depth is
    /// read through (see [`shaders::samples_scene_depth`]).
    scene_depth_sampler: Option<wgpu::Sampler>,
    scene_layout: wgpu::BindGroupLayout,
    /// The scene bind group of passes that can't see the scene.
    no_scene: wgpu::BindGroup,
    /// `no_scene`'s colour stand-in, kept for the GPU memory report.
    no_scene_color: wgpu::TextureView,
    /// The global illumination atlas's stand-in while it's off.
    no_gi: wgpu::TextureView,
    dummy_depth: wgpu::TextureView,
    /// With a texture slot for the reflections' spread image (see
    /// `GpuLimits::reflection_spread`): its stand-in, for every scene bind
    /// group but the opaque pass's with reflections.
    no_spread: Option<wgpu::TextureView>,
    /// With a texture slot for the light shafts' image (see
    /// `GpuLimits::light_shaft_pass`): its 1x1 stand-in, for every scene
    /// bind group of a frame without the pass, which the materials take for
    /// "march the shafts here".
    no_shafts: Option<wgpu::TextureView>,
    /// The light shafts' own pass (`LightShaftMode::Half` and `Quarter`),
    /// made the first frame one is on (see `shafts.rs`).
    shaft_pass: Option<shafts::ShaftPass>,
    /// The outlines' pass, and whether this frame has any (`outline.rs`).
    outline_pass: Option<outline::OutlinePass>,
    outlines: bool,
    no_decal_view: wgpu::TextureView,
    /// The physical sky: made into `sky_view` each frame, then drawn behind
    /// everything. Only with an atmosphere.
    sky_view: wgpu::TextureView,
    sky_texture: wgpu::Texture,
    sky_lut: wgpu::RenderPipeline,
    #[doc(hidden)]
    pub sky: wgpu::RenderPipeline,
    /// The game's sky shaders (see `sky_shaders.rs`).
    #[doc(hidden)]
    pub sky_shaders: sky_shaders::SkyShaders,
    /// The compute passes' bind group and pipeline layouts; `None` where
    /// the GPU can't run compute shaders (WebGL2).
    compute_layouts: Option<(wgpu::BindGroupLayout, wgpu::PipelineLayout)>,
    /// What texture compute passes take to run as fragment passes, where
    /// the GPU has no compute shaders (see `compute_fragment.rs`).
    fragment_compute: Option<compute_fragment::FragmentCompute>,

    // ---- Resources: live until the game frees them ----
    /// Meshes, materials, texture arrays and GPU buffers (see `resources.rs`).
    input_limits: material_inputs::InputLimits,
    #[doc(hidden)]
    pub resources: Resources,
    /// Every material shader's pipelines (see `shaders.rs`).
    #[doc(hidden)]
    pub shaders: Shaders,
    /// The game's render targets, and what target cameras and compute
    /// passes made for them (see `targets.rs`).
    render_targets: RenderTargets,
    /// Compute pass pipelines, by compute id.
    #[doc(hidden)]
    pub compute_pipelines: Vec<Option<compute_fragment::PassPipeline>>,
    /// Which of them write a GPU buffer.
    buffer_computes: Vec<bool>,
    #[doc(hidden)]
    pub static_batches: Vec<Option<StaticBatch>>,
    static_shadowless: Vec<u32>,
    static_culling: Option<Culling>,
    /// The batches' path choice, draw order and per-frame scratch.
    #[doc(hidden)]
    pub batching: Batching,
    /// Crowds of skinned characters (see `crowds.rs`); nothing is made
    /// for them until a game makes one.
    crowds: crowds::Crowds,
    /// The game's shader pipelines in use before the GPU checked them (a
    /// browser's WebGPU answers later; see `shader_checks.rs`).
    #[doc(hidden)]
    pub shader_checks: Vec<shader_checks::PendingCheck>,
    /// How many times each game shader's pipelines were put in use, by
    /// kind and id: tells a late GPU rejection whether newer code runs.
    shader_versions: std::collections::HashMap<(ShaderKind, u32), u64>,
    /// Tests: treat every GPU check as one that answers later.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub defer_checks: bool,

    // ---- Subsystems: each owns its pipelines, images and frame state ----
    /// The sun's shadow map, the lights' shadow atlas and the frame
    /// uniforms their passes draw with (see `shadows.rs`).
    #[doc(hidden)]
    pub shadows: ShadowMaps,
    /// Which shadow views keep what they hold (see [`ShadowCache`]).
    #[doc(hidden)]
    pub shadow_cache: ShadowCache,
    /// Bloom, tone mapping, antialiasing and scaling (see `post.rs`).
    #[doc(hidden)]
    pub post: PostChain,
    /// The game's screen and target effects (see `effects.rs`).
    #[doc(hidden)]
    pub effects: Effects,
    /// The hazard check over the game's passes (see `custom_passes.rs`).
    custom_passes: custom_passes::CustomPasses,
    /// Temporal antialiasing, ambient occlusion and reflections: their
    /// passes and whether each runs this frame (see `screen_space.rs`).
    #[doc(hidden)]
    pub screen: ScreenSpace,
    /// Global illumination: the probes (made when first used).
    #[doc(hidden)]
    pub gi: Option<super::gi::Gi>,
    environment: super::environment::Environment,
    #[doc(hidden)]
    pub lights: LightTextures,
    /// This frame's skinned models, drawn as mesh ids past `meshes`.
    #[doc(hidden)]
    pub skinning: skinning::Skinning,
    /// The depth grid occlusion culling tests against.
    #[doc(hidden)]
    pub occlusion: super::occlusion::Occlusion,
    particles: super::particles::Particles,
    /// `ctx.debug`'s 3D lines (made the first time a frame has one).
    debug_lines: Option<Box<super::debug_lines::DebugLines>>,
    /// Tests: draw see-through debug lines this way instead of the cheaper
    /// one for the sample count (to time both in one run).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub debug_see_through: Option<super::debug_lines::SeeThrough>,
    /// Tests: light with the probes' latest light instead of the settled
    /// estimate (see `gi_update.wgsl`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub gi_unsettled: bool,

    // ---- Scene targets: replaced when the size or the passes change ----
    #[doc(hidden)]
    pub targets: Option<Targets>,
    frame_bind_group: wgpu::BindGroup,
    /// What frame bind groups are made of, for each target camera's own.
    #[doc(hidden)]
    pub frame_sources: FrameSources,
    /// The decal texture array the frame bind groups hold (`None`: the stand-in).
    decal_array: Option<u32>,
    /// The terrain height map the game made, if it did (see `terrain_height.rs`).
    terrain_height: Option<terrain_height::TerrainHeightGpu>,
    /// Baked lighting's lowest probe in the world (`GpuBaked::probe_origin`,
    /// moved with the world origin since).
    baked_probes: glam::Vec3,

    // ---- This frame: written by `prepare`, read by `draw` ----
    /// This frame's draw lists (see `lists.rs`).
    #[doc(hidden)]
    pub lists: FrameLists,
    /// Whether the sky is drawn (the atmosphere or a sky shader), not flat.
    atmosphere: bool,
    /// This frame's sky shader, if it has one the renderer made.
    sky_shader: Option<u32>,
    /// This frame's sky kit (`Sky::kit`), when it draws the sky (no sky
    /// shader of the game's and its shader built).
    kit: Option<crate::three::SkyKit>,
    /// The sky kit's passes (see `clouds.rs`): made the first frame it's on.
    clouds: Option<Box<super::clouds::Clouds>>,
    /// The rain and snow's pass (see `precipitation.rs`): made the first
    /// frame with precipitation.
    precipitation: Option<Box<super::precipitation::PrecipitationPass>>,
    /// How far the kit's clouds have drifted with the wind so far.
    cloud_drift: glam::Vec2,
    /// How far the volumetric clouds' billows have drifted: 1.3 times the
    /// wind's drift, plus every origin shift once (a shift moves the
    /// weather and the billows alike, by the shift).
    billow_drift: glam::Vec2,
    /// How many models in view the frame culled as hidden.
    pub occluded: usize,
    /// This frame has more instances than the device's largest buffer
    /// holds (reported once): it isn't drawn.
    too_many: bool,
    /// Whether order-independent passes draw their runs sorted by state
    /// (on; off draws them in mesh order, for comparing).
    #[doc(hidden)]
    pub group_draws: bool,
    /// Whether the main view's particles are drawn among the see-through
    /// models, far to near (on; off draws them after all of them, for
    /// comparing).
    #[doc(hidden)]
    pub particles_in_blend_order: bool,
    /// Whether the main view's ribbons, lines and see-through batches
    /// drawn far to near join that order too (on; off draws the batches
    /// after the models and the ribbons and lines after both, for
    /// comparing).
    #[doc(hidden)]
    pub sort_strips_and_batches: bool,
    /// Whether see-through models of one mesh are drawn together where
    /// no other model they jump over covers the same pixels (on; off
    /// draws them strictly far to near, for comparing).
    #[doc(hidden)]
    pub group_see_through: bool,
    /// Whether that grouping uses each model's oriented box on screen
    /// and lets models move past particles, ribbons and lines they don't
    /// overlap (and additive ones past each other). Off: the bounding
    /// sphere's rectangle, and every effect stops a model, as before (for
    /// comparing).
    #[doc(hidden)]
    pub tight_grouping: bool,
    /// The model passes' state changes since the last `take_state_changes`.
    state_counters: draw_order::StateCounters,
    /// The same for the particles, ribbons, lines and text of the main
    /// view (see `take_particle_changes`).
    particle_counters: draw_order::StateCounters,
    /// The main view's see-through list's, every frame (see
    /// `see_through_changes`).
    see_through_counters: draw_order::StateCounters,

    // ---- Kept from frame to frame ----
    /// What the temporal effects keep (see `history.rs`).
    #[doc(hidden)]
    pub history: History,
    /// The window views' own frame state (`views.rs`), in
    /// `SceneSettings::views` order.
    extra_views: Vec<views::ViewState>,
    /// The first-person view model's pass (`view_model.rs`); `None`
    /// without one.
    view_model: Option<view_model::ViewModelPass>,
    /// Whether a window view is being prepared or drawn: the steps the
    /// main frame does for every view (skinning, compute passes, shadow
    /// maps, target cameras, probes) are skipped.
    extra: bool,
    /// Window-wide display factor, shared by split-screen views.
    #[doc(hidden)]
    pub window_render_scale_cap: f32,
    /// The platform upscaler (`Upscaler::MetalFxSpatial`, see
    /// `metalfx.rs`): the main frame's only, made when first on.
    platform_upscale: crate::render::metalfx::PlatformUpscale,
    /// Whether it scales this frame (instead of the post chain's stretch).
    platform_upscale_on: bool,
    /// Whether the window generates frames between drawn ones (set by the
    /// window renderer before `prepare`): the frame then has motion vectors
    /// and the motion pass writes the motion and depth the generator reads.
    frame_generation: bool,
    /// The camera this frame was drawn with, as frame generation reads it,
    /// and whether its history is dropped this frame.
    generation_camera: crate::render::metalfx::CameraInput,
    generation_reset: bool,
    /// This frame's cameras (jittered, unjittered, last frame's) and planes,
    /// as the FSR frame generator reads them.
    generation_cameras: (Mat4, Mat4, Mat4, (f32, f32)),
    /// AMD FSR frame generation (`fsr_fg.rs`), where MetalFX's isn't.
    fsr_frame_gen: crate::render::fsr_fg::FsrFrameGen,
    /// The reactive mask's pipeline (`reactive.rs`), made when a temporal
    /// platform upscaler first runs.
    reactive_pass: Option<reactive::ReactivePass>,
    /// AMD FSR 3.1 (`Upscaler::Fsr`, see `fsr.rs`): made when first on.
    fsr: crate::render::fsr::Fsr,
    /// Whether FSR upscales this frame (as the platform upscaler would).
    fsr_on: bool,
    /// NVIDIA DLSS (`Upscaler::Dlss`, feature `dlss`, see `dlss.rs`): NGX
    /// started when first asked for.
    #[cfg(feature = "dlss")]
    dlss: crate::render::dlss::Dlss,
    /// Whether DLSS upscales this frame.
    dlss_on: bool,
    /// The frame's small buffer writes, gathered and uploaded by `prepare`
    /// (see `traffic::WriteBatch`); `draw` records their copies into place
    /// first (or the next `prepare` does, if the frame wasn't drawn).
    writes: std::sync::Mutex<traffic::WriteBatch>,
    /// `draw`'s list of the frame's parts, kept between frames.
    parts: std::sync::Mutex<Vec<record::Part>>,
    /// Images made since the last `draw` that a pass first writes by
    /// resolving into them: `draw` clears each once before anything else
    /// (see `clear_before_resolving`).
    unresolved: std::sync::Mutex<Vec<wgpu::TextureView>>,
    frame_buffer: wgpu::Buffer,
    /// What `frame_buffer` holds (see `sync_frame`).
    frame_mirror: Mirror,
    #[doc(hidden)]
    pub instances: wgpu::Buffer,
    /// What `instances` holds, so each frame uploads only what changed.
    instance_mirror: Mirror,
    /// Capacity of `instances`, in instances.
    capacity: usize,
    /// Models that moved: their instances (see `MovedInstance`).
    /// Written a vec4 at a time: a model that only moved (and didn't turn)
    /// changes two of its record's nine, the rest are as the last frame's.
    moved: Synced,
}

impl Renderer3D {
    pub fn new(
        device: &wgpu::Device,
        texture_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        white: u32,
        white_array: &wgpu::Texture,
        samples: u32,
        solid_prepass: bool,
    ) -> Self {
        debug_assert_eq!(passes::check_passes(&passes::FRAME_PASSES), Ok(()));
        // The window asks for one sample on OpenGL (`msaa_counts`); a
        // renderer made with more there (an offscreen one, a test's) draws
        // with one too instead of leaving its frame black.
        let samples = if gl_has_no_multisampled_textures(device.adapter_info().backend) {
            1
        } else {
            samples
        };
        // The material shaders' bindings are seen by compute passes too
        // (they read the frame and their material), where there are any.
        let compute = can_compute(device);
        let decals = supports_decals(device);
        let float_depth = shaders::reads_depth_as_float(device);
        // Where the scene depth is sampled (the GL backend, one sample).
        let scene_depth_sampler = shaders::samples_scene_depth(float_depth, samples).then(|| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("3d scene depth"),
                ..Default::default()
            })
        });
        let all_stages = if compute {
            wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE
        } else {
            wgpu::ShaderStages::VERTEX_FRAGMENT
        };
        let uniform_entry = |visibility| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let gi = supports_gi(device);
        // The opaque pass reads the reflections' spread image itself (see
        // `ssr.rs`) where there's a texture slot for it.
        let spread = shaders::supports_reflection_spread(device);
        // And the light shafts' image, where there is a slot past that and
        // the depth is read as depth (not on the GL backend).
        let shafts_slot = spread && !float_depth && shaders::supports_light_shaft_pass(device);
        // The terrain height map, where a texture slot is left for it.
        let height = GpuLimits::of(device).terrain_height();
        let frame_bindings = frame_entries(all_stages, false, decals, gi, height);
        let frame_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d frame layout"),
            entries: &frame_bindings,
        });
        let shadow_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d shadow layout"),
            entries: &frame_entries(all_stages, true, decals, gi, height),
        });
        let material_texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: all_stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let material_array = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: all_stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let material_entries = [
            uniform_entry(all_stages),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: all_stages,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            material_texture(2),
            material_texture(3),
            material_texture(4),
            material_texture(5),
            material_texture(6),
            material_texture(7),
            material_array(8),
            material_array(9),
            material_array(10),
        ];
        let material_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d material layout"),
            entries: &material_entries,
        });
        let scene_entries = [
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: all_stages,
                ty: wgpu::BindingType::Texture {
                    // Filtered for the screen-space reflections (see `ssr.rs`).
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: all_stages,
                ty: wgpu::BindingType::Texture {
                    sample_type: shaders::scene_depth_sample_type(float_depth),
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: samples > 1,
                },
                count: None,
            },
        ]
        .into_iter()
        .chain(scene_depth_sampler.as_ref().map(|_| wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: all_stages,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
            count: None,
        }))
        .chain(spread.then_some(wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: all_stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }))
        .chain(shafts_slot.then_some(wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: all_stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }))
        .collect::<Vec<_>>();
        let scene_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d scene layout"),
            entries: &scene_entries,
        });
        let storage_layout = |read_only| {
            device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("GPU buffer layout"),
                entries: &(0..if read_only { 2 } else { 1 })
                    .map(|binding| wgpu::BindGroupLayoutEntry {
                        binding,
                        visibility: if read_only {
                            wgpu::ShaderStages::VERTEX_FRAGMENT
                        } else {
                            wgpu::ShaderStages::COMPUTE
                        },
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    })
                    .collect::<Vec<_>>(),
            })
        };
        let storage_supported = GpuLimits::of(device).storage_buffers();
        let storage_read = storage_supported.then(|| storage_layout(true));
        let storage_dummy = storage_read.as_ref().map(|layout| {
            let buffer = device.new_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &(0..2)
                    .map(|binding| wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    })
                    .collect::<Vec<_>>(),
            })
        });
        let pipeline_layout = |label, frame: &wgpu::BindGroupLayout, material: &wgpu::BindGroupLayout| {
            let mut groups = vec![Some(frame), Some(material), Some(&scene_layout)];
            groups.extend(storage_read.as_ref().map(Some));
            device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &groups,
                immediate_size: 0,
            })
        };
        let layout = pipeline_layout("3d pipeline layout", &frame_layout, &material_layout);
        let shadow_pipeline_layout = pipeline_layout("3d shadow pipeline layout", &shadow_layout, &material_layout);
        // Bindings visible to the fragment stage: five frame images,
        // nine material images and two scene images before optional effects.
        let sampled = frame_bindings
            .iter()
            .chain(&material_entries)
            .chain(&scene_entries)
            .filter(|entry| {
                entry.visibility.contains(wgpu::ShaderStages::FRAGMENT)
                    && matches!(entry.ty, wgpu::BindingType::Texture { .. })
            })
            .count() as u32;
        let input_limits = material_inputs::InputLimits::new(&device.limits(), sampled, storage_supported);
        // A mode's material entries: the usual ones, then its uniforms and
        // extra images.
        let entries_for = |base: &[wgpu::BindGroupLayoutEntry], mode: MaterialInputMode| {
            let mut entries = base.to_vec();
            if mode != MaterialInputMode::Legacy {
                entries.extend([11, 12].map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    ..uniform_entry(wgpu::ShaderStages::VERTEX_FRAGMENT)
                }));
            }
            if mode == MaterialInputMode::Textures {
                entries.extend(
                    [material_texture(13), material_texture(14), material_array(15)].map(|entry| {
                        wgpu::BindGroupLayoutEntry {
                            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                            ..entry
                        }
                    }),
                );
            }
            entries
        };
        let input_layouts = [MaterialInputMode::Uniforms, MaterialInputMode::Textures].map(|mode| {
            if input_limits.error(mode).is_some() {
                return None;
            }
            let material = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("3d custom material layout"),
                entries: &entries_for(&material_entries, mode),
            });
            Some(material_inputs::InputLayouts {
                main: pipeline_layout("3d custom material", &frame_layout, &material),
                shadow: pipeline_layout("3d custom material shadow", &shadow_layout, &material),
                material,
            })
        });
        // Without the terrain height map's frame slot, the materials that
        // read it have it in `custom_array0`'s slot (binding 8; see
        // `shaders::height_in_material`): as many textures as their usual
        // layouts, so made for each mode that fits.
        let height_layouts = [
            MaterialInputMode::Legacy,
            MaterialInputMode::Uniforms,
            MaterialInputMode::Textures,
        ]
        .map(|mode| {
            if height || input_limits.error(mode).is_some() {
                return None;
            }
            let base = material_entries.map(|entry| {
                if entry.binding == terrain_height::MATERIAL_SLOT {
                    terrain_height::material_slot_entry()
                } else {
                    entry
                }
            });
            let material = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("3d terrain height material layout"),
                entries: &entries_for(&base, mode),
            });
            Some(material_inputs::InputLayouts {
                main: pipeline_layout("3d terrain height material", &frame_layout, &material),
                shadow: pipeline_layout("3d terrain height material shadow", &shadow_layout, &material),
                material,
            })
        });
        let input_material_layouts = input_layouts
            .each_ref()
            .map(|layout| layout.as_ref().map(|l| l.material.clone()));
        // Passes that can't see the scene bind a 1x1 stand-in (black, far),
        // and so does any but the opaque pass for the reflections' spread.
        let no_shafts = shafts_slot.then(|| shafts::stand_in(device));
        let (no_scene, no_scene_color, dummy_depth, no_spread) = {
            let tiny = |label, format, samples, usage| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            let color = tiny("3d no scene color", HDR_FORMAT, 1, wgpu::TextureUsages::TEXTURE_BINDING);
            let depth = tiny(
                "3d no scene depth",
                DEPTH_FORMAT,
                samples,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            );
            let no_spread = spread.then(|| {
                tiny(
                    "3d no reflection spread",
                    crate::render::ssr::SPREAD_FORMAT,
                    1,
                    wgpu::TextureUsages::TEXTURE_BINDING,
                )
            });
            (
                scene_bind_group(
                    device,
                    &scene_layout,
                    &color,
                    &depth,
                    scene_depth_sampler.as_ref(),
                    no_spread.as_ref(),
                    no_shafts.as_ref(),
                ),
                color,
                depth,
                no_spread,
            )
        };
        let material_sampler = resources::material_sampler(device, DEFAULT_ANISOTROPY);
        let mut shaders = Shaders::new(
            device,
            layout,
            shadow_pipeline_layout,
            Features {
                decals,
                gi,
                storage: storage_supported,
                spread,
                shafts: shafts_slot,
                height,
                // Until a frame says otherwise: the default filter and
                // shaft mode (see `Shaders::set_parts`).
                tents: false,
                shaft_read: false,
            },
            samples,
            float_depth,
        );
        shaders.input_layouts = input_layouts;
        let height_material_layouts = (!height).then(|| {
            height_layouts
                .each_ref()
                .map(|layout| layout.as_ref().map(|l| l.material.clone()))
        });
        shaders.height_layouts = height_layouts;
        let post = PostChain::new(device, texture_layout, format, white);
        let particles = super::particles::Particles::new(
            device,
            texture_layout,
            &super::particles::SceneDepth {
                layout: &scene_layout,
                adapt: &|source| shaders::for_samples(source, samples, float_depth).into_owned(),
            },
            samples,
            DEPTH_FORMAT,
        );
        let frame_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("3d frame"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | MIRRORED,
            mapped_at_creation: false,
        });
        let shadow_map = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d shadow map"),
            // A stand-in until a frame casts shadows (see `set_shadow_map`).
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: array_layers(device.adapter_info().backend, 1),
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | SHADOW_READBACK,
            view_formats: &[],
        });
        let shadow_view = shadow_map.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let shadow_layers = (0..1)
            .map(|layer| {
                shadow_map.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("3d shadow cascade"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let align = device.limits().min_uniform_buffer_offset_alignment as u64;
        let shadow_stride = (size_of::<FrameUniform>() as u64).div_ceil(align) * align;
        let shadow_frames = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("3d shadow frames"),
            // And one for global illumination's shadow map (see `gi.rs`).
            size: shadow_stride * (MAX_SHADOW_VIEWS as u64 + 1),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | MIRRORED,
            mapped_at_creation: false,
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("3d shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let sky_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d sky"),
            size: wgpu::Extent3d {
                width: SKY_SIZE.0,
                height: SKY_SIZE.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let sky_view = sky_texture.create_view(&Default::default());
        let environment = super::environment::Environment::new(device, &sky_view);
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("3d sky"),
            // Packed regions bound their own filter footprints; the sky wraps
            // longitude explicitly inside its region (sample_sky).
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sky_module = crate::render::shader_code::ShaderCode::new(
            device,
            Some("3d sky"),
            for_samples(&format!("{MESH_PRELUDE}\n{SKY}"), samples, float_depth).into_owned(),
        );
        let sky_pipeline = |label, layout: &wgpu::PipelineLayout, entry_point, samples, depth| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &sky_module,
                    entry_point: Some("vs_far"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth,
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &sky_module,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    targets: &[Some(HDR_FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sky_lut_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d sky texture"),
            bind_group_layouts: &[Some(&shadow_layout)],
            immediate_size: 0,
        });
        let sky_lut = sky_pipeline("3d sky texture", &sky_lut_layout, "fs_lut", 1, None);
        // Behind everything: only where the depth is still the far plane.
        let sky_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d sky"),
            bind_group_layouts: &[Some(&frame_layout)],
            immediate_size: 0,
        });
        let sky = sky_pipeline(
            "3d sky",
            &sky_layout,
            "fs_sky",
            samples,
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(SCENE_DEPTH_NEARER_OR_EQUAL),
                stencil: Default::default(),
                bias: Default::default(),
            }),
        );
        let stand_in = |label, format, layers| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: if layers == wgpu::TextureViewDimension::D2Array {
                            array_layers(device.adapter_info().backend, 1)
                        } else {
                            1
                        },
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(layers),
                    ..Default::default()
                })
        };
        let no_light_shadow = stand_in("3d no light shadows", DEPTH_FORMAT, wgpu::TextureViewDimension::D2);
        let no_decal_view = stand_in(
            "3d no decal images",
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureViewDimension::D2Array,
        );
        let no_gi = stand_in("3d no gi", HDR_FORMAT, wgpu::TextureViewDimension::D2);
        let frame_sources = FrameSources {
            gi,
            gi_view: no_gi.clone(),
            // Never read until the game makes a map: the probes' stand-in
            // (zeros, which `ponko_terrain_height` treats as no map), so a game
            // that never asks allocates nothing for it.
            height,
            height_view: no_gi.clone(),
            layout: frame_layout,
            shadow_view,
            light_shadow_view: no_light_shadow.clone(),
            shadow_sampler,
            sky_view: environment.atlas.create_view(&Default::default()),
            sky_sampler,
            decals,
            // Never sampled: without images every decal reads as flat color.
            decal_view: no_decal_view.clone(),
            decal_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("3d decals"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
        };
        let lights = LightTextures::new(device);
        let frame_bind_group = frame_sources.bind_group(device, &frame_buffer, &lights);
        // A compute pass reads its render target and writes a scratch copy.
        let compute_layouts = compute.then(|| {
            let compute_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("3d compute layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: HDR_FORMAT,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                ],
            });
            let compute_pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("3d compute pipeline layout"),
                bind_group_layouts: &[
                    Some(&frame_sources.layout),
                    Some(&material_layout),
                    Some(&scene_layout),
                    Some(&compute_layout),
                ],
                immediate_size: 0,
            });
            (compute_layout, compute_pipeline_layout)
        });
        let fragment_compute = (!compute).then(|| {
            compute_fragment::FragmentCompute::new(device, &frame_bindings, &material_layout, &scene_layout, |layout| {
                frame_sources.texel_bind_group(device, layout, &frame_buffer, &lights)
            })
        });
        let storage_write = storage_supported.then(|| {
            let binding = storage_layout(false);
            let pipeline = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("GPU buffer compute"),
                bind_group_layouts: &[
                    Some(&frame_sources.layout),
                    Some(&material_layout),
                    Some(&scene_layout),
                    Some(&binding),
                ],
                immediate_size: 0,
            });
            (binding, pipeline)
        });
        let no_shadow = stand_in("3d no shadow", DEPTH_FORMAT, wgpu::TextureViewDimension::D2Array);
        let no_sky = stand_in("3d no sky", HDR_FORMAT, wgpu::TextureViewDimension::D2);
        let no_sky_sampler = device.create_sampler(&Default::default());
        let no_shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_stand_ins = shadows::ShadowStandIns {
            layout: shadow_layout.clone(),
            frames: shadow_frames.clone(),
            no_shadow,
            no_shadow_sampler,
            no_sky,
            no_sky_sampler,
            lights: LightTextures::new(device),
            no_light_shadow: no_light_shadow.clone(),
            no_gi: gi.then(|| no_gi.clone()),
            decals: decals.then(|| (frame_sources.decal_view.clone(), frame_sources.decal_sampler.clone())),
            height: height.then(|| no_gi.clone()),
        };
        let shadow_bind_group = shadow_stand_ins.bind_group(device, None);
        let capacity = 1024;
        Self {
            texture_layout: texture_layout.clone(),
            sky_module,
            sky_layout,
            samples,
            solid_prepass,
            float_depth,
            depth_copy: float_depth.then(|| depth_copy::DepthCopy::new(device, samples)),
            stencil: Default::default(),
            stencil_read_only: false,
            scene_depth_sampler,
            input_limits,
            resources: Resources {
                meshes: Vec::new(),
                mesh_arena: Default::default(),
                materials: Vec::new(),
                refractors: 0,
                in_front: 0,
                glossy: None,
                noted: Vec::new(),
                buffered_meshes: false,
                material_ids: Default::default(),
                material_layout,
                input_material_layouts,
                height: height_material_layouts.map(|layouts| resources::HeightMaterials {
                    layouts,
                    view: no_gi.clone(),
                    on: false,
                }),
                globals_buffer: None,
                global_values: [[0.0; 4]; 16],
                globals_dirty: false,
                material_sampler,
                anisotropy: DEFAULT_ANISOTROPY,
                // The window's renderer turns these off where the device has
                // no view formats (`Renderer::make_three`); in tests, the
                // suites' own renderers follow the device the same way, so a
                // fixture can't ask OpenGL for views it doesn't have.
                linear_views: cfg!(not(any(test, feature = "test-support"))) || linear_views_in_test(device),
                white,
                arrays: Vec::new(),
                white_array: array_view(white_array),
                lightmap: None,
                storage_read,
                storage_write,
                storage_buffers: Vec::new(),
                freed_material: None,
                storage_dummy,
                past_copy: None,
            },
            shaders,
            scene_layout,
            no_scene,
            no_scene_color,
            history: History::default(),
            extra_views: Vec::new(),
            view_model: None,
            extra: false,
            window_render_scale_cap: 1.0,
            platform_upscale: Default::default(),
            reactive_pass: None,
            fsr: Default::default(),
            fsr_on: false,
            #[cfg(feature = "dlss")]
            dlss: Default::default(),
            dlss_on: false,
            platform_upscale_on: false,
            frame_generation: false,
            generation_camera: Default::default(),
            generation_reset: true,
            generation_cameras: (Mat4::IDENTITY, Mat4::IDENTITY, Mat4::IDENTITY, (0.1, 1000.0)),
            fsr_frame_gen: Default::default(),
            writes: Default::default(),
            parts: Default::default(),
            unresolved: Default::default(),
            post,
            effects: Effects::default(),
            custom_passes: Default::default(),
            screen: ScreenSpace::new(can_compute(device)),
            lists: FrameLists::default(),
            moved: Synced::new(
                device,
                "3d moved instances",
                wgpu::BufferUsages::VERTEX,
                16 * size_of::<MovedInstance>(),
                Upload::Instances,
                (16, 0, MAX_WRITES),
            ),
            gi: None,
            no_gi,
            dummy_depth,
            no_spread,
            no_shafts,
            shaft_pass: None,
            outline_pass: None,
            outlines: false,
            frame_buffer,
            sky_view,
            sky_texture,
            environment,
            sky_lut,
            sky,
            sky_shaders: sky_shaders::SkyShaders::new(sky_lut_layout),
            atmosphere: false,
            sky_shader: None,
            kit: None,
            clouds: None,
            precipitation: None,
            cloud_drift: glam::Vec2::ZERO,
            billow_drift: glam::Vec2::ZERO,
            frame_bind_group,
            lights,
            frame_sources,
            decal_array: None,
            terrain_height: None,
            baked_probes: glam::Vec3::ZERO,
            no_decal_view,
            render_targets: RenderTargets::default(),
            compute_pipelines: Vec::new(),
            static_batches: Vec::new(),
            static_shadowless: Vec::new(),
            static_culling: None,
            batching: Batching::default(),
            crowds: crowds::Crowds::new(shadow_layout.clone()),
            buffer_computes: Vec::new(),
            compute_layouts,
            fragment_compute,
            skinning: skinning::Skinning::new(device, GpuLimits::of(device).gpu_skinning()),
            particles,
            debug_lines: None,
            #[cfg(any(test, feature = "test-support"))]
            debug_see_through: None,
            #[cfg(any(test, feature = "test-support"))]
            gi_unsettled: false,
            occlusion: super::occlusion::Occlusion::new(device, compute),
            occluded: 0,
            shadows: ShadowMaps {
                frames: shadow_frames,
                mirrors: (0..=MAX_SHADOW_VIEWS).map(|_| Mirror::default()).collect(),
                stride: shadow_stride,
                bind_group: shadow_bind_group,
                stand_ins: shadow_stand_ins,
                layers: shadow_layers,
                dims: (1, 1),
                #[cfg(any(test, feature = "test-support"))]
                map: shadow_map.clone(),
                light_dims: None,
                light_atlas: None,
                tile_clear: None,
                no_light_shadow,
            },
            instances: Self::instance_buffer(device, capacity),
            too_many: false,
            instance_mirror: Default::default(),
            frame_mirror: Mirror::default(),
            capacity,
            targets: None,
            shader_checks: Vec::new(),
            shader_versions: std::collections::HashMap::new(),
            #[cfg(any(test, feature = "test-support"))]
            defer_checks: false,
            group_draws: true,
            particles_in_blend_order: true,
            sort_strips_and_batches: true,
            group_see_through: true,
            tight_grouping: true,
            see_through_counters: Default::default(),
            particle_counters: Default::default(),
            state_counters: Default::default(),
            shadow_cache: ShadowCache::default(),
        }
    }

    /// Keeps render target `id` (`texture`, in `HDR_FORMAT`), for target
    /// cameras and compute passes.
    pub fn add_render_target(&mut self, id: u32, texture: &wgpu::Texture) {
        self.render_targets.add(id, texture);
    }

    /// Render target `id` was written outside the 3D frame (a UI panel, the
    /// CPU): if it is mipmapped, its levels are made again in the next
    /// target camera stage.
    pub fn wrote_render_target(&mut self, id: u32) {
        self.render_targets.wrote(id, true);
    }

    /// Render target `id` was freed: target cameras and compute passes let
    /// go of it and of what they made for it.
    pub fn free_render_target(&mut self, id: u32) {
        self.render_targets.free(id);
    }

    /// Whether the scene depth is read as a float texture, and the frame's
    /// transparent surfaces read a copy of it (the GL backend; for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn copies_scene_depth(&self) -> (bool, bool) {
        let copy = self.targets.as_ref().is_some_and(|t| t.depth_copy.is_some());
        (self.float_depth, copy)
    }

    /// How many target effects run this frame (for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn target_effect_count(&self) -> usize {
        self.effects.target_frame.len()
    }

    /// How many scene compute passes run this frame, how many frames ran
    /// the hazard check over the game's passes, and this frame's hazards
    /// (for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn custom_pass_state(&self) -> (usize, usize, Vec<String>) {
        let passes = &self.custom_passes;
        (
            self.lists.scene_computes.len(),
            passes.checked,
            passes.hazards.iter().map(ToString::to_string).collect(),
        )
    }

    /// Compiles a compute pass from the game's WGSL; returns its id.
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_compute(
        &mut self,
        device: &wgpu::Device,
        name: &str,
        user: &str,
    ) -> Result<u32, Box<ShaderDiagnostic>> {
        let slot = self.compute_pipelines.len() as u32;
        self.create_compute_at(device, slot, name, user)?;
        Ok(slot)
    }

    pub fn create_compute_at(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        user: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        let start = crate::perf::Instant::now();
        let made = self.compile_compute(device, id, name, user);
        self.shaders.cache.counters.compiled(start.elapsed());
        made
    }

    fn compile_compute(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        user: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        let buffer = defines(user, "update");
        let Some((pipeline, verdict)) = self.build_pass_pipeline(device, name, user)? else {
            // A buffer pass where the GPU has no storage buffers: made, and
            // skipped every frame.
            write_slot(&mut self.buffer_computes, id, true);
            write_slot(&mut self.compute_pipelines, id, None);
            return Ok(());
        };
        self.installed(ShaderKind::Compute, id);
        if let Some(verdict) = verdict {
            let swap = Swap::Compute {
                new: pipeline.clone(),
                old: None,
            };
            self.wait_for_verdict(id, name, COMPUTE_VARIANT, swap, verdict);
        }
        write_slot(&mut self.buffer_computes, id, buffer);
        write_slot(&mut self.compute_pipelines, id, Some(pipeline));
        Ok(())
    }

    /// Checks compute pass `user` and builds its pipeline: a compute
    /// pipeline where the GPU has compute shaders, a fragment one for a
    /// texture pass where it hasn't (see `compute_fragment.rs`), `None` for
    /// a buffer pass the GPU can't run (no storage buffers: WebGL2),
    /// which is skipped with a warning.
    fn build_pass_pipeline(
        &self,
        device: &wgpu::Device,
        name: &str,
        user: &str,
    ) -> Result<Option<(compute_fragment::PassPipeline, Option<shader_checks::Verdict>)>, Box<ShaderDiagnostic>> {
        use compute_fragment::PassPipeline;
        // No frame binding for the terrain height map here: the helpers read nothing.
        let source = shaders::with_terrain_height(compose_compute(user), false);
        super::diagnose(name, ShaderKind::Compute, COMPUTE_VARIANT, &source)?;
        let buffer = defines(user, "update");
        let layouts = if buffer {
            &self.resources.storage_write
        } else {
            &self.compute_layouts
        };
        if let Some((_, layout)) = layouts {
            if !buffer && let Some((_, message)) = super::shader_diagnostics::texel_portability(user) {
                crate::render::traffic::warn(&format!(
                    "ponko: compute pass `{name}` won't run on GPUs without compute shaders (WebGL2): it {message}"
                ));
            }
            let source = for_samples(&source, self.samples, self.float_depth);
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipeline = build_compute(device, layout, name, &source);
            return self
                .pipeline_verdict(scope, name, COMPUTE_VARIANT)
                .map(|verdict| Some((PassPipeline::Compute(pipeline), verdict)));
        }
        if buffer {
            crate::render::traffic::warn(&format!(
                "ponko: compute pass `{name}` updates a GPU buffer, which needs storage buffers; this GPU has none (WebGL2), so the pass is skipped every frame. Texture compute passes (`fn compute(c: Cell)`) run there as fragment passes"
            ));
            return Ok(None);
        }
        let Some(fragment) = &self.fragment_compute else {
            return Err(super::without_location(
                name,
                ShaderKind::Compute,
                COMPUTE_VARIANT,
                "this GPU can't run compute passes".to_string(),
            ));
        };
        // The same code as a fragment shader: what can't run there is
        // named, never left to run differently.
        super::shader_diagnostics::require_texel_portable(name, user)?;
        let variant = super::shader_diagnostics::COMPUTE_FRAGMENT_VARIANT;
        let source = shaders::with_terrain_height(compose_compute_fragment(user), false);
        super::diagnose(name, ShaderKind::Compute, variant, &source)?;
        let source = for_samples(&source, self.samples, self.float_depth);
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = compute_fragment::build_fragment_compute(device, &fragment.pipeline_layout, name, &source);
        self.pipeline_verdict(scope, name, variant)
            .map(|verdict| Some((PassPipeline::Fragment(pipeline), verdict)))
    }

    /// The end of a compute pass pipeline's GPU error scope: an error, or
    /// the verdict to wait for if the GPU answers later.
    fn pipeline_verdict(
        &self,
        scope: wgpu::ErrorScopeGuard,
        name: &str,
        variant: &str,
    ) -> Result<Option<shader_checks::Verdict>, Box<ShaderDiagnostic>> {
        match end_scope(scope, self.defer_checks()) {
            Ok(None) => Ok(None),
            Ok(Some(error)) => Err(rejected(name, ShaderKind::Compute, variant, &error)),
            Err(verdict) => Ok(Some(verdict)),
        }
    }

    /// Recompiles compute pass `id` (hot reload). On an error the old one stays.
    pub fn replace_compute(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        user: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        let start = crate::perf::Instant::now();
        let made = self.recompile_compute(device, id, name, user);
        self.shaders.cache.counters.compiled(start.elapsed());
        made
    }

    fn recompile_compute(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        user: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        let i = id as usize;
        if matches!(
            self.compute_pipelines.get(i),
            Some(Some(compute_fragment::PassPipeline::Fragment(_)))
        ) && defines(user, "update")
        {
            return Err(rejected(
                name,
                ShaderKind::Compute,
                COMPUTE_VARIANT,
                "replacing a texture compute pass with a GPU buffer update needs storage buffers; this GPU has none",
            ));
        }
        let Some((pipeline, verdict)) = self.build_pass_pipeline(device, name, user)? else {
            return Ok(());
        };
        if i >= self.compute_pipelines.len() {
            return Ok(());
        }
        let old = self.compute_pipelines[i].replace(pipeline.clone());
        let old_buffer = std::mem::replace(&mut self.buffer_computes[i], defines(user, "update"));
        self.installed(ShaderKind::Compute, id);
        if let Some(verdict) = verdict {
            let swap = Swap::Compute {
                new: pipeline,
                old: Some((old, old_buffer)),
            };
            self.wait_for_verdict(id, name, COMPUTE_VARIANT, swap, verdict);
        }
        Ok(())
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("3d instances"),
            size: (capacity * size_of::<Instance3D>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | MIRRORED,
            mapped_at_creation: false,
        })
    }

    /// Makes GPU buffer `id`: a freed one's slot, or the next new one.
    pub fn create_gpu_buffer(&mut self, device: &wgpu::Device, id: u32, len: u32, data: &[glam::Vec4]) {
        self.resources.create_gpu_buffer(device, id, len, data);
    }

    /// Frees GPU buffer `id`; passes and meshes using it do nothing from now on.
    pub fn free_gpu_buffer(&mut self, id: u32) {
        self.resources.free_gpu_buffer(id);
    }

    pub fn write_gpu_buffer(&self, queue: &wgpu::Queue, id: u32, offset: u32, data: &[glam::Vec4]) {
        self.resources.write_gpu_buffer(queue, id, offset, data);
    }

    /// GPU buffer `id`'s GPU copy (its live elements first); `None` on a
    /// GPU without storage buffers (WebGL2) or for a freed one.
    pub fn gpu_buffer(&self, id: u32) -> Option<&wgpu::Buffer> {
        Some(&self.resources.storage_buffers.get(id as usize)?.as_ref()?.buffer)
    }

    /// Makes GPU buffer `id` keep the elements the last frame drew, for
    /// the motion pass, or stop (see `Graphics::set_gpu_buffer_motion`).
    pub fn set_gpu_buffer_motion(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u32, keep: bool) {
        self.resources.set_gpu_buffer_motion(device, queue, id, keep);
    }

    pub fn set_mesh_gpu_buffer(&mut self, mesh: u32, b: u32, count: u32) {
        self.shadow_cache.invalidate();
        self.resources.set_mesh_gpu_buffer(mesh, b, count);
    }

    /// Keeps a texture array in its assigned slot.
    pub fn add_texture_array_at(&mut self, slot: u32, texture: &wgpu::Texture) {
        self.resources.add_texture_array_at(slot, texture);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_texture_array(&mut self, texture: &wgpu::Texture) -> u32 {
        let slot = self.resources.arrays.len() as u32;
        self.add_texture_array_at(slot, texture);
        slot
    }

    /// Uploads baked lighting (`BakedLighting::gpu_layers`) and binds it in
    /// every material's empty array slots: the header (the table of
    /// lightmaps and the probes) in the third, the pages in the second
    /// (BC6H where the device samples it, else the shared-exponent format,
    /// for a compressed bake); `None` takes it away.
    pub fn set_baked_lighting(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        baked: Option<&crate::three::bake::GpuBaked>,
        textures: &dyn TextureTable,
    ) {
        use crate::three::bake::PageFormat;
        self.baked_probes = baked.map_or(glam::Vec3::ZERO, |b| b.probe_origin);
        let array = |label: &str, (width, height): (u32, u32), layers: u32, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        // One layer's data, `row` bytes a row of `rows` (texels, or blocks).
        let write =
            |texture: &wgpu::Texture, layer: u32, (width, height): (u32, u32), data: &[u8], row: u32, rows: u32| {
                queue.uploading(Upload::Textures).write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(rows),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            };
        let views = baked.map(|baked| {
            let (header_layers, page_layers) = baked.layers();
            let size = (baked.header_side, baked.header_rows);
            let header = array(
                "3d baked lighting",
                size,
                header_layers,
                wgpu::TextureFormat::Rgba16Float,
            );
            write(
                &header,
                0,
                size,
                bytemuck::cast_slice(&baked.header),
                size.0 * 8,
                size.1,
            );
            let side = baked.page_size;
            let square = (side, side);
            let bc = device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
            let format = baked.format(bc);
            let pages = (!baked.pages.is_empty()).then(|| {
                let pages = match format {
                    PageFormat::Half => {
                        let t = array("3d lightmaps", square, page_layers, wgpu::TextureFormat::Rgba16Float);
                        for (i, page) in baked.pages.iter().enumerate() {
                            write(&t, i as u32, square, bytemuck::cast_slice(page), side * 8, side);
                        }
                        t
                    }
                    PageFormat::Bc6h => {
                        let t = array("3d lightmaps", square, page_layers, wgpu::TextureFormat::Bc6hRgbUfloat);
                        for (i, page) in baked.blocks.iter().flatten().enumerate() {
                            write(&t, i as u32, square, page, side / 4 * 16, side / 4);
                        }
                        t
                    }
                    PageFormat::SharedExponent => {
                        let t = array("3d lightmaps", square, page_layers, wgpu::TextureFormat::Rgb9e5Ufloat);
                        for (i, page) in baked.shared_exponent_pages().iter().enumerate() {
                            write(&t, i as u32, square, bytemuck::cast_slice(page), side * 4, side);
                        }
                        t
                    }
                };
                array_view(&pages)
            });
            (array_view(&header), pages)
        });
        self.resources.set_lightmap(device, views, textures);
    }

    /// Binds again the materials that read texture `texture` or texture
    /// array `array`, which were freed (see `Resources::rebind_materials`).
    pub fn rebind_materials(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: &dyn TextureTable,
        texture: Option<u32>,
        array: Option<u32>,
    ) {
        if let Some(texture) = texture {
            self.texture_alpha_changed(texture, true);
        }
        self.resources.rebind_materials(device, queue, textures, texture, array);
    }

    /// Binds the materials that read texture `texture` again, keeping their
    /// maps on (see `Resources::texture_replaced`).
    pub fn texture_replaced(&mut self, device: &wgpu::Device, textures: &dyn TextureTable, texture: u32) {
        self.resources.texture_replaced(device, textures, texture);
    }

    // For tests and the native benches (unused in a web build).
    #[cfg(all(
        not(target_arch = "wasm32"),
        any(test, feature = "test-support", feature = "bench-internals")
    ))]
    pub fn create_material(
        &mut self,
        device: &wgpu::Device,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
    ) -> u32 {
        let id = self.resources.materials.len() as u32;
        self.create_material_at(device, id, desc, textures);
        id
    }

    pub fn create_material_at(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
    ) {
        self.shadow_cache.invalidate();
        let shaders = self.shaders.sets.len() as u32;
        let shader = desc.shader.min(shaders - 1);
        let mode = self.shaders.requested_inputs.get(&shader).copied().unwrap_or_default();
        let fallback = self.material_input_mode(shader) == MaterialInputMode::Legacy;
        self.resources
            .create_material_at(device, id, desc, textures, (shader, mode));
        if fallback && mode != MaterialInputMode::Legacy {
            self.resources.materials[(id & INDEX_MASK) as usize].use_legacy_inputs();
        }
        self.assign_stencil(id & INDEX_MASK, desc);
    }

    /// Material `id` draws with `desc`'s stencil state (or none).
    fn assign_stencil(&mut self, id: u32, desc: &GpuMaterialDesc) {
        if desc.stencil.is_none() && !self.stencil.has(id) {
            return;
        }
        let m = self.resources.material(id);
        self.stencil.assign(
            &self.shaders,
            id,
            desc.stencil.as_ref(),
            m.shader,
            m.double_sided,
            m.transparent,
        );
    }

    /// Changes material `id` in place: every model using it changes.
    pub fn update_material(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u32,
        desc: &GpuMaterialDesc,
        textures: &dyn TextureTable,
    ) -> bool {
        if !self.resources.material_ids.contains(id) {
            return false;
        }
        let slot = id & INDEX_MASK;
        let casts = |m: &resources::GpuMaterial| (m.transparent, m.refracts);
        // What the batches' draw order (by pipeline: shader and sides) and
        // the passes their levels go in (blend, refraction, cut-out) read.
        let drawn_as = |m: &resources::GpuMaterial| (m.shader, m.double_sided, m.transparent, m.refracts, m.cutout);
        let before_drawn = self.resources.materials.get(slot as usize).map(drawn_as);
        let before = self.resources.materials.get(slot as usize).map(casts);
        let shaders = self.shaders.sets.len() as u32;
        let shader = desc.shader.min(shaders - 1);
        let mode = self.shaders.requested_inputs.get(&shader).copied().unwrap_or_default();
        let fallback = self.material_input_mode(shader) == MaterialInputMode::Legacy;
        let changed = self
            .resources
            .update_material(device, queue, id, desc, textures, (shader, mode));
        if before == self.resources.materials.get(slot as usize).map(casts) {
            // Only the shadow views drawn with it read what changed (a
            // material updated every frame, such as a sky's, no longer
            // makes every cached shadow map be drawn again).
            self.shadow_cache.material_changed(slot);
        } else {
            // It starts or stops casting: which models cast changes.
            self.shadow_cache.invalidate();
        }
        if fallback && mode != MaterialInputMode::Legacy {
            self.resources.materials[slot as usize].use_legacy_inputs();
        }
        // Only a material drawn another way changes the batches' order and
        // passes. New values alone (a colour, a fade, a glow animated every
        // frame) leave every batch row as it was: the update costs the same
        // however many models and batch rows use the material.
        if before_drawn != self.resources.materials.get(slot as usize).map(drawn_as) {
            self.batching.order_stale = true;
            self.batching.hot_stale = true;
        }
        self.assign_stencil(id & INDEX_MASK, desc);
        changed
    }

    /// Makes mesh `id`: a freed one's slot, or the next new one.
    pub fn create_mesh_at(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skinned: bool,
    ) {
        self.shadow_cache.invalidate();
        // A batch level's draw order follows its mesh's first material.
        self.batching.order_stale = true;
        self.batching.hot_stale = true;
        self.resources
            .create_mesh_at(device, id, data, parts, skinned, &mut self.skinning);
    }

    /// Puts `data` in place of mesh `id`'s geometry (`Graphics::update_mesh`):
    /// the mesh's draws, shadows and bounds follow from the next frame.
    /// Instance batches that draw it are handed over again by the engine.
    pub fn update_mesh(&mut self, device: &wgpu::Device, id: u32, data: &MeshData, parts: &[(Range<u32>, Material)]) {
        self.shadow_cache.invalidate();
        self.batching.order_stale = true;
        self.batching.hot_stale = true;
        self.resources.update_mesh(device, id, data, parts, &mut self.skinning);
    }

    /// Meshes with GPU buffers and their bytes, then GPU buffers and
    /// theirs (`Ctx::asset_inventory`).
    pub fn residency(&self) -> (usize, u64, usize, u64) {
        self.resources.residency()
    }

    /// Hands everything the 3D renderer holds on the GPU to `t`, by class
    /// (see `memory.rs`): the owners of shared textures first, so a
    /// shadow map read by the frame's bind groups is counted as a shadow.
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        self.shadows.tally_memory(t);
        self.platform_upscale.tally_memory(t);
        self.fsr.tally_memory(t);
        #[cfg(feature = "dlss")]
        self.dlss.tally_memory(t);
        self.fsr_frame_gen.tally_memory(t);
        if let Some(gi) = &self.gi {
            gi.tally_memory(t);
        }
        self.environment.tally_memory(t);
        self.skinning.tally_memory(t);
        for batch in self.static_batches.iter().flatten() {
            batch.tally_memory(t);
        }
        self.batching.tally_memory(t);
        if let Some(culling) = &self.static_culling {
            culling.tally_memory(t);
        }
        self.crowds.tally_memory(t);
        t.buffer(C::InstanceBatches, "model instances", &self.instances);
        t.buffer(C::InstanceBatches, "moved instances", self.moved.buffer());
        if let Some(targets) = &self.targets {
            targets.tally_memory(t);
        }
        for view in &self.extra_views {
            view.tally_memory(t);
        }
        self.render_targets.tally_memory(t);
        self.post.tally_memory(t);
        if let Some(taa) = &self.screen.taa {
            taa.tally_memory(t);
        }
        if let Some(ao) = &self.screen.ao {
            ao.tally_memory(t);
        }
        if let Some(ssr) = &self.screen.ssr {
            ssr.tally_memory(t);
        }
        if let Some(clouds) = &self.clouds {
            clouds.tally_memory(t);
        }
        self.resources.tally_memory(t);
        self.lights.tally_memory(t, C::Other);
        self.occlusion.tally_memory(t);
        self.particles.tally_memory(t);
        if let Some(lines) = &self.debug_lines {
            lines.tally_memory(t);
        }
        t.buffer(C::Other, "frame uniforms", &self.frame_buffer);
        self.tally_view_model(t);
        t.texture(C::Other, "sky lookup", &self.sky_texture);
        for (label, view) in [
            ("sky view lookup", &self.sky_view),
            ("probe stand-in", &self.no_gi),
            ("scene color stand-in", &self.no_scene_color),
            ("depth stand-in", &self.dummy_depth),
            ("decal stand-in", &self.no_decal_view),
        ] {
            t.view(C::Other, label, view);
        }
        if let Some(view) = &self.no_spread {
            t.view(C::Other, "reflection spread stand-in", view);
        }
        if let Some(map) = &self.terrain_height {
            t.texture(C::Textures, "terrain height map", map.texture());
        }
        if let Some(view) = &self.no_shafts {
            t.view(C::Other, "light shafts stand-in", view);
        }
    }

    /// Whether the light shafts' own pass runs this frame, with its image
    /// made (tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn light_shaft_pass_on(&self) -> bool {
        self.screen.shafts_run && self.shaft_pass.is_some() && self.targets.as_ref().is_some_and(|t| t.shafts.is_some())
    }

    /// Frees mesh `id`'s GPU memory; it draws nothing from now on.
    pub fn free_mesh(&mut self, id: u32) {
        self.shadow_cache.invalidate();
        self.resources.free_mesh(id);
    }

    /// Compiles a material shader from the game's WGSL; returns its index.
    // For tests and the native benches (unused in a web build).
    #[cfg(all(
        not(target_arch = "wasm32"),
        any(test, feature = "test-support", feature = "bench-internals")
    ))]
    pub fn create_shader(
        &mut self,
        device: &wgpu::Device,
        name: &str,
        user: &str,
    ) -> Result<u32, Box<ShaderDiagnostic>> {
        let slot = self.shaders.sets.len() as u32;
        self.create_shader_at(device, slot, name, user)?;
        Ok(slot)
    }

    pub fn create_shader_at(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        user: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        let inputs = MaterialInputMode::of(user);
        if self.input_limits.error(inputs).is_some() {
            // Keep the compiled source contract on this device so the
            // material call can report the limit as an engine Error.
            super::diagnose(name, ShaderKind::Material, FULL_MATERIAL_VARIANT, &compose_shader(user))?;
            self.shaders.requested_inputs.insert(id, inputs);
            let builtin = self.shaders.sets[0].clone();
            write_slot(&mut self.shaders.sets, id, builtin);
            write_slot(&mut self.shadow_cache.shaders, id, ShadowCache::shader_traits(""));
            self.installed(ShaderKind::Material, id);
            return Ok(());
        }
        let (pipelines, verdict) = self
            .shaders
            .material_pipelines(device, name, user, None, self.defer_checks())?;
        if inputs != MaterialInputMode::Legacy {
            self.shaders.requested_inputs.insert(id, inputs);
        }
        self.height_slot_used(device, pipelines.height_slot);
        self.installed(ShaderKind::Material, id);
        if let Some((variant, verdict)) = verdict {
            let swap = Swap::Material {
                new: pipelines.clone(),
                old: None,
            };
            self.wait_for_verdict(id, name, &variant, swap, verdict);
        }
        write_slot(&mut self.shaders.sets, id, pipelines);
        write_slot(&mut self.shadow_cache.shaders, id, ShadowCache::shader_traits(user));
        Ok(())
    }

    /// Recompiles shader `id` (hot reload). On an error the old one stays.
    /// Only `id`'s pipelines change: its old set is dropped (unless another
    /// shader shares it), and every other shader keeps its own.
    pub fn replace_shader(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        user: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        self.check_input_reload(id, name, MaterialInputMode::of(user))?;
        let (pipelines, verdict) =
            self.shaders
                .material_pipelines(device, name, user, Some(id), self.defer_checks())?;
        self.height_slot_used(device, pipelines.height_slot);
        self.resources.glossy = None;
        let old = std::mem::replace(&mut self.shaders.sets[id as usize], pipelines.clone());
        let old_traits = std::mem::replace(
            &mut self.shadow_cache.shaders[id as usize],
            ShadowCache::shader_traits(user),
        );
        for (material, m) in self.resources.materials.iter().enumerate() {
            if m.shader == id && (old_traits.vertex || self.shadow_cache.shaders[id as usize].vertex || m.cutout) {
                self.shadow_cache.material_changed(material as u32);
            }
        }
        if pipelines.inputs != MaterialInputMode::Legacy {
            for material in &mut self.resources.materials {
                if material.shader == id {
                    material.restore_extra_inputs();
                }
            }
        }
        self.installed(ShaderKind::Material, id);
        if let Some((variant, verdict)) = verdict {
            let swap = Swap::Material {
                new: pipelines,
                old: Some((old, old_traits)),
            };
            self.wait_for_verdict(id, name, &variant, swap, verdict);
        }
        self.history.content_changed = true;
        Ok(())
    }

    /// Material `id` was freed: it draws as the default material from now
    /// on, and lets go of its textures and its own buffer and bind group:
    /// freed materials share the default's.
    pub fn free_material(&mut self, device: &wgpu::Device, _queue: &wgpu::Queue, id: u32, textures: &dyn TextureTable) {
        if !self.resources.material_ids.contains(id) {
            return;
        }
        self.shadow_cache.invalidate();
        self.resources.free_material(device, id, textures);
        let default = GpuMaterialDesc::new(&crate::three::MaterialDesc::default());
        self.assign_stencil(id & INDEX_MASK, &default);
    }

    /// Material shader `id` (an index into `shaders`) was freed: its
    /// materials draw with the built-in shader from now on.
    pub fn free_shader(&mut self, id: u32) {
        if id == 0 {
            return;
        }
        self.resources.glossy = None;
        let vertex = self.shadow_cache.shaders.get(id as usize).is_none_or(|s| s.vertex);
        for (index, material) in self.resources.materials.iter_mut().enumerate() {
            if material.shader == id {
                if vertex || material.cutout {
                    self.shadow_cache.material_changed(index as u32);
                }
                material.shader = 0;
                material.drop_extra_inputs();
                self.stencil.use_builtin_shader(&self.shaders, index);
            }
        }
        self.shaders.free(id);
        self.shaders.requested_inputs.remove(&id);
        self.forget_shader_checks(ShaderKind::Material, id);
        if let Some(traits) = self.shadow_cache.shaders.get_mut(id as usize) {
            *traits = ShadowCache::shader_traits("");
        }
    }

    /// Compute pass `id` was freed: its pipeline goes, and passes naming it
    /// are skipped.
    pub fn free_compute(&mut self, id: u32) {
        self.forget_shader_checks(ShaderKind::Compute, id);
        if let Some(pipeline) = self.compute_pipelines.get_mut(id as usize) {
            *pipeline = None;
        }
    }

    /// Texture array `id` was freed: it reads as the white one from now on.
    pub fn free_texture_array(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u32,
        textures: &dyn TextureTable,
    ) {
        let Some(view) = self.resources.arrays.get_mut(id as usize) else {
            return;
        };
        *view = self.resources.white_array.clone();
        if self.decal_array == Some(id) {
            self.decal_array = None;
            self.frame_sources.decal_view = self.no_decal_view.clone();
            self.rebind_frames(device);
        }
        self.rebind_materials(device, queue, textures, None, Some(id));
    }

    /// Builds every material shader's pipeline variants that would
    /// otherwise be built the first time a frame draws them (crossfading
    /// level-of-detail instances, buffer-driven instances), and from now on
    /// builds them with each new shader. Building one takes several
    /// milliseconds, a visible hitch inside a frame.
    pub fn warm_pipelines(&mut self, device: &wgpu::Device) {
        self.warm_pipelines_until(device, None);
    }

    /// Builds unbuilt pipeline variants until `deadline`: (built, total).
    pub fn warm_pipelines_until(
        &mut self,
        device: &wgpu::Device,
        deadline: Option<crate::perf::Instant>,
    ) -> (usize, usize) {
        // Stencil materials draw into a depth target with stencil bits:
        // switch to it now, as the next frame would, so nothing built here
        // is rebuilt for the new format.
        self.prepare_stencil(device);
        let (crowds, stencil) = (&self.crowds, &self.stencil);
        let (built, total) = self
            .shaders
            .warm_step(deadline, self.shader_checks.is_empty(), || shaders::Companions {
                crowds: crowds.parts(),
                stencil: stencil.parts(),
            });
        self.adopt_crowd_parts();
        // Then the stencil materials' own pipelines, all at once (few).
        let (stencil_built, stencil_total) = if built >= total { self.stencil.warm() } else { (0, 0) };
        let (post_built, post_total) = if built >= total {
            self.warm_effects(device)
        } else {
            (0, 1)
        };
        (built + stencil_built + post_built, total + stencil_total + post_total)
    }

    /// Builds the listed pipeline variants until `deadline`: (built, total).
    pub fn warm_pipelines_listed(
        &mut self,
        device: &wgpu::Device,
        listed: &[(u64, u8)],
        deadline: Option<crate::perf::Instant>,
    ) -> (usize, usize) {
        let (built, total) = self.shaders.warm_listed(listed, deadline);
        // The screen effects' passes too (see `warm_pipelines_until`).
        let (post_built, post_total) = if built >= total {
            self.warm_effects(device)
        } else {
            (0, 1)
        };
        (built + post_built, total + post_total)
    }

    /// Builds the passes of screen effects that are else built when the
    /// effect first turns on (ambient occlusion and contact shadows, auto
    /// exposure), which no material shader covers: (built, total).
    fn warm_effects(&mut self, device: &wgpu::Device) -> (usize, usize) {
        if self.screen.ao.is_none() && can_compute(device) {
            self.screen.ao = Some(crate::render::screen::Ao::new(device, self.samples));
        }
        self.post.warm(device)
    }

    /// The pipeline variants built beyond the plain ones.
    pub fn pipeline_variants(&self) -> Vec<(u64, u8)> {
        self.shaders.built_variants()
    }

    /// Opens the driver's pipeline cache in `dir` (see
    /// `Graphics::open_pipeline_cache`).
    pub fn open_pipeline_cache(
        &mut self,
        device: &wgpu::Device,
        dir: &std::path::Path,
    ) -> crate::render::PipelineDiskCache {
        self.shaders.open_disk_cache(device, dir)
    }

    /// Saves the driver's pipeline cache (see `Graphics::save_pipeline_cache`).
    pub fn save_pipeline_cache(&self) -> std::io::Result<usize> {
        self.shaders.save_disk_cache()
    }

    /// Builds a change of the material shaders' parts off the frame
    /// (`true`, as in a game) or inside it (the tests' default).
    #[cfg(any(test, feature = "test-support"))]
    pub fn build_parts_off_frame(&mut self, off_frame: bool) {
        self.shaders.build_parts_off_frame(off_frame);
    }

    /// Waits for the material shaders' composition the frames last asked
    /// for (see `Shaders::set_parts`) and puts it in place: what the next
    /// frame draws is then composed with the parts it wants.
    #[cfg(any(test, feature = "test-support"))]
    pub fn settle_shader_parts(&mut self) -> bool {
        let (crowds, stencil) = (&self.crowds, &self.stencil);
        let changed = self
            .shaders
            .settle_parts(shaders::Wait::Done, self.shader_checks.is_empty(), || {
                shaders::Companions {
                    crowds: crowds.parts(),
                    stencil: stencil.parts(),
                }
            });
        self.adopt_crowd_parts();
        changed
    }

    /// The material shaders being composed again for new parts (a shadow
    /// filter or light shaft mode chosen after the first frame): (sets
    /// built, sets), `None` once they are composed as the frames last
    /// asked. A change not yet started counts as nothing built of one.
    pub fn shader_rebuild_progress(&self) -> Option<(usize, usize)> {
        if self.shaders.parts_settled() {
            return None;
        }
        Some(self.shaders.parts_progress().unwrap_or((0, 1)))
    }

    /// Whether the material shaders are composed as the frames last asked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shader_parts_settled(&self) -> bool {
        self.shaders.parts_settled()
    }

    /// Whether every variant warming builds is built for shader `id`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shader_warm(&self, id: u32) -> bool {
        let shader = &self.shaders.sets[id as usize];
        ShaderVariant::warmed().all(|v| shader.built(v) || !shader.has_own_set(v))
    }

    /// The pipeline shader `id` draws `role` of `variant` with, building
    /// the variant if needed (tests check every documented pair builds).
    #[cfg(any(test, feature = "test-support"))]
    pub fn shader_pipeline(
        &self,
        id: u32,
        variant: ShaderVariant,
        role: PipelineRole,
    ) -> Option<&wgpu::RenderPipeline> {
        self.shaders.sets[id as usize].lookup(variant, false).role(role)
    }

    /// The shadow views the last prepared frame draws (see
    /// `RenderDetail::shadow_views_drawn`).
    pub fn shadow_views_drawn(&self) -> u32 {
        self.lists.redrawn.count_ones()
    }

    /// How many pipeline variants frames built while drawing since the last
    /// call (each one a hitch; see [`Renderer3D::warm_pipelines`]).
    pub fn take_pipelines_built(&self) -> usize {
        self.shaders.cache.counters.frame_misses.swap(0, Ordering::Relaxed) as usize
            + crate::render::shader_code::take_in_frame()
    }

    /// Variant sets built and shaders compiled since the last call, and
    /// the milliseconds they took (see `RenderStats::pipelines_created`).
    pub fn take_pipelines_created(&self) -> (usize, f32) {
        self.shaders.cache.counters.take_frame()
    }

    /// The variant sets built and shaders compiled since the last
    /// [`take_pipelines_created`](Self::take_pipelines_created), without
    /// taking them.
    pub fn pipelines_created_pending(&self) -> usize {
        self.shaders.cache.counters.pending_frame()
    }

    /// The pipeline cache's counters and what it holds now.
    pub fn pipeline_stats(&self) -> crate::render::PipelineStats {
        self.shaders.cache.stats()
    }

    /// Panics unless every buffer the renderer writes only the changes of
    /// holds what its mirror says: the frame uniforms (every view's copy,
    /// shadow views' and probe faces'), the post, ambient occlusion,
    /// reflection, antialiasing, probe-update and environment settings,
    /// the instances, the motion records, particles, skinning, and the
    /// static batches' views and culling. Call after a frame was submitted.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn check_mirrors(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        // Writes gathered but not drawn yet land first.
        self.submit_pending_writes(device, queue);
        self.frame_mirror
            .check(device, queue, &self.frame_buffer, 0, "frame uniform");
        for (i, mirror) in self.shadows.mirrors.iter().enumerate() {
            let at = self.shadows.stride * i as u64;
            mirror.check(device, queue, &self.shadows.frames, at, "shadow view frame uniform");
        }
        for (_, target) in &self.render_targets.views {
            let buffer = &target.frame_buffer;
            target
                .frame_mirror
                .check(device, queue, buffer, 0, "target camera frame uniform");
        }
        self.post
            .mirror
            .check(device, queue, &self.post.buffer, 0, "post uniform");
        self.instance_mirror
            .check(device, queue, &self.instances, 0, "instances");
        self.moved.check(device, queue);
        self.particles.check_mirrors(device, queue);
        if let Some(lines) = &self.debug_lines {
            lines.check_mirrors(device, queue);
        }
        self.skinning.check_mirrors(device, queue);
        self.environment.check_mirrors(device, queue);
        if let Some(clouds) = &self.clouds {
            clouds.check_mirrors(device, queue);
        }
        if let Some(ao) = &self.screen.ao {
            ao.check_mirrors(device, queue);
        }
        if let Some(ssr) = &self.screen.ssr {
            ssr.check_mirrors(device, queue);
        }
        if let Some(taa) = &self.screen.taa {
            taa.check_mirrors(device, queue);
        }
        if let Some(gi) = &self.gi {
            gi.check_mirrors(device, queue);
        }
        self.check_batch_mirrors(device, queue);
    }

    /// What the last prepared frame hands the GPU, by name: its runs, the
    /// instances and uniforms as uploaded, and the shadow views it keeps.
    /// Two frames that should draw the same picture have the same inputs,
    /// so a test can tell a CPU-side difference from the GPU's.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn frame_inputs(&self) -> Vec<(&'static str, Vec<u8>)> {
        let shadow_frames: Vec<u8> = self.shadows.mirrors.iter().flat_map(|m| m.bytes().to_vec()).collect();
        vec![
            ("runs", format!("{:?}", self.lists.runs).into_bytes()),
            ("shadow runs", format!("{:?}", self.lists.shadow_runs).into_bytes()),
            ("solid runs", format!("{:?}", self.lists.solid_runs).into_bytes()),
            ("blended runs", format!("{:?}", self.lists.blended_runs).into_bytes()),
            ("blended instances", bytemuck::cast_slice(&self.lists.blended).to_vec()),
            ("instances", self.instance_mirror.bytes().to_vec()),
            ("frame uniform", self.frame_mirror.bytes().to_vec()),
            ("shadow view uniforms", shadow_frames),
            ("post uniform", self.post.mirror.bytes().to_vec()),
            (
                "kept shadow views",
                format!("{:#b}", self.shadow_cache.kept).into_bytes(),
            ),
        ]
    }

    /// The sun's shadow map as the GPU holds it now: every cascade's depth,
    /// layer after layer (tests: what a kept shadow view still shows).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn shadow_map_bytes(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<u8> {
        let map = &self.shadows.map;
        let (width, height, layers) = (map.width(), map.height(), map.depth_or_array_layers());
        let row = width * 4;
        let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(padded * height * layers),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: map,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            map.size(),
        );
        queue.submit([encoder.finish()]);
        readback.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        readback.get_mapped_range(..).unwrap().to_vec()
    }

    /// Every material pipeline key built so far (tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn built_pipeline_keys(&self) -> Vec<pipeline_cache::PipelineKey> {
        self.shaders.cache.built_keys()
    }

    /// Makes the next new mesh (tests make meshes this way).
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_mesh(
        &mut self,
        device: &wgpu::Device,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skinned: bool,
    ) -> u32 {
        let id = self.resources.meshes.len() as u32;
        self.create_mesh_at(device, id, data, parts, skinned);
        id
    }

    /// The newest depth grid read back for occlusion culling, if one came
    /// back since the last call (test hook: frames use `replace_occlusion`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_occlusion(&mut self) -> Option<crate::three::occlusion::OcclusionGrid> {
        self.occlusion.latest.take()
    }

    /// Puts the newest depth grid read back, if one came back since the
    /// last call, into `slot`; the grid it held is kept to build a later
    /// one in (no allocation once warm).
    pub fn replace_occlusion(&mut self, slot: &mut Option<crate::three::occlusion::OcclusionGrid>) {
        if let Some(grid) = self.occlusion.latest.take()
            && let Some(old) = slot.replace(grid)
        {
            self.occlusion.spare = Some(old);
        }
    }

    /// Starts reading this frame's occlusion depth back. Call after submitting.
    pub fn submitted(&mut self) {
        self.occlusion.submitted();
        if let Some(gi) = &self.gi {
            gi.submitted();
        }
    }

    /// For a device without view formats (WebGL2): a sprite texture is read
    /// as it is, in its own (sRGB) format, in the material slots that
    /// otherwise read it linearly. Data textures (normal, ORM maps) aren't
    /// affected: they are remade as linear textures when a material first
    /// uses them (`Gpu::ensure_mips`). What is still read decoded there is the
    /// default white image (the same either way) and a texture that was first
    /// used as a color and then as data.
    #[doc(hidden)]
    pub fn without_linear_views(&mut self) {
        self.resources.linear_views = false;
    }

    /// Filters material and terrain images anisotropically with up to
    /// `level` samples (1: off) from the next frame: the material sampler
    /// is made again and every material bound to it (see
    /// `Resources::set_anisotropy`).
    #[doc(hidden)]
    pub fn set_anisotropy(&mut self, device: &wgpu::Device, level: u16) {
        self.resources.set_anisotropy(device, level);
    }

    /// Samples per pixel of the frame (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// The material sampler's anisotropic filtering (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn anisotropy(&self) -> u16 {
        self.resources.anisotropy
    }

    /// The effective size of the main 3D view.
    #[doc(hidden)]
    pub fn scene_size(&self) -> Option<(u32, u32)> {
        self.targets.as_ref().map(|t| t.size)
    }

    /// The sun's shadow map: width and layers (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn shadow_map(&self) -> (u32, u32) {
        self.shadows.dims
    }

    /// The point and spot lights' shadow atlas: its width, once made (test
    /// hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn light_shadow_map(&self) -> Option<u32> {
        self.shadows.light_dims
    }

    /// Whether the scaling pass has its target (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn scales_output(&self) -> bool {
        self.targets.as_ref().is_some_and(|t| t.post.scales_output())
    }

    /// Whether FSR (`Upscaler::Fsr`) scales this frame (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn upscales_with_fsr(&self) -> bool {
        self.fsr_on
    }

    /// Whether DLSS can upscale on `device` (`Upscaler::Dlss`; FSR stands in
    /// where it can't).
    pub(super) fn dlss_usable(&mut self, device: &wgpu::Device) -> bool {
        #[cfg(feature = "dlss")]
        return self.dlss.usable(device);
        #[cfg(not(feature = "dlss"))]
        {
            let _ = device;
            false
        }
    }

    /// Whether the engine's own temporal upscaler (not the platform's)
    /// scales this frame (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn upscales_temporally_with_the_engine(&self) -> bool {
        self.screen.upscale_on && !self.screen.platform_temporal
    }

    /// Asks for (or stops) the motion and depth frame generation reads,
    /// from the next `prepare` on.
    #[doc(hidden)]
    pub fn set_frame_generation(&mut self, on: bool) {
        self.frame_generation = on;
    }

    /// One generated frame between the 3D pictures `previous` (the last
    /// frame's) and `current` (this frame's), with `ui` laid over it, into
    /// `output`: a command buffer to submit after this frame's and the UI's.
    /// `None` when it can't be made (frame generation off, no motion this
    /// frame, or the generator failing: the reason is printed once).
    /// With `fsr`, AMD's generator (`fsr_fg.rs`) makes it, else MetalFX's.
    #[doc(hidden)]
    pub fn generate_frame(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        (previous, current, ui, output): (&wgpu::Texture, &wgpu::Texture, &wgpu::Texture, &wgpu::Texture),
        delta_time: f32,
        fsr: bool,
    ) -> Option<wgpu::CommandBuffer> {
        // A cut, a resize or the first frame: nothing to generate from.
        if !self.frame_generation || self.generation_reset {
            self.fsr_frame_gen.skip();
            return None;
        }
        if fsr {
            let targets = self.targets.as_ref()?;
            let velocity = targets.velocity.as_ref()?.velocity();
            let (jittered, current_camera, previous_camera, planes) = self.generation_cameras;
            let input = crate::render::fsr_fg::FgInput {
                previous,
                current,
                ui,
                output,
                depth: &targets.depth_read,
                velocity,
                jittered,
                current_camera,
                previous_camera,
                planes,
                fov_y: self.generation_camera.fov_y_degrees.to_radians(),
                reset: false,
            };
            return self.fsr_frame_gen.generate(device, queue, &input);
        }
        let input = crate::render::metalfx::InterpolateInput {
            previous,
            current,
            ui,
            output,
            camera: self.generation_camera,
            delta_time,
            reset: self.generation_reset,
        };
        self.platform_upscale.interpolate(device, &input)
    }

    /// Frame generation's GPU time per generated frame (ms) since the last
    /// call, and the frames it covers.
    pub(crate) fn take_generation_gpu(&self) -> (f64, u32) {
        let fsr = self.fsr_frame_gen.take_gpu();
        if fsr.1 > 0 {
            return fsr;
        }
        self.platform_upscale.take_interpolation_gpu()
    }

    /// After the frame generator's commands were submitted (its GPU time is
    /// read back).
    #[doc(hidden)]
    pub fn generation_submitted(&self) {
        self.fsr_frame_gen.submitted();
    }

    /// Whether the platform upscaler (`Upscaler::MetalFxSpatial`) scales
    /// this frame (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn upscales_on_the_platform(&self) -> bool {
        self.platform_upscale_on
    }

    /// Whether the temporal upscaler scales this frame, with its histories
    /// (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn upscales_temporally(&self) -> bool {
        self.screen.upscale_on
            && self
                .targets
                .as_ref()
                .is_some_and(|t| t.upscaler.is_some() && t.taa.is_none())
    }

    /// Draw calls the frame's models take: two per mesh part (depth
    /// prepass and lit), one per mesh part in each shadow cascade, one per
    /// screen effect, and the post chain's own (see `PostChain::draw_calls`).
    /// (With screen-space reflections the prepass writes their normals in
    /// the same draws.)
    /// HDR output's headroom over SDR white for the tone mapping of the
    /// frames prepared from now on; `None` tone maps for SDR.
    #[doc(hidden)]
    pub fn set_hdr_headroom(&mut self, headroom: Option<f32>) {
        self.post.hdr_headroom = headroom;
    }

    /// Whether the game asks for multisampling this GPU doesn't have
    /// (WebGL2) or that starts with the next run: a frame without
    /// antialiasing of its own then gets FXAA instead of jagged edges.
    pub(crate) fn set_missing_multisampling(&mut self, missing: bool) {
        self.post.missing_multisampling = missing;
    }

    /// The color (linear) [`draw`](Self::draw) clears the frames prepared
    /// from now on to: the tone mapping pass keeps it as it is and grades
    /// only the share of each pixel that models cover, so antialiased
    /// edges are graded like the rest of the picture. Black until set.
    #[doc(hidden)]
    pub fn set_background(&mut self, clear: wgpu::Color) {
        self.post.background = clear;
    }

    pub fn draw_calls(&self) -> usize {
        let parts: usize = self
            .lists
            .runs
            .iter()
            .map(|&(mesh, _, _)| self.resources.meshes[self.base(mesh) as usize].parts.len())
            .sum();
        let view_parts: usize = self
            .lists
            .views
            .iter()
            .flat_map(|(_, runs, _)| runs)
            .map(|&(mesh, _, _)| self.resources.meshes[self.base(mesh) as usize].parts.len())
            .sum();
        // The view model's held items: one lit draw per part, no prepass.
        let held_parts: usize = self
            .view_model_runs()
            .iter()
            .map(|&(mesh, _, _)| self.resources.meshes[self.base(mesh) as usize].parts.len())
            .sum();
        self.lists.computes.len()
            + (parts + view_parts) * 2
            + held_parts
            + self
                .particles
                .held()
                .filter(|_| !self.extra)
                .map_or(0, |v| v.draw_count())
            + self.lists.views.len() * usize::from(self.atmosphere)
            + self
                .particles
                .draw_count(self.lists.see_through.iter().filter_map(|e| match e {
                    draw_order::SeeThrough::Particles(_, end) => Some(*end),
                    _ => None,
                }))
            + self.debug_lines.as_ref().map_or(0, |l| l.draw_count())
            + self.effects.frame.len()
            + self.effects.target_frame.len()
            + usize::from(self.screen.ao_enabled) * 2
            + usize::from(self.screen.ssr_on) * 2
            + usize::from(self.screen.taa_on)
            + if self.screen.velocity_on {
                // The motion pass (one draw per moved part).
                self.lists
                    .moved_runs
                    .iter()
                    .map(|&(mesh, _, _)| self.resources.meshes[self.base(mesh) as usize].parts.len())
                    .sum::<usize>()
            } else {
                0
            }
            + self.view_model_motion_parts()
            + if self.screen.still_motion {
                self.still_motion_parts()
            } else {
                0
            }
            + if self.atmosphere { 2 } else { 0 }
            + shadow_views(self.lists.cascades, self.lists.light_views)
                .map(|v| self.lists.shadow_runs[v].len())
                .sum::<usize>()
            + self.post.draw_calls(self.targets.as_ref().map(|t| &t.post))
    }

    /// The camera's mesh parts the motion pass draws although they hold
    /// still: their shader's `vertex` moves them (see `vertex_motion.rs`).
    fn still_motion_parts(&self) -> usize {
        let mut parts = 0;
        for &(run_mesh, _, _) in &self.lists.runs {
            let run_mesh = run_mesh & !RUN_FLAGS;
            let mesh = &self.resources.meshes[self.base(run_mesh) as usize];
            let kept = mesh.gpu_buffer.is_some_and(|(b, _)| {
                self.resources
                    .storage_buffers
                    .get(b as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(resources::StorageBuffer::keeps_past)
            });
            for (part, &(_, own)) in mesh.parts.iter().enumerate() {
                let m = self.resources.material(self.part_material(run_mesh, part, own));
                parts +=
                    usize::from(!m.transparent && record::still_moves(&self.shaders.sets[m.shader as usize], kept));
            }
        }
        parts
    }

    /// (instances, triangles) the camera draws, then the same for the shadow maps.
    pub fn counts(&self) -> [(usize, usize); 2] {
        let count = |runs: &[(u32, u32, u32)]| {
            runs.iter().fold((0, 0), |(n, tris), &(mesh, _, k)| {
                let per: u32 = self.resources.meshes[self.base(mesh) as usize]
                    .parts
                    .iter()
                    .map(|(range, _)| range.len() as u32 / 3)
                    .sum();
                (n + k as usize, tris + per as usize * k as usize)
            })
        };
        let shadows = shadow_views(self.lists.cascades, self.lists.light_views)
            .map(|v| count(&self.lists.shadow_runs[v]))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        [count(&self.lists.runs), shadows]
    }

    /// Visits each draw run as (mesh, camera models, camera triangles,
    /// shadow models, shadow triangles). A mesh can occur in multiple runs;
    /// callers aggregate them without an intermediate allocation.
    pub fn visit_mesh_costs(&self, mut visit: impl FnMut(u32, usize, usize, usize, usize)) {
        let tris = |mesh: u32| -> usize {
            self.resources.meshes[self.base(mesh) as usize]
                .parts
                .iter()
                .map(|(range, _)| range.len() / 3)
                .sum()
        };
        let mut add = |mesh: u32, count: u32, shadow: bool| {
            // A material override counts towards its mesh.
            let mesh = self.material_override(mesh).map_or(mesh & !RUN_FLAGS, |o| o.mesh);
            let (n, t) = (count as usize, tris(mesh) * count as usize);
            if shadow {
                visit(mesh, 0, 0, n, t);
            } else {
                visit(mesh, n, t, 0, 0);
            }
        };
        for &(mesh, _, count) in &self.lists.runs {
            add(mesh, count, false);
        }
        for view in shadow_views(self.lists.cascades, self.lists.light_views) {
            for &(mesh, _, count) in &self.lists.shadow_runs[view] {
                add(mesh, count, true);
            }
        }
    }

    /// Whether this frame has anything to draw. A target camera always
    /// clears its target even with nothing in sight. Compute passes, effects
    /// and held items (`view_model.rs`) can also run on their own.
    pub fn has_draws(&self) -> bool {
        self.static_batches.iter().any(Option::is_some)
            || !self.lists.views.is_empty()
            || (!self.extra && (!self.view_model_runs().is_empty() || self.particles.held().is_some()))
            || self.crowds.has_draws()
            || !self.lists.runs.is_empty()
            || self.particles.has_draws()
            || self.precipitation.as_ref().is_some_and(|p| p.has_draws())
            || self.debug_lines.as_ref().is_some_and(|l| l.count() > 0)
            || !self.lists.computes.is_empty()
            || !self.lists.scene_computes.is_empty()
            || !self.effects.frame.is_empty()
            || !self.effects.target_frame.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn assert_target_configuration(&self, size: (u32, u32), samples: u32) {
        let targets = self.targets.as_ref().expect("drawn scene targets");
        assert_eq!(targets.size, size);
        assert_eq!(targets.samples, samples);
        assert_eq!(targets.depth.texture().sample_count(), samples);
        assert_eq!(targets.color.texture().sample_count(), samples);
        for (_, view) in &self.render_targets.views {
            assert_eq!(view.color.texture().sample_count(), samples);
            assert_eq!(view.depth.texture().sample_count(), samples);
        }
    }

    /// The motion vector image of the last frame (for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn velocity_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref()?.velocity.as_ref().map(|t| &t.velocity_texture)
    }

    /// Why the last prepared frame dropped the temporal history (for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn history_reset(&self) -> HistoryReset {
        self.history.reset
    }

    /// Turns the temporal upscaler's mip bias off (`true`): the negative
    /// control of the mip bias tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_mip_bias_off(&mut self, off: bool) {
        self.screen.mip_bias_off = off;
    }

    /// Runs the motion pass every frame (`true`), as before frames where
    /// nothing moves skipped it: the control of its tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_motion_pass_always(&mut self, on: bool) {
        self.screen.motion_always = on;
    }

    /// Whether the last prepared frame skips the motion pass (for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn motion_pass_skipped(&self) -> bool {
        self.screen.motion_kept
    }

    /// Whether this frame is resolved by temporal antialiasing (for tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn taa_active(&self) -> bool {
        self.screen.taa_on
    }

    /// The probe slots' codes, negative where a probe is buried in a wall
    /// (see `Gi::probe_codes`); `None` without global illumination.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn gi_probe_codes(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Vec<f32>> {
        self.gi.as_ref().map(|gi| gi.probe_codes(device, queue))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_uniform_matches_shader_layout() {
        let module = wgpu::naga::front::wgsl::parse_str(&compose_shader("")).unwrap();
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some("Frame"))
            .unwrap();
        let wgpu::naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Frame must be a struct");
        };
        assert_eq!(*span as usize, size_of::<FrameUniform>());
        for (name, offset) in [
            ("fog_far", std::mem::offset_of!(FrameUniform, fog_far)),
            ("probes", std::mem::offset_of!(FrameUniform, probes)),
            ("gi", std::mem::offset_of!(FrameUniform, gi)),
            (
                "unjittered_view_proj",
                std::mem::offset_of!(FrameUniform, unjittered_view_proj),
            ),
            (
                "previous_view_proj",
                std::mem::offset_of!(FrameUniform, previous_view_proj),
            ),
            ("reprojection", std::mem::offset_of!(FrameUniform, reprojection)),
            ("jitter", std::mem::offset_of!(FrameUniform, jitter)),
            ("cluster_depth", std::mem::offset_of!(FrameUniform, cluster_depth)),
            (
                "cluster_view_proj",
                std::mem::offset_of!(FrameUniform, cluster_view_proj),
            ),
        ] {
            assert_eq!(
                members.iter().find(|m| m.name.as_deref() == Some(name)).unwrap().offset as usize,
                offset,
                "{name}"
            );
        }
    }

    #[test]
    fn custom_materials_can_evaluate_punctual_lighting() {
        check_shader(
            "punctual",
            &compose_shader(
                "fn surface(s: Surface) -> Surface { var o = s; o.emissive = punctual_light(s); return o; }",
            ),
        )
        .unwrap();
    }

    #[test]
    fn finds_defined_functions() {
        assert!(defines("fn vertex(v: Vertex) -> Vertex { return v; }", "vertex"));
        assert!(defines("fn  surface (s: Surface) -> Surface", "surface"));
        assert!(!defines("fn vertex_helper() {}", "vertex"));
        assert!(!defines("fn myvertex() {}", "vertex"));
        assert!(!defines("let fnvertex = 1;", "vertex"));
    }

    #[test]
    fn the_built_in_shader_is_valid() {
        check_shader("built-in", &compose_shader("")).unwrap();
    }

    #[test]
    fn the_layered_build_is_valid_and_only_it_turns_the_layers_on() {
        let layered = compose_shader(crate::three::LAYERED_SHADER);
        check_shader("layered", &layered).unwrap();
        assert!(layered.contains("const MATERIAL_LAYERS: bool = true;"));
        // Every other material shader has the layers' code behind a false
        // constant, which the shader compilers drop.
        for user in ["", "fn surface(s: Surface) -> Surface { return s; }"] {
            let plain = compose_shader(user);
            assert!(plain.contains("const MATERIAL_LAYERS: bool = false;"), "{user}");
            assert!(!plain.contains("MATERIAL_LAYERS: bool = true"), "{user}");
        }
        // The cook's copy of the prelude has them off too.
        assert!(compose_effect("").contains("const MATERIAL_LAYERS: bool = false;"));
    }

    #[test]
    fn material_uniform_matches_shader_layout() {
        let module = wgpu::naga::front::wgsl::parse_str(&compose_shader("")).unwrap();
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some("MaterialData"))
            .unwrap();
        let wgpu::naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("MaterialData must be a struct");
        };
        type U = crate::three::MaterialUniform;
        assert_eq!(*span as usize, size_of::<U>());
        for (name, offset) in [
            ("maps", std::mem::offset_of!(U, maps)),
            ("custom", std::mem::offset_of!(U, custom)),
            ("layer_info", std::mem::offset_of!(U, layer_info)),
            ("layers", std::mem::offset_of!(U, layers)),
            ("uv_transform", std::mem::offset_of!(U, uv_transform)),
        ] {
            assert_eq!(
                members.iter().find(|m| m.name.as_deref() == Some(name)).unwrap().offset as usize,
                offset,
                "{name}"
            );
        }
    }

    #[test]
    fn compute_passes_compose_into_valid_shaders() {
        let blur = "fn compute(c: Cell) -> vec4<f32> {
            let around = cell_at(c.pixel + vec2<i32>(1, 0)) + cell_at(c.pixel - vec2<i32>(1, 0));
            return mix(c.value, around * 0.5, material.custom[0].x * frame.time.y);
        }";
        check_shader("blur", &compose_compute(blur)).unwrap();
        let err = check_shader(
            "bad.wgsl",
            &compose_compute("fn compute(c: Cell) -> f32 { return 1.0; }"),
        )
        .unwrap_err();
        assert!(err.contains("bad.wgsl"), "{err}");
    }

    #[test]
    fn every_built_in_shader_is_valid() {
        // Compiled only on a GPU, so naga checks them here (a reserved word
        // once crashed every textured material at startup).
        check_shader("mipmaps", super::super::mips::SHADER).unwrap();
        check_shader("post", include_str!("post.wgsl")).unwrap();
        // Depth of field, in each form its scene depth is declared in.
        let dof = format!("{}\n{}", include_str!("post.wgsl"), include_str!("dof.wgsl"));
        let blur = format!("{}\n{}", include_str!("post.wgsl"), include_str!("motion_blur.wgsl"));
        for (samples, float_depth) in [(4, false), (1, false), (4, true), (1, true)] {
            check_shader("depth of field", &for_samples(&dof, samples, float_depth)).unwrap();
            check_shader("motion blur", &for_samples(&blur, samples, float_depth)).unwrap();
        }
        check_shader("sprite", include_str!("sprite.wgsl")).unwrap();
    }

    #[test]
    fn the_sky_shader_is_valid() {
        check_shader("sky", &format!("{MESH_PRELUDE}\n{SKY}")).unwrap();
    }

    #[test]
    fn the_precipitation_shader_is_valid() {
        check_shader("precipitation", &super::super::precipitation::source(MESH_PRELUDE)).unwrap();
    }

    #[test]
    fn the_environment_shader_is_valid() {
        check_shader("environment", super::super::environment::SHADER).unwrap();
    }

    #[test]
    fn a_shader_with_both_hooks_is_valid() {
        let user = "fn vertex(v: Vertex) -> Vertex { var o = v; o.position.y += sin(frame.time.x); return o; }\n\
                    fn surface(s: Surface) -> Surface { var o = s; o.albedo *= noise2(s.uv * 8.0); return o; }";
        check_shader("both", &compose_shader(user)).unwrap();
    }

    #[test]
    fn shadow_passes_bind_everything_a_material_shader_reads() {
        let user = "fn surface(s: Surface) -> Surface { var o = s; o.emissive = sky_radiance(s.normal) * sunlight(s.world, s.normal); return o; }";
        let module = wgpu::naga::front::wgsl::parse_str(&compose_shader(user)).unwrap();
        let shadow: Vec<u32> = frame_entries(wgpu::ShaderStages::VERTEX_FRAGMENT, true, true, true, true)
            .iter()
            .map(|e| e.binding)
            .collect();
        let frame: Vec<u32> = frame_entries(wgpu::ShaderStages::VERTEX_FRAGMENT, false, true, true, true)
            .iter()
            .map(|e| e.binding)
            .collect();
        for (_, g) in module.global_variables.iter() {
            if let Some(b) = &g.binding
                && b.group == 0
            {
                assert!(
                    shadow.contains(&b.binding),
                    "group 0 binding {} is not in the shadow passes",
                    b.binding
                );
                assert!(
                    frame.contains(&b.binding),
                    "group 0 binding {} is not in the frame",
                    b.binding
                );
            }
        }
    }

    #[test]
    fn shaders_read_the_second_uv_set() {
        let user = "fn vertex(v: Vertex) -> Vertex { var o = v; o.position.y += v.uv1.x; return o; }\n\
                    fn surface(s: Surface) -> Surface { var o = s; o.albedo *= s.uv1.y; return o; }";
        check_shader("uv1", &compose_shader(user)).unwrap();
    }

    #[test]
    fn shaders_read_the_model_origin() {
        let user = "fn vertex(v: Vertex) -> Vertex { var o = v; o.position.x += sin(v.origin.x); return o; }\n\
                    fn surface(s: Surface) -> Surface { var o = s; o.albedo *= fract(s.origin.x * 0.37); return o; }";
        check_shader("origin", &compose_shader(user)).unwrap();
    }

    #[test]
    fn shader_errors_name_the_file() {
        let e = check_shader(
            "water.wgsl",
            &compose_shader("fn surface(s: Surface) -> Surface { return 1; }"),
        )
        .unwrap_err();
        assert!(e.contains("water.wgsl"), "{e}");
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "gpu3d/webgl2_shaders_test.rs"]
#[doc(hidden)]
pub mod webgl2_shaders_test;

/// Tests: whether a renderer made on `device` reads sprite images through
/// linear views (see `render_test_support::has_view_formats`).
#[cfg(any(test, feature = "test-support"))]
fn linear_views_in_test(device: &wgpu::Device) -> bool {
    super::render_test_support::has_view_formats(device)
}

#[cfg(not(any(test, feature = "test-support")))]
fn linear_views_in_test(_: &wgpu::Device) -> bool {
    true
}
