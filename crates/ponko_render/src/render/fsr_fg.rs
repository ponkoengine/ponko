//! AMD FidelityFX frame generation (`Graphics::set_frame_generation` where
//! MetalFX's interpolator isn't available): the optical flow and frame
//! interpolation of AMD's FSR SDK, its shaders ported to WGSL, so a frame
//! is generated between each two the game draws on every backend with
//! compute shaders (Vulkan, Direct3D 12, Metal), on any vendor's GPU.
//!
//! It takes what frame generation's other back end takes (see
//! `frame_gen.rs`): the last and this frame's 3D pictures without the UI
//! (at the window's size), this frame's UI, the depth and the moved models'
//! motion at the render size, the cameras, and a reset on camera cuts,
//! teleports and size changes. Each generated frame, in the SDK's order
//! (the `.wgsl` files say which part of the SDK each ports):
//!
//! 1. optical flow, at the display size: the frame's luma and its pyramid
//!    (6 levels below), scene change detection (luma histograms of 3x3
//!    regions against last frame's), then block matching from the coarsest
//!    level to the finest, each level filtered and scaled to the next, into
//!    one vector per 8x8 pixels;
//! 2. frame interpolation: the nearest depth and its motion, the depth
//!    reprojected to last frame and to the generated frame, the game's
//!    motion and the optical flow scattered to where each pixel is half way
//!    (with priorities and an inpainting pyramid for the gaps), the
//!    disocclusion mask, the generated colour from both frames along both
//!    motions, and inpainting where neither frame shows a pixel;
//! 3. this frame's UI laid over it (the UI is never interpolated, so text
//!    and the HUD don't smear), into the output frame generation presents.
//!
//! The shaders are a port of the FSR 3.1.6 frame generation of AMD's FSR
//! SDK 2.4.0 (checked 2026-12-03), whose shader sources AMD licenses under
//! MIT; the notice is at the top of `fsr_fg/common.wgsl` and in the
//! engine's `NOTICE`. The SDK's own swap chain (which paces the two
//! images in a thread of its own) is not used: wgpu owns the swap chain,
//! and the engine presents both images itself (`gpu.rs`). Nothing is linked
//! or loaded at run time.

use crate::render::shader_code::ShaderDevice as _;
use glam::Mat4;

const COMMON: &str = include_str!("fsr_fg/common.wgsl");
const GAME_FIELD: &str = include_str!("fsr_fg/fi_game_field.wgsl");

/// The passes, in the order they run: (label, source, entry point,
/// bindings after the two uniforms).
const LUMA: &str = include_str!("fsr_fg/of_luma.wgsl");
const PYRAMID: &str = include_str!("fsr_fg/of_pyramid.wgsl");
const SCD_HISTOGRAM: &str = include_str!("fsr_fg/of_scd_histogram.wgsl");
const SCD_DIVERGENCE: &str = include_str!("fsr_fg/of_scd_divergence.wgsl");
const SEARCH: &str = include_str!("fsr_fg/of_search.wgsl");
const FILTER: &str = include_str!("fsr_fg/of_filter.wgsl");
const SCALE: &str = include_str!("fsr_fg/of_scale.wgsl");
const RECONSTRUCT_AND_DILATE: &str = include_str!("fsr_fg/fi_reconstruct_and_dilate.wgsl");
const SETUP: &str = include_str!("fsr_fg/fi_setup.wgsl");
const RECONSTRUCT_PREVIOUS_DEPTH: &str = include_str!("fsr_fg/fi_reconstruct_previous_depth.wgsl");
const GAME_MOTION_VECTOR_FIELD: &str = include_str!("fsr_fg/fi_game_motion_vector_field.wgsl");
const VECTOR_PYRAMID: &str = include_str!("fsr_fg/fi_vector_pyramid.wgsl");
const OPTICAL_FLOW_VECTOR_FIELD: &str = include_str!("fsr_fg/fi_optical_flow_vector_field.wgsl");
const DISOCCLUSION_MASK: &str = include_str!("fsr_fg/fi_disocclusion_mask.wgsl");
const INTERPOLATE: &str = include_str!("fsr_fg/fi_interpolate.wgsl");
const INPAINTING_PYRAMID: &str = include_str!("fsr_fg/fi_inpainting_pyramid.wgsl");
const INPAINT: &str = include_str!("fsr_fg/fi_inpaint.wgsl");

/// Levels of the optical flow's pyramid (the full-size one and 6 below).
const LEVELS: usize = 7;
/// The optical flow's blocks: one vector per 8x8 pixels.
const BLOCK: u32 = 8;
/// Bytes between two steps in the step buffer (the dynamic offset's
/// alignment).
const STEP_STRIDE: u64 = 256;
/// Steps the buffer holds: 6 pyramid levels, 7 searches, 7 filters, 6
/// scales and up to 16 levels of each of the two inpainting pyramids.
const STEPS: u64 = 64;

/// Why the generator can't run on `device` (`Err`), or `Ok`.
#[doc(hidden)]
pub fn support(device: &wgpu::Device) -> Result<(), &'static str> {
    if cfg!(target_arch = "wasm32") {
        return Err(crate::render::capabilities::BROWSER_ONE_IMAGE);
    }
    let limits = device.limits();
    if limits.max_compute_workgroup_size_x < 256
        || limits.max_compute_invocations_per_workgroup < 256
        || limits.max_compute_workgroup_storage_size < 12 * 1024
        || limits.max_storage_textures_per_shader_stage < 2
        || limits.max_storage_buffers_per_shader_stage < crate::render::capabilities::FRAME_GENERATION_STORAGE_BUFFERS
    {
        return Err(
            "the GPU's compute shaders can't bind the storage textures and buffers AMD's frame generator needs",
        );
    }
    Ok(())
}

/// The generator's per-frame constants (`Fg` in `common.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Constants {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    previous_view_proj: [[f32; 4]; 4],
    device_to_view: [f32; 4],
    sizes: [f32; 4],
    misc: [f32; 4],
    flow: [f32; 4],
}

/// One dispatch's level and sizes (`Step` in `common.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Step {
    level: u32,
    level_count: u32,
    _pad: [u32; 2],
    src_size: [u32; 2],
    dst_size: [u32; 2],
}

/// What a generated frame is made from this frame.
pub(crate) struct FgInput<'a> {
    /// The last frame's and this frame's 3D pictures, and this frame's UI
    /// (all at the window's size, in its format).
    pub previous: &'a wgpu::Texture,
    pub current: &'a wgpu::Texture,
    pub ui: &'a wgpu::Texture,
    /// Where the generated frame goes (four half floats, storage).
    pub output: &'a wgpu::Texture,
    /// The scene depth (multisampled or not, reversed: 1 near) and the
    /// moved models' motion (backward, in UV), at the render size.
    pub depth: &'a wgpu::TextureView,
    pub velocity: &'a wgpu::TextureView,
    /// The jittered camera, the same without jitter, and last frame's.
    pub jittered: Mat4,
    pub current_camera: Mat4,
    pub previous_camera: Mat4,
    /// The camera's near and far planes (far may be infinite) and vertical
    /// field of view (radians).
    pub planes: (f32, f32),
    pub fov_y: f32,
    /// Drop the history (a cut, a resize, the first frame).
    pub reset: bool,
}

/// A binding's kind, for the layouts.
#[derive(Clone, Copy)]
enum B {
    /// `texture_2d<f32>`, read with `textureLoad` (or sampled when
    /// `filterable`).
    Float(bool),
    Uint,
    Sint,
    Depth(bool),
    Sampler,
    Storage(wgpu::TextureFormat),
    Buffer(bool),
}

const R32U: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
const R32F: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const RG32F: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
const RG32I: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Sint;
const RGBA8: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const RGBA16F: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Each pass: label, source, entry point and its bindings (from 2).
fn passes(multisampled: bool) -> [(&'static str, String, &'static str, Vec<B>); 17] {
    use B::*;
    let depth = if multisampled {
        "texture_depth_multisampled_2d"
    } else {
        "texture_depth_2d"
    };
    let with = |s: &str| format!("{COMMON}\n{s}");
    let with_field = |s: &str| format!("{COMMON}\n{s}\n{GAME_FIELD}");
    [
        (
            "fg luma",
            with(LUMA),
            "cs_luma",
            vec![Float(false), Storage(R32U), Storage(R32F)],
        ),
        (
            "fg luma pyramid",
            with(PYRAMID),
            "cs_pyramid",
            vec![Float(false), Storage(R32U), Storage(R32F)],
        ),
        (
            "fg scene change histogram",
            with(SCD_HISTOGRAM),
            "cs_scd_histogram",
            vec![Uint, Buffer(false)],
        ),
        (
            "fg scene change",
            with(SCD_DIVERGENCE),
            "cs_scd_divergence",
            vec![Buffer(false), Buffer(true), Buffer(false), Buffer(false), Buffer(false)],
        ),
        (
            "fg flow search",
            with(SEARCH),
            "cs_search",
            vec![Uint, Uint, Sint, Storage(RG32I), Buffer(true)],
        ),
        ("fg flow filter", with(FILTER), "cs_filter", vec![Sint, Storage(RG32I)]),
        (
            "fg flow scale",
            with(SCALE),
            "cs_scale",
            vec![Uint, Uint, Sint, Storage(RG32I), Buffer(true)],
        ),
        (
            "fg reconstruct and dilate",
            with(&RECONSTRUCT_AND_DILATE.replace("DEPTH", depth)),
            "cs_reconstruct_and_dilate",
            vec![
                Depth(multisampled),
                Float(false),
                Storage(R32F),
                Storage(RG32F),
                Buffer(false),
            ],
        ),
        (
            "fg setup",
            with(SETUP),
            "cs_setup",
            vec![Buffer(false), Storage(RGBA8), Buffer(true)],
        ),
        (
            "fg reconstruct previous depth",
            with(RECONSTRUCT_PREVIOUS_DEPTH),
            "cs_reconstruct_previous_depth",
            vec![Float(false), Float(false), Buffer(false)],
        ),
        (
            "fg game motion field",
            with(GAME_MOTION_VECTOR_FIELD),
            "cs_game_motion_vector_field",
            vec![
                Float(false),
                Float(false),
                Float(true),
                Float(true),
                Sampler,
                Buffer(false),
                Buffer(false),
            ],
        ),
        (
            "fg game motion pyramid",
            with(VECTOR_PYRAMID),
            "cs_vector_pyramid",
            vec![Buffer(true), Buffer(true), Float(false), Storage(RGBA16F)],
        ),
        (
            "fg flow field",
            with(OPTICAL_FLOW_VECTOR_FIELD),
            "cs_optical_flow_vector_field",
            vec![Sint, Float(true), Float(true), Sampler, Buffer(false), Buffer(false)],
        ),
        (
            "fg disocclusion",
            with_field(DISOCCLUSION_MASK),
            "cs_disocclusion_mask",
            vec![
                Buffer(true),
                Buffer(true),
                Float(false),
                Buffer(true),
                Buffer(true),
                Float(false),
                Storage(RGBA8),
            ],
        ),
        (
            "fg interpolate",
            with_field(INTERPOLATE),
            "cs_interpolate",
            vec![
                Buffer(true),
                Buffer(true),
                Float(false),
                Buffer(true),
                Buffer(true),
                Float(true),
                Float(false),
                Float(false),
                Sampler,
                Buffer(true),
                Storage(RGBA16F),
            ],
        ),
        (
            "fg inpainting pyramid",
            with(INPAINTING_PYRAMID),
            "cs_inpainting_pyramid",
            vec![Float(false), Float(false), Storage(RGBA16F)],
        ),
        (
            "fg inpaint",
            with(INPAINT),
            "cs_inpaint",
            vec![Float(false), Float(false), Float(false), Storage(RGBA16F)],
        ),
    ]
}

/// Pass indices into [`passes`].
mod pass {
    pub const LUMA: usize = 0;
    pub const PYRAMID: usize = 1;
    pub const SCD_HISTOGRAM: usize = 2;
    pub const SCD_DIVERGENCE: usize = 3;
    pub const SEARCH: usize = 4;
    pub const FILTER: usize = 5;
    pub const SCALE: usize = 6;
    pub const RECONSTRUCT_AND_DILATE: usize = 7;
    pub const SETUP: usize = 8;
    pub const RECONSTRUCT_PREVIOUS_DEPTH: usize = 9;
    pub const GAME_FIELD: usize = 10;
    pub const VECTOR_PYRAMID: usize = 11;
    pub const FLOW_FIELD: usize = 12;
    pub const DISOCCLUSION: usize = 13;
    pub const INTERPOLATE: usize = 14;
    pub const INPAINTING_PYRAMID: usize = 15;
    pub const INPAINT: usize = 16;
}

/// The pipelines, made for one depth kind.
struct Pipelines {
    multisampled: bool,
    layouts: Vec<wgpu::BindGroupLayout>,
    pipelines: Vec<wgpu::ComputePipeline>,
    sampler: wgpu::Sampler,
}

impl Pipelines {
    fn new(device: &wgpu::Device, multisampled: bool) -> Self {
        let mut layouts = Vec::new();
        let mut pipelines = Vec::new();
        for (label, source, entry, kinds) in passes(multisampled) {
            let mut entries = vec![
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Step>() as u64),
                    },
                    count: None,
                },
            ];
            for (n, kind) in kinds.iter().enumerate() {
                let texture = |sample_type, multisampled| wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                };
                let ty = match *kind {
                    B::Float(filterable) => texture(wgpu::TextureSampleType::Float { filterable }, false),
                    B::Uint => texture(wgpu::TextureSampleType::Uint, false),
                    B::Sint => texture(wgpu::TextureSampleType::Sint, false),
                    B::Depth(ms) => texture(wgpu::TextureSampleType::Depth, ms),
                    B::Sampler => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    B::Storage(format) => wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    B::Buffer(read_only) => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                };
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: n as u32 + 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty,
                    count: None,
                });
            }
            let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            });
            let module = crate::render::shader_code::ShaderCode::new(device, Some(label), source);
            let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            pipelines.push(device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            }));
            layouts.push(layout);
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fg linear clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            multisampled,
            layouts,
            pipelines,
            sampler,
        }
    }
}

/// A texture with a view of each mip level and one of all of them.
struct Mipped {
    texture: wgpu::Texture,
    all: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    sizes: Vec<(u32, u32)>,
}

/// The generator's images and buffers, for one render and display size.
struct Images {
    render: (u32, u32),
    display: (u32, u32),
    /// The optical flow's grid (display / 8, rounded up) and each level's.
    flow_sizes: [(u32, u32); LEVELS],
    luma_sizes: [(u32, u32); LEVELS],
    /// This frame's and last frame's luma, alternating, at each level.
    luma: [[wgpu::TextureView; LEVELS]; 2],
    luma_float: [wgpu::TextureView; LEVELS],
    /// Each level's searched, filtered (level 0: the result) and
    /// predicted (from the level above) vectors.
    searched: [wgpu::TextureView; LEVELS],
    filtered: [wgpu::TextureView; LEVELS],
    predicted: [wgpu::TextureView; LEVELS],
    histogram: wgpu::Buffer,
    previous_histogram: [wgpu::Buffer; 2],
    scd_temp: wgpu::Buffer,
    scd_output: wgpu::Buffer,
    counters: wgpu::Buffer,
    reconstructed_previous_depth: wgpu::Buffer,
    interpolated_depth: wgpu::Buffer,
    game: [wgpu::Buffer; 2],
    flow: [wgpu::Buffer; 2],
    dilated_depth: wgpu::TextureView,
    dilated_motion: wgpu::TextureView,
    disocclusion: wgpu::TextureView,
    vector_pyramid: Mipped,
    inpainting_pyramid: Mipped,
    /// A stand-in for "the level below" of each pyramid's first level.
    no_level: wgpu::TextureView,
    generated: wgpu::TextureView,
    textures: Vec<wgpu::Texture>,
    buffers: Vec<wgpu::Buffer>,
}

fn level_size(size: (u32, u32), level: usize) -> (u32, u32) {
    ((size.0 >> level).max(1), (size.1 >> level).max(1))
}

impl Images {
    fn new(device: &wgpu::Device, render: (u32, u32), display: (u32, u32)) -> Self {
        let mut textures = Vec::new();
        let mut buffers = Vec::new();
        let mut image = |label: &str, size: (u32, u32), format, mips: u32| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            textures.push(t.clone());
            t
        };
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let mut flow_sizes = [(1, 1); LEVELS];
        flow_sizes[0] = (display.0.div_ceil(BLOCK), display.1.div_ceil(BLOCK));
        for l in 1..LEVELS {
            flow_sizes[l] = (flow_sizes[l - 1].0.div_ceil(2), flow_sizes[l - 1].1.div_ceil(2));
        }
        let luma_sizes: [(u32, u32); LEVELS] = std::array::from_fn(|l| level_size(display, l));
        let luma = std::array::from_fn(|_| std::array::from_fn(|l| view(&image("fg luma", luma_sizes[l], R32U, 1))));
        let luma_float = std::array::from_fn(|l| view(&image("fg luma float", luma_sizes[l], R32F, 1)));
        let searched = std::array::from_fn(|l| view(&image("fg flow searched", flow_sizes[l], RG32I, 1)));
        let filtered = std::array::from_fn(|l| view(&image("fg flow filtered", flow_sizes[l], RG32I, 1)));
        let predicted = std::array::from_fn(|l| view(&image("fg flow predicted", flow_sizes[l], RG32I, 1)));
        let dilated_depth = view(&image("fg dilated depth", render, R32F, 1));
        let dilated_motion = view(&image("fg dilated motion", render, RG32F, 1));
        let disocclusion = view(&image("fg disocclusion", render, RGBA8, 1));
        let generated = view(&image("fg generated", display, RGBA16F, 1));
        let no_level = view(&image("fg no level", (1, 1), RGBA16F, 1));
        let mut mipped = |label: &str, base: (u32, u32)| {
            let size = ((base.0 / 2).max(1), (base.1 / 2).max(1));
            let mips = 32 - size.0.max(size.1).leading_zeros();
            let texture = image(label, size, RGBA16F, mips);
            let levels = (0..mips)
                .map(|m| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: m,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            let sizes = (0..mips as usize).map(|m| level_size(size, m)).collect();
            Mipped {
                all: view(&texture),
                texture,
                levels,
                sizes,
            }
        };
        let largest = (render.0.max(display.0), render.1.max(display.1));
        let vector_pyramid = mipped("fg game motion pyramid", largest);
        let inpainting_pyramid = mipped("fg inpainting pyramid", display);
        let mut buffer = |label: &str, bytes: u64| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.max(16).next_multiple_of(4),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            buffers.push(b.clone());
            b
        };
        let render_bytes = u64::from(render.0) * u64::from(render.1) * 4;
        let flow_bytes = u64::from(display.0 / BLOCK) * u64::from(display.1 / BLOCK) * 4;
        Self {
            render,
            display,
            flow_sizes,
            luma_sizes,
            luma,
            luma_float,
            searched,
            filtered,
            predicted,
            histogram: buffer("fg scene change histogram", 9 * 256 * 4),
            previous_histogram: [
                buffer("fg scene change previous histogram", 9 * 256 * 4),
                buffer("fg scene change previous histogram", 9 * 256 * 4),
            ],
            scd_temp: buffer("fg scene change sums", 16),
            scd_output: buffer("fg scene change", 16),
            counters: buffer("fg counters", 16),
            reconstructed_previous_depth: buffer("fg reconstructed previous depth", render_bytes),
            interpolated_depth: buffer("fg interpolated depth", render_bytes),
            game: [
                buffer("fg game motion field x", render_bytes),
                buffer("fg game motion field y", render_bytes),
            ],
            flow: [
                buffer("fg flow field x", flow_bytes),
                buffer("fg flow field y", flow_bytes),
            ],
            dilated_depth,
            dilated_motion,
            disocclusion,
            vector_pyramid,
            inpainting_pyramid,
            no_level,
            generated,
            textures,
            buffers,
        }
    }

    /// The step buffer's contents for these sizes, and where each kind of
    /// dispatch's steps start.
    fn steps(&self) -> (Vec<u8>, StepSlots) {
        let mut bytes = vec![0u8; (STEP_STRIDE * STEPS) as usize];
        let mut next = 0usize;
        let mut put = |s: Step| {
            let at = next * STEP_STRIDE as usize;
            bytes[at..at + std::mem::size_of::<Step>()].copy_from_slice(bytemuck::bytes_of(&s));
            next += 1;
            (next - 1) as u32
        };
        let step = |level: usize, src: (u32, u32), dst: (u32, u32)| Step {
            level: level as u32,
            level_count: LEVELS as u32,
            _pad: [0; 2],
            src_size: [src.0, src.1],
            dst_size: [dst.0, dst.1],
        };
        let pyramid: Vec<u32> = (1..LEVELS)
            .map(|l| put(step(l, self.luma_sizes[l - 1], self.luma_sizes[l])))
            .collect();
        let flow: Vec<u32> = (0..LEVELS)
            .map(|l| put(step(l, self.luma_sizes[l], self.flow_sizes[l])))
            .collect();
        // The game motion pyramid covers the render size; mip m holds
        // render >> (m + 1). As many levels as the downsampler makes
        // (log2 of the larger side), within the texture's.
        let spd_mips = |size: (u32, u32)| (31 - size.0.max(size.1).max(1).leading_zeros()) as usize;
        let vector_levels = spd_mips(self.render).min(self.vector_pyramid.levels.len());
        let vector: Vec<u32> = (0..vector_levels)
            .map(|m| {
                let src = if m == 0 {
                    self.render
                } else {
                    level_size(self.render, m)
                };
                put(step(m, src, level_size(self.render, m + 1)))
            })
            .collect();
        let inpaint_levels = spd_mips(self.display).min(self.inpainting_pyramid.levels.len());
        let inpaint: Vec<u32> = (0..inpaint_levels)
            .map(|m| {
                let src = if m == 0 {
                    self.display
                } else {
                    level_size(self.display, m)
                };
                put(step(m, src, level_size(self.display, m + 1)))
            })
            .collect();
        let none = put(step(0, (1, 1), (1, 1)));
        (
            bytes,
            StepSlots {
                pyramid,
                flow,
                vector,
                inpaint,
                none,
            },
        )
    }

    fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        for texture in &self.textures {
            t.texture(C::FrameTargets, "frame generation (fsr)", texture);
        }
        for buffer in &self.buffers {
            t.buffer(C::FrameTargets, "frame generation (fsr)", buffer);
        }
    }
}

/// Where each kind of dispatch's steps are in the step buffer (indices of
/// `STEP_STRIDE`-byte slots).
struct StepSlots {
    pyramid: Vec<u32>,
    flow: Vec<u32>,
    vector: Vec<u32>,
    inpaint: Vec<u32>,
    none: u32,
}

/// The inputs a set of bind groups was made for.
#[derive(PartialEq)]
struct Sources {
    previous: wgpu::Texture,
    current: wgpu::Texture,
    ui: wgpu::Texture,
    output: wgpu::Texture,
    depth: wgpu::TextureView,
    velocity: wgpu::TextureView,
    /// Which luma image is this frame's.
    parity: usize,
}

/// One frame's bind groups, in dispatch order.
struct Groups {
    sources: Sources,
    luma: wgpu::BindGroup,
    pyramid: Vec<wgpu::BindGroup>,
    scd_histogram: wgpu::BindGroup,
    /// By which previous histogram is read.
    scd_divergence: [wgpu::BindGroup; 2],
    /// Per level: search, filter, and scale (none at level 0).
    search: Vec<wgpu::BindGroup>,
    filter: Vec<wgpu::BindGroup>,
    scale: Vec<Option<wgpu::BindGroup>>,
    reconstruct_and_dilate: wgpu::BindGroup,
    setup: wgpu::BindGroup,
    reconstruct_previous_depth: wgpu::BindGroup,
    game_field: wgpu::BindGroup,
    vector_pyramid: Vec<wgpu::BindGroup>,
    flow_field: wgpu::BindGroup,
    disocclusion: wgpu::BindGroup,
    interpolate: wgpu::BindGroup,
    inpainting_pyramid: Vec<wgpu::BindGroup>,
    inpaint: wgpu::BindGroup,
}

/// GPU timing of the generator, where the device has timestamps.
struct Timing {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    period: f32,
    /// A readback is in flight (mapping requested).
    pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// This frame's timestamps were copied for reading.
    copied: std::sync::atomic::AtomicBool,
    /// The last measured time (ms) and frames measured since taken.
    measured: std::sync::Arc<std::sync::Mutex<(f64, u32)>>,
}

/// The generator's state, kept by the 3D renderer.
#[derive(Default)]
pub(crate) struct FsrFrameGen {
    pipelines: Option<Pipelines>,
    images: Option<Images>,
    steps: Option<(wgpu::Buffer, StepSlots)>,
    constants: Option<wgpu::Buffer>,
    /// Two sets of groups, one for each luma parity.
    groups: Vec<Groups>,
    timing: Option<Option<Timing>>,
    /// Which luma image is this frame's, and which previous histogram is
    /// read.
    parity: usize,
    histogram_parity: usize,
    /// Optical flow frames since the last reset.
    flow_frame: u32,
    /// A frame was skipped (nothing generated): the next one resets.
    skipped: bool,
}

impl FsrFrameGen {
    /// Notes a drawn frame no frame was generated for: the next generated
    /// frame starts the history over (its optical flow has no last frame).
    #[doc(hidden)]
    pub fn skip(&mut self) {
        self.skipped = true;
    }

    /// Records one generated frame from `input` into a command buffer to
    /// submit after this frame's own (and the UI's).
    #[doc(hidden)]
    pub fn generate(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &FgInput<'_>,
    ) -> Option<wgpu::CommandBuffer> {
        let render = (input.depth.texture().width(), input.depth.texture().height());
        let display = (input.current.width(), input.current.height());
        let multisampled = input.depth.texture().sample_count() > 1;
        if self.pipelines.as_ref().is_none_or(|p| p.multisampled != multisampled) {
            self.pipelines = Some(Pipelines::new(device, multisampled));
            self.groups.clear();
        }
        let mut reset = input.reset || std::mem::take(&mut self.skipped);
        if self
            .images
            .as_ref()
            .is_none_or(|i| i.render != render || i.display != display)
        {
            let images = Images::new(device, render, display);
            let (bytes, slots) = images.steps();
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fg steps"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, &bytes);
            self.steps = Some((buffer, slots));
            self.images = Some(images);
            self.groups.clear();
            reset = true;
        }
        let constants = self
            .constants
            .get_or_insert_with(|| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fg constants"),
                    size: std::mem::size_of::<Constants>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .clone();
        self.parity = 1 - self.parity;
        self.flow_frame = if reset { 0 } else { self.flow_frame.saturating_add(1) };
        let sources = Sources {
            previous: input.previous.clone(),
            current: input.current.clone(),
            ui: input.ui.clone(),
            output: input.output.clone(),
            depth: input.depth.clone(),
            velocity: input.velocity.clone(),
            parity: self.parity,
        };
        let index = match self.groups.iter().position(|g| g.sources == sources) {
            Some(i) => i,
            None => {
                if self.groups.len() >= 2 {
                    self.groups.remove(0);
                }
                let groups = self.make_groups(device, sources, &constants)?;
                self.groups.push(groups);
                self.groups.len() - 1
            }
        };
        let (Some(p), Some(i), Some((steps, slots))) = (&self.pipelines, &self.images, &self.steps) else {
            return None;
        };
        let g = &self.groups[index];
        // The constants.
        let (near, far) = input.planes;
        let (render_w, render_h) = (render.0 as f32, render.1 as f32);
        let tan_y = (input.fov_y * 0.5).tan();
        let tan_x = tan_y * render_w / render_h.max(1.0);
        let [d0, d1] = device_to_view(near, far);
        let c = Constants {
            inv_view_proj: input.jittered.inverse().to_cols_array_2d(),
            view_proj: input.current_camera.to_cols_array_2d(),
            previous_view_proj: input.previous_camera.to_cols_array_2d(),
            device_to_view: [d0, d1, tan_x, tan_y],
            sizes: [render_w, render_h, display.0 as f32, display.1 as f32],
            misc: [
                if input.current.format().is_srgb() { 1.0 } else { 0.0 },
                if reset { 1.0 } else { 0.0 },
                tan_x,
                self.flow_frame as f32,
            ],
            flow: [(display.0 / BLOCK) as f32, (display.1 / BLOCK) as f32, 0.0, 0.0],
        };
        queue.write_buffer(&constants, 0, bytemuck::bytes_of(&c));
        let timing = self.timing.get_or_insert_with(|| Timing::new(device, queue)).as_ref();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fsr frame generation"),
        });
        // Everything cleared first (the original clears just before each
        // use; nothing reads these between).
        encoder.clear_buffer(&i.histogram, 0, None);
        encoder.clear_buffer(&i.reconstructed_previous_depth, 0, None);
        if reset {
            for b in [
                &i.scd_temp,
                &i.scd_output,
                &i.previous_histogram[0],
                &i.previous_histogram[1],
            ] {
                encoder.clear_buffer(b, 0, None);
            }
        }
        if !reset {
            for b in [&i.game[0], &i.game[1], &i.flow[0], &i.flow[1], &i.interpolated_depth] {
                encoder.clear_buffer(b, 0, None);
            }
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fsr frame generation"),
                timestamp_writes: timing.map(|t| wgpu::ComputePassTimestampWrites {
                    query_set: &t.queries,
                    beginning_of_pass_write_index: Some(0),
                    end_of_pass_write_index: Some(1),
                }),
            });
            let groups = |size: (u32, u32), x: u32, y: u32| (size.0.div_ceil(x).max(1), size.1.div_ceil(y).max(1));
            let mut run = |n: usize, group: &wgpu::BindGroup, slot: u32, size: (u32, u32, u32)| {
                pass.set_pipeline(&p.pipelines[n]);
                pass.set_bind_group(0, group, &[slot * STEP_STRIDE as u32]);
                pass.dispatch_workgroups(size.0, size.1, size.2);
            };
            let _ = steps;
            // 1. Optical flow.
            let d = groups(display, 8, 8);
            run(pass::LUMA, &g.luma, slots.none, (d.0, d.1, 1));
            for (l, group) in g.pyramid.iter().enumerate() {
                let s = groups(i.luma_sizes[l + 1], 8, 8);
                run(pass::PYRAMID, group, slots.pyramid[l], (s.0, s.1, 1));
            }
            let strata = (display.0 / 4) / 3;
            run(
                pass::SCD_HISTOGRAM,
                &g.scd_histogram,
                slots.none,
                (strata.div_ceil(32).max(1), 16, 9),
            );
            run(
                pass::SCD_DIVERGENCE,
                &g.scd_divergence[self.histogram_parity],
                slots.none,
                (9, 3, 1),
            );
            for l in (0..LEVELS).rev() {
                let (w, h) = i.luma_sizes[l];
                let x = ((w.div_ceil(4) * 16).div_ceil(64)).max(1);
                run(pass::SEARCH, &g.search[l], slots.flow[l], (x, h.div_ceil(16).max(1), 1));
                let f = groups(i.flow_sizes[l], 16, 4);
                run(pass::FILTER, &g.filter[l], slots.flow[l], (f.0, f.1, 1));
                if let Some(scale) = &g.scale[l] {
                    let s = groups(i.flow_sizes[l - 1], 4, 4);
                    run(pass::SCALE, scale, slots.flow[l], (s.0, s.1, 1));
                }
            }
            // 2. Frame interpolation.
            let r = groups(render, 8, 8);
            run(
                pass::RECONSTRUCT_AND_DILATE,
                &g.reconstruct_and_dilate,
                slots.none,
                (r.0, r.1, 1),
            );
            run(pass::SETUP, &g.setup, slots.none, (r.0, r.1, 1));
            if !reset {
                run(
                    pass::RECONSTRUCT_PREVIOUS_DEPTH,
                    &g.reconstruct_previous_depth,
                    slots.none,
                    (r.0, r.1, 1),
                );
                run(pass::GAME_FIELD, &g.game_field, slots.none, (r.0, r.1, 1));
                for (m, group) in g.vector_pyramid.iter().enumerate() {
                    let s = groups(level_size(render, m + 1), 8, 8);
                    run(pass::VECTOR_PYRAMID, group, slots.vector[m], (s.0, s.1, 1));
                }
                let f = groups((display.0 / BLOCK, display.1 / BLOCK), 8, 8);
                run(pass::FLOW_FIELD, &g.flow_field, slots.none, (f.0, f.1, 1));
                run(pass::DISOCCLUSION, &g.disocclusion, slots.none, (r.0, r.1, 1));
            }
            run(pass::INTERPOLATE, &g.interpolate, slots.none, (d.0, d.1, 1));
            for (m, group) in g.inpainting_pyramid.iter().enumerate() {
                let s = groups(level_size(display, m + 1), 8, 8);
                run(pass::INPAINTING_PYRAMID, group, slots.inpaint[m], (s.0, s.1, 1));
            }
            run(pass::INPAINT, &g.inpaint, slots.none, (d.0, d.1, 1));
        }
        self.histogram_parity = 1 - self.histogram_parity;
        if let Some(t) = timing {
            t.record(&mut encoder);
        }
        let buffer = encoder.finish();
        Some(buffer)
    }

    /// After the generator's command buffer was submitted: reads back its
    /// GPU time when the readback buffer is free.
    #[doc(hidden)]
    pub fn submitted(&self) {
        if let Some(Some(t)) = &self.timing {
            t.read_back();
        }
    }

    /// The generator's mean GPU time per generated frame (ms) since the
    /// last call, and how many frames that covers.
    pub(crate) fn take_gpu(&self) -> (f64, u32) {
        let Some(Some(t)) = &self.timing else {
            return (0.0, 0);
        };
        let Ok(mut m) = t.measured.lock() else {
            return (0.0, 0);
        };
        let taken = *m;
        *m = (0.0, 0);
        (if taken.1 > 0 { taken.0 / f64::from(taken.1) } else { 0.0 }, taken.1)
    }

    /// Counts its images and buffers as frame targets.
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        if let Some(i) = &self.images {
            i.tally_memory(t);
        }
    }

    fn make_groups(&self, device: &wgpu::Device, sources: Sources, constants: &wgpu::Buffer) -> Option<Groups> {
        let (p, i, (steps, slots)) = (self.pipelines.as_ref()?, self.images.as_ref()?, self.steps.as_ref()?);
        let step = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: steps,
            offset: 0,
            size: wgpu::BufferSize::new(std::mem::size_of::<Step>() as u64),
        });
        let group = |n: usize, label: &str, resources: Vec<wgpu::BindingResource<'_>>| {
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: constants.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: step.clone(),
                },
            ];
            entries.extend(
                resources
                    .into_iter()
                    .enumerate()
                    .map(|(k, resource)| wgpu::BindGroupEntry {
                        binding: k as u32 + 2,
                        resource,
                    }),
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &p.layouts[n],
                entries: &entries,
            })
        };
        use wgpu::BindingResource::{Sampler as S, TextureView as T};
        let k = sources.parity;
        let other = 1 - k;
        let previous = sources.previous.create_view(&Default::default());
        let current = sources.current.create_view(&Default::default());
        let ui = sources.ui.create_view(&Default::default());
        let output = sources.output.create_view(&Default::default());
        fn b(buffer: &wgpu::Buffer) -> wgpu::BindingResource<'_> {
            buffer.as_entire_binding()
        }
        let _ = slots;
        let luma = group(
            pass::LUMA,
            "fg luma",
            vec![T(&current), T(&i.luma[k][0]), T(&i.luma_float[0])],
        );
        let pyramid = (1..LEVELS)
            .map(|l| {
                group(
                    pass::PYRAMID,
                    "fg luma pyramid",
                    vec![T(&i.luma_float[l - 1]), T(&i.luma[k][l]), T(&i.luma_float[l])],
                )
            })
            .collect();
        let scd_histogram = group(
            pass::SCD_HISTOGRAM,
            "fg scene change histogram",
            vec![T(&i.luma[k][0]), b(&i.histogram)],
        );
        let scd_divergence = std::array::from_fn(|h| {
            group(
                pass::SCD_DIVERGENCE,
                "fg scene change",
                vec![
                    b(&i.histogram),
                    b(&i.previous_histogram[h]),
                    b(&i.previous_histogram[1 - h]),
                    b(&i.scd_temp),
                    b(&i.scd_output),
                ],
            )
        });
        let search = (0..LEVELS)
            .map(|l| {
                // The top level has no prediction: any image stands in.
                let prediction = if l + 1 < LEVELS {
                    &i.predicted[l]
                } else {
                    &i.filtered[l]
                };
                group(
                    pass::SEARCH,
                    "fg flow search",
                    vec![
                        T(&i.luma[k][l]),
                        T(&i.luma[other][l]),
                        T(prediction),
                        T(&i.searched[l]),
                        b(&i.scd_output),
                    ],
                )
            })
            .collect();
        let filter = (0..LEVELS)
            .map(|l| {
                group(
                    pass::FILTER,
                    "fg flow filter",
                    vec![T(&i.searched[l]), T(&i.filtered[l])],
                )
            })
            .collect();
        let scale = (0..LEVELS)
            .map(|l| {
                (l > 0).then(|| {
                    group(
                        pass::SCALE,
                        "fg flow scale",
                        vec![
                            T(&i.luma[k][l]),
                            T(&i.luma[other][l]),
                            T(&i.filtered[l]),
                            T(&i.predicted[l - 1]),
                            b(&i.scd_output),
                        ],
                    )
                })
            })
            .collect();
        let reconstruct_and_dilate = group(
            pass::RECONSTRUCT_AND_DILATE,
            "fg reconstruct and dilate",
            vec![
                T(&sources.depth),
                T(&sources.velocity),
                T(&i.dilated_depth),
                T(&i.dilated_motion),
                b(&i.reconstructed_previous_depth),
            ],
        );
        let setup = group(
            pass::SETUP,
            "fg setup",
            vec![b(&i.counters), T(&i.disocclusion), b(&i.scd_output)],
        );
        let reconstruct_previous_depth = group(
            pass::RECONSTRUCT_PREVIOUS_DEPTH,
            "fg reconstruct previous depth",
            vec![T(&i.dilated_depth), T(&i.dilated_motion), b(&i.interpolated_depth)],
        );
        let game_field = group(
            pass::GAME_FIELD,
            "fg game motion field",
            vec![
                T(&i.dilated_depth),
                T(&i.dilated_motion),
                T(&previous),
                T(&current),
                S(&p.sampler),
                b(&i.game[0]),
                b(&i.game[1]),
            ],
        );
        let vector_pyramid = (0..slots.vector.len())
            .map(|m| {
                let below = if m == 0 {
                    &i.no_level
                } else {
                    &i.vector_pyramid.levels[m - 1]
                };
                group(
                    pass::VECTOR_PYRAMID,
                    "fg game motion pyramid",
                    vec![b(&i.game[0]), b(&i.game[1]), T(below), T(&i.vector_pyramid.levels[m])],
                )
            })
            .collect();
        let flow_field = group(
            pass::FLOW_FIELD,
            "fg flow field",
            vec![
                T(&i.filtered[0]),
                T(&previous),
                T(&current),
                S(&p.sampler),
                b(&i.flow[0]),
                b(&i.flow[1]),
            ],
        );
        let disocclusion = group(
            pass::DISOCCLUSION,
            "fg disocclusion",
            vec![
                b(&i.game[0]),
                b(&i.game[1]),
                T(&i.vector_pyramid.all),
                b(&i.interpolated_depth),
                b(&i.reconstructed_previous_depth),
                T(&i.dilated_depth),
                T(&i.disocclusion),
            ],
        );
        let interpolate = group(
            pass::INTERPOLATE,
            "fg interpolate",
            vec![
                b(&i.game[0]),
                b(&i.game[1]),
                T(&i.vector_pyramid.all),
                b(&i.flow[0]),
                b(&i.flow[1]),
                T(&i.disocclusion),
                T(&previous),
                T(&current),
                S(&p.sampler),
                b(&i.counters),
                T(&i.generated),
            ],
        );
        let inpainting_pyramid = (0..slots.inpaint.len())
            .map(|m| {
                let below = if m == 0 {
                    &i.no_level
                } else {
                    &i.inpainting_pyramid.levels[m - 1]
                };
                group(
                    pass::INPAINTING_PYRAMID,
                    "fg inpainting pyramid",
                    vec![T(&i.generated), T(below), T(&i.inpainting_pyramid.levels[m])],
                )
            })
            .collect();
        let inpaint = group(
            pass::INPAINT,
            "fg inpaint",
            vec![T(&i.generated), T(&i.inpainting_pyramid.all), T(&ui), T(&output)],
        );
        let _ = (
            &i.vector_pyramid.texture,
            &i.vector_pyramid.sizes,
            &i.inpainting_pyramid.texture,
        );
        Some(Groups {
            sources,
            luma,
            pyramid,
            scd_histogram,
            scd_divergence,
            search,
            filter,
            scale,
            reconstruct_and_dilate,
            setup,
            reconstruct_previous_depth,
            game_field,
            vector_pyramid,
            flow_field,
            disocclusion,
            interpolate,
            inpainting_pyramid,
            inpaint,
        })
    }
}

/// View-depth factors for a reversed-depth projection with near and far
/// planes (far may be infinite): view depth = `[1] / (device - [0])`.
fn device_to_view(near: f32, far: f32) -> [f32; 2] {
    if far.is_finite() && far > near {
        let r = near / (far - near);
        [-r, near * far / (far - near)]
    } else {
        [0.0, near]
    }
}

impl Timing {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("fg timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fg timestamps"),
            size: 16,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fg timestamps readback"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            queries,
            resolve,
            readback,
            period: queue.get_timestamp_period(),
            pending: Default::default(),
            copied: Default::default(),
            measured: Default::default(),
        })
    }

    /// Resolves this frame's timestamps, and copies them for reading when
    /// the last readback is done.
    fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        if !self.pending.load(std::sync::atomic::Ordering::Acquire) {
            encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, 16);
            self.copied.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    /// Starts reading the copied timestamps back (when none is in flight).
    fn read_back(&self) {
        if !self.copied.swap(false, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        self.pending.store(true, std::sync::atomic::Ordering::Release);
        let pending = self.pending.clone();
        let measured = self.measured.clone();
        let readback = self.readback.clone();
        let period = f64::from(self.period);
        self.readback.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            if result.is_ok() {
                let ms = match readback.slice(..).get_mapped_range() {
                    Ok(data) => {
                        let t: [u64; 2] = bytemuck::pod_read_unaligned(&data[..16]);
                        t[1].saturating_sub(t[0]) as f64 * period / 1e6
                    }
                    Err(_) => 0.0,
                };
                readback.unmap();
                if ms > 0.0
                    && ms < 1000.0
                    && let Ok(mut m) = measured.lock()
                {
                    m.0 += ms;
                    m.1 += 1;
                }
            }
            pending.store(false, std::sync::atomic::Ordering::Release);
        });
    }
}

#[cfg(test)]
mod tests {
    fn validate(label: &str, source: &str) {
        let module =
            naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{label}: {}", e.emit_to_string(source)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{label}: {e:?}"));
    }

    #[test]
    fn every_pass_parses_and_validates() {
        for multisampled in [false, true] {
            for (label, source, _, _) in super::passes(multisampled) {
                validate(label, &source);
            }
        }
    }

    #[test]
    fn the_constants_match_the_shader_struct_size() {
        assert_eq!(std::mem::size_of::<super::Constants>(), 256);
        assert_eq!(std::mem::size_of::<super::Step>(), 32);
    }

    #[test]
    fn the_flow_grid_halves_rounding_up() {
        let i = (1920u32.div_ceil(8), 1080u32.div_ceil(8));
        assert_eq!(i, (240, 135));
        assert_eq!((i.0.div_ceil(2), i.1.div_ceil(2)), (120, 68));
    }
}
