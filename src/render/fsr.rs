//! AMD FidelityFX Super Resolution 3.1 (`Upscaler::Fsr`): the temporal
//! upscaler of AMD's FSR SDK, its shaders ported to WGSL, so it runs on
//! every backend with compute shaders (Vulkan, Direct3D 12, Metal), on any
//! vendor's GPU.
//!
//! It takes the same inputs as the platform's temporal upscaler (see
//! `metalfx.rs`): the tone mapped frame at the render size, drawn with the
//! engine's sub-pixel jitter (Halton 2, 3), the scene depth and the moved
//! models' motion, the camera now and last frame, the renderer's reactive
//! mask, and a history reset on camera cuts, teleports and size changes.
//! Its passes, in the order the SDK runs them (see the `.wgsl` files):
//!
//! 1. prepare inputs: depth dilation, motion vectors (worked out from the
//!    depth and the cameras, plus the models' own), the previous frame's
//!    depth reprojected, luma;
//! 2. pyramid: the farthest depth at half size, and the shading change
//!    pyramid (signed luma change against last frame);
//! 3. shading change;
//! 4. prepare reactivity: disocclusion, motion divergence, the reactive
//!    mask dilated, accumulation, thin-feature locks;
//! 5. luma instability;
//! 6. accumulate: Lanczos upsampling, history reprojection and
//!    rectification, at the window's size;
//! 7. RCAS sharpening, written into the frame's output (a render pass, so
//!    sRGB outputs need no storage use).
//!
//! The shaders are a port of the FSR 3.1.6 upscaler of AMD's FSR SDK
//! 2.4.0 (checked 2026-12-03), whose shader sources AMD licenses under MIT;
//! the notice is at the top of `fsr/common.wgsl` and in the engine's
//! `NOTICE`. FSR 4 (the SDK's machine-learning upscaler) is
//! a binary-only library for AMD GPUs and is not used. Nothing is linked or
//! loaded at run time.

use glam::Mat4;

/// The shaders: the shared prelude and one file per pass.
const COMMON: &str = include_str!("fsr/common.wgsl");
const PREPARE_INPUTS: &str = include_str!("fsr/prepare_inputs.wgsl");
const PYRAMID: &str = include_str!("fsr/pyramid.wgsl");
const SHADING_CHANGE: &str = include_str!("fsr/shading_change.wgsl");
const PREPARE_REACTIVITY: &str = include_str!("fsr/prepare_reactivity.wgsl");
const LUMA_INSTABILITY: &str = include_str!("fsr/luma_instability.wgsl");
const ACCUMULATE: &str = include_str!("fsr/accumulate.wgsl");
const RCAS: &str = include_str!("fsr/rcas.wgsl");
/// Clears the new locks before the reactivity pass scatters into them.
const CLEAR_LOCKS: &str = "
@group(0) @binding(1) var new_locks: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_clear_locks(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if is_on_screen(p, upscale_size()) {
        textureStore(new_locks, p, vec4<f32>(0.0));
    }
}
";

/// The render scales FSR is made for: up to three times the render size.
pub(crate) const RENDER_SCALE_RANGE: (f32, f32) = (1.0 / 3.0, 1.0);

/// Whether FSR upscales a `render`-wide picture to `window`: within
/// [`RENDER_SCALE_RANGE`], counting a render size rounded down from the
/// window over the largest factor (2560 / 3 = 853 pixels, a factor of
/// 3.0012) as in range.
pub(crate) fn takes(window: u32, render: u32) -> bool {
    let (low, high) = RENDER_SCALE_RANGE;
    let render = render.max(1) as f32;
    let window = window as f32;
    render <= window * high + 1e-3 && render + 1.0 > window * low
}

/// RCAS sharpness, 0 (off) to 1: the SDK's default, 0.8 for the window's
/// own resolution, as the SDK's samples set it.
const SHARPNESS: f32 = 0.8;

/// Why FSR can't run on `device` (`Err`), or `Ok`.
pub(crate) fn support(device: &wgpu::Device) -> Result<(), &'static str> {
    let limits = device.limits();
    if limits.max_compute_workgroup_size_x < 8
        || limits.max_compute_invocations_per_workgroup < 64
        || limits.max_storage_textures_per_shader_stage < 3
        || limits.max_storage_buffers_per_shader_stage < 1
    {
        return Err("the GPU has no compute shaders with storage textures (WebGL2)");
    }
    Ok(())
}

/// What FSR reads this frame.
pub(crate) struct FsrInput<'a> {
    /// The tone mapped frame at the render size.
    pub color: &'a wgpu::Texture,
    /// The scene depth (multisampled or not, reversed: 1 near, 0 far).
    pub depth: &'a wgpu::TextureView,
    /// Moved models' own motion (backward, in UV), resolved.
    pub velocity: &'a wgpu::TextureView,
    /// The renderer's reactive mask (one 8-bit channel), if it makes one.
    pub reactive: Option<&'a wgpu::TextureView>,
    /// The window's size: the output's.
    pub window: (u32, u32),
    pub output_format: wgpu::TextureFormat,
    /// The jittered camera, the same without jitter, and last frame's.
    pub jittered: Mat4,
    pub current: Mat4,
    pub previous: Mat4,
    /// The jitter in render pixels (+x right, +y down), and how many
    /// positions its sequence has.
    pub jitter: [f32; 2],
    pub jitter_phases: u32,
    /// The camera's near and far planes (far may be infinite).
    pub planes: (f32, f32),
    /// Seconds since the last frame.
    pub delta_time: f32,
    /// Drop the history.
    pub reset: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Constants {
    device_to_view: [f32; 4],
    render_size: [f32; 2],
    upscale_size: [f32; 2],
    prev_render_size: [f32; 2],
    prev_upscale_size: [f32; 2],
    jitter: [f32; 2],
    prev_jitter: [f32; 2],
    downscale: [f32; 2],
    frame_index: f32,
    jitter_phases: f32,
    sharpness: f32,
    view_to_meters: f32,
    delta_time: f32,
    velocity_factor: f32,
    accumulation_per_frame: f32,
    min_disocclusion_accumulation: f32,
    reactive_scale: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MotionUniform {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    previous_view_proj: [[f32; 4]; 4],
}

/// FSR's view-depth factors for a reversed-depth projection with `planes`:
/// view depth = `[1] / (device - [0])`.
fn device_to_view((near, far): (f32, f32)) -> [f32; 4] {
    if far.is_finite() && far > near {
        let r = near / (far - near);
        [-r, near * far / (far - near), 1.0, 1.0]
    } else {
        [0.0, near, 1.0, 1.0]
    }
}

/// One kind of binding, for the layouts.
#[derive(Clone, Copy)]
enum B {
    Uniform,
    Sampler,
    /// A texture read with `textureLoad` (any float format).
    Load,
    /// A texture sampled with filtering.
    Filter,
    Depth(bool),
    Storage(wgpu::TextureFormat),
    Buffer(bool),
}

fn layout(device: &wgpu::Device, label: &str, kinds: &[B], visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility,
            ty: match *kind {
                B::Uniform => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                B::Sampler => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                B::Load | B::Filter => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float {
                        filterable: matches!(kind, B::Filter),
                    },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                B::Depth(multisampled) => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                },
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
            },
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &entries,
    })
}

const R32F: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const RGBA16F: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const RGBA8: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The passes' layouts, in pass order (prepare inputs, pyramid, shading
/// change, clear locks, prepare reactivity, luma instability, accumulate),
/// and RCAS's.
fn pass_layouts(device: &wgpu::Device, multisampled: bool) -> ([wgpu::BindGroupLayout; 7], wgpu::BindGroupLayout) {
    use B::*;
    let c = wgpu::ShaderStages::COMPUTE;
    (
        [
            layout(
                device,
                "fsr prepare inputs",
                &[
                    Uniform,
                    Uniform,
                    Depth(multisampled),
                    Load,
                    Load,
                    Storage(R32F),
                    Storage(RGBA16F),
                    Buffer(false),
                    Storage(R32F),
                    Storage(RGBA16F),
                ],
                c,
            ),
            layout(
                device,
                "fsr pyramid",
                &[
                    Uniform,
                    Load,
                    Load,
                    Load,
                    Load,
                    Storage(RGBA16F),
                    Storage(RGBA16F),
                    Storage(RGBA16F),
                    Storage(RGBA16F),
                ],
                c,
            ),
            layout(
                device,
                "fsr shading change",
                &[Uniform, Sampler, Filter, Storage(RGBA16F)],
                c,
            ),
            layout(device, "fsr clear locks", &[Uniform, Storage(R32F)], c),
            layout(
                device,
                "fsr prepare reactivity",
                &[
                    Uniform,
                    Sampler,
                    Load,
                    Load,
                    Buffer(true),
                    Load,
                    Filter,
                    Filter,
                    Load,
                    Storage(RGBA8),
                    Storage(RGBA8),
                    Storage(R32F),
                ],
                c,
            ),
            layout(
                device,
                "fsr luma instability",
                &[
                    Uniform,
                    Sampler,
                    Load,
                    Filter,
                    Filter,
                    Filter,
                    Storage(RGBA16F),
                    Storage(RGBA16F),
                ],
                c,
            ),
            layout(
                device,
                "fsr accumulate",
                &[
                    Uniform,
                    Sampler,
                    Load,
                    Load,
                    Filter,
                    Filter,
                    Filter,
                    Load,
                    Load,
                    Storage(RGBA16F),
                ],
                c,
            ),
        ],
        layout(device, "fsr rcas", &[Uniform, Load], wgpu::ShaderStages::FRAGMENT),
    )
}

/// The pipelines, made for one depth sample count and output format.
struct Pipelines {
    multisampled: bool,
    format: wgpu::TextureFormat,
    layouts: [wgpu::BindGroupLayout; 7],
    rcas_layout: wgpu::BindGroupLayout,
    compute: [wgpu::ComputePipeline; 7],
    rcas: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl Pipelines {
    fn new(device: &wgpu::Device, multisampled: bool, format: wgpu::TextureFormat) -> Self {
        let (layouts, rcas_layout) = pass_layouts(device, multisampled);
        let prepare = if multisampled {
            PREPARE_INPUTS.to_owned()
        } else {
            PREPARE_INPUTS.replace("texture_depth_multisampled_2d", "texture_depth_2d")
        };
        let sources: [(&str, String, &str); 7] = [
            ("fsr prepare inputs", prepare, "cs_prepare_inputs"),
            ("fsr pyramid", PYRAMID.to_owned(), "cs_pyramid"),
            ("fsr shading change", SHADING_CHANGE.to_owned(), "cs_shading_change"),
            ("fsr clear locks", CLEAR_LOCKS.to_owned(), "cs_clear_locks"),
            (
                "fsr prepare reactivity",
                PREPARE_REACTIVITY.to_owned(),
                "cs_prepare_reactivity",
            ),
            (
                "fsr luma instability",
                LUMA_INSTABILITY.to_owned(),
                "cs_luma_instability",
            ),
            ("fsr accumulate", ACCUMULATE.to_owned(), "cs_accumulate"),
        ];
        let compute = std::array::from_fn(|i| {
            let (label, source, entry) = &sources[i];
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{source}").into()),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&layouts[i])],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fsr rcas"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{RCAS}").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fsr rcas"),
            bind_group_layouts: &[Some(&rcas_layout)],
            immediate_size: 0,
        });
        let rcas = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fsr rcas"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_rcas"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fsr linear clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            multisampled,
            format,
            layouts,
            rcas_layout,
            compute,
            rcas,
            sampler,
        }
    }
}

/// FSR's own images for one render and window size. Those kept from frame
/// to frame come in pairs: this frame writes one, reads the other.
struct Images {
    render: (u32, u32),
    upscale: (u32, u32),
    dilated_depth: wgpu::TextureView,
    dilated_motion: wgpu::TextureView,
    reconstructed_depth: wgpu::Buffer,
    farthest_depth: wgpu::TextureView,
    farthest_depth_mip1: wgpu::TextureView,
    shading_pyramid: wgpu::TextureView,
    shading_mips: [wgpu::TextureView; 3],
    shading_change: wgpu::TextureView,
    dilated_reactive: wgpu::TextureView,
    new_locks: wgpu::TextureView,
    luma_instability: wgpu::TextureView,
    luma: [wgpu::TextureView; 2],
    accumulation: [wgpu::TextureView; 2],
    luma_history: [wgpu::TextureView; 2],
    history: [wgpu::TextureView; 2],
    /// A black stand-in for the reactive mask.
    no_mask: wgpu::TextureView,
    textures: Vec<wgpu::Texture>,
}

impl Images {
    fn new(device: &wgpu::Device, render: (u32, u32), upscale: (u32, u32)) -> Self {
        let mut textures = Vec::new();
        let mut image = |label: &str, size: (u32, u32), format, mips: u32| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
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
            let view = texture.create_view(&Default::default());
            let levels: Vec<_> = (0..mips)
                .map(|level| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            textures.push(texture);
            (view, levels)
        };
        let half = (render.0 / 2, render.1 / 2);
        let one = |v: (wgpu::TextureView, Vec<wgpu::TextureView>)| v.0;
        let dilated_depth = one(image("fsr dilated depth", render, R32F, 1));
        let dilated_motion = one(image("fsr dilated motion", render, RGBA16F, 1));
        let farthest_depth = one(image("fsr farthest depth", render, R32F, 1));
        let farthest_depth_mip1 = one(image("fsr farthest depth mip 1", half, RGBA16F, 1));
        let (shading_pyramid, levels) = image("fsr shading change pyramid", half, RGBA16F, 3);
        let shading_mips = [levels[0].clone(), levels[1].clone(), levels[2].clone()];
        let shading_change = one(image("fsr shading change", half, RGBA16F, 1));
        let dilated_reactive = one(image("fsr dilated reactive masks", render, RGBA8, 1));
        let new_locks = one(image("fsr new locks", upscale, R32F, 1));
        let luma_instability = one(image("fsr luma instability", render, RGBA16F, 1));
        let luma = [
            one(image("fsr luma", render, RGBA16F, 1)),
            one(image("fsr luma", render, RGBA16F, 1)),
        ];
        let accumulation = [
            one(image("fsr accumulation", render, RGBA8, 1)),
            one(image("fsr accumulation", render, RGBA8, 1)),
        ];
        let luma_history = [
            one(image("fsr luma history", render, RGBA16F, 1)),
            one(image("fsr luma history", render, RGBA16F, 1)),
        ];
        let history = [
            one(image("fsr history", upscale, RGBA16F, 1)),
            one(image("fsr history", upscale, RGBA16F, 1)),
        ];
        let no_mask = one(image("fsr no reactive mask", (1, 1), RGBA8, 1));
        let reconstructed_depth = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fsr reconstructed previous depth"),
            size: u64::from(render.0.max(1)) * u64::from(render.1.max(1)) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            render,
            upscale,
            dilated_depth,
            dilated_motion,
            reconstructed_depth,
            farthest_depth,
            farthest_depth_mip1,
            shading_pyramid,
            shading_mips,
            shading_change,
            dilated_reactive,
            new_locks,
            luma_instability,
            luma,
            accumulation,
            luma_history,
            history,
            no_mask,
            textures,
        }
    }
}

/// What the bind groups were made from: the inputs' textures.
#[derive(PartialEq)]
struct Sources {
    color: wgpu::Texture,
    depth: wgpu::TextureView,
    velocity: wgpu::TextureView,
    reactive: Option<wgpu::TextureView>,
}

/// One frame parity's bind groups (`[parity]`: frame writes slot `parity`).
struct Groups {
    sources: Sources,
    passes: [[wgpu::BindGroup; 7]; 2],
    rcas: [wgpu::BindGroup; 2],
}

/// Last frame's jitter, render size and window size.
type Previous = ([f32; 2], (u32, u32), (u32, u32));

/// The upscaler's state, kept by the 3D renderer.
#[derive(Default)]
pub(crate) struct Fsr {
    pipelines: Option<Pipelines>,
    images: Option<Images>,
    groups: Option<Groups>,
    constants: Option<wgpu::Buffer>,
    motion: Option<wgpu::Buffer>,
    /// Frames since the last reset (0: this frame starts over).
    frame_index: u32,
    /// Which slot of each pair this frame writes.
    parity: usize,
    /// Last frame's jitter, render and window size.
    previous: Option<Previous>,
    /// Whether it upscales this frame.
    on: bool,
}

impl Fsr {
    /// Makes (or keeps) everything for this frame's `input`, or turns it
    /// off with `None`. Returns whether it upscales this frame.
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: Option<&FsrInput<'_>>) -> bool {
        let Some(input) = input else {
            self.on = false;
            self.previous = None;
            return false;
        };
        let render = (input.color.width(), input.color.height());
        let upscale = input.window;
        let multisampled = input.depth.texture().sample_count() > 1;
        if self
            .pipelines
            .as_ref()
            .is_none_or(|p| p.multisampled != multisampled || p.format != input.output_format)
        {
            self.pipelines = Some(Pipelines::new(device, multisampled, input.output_format));
            self.groups = None;
        }
        let resized = self
            .images
            .as_ref()
            .is_none_or(|i| i.render != render || i.upscale != upscale);
        if resized {
            self.images = Some(Images::new(device, render, upscale));
            self.groups = None;
        }
        let buffer = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 256,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let constants = self.constants.get_or_insert_with(|| buffer("fsr constants")).clone();
        let motion = self.motion.get_or_insert_with(|| buffer("fsr motion")).clone();
        let sources = Sources {
            color: input.color.clone(),
            depth: input.depth.clone(),
            velocity: input.velocity.clone(),
            reactive: input.reactive.cloned(),
        };
        if self.groups.as_ref().is_none_or(|g| g.sources != sources) {
            self.groups = Some(self.make_groups(device, sources, &constants, &motion));
        }
        // Frame bookkeeping: a reset or a new size starts the history over.
        let reset = input.reset || resized || self.previous.is_none();
        self.frame_index = if reset { 0 } else { self.frame_index.saturating_add(1) };
        self.parity = 1 - self.parity;
        let (prev_jitter, prev_render, prev_upscale) = self.previous.unwrap_or((input.jitter, render, upscale));
        let size = |s: (u32, u32)| [s.0 as f32, s.1 as f32];
        let c = Constants {
            device_to_view: device_to_view(input.planes),
            render_size: size(render),
            upscale_size: size(upscale),
            prev_render_size: size(prev_render),
            prev_upscale_size: size(prev_upscale),
            jitter: input.jitter,
            prev_jitter,
            downscale: [render.0 as f32 / upscale.0 as f32, render.1 as f32 / upscale.1 as f32],
            frame_index: self.frame_index as f32,
            jitter_phases: input.jitter_phases.max(1) as f32,
            sharpness: (-(2.0 - 2.0 * SHARPNESS)).exp2(),
            view_to_meters: 1.0,
            delta_time: input.delta_time.clamp(0.0, 1.0),
            velocity_factor: 1.0,
            accumulation_per_frame: 1.0 / 3.0,
            min_disocclusion_accumulation: -1.0 / 3.0,
            reactive_scale: if input.reactive.is_some() { 1.0 } else { 0.0 },
            _pad: 0.0,
        };
        queue.write_buffer(&constants, 0, bytemuck::bytes_of(&c));
        let m = MotionUniform {
            inv_view_proj: input.jittered.inverse().to_cols_array_2d(),
            view_proj: input.current.to_cols_array_2d(),
            previous_view_proj: input.previous.to_cols_array_2d(),
        };
        queue.write_buffer(&motion, 0, bytemuck::bytes_of(&m));
        self.previous = Some((input.jitter, render, upscale));
        self.on = true;
        true
    }

    fn make_groups(
        &self,
        device: &wgpu::Device,
        sources: Sources,
        constants: &wgpu::Buffer,
        motion: &wgpu::Buffer,
    ) -> Groups {
        let (Some(p), Some(i)) = (&self.pipelines, &self.images) else {
            unreachable!("made just before");
        };
        let color = sources.color.create_view(&Default::default());
        let reactive = sources.reactive.clone().unwrap_or_else(|| i.no_mask.clone());
        let group = |layout: &wgpu::BindGroupLayout, label: &str, resources: &[wgpu::BindingResource<'_>]| {
            let entries: Vec<_> = resources
                .iter()
                .enumerate()
                .map(|(n, r)| wgpu::BindGroupEntry {
                    binding: n as u32,
                    resource: r.clone(),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &entries,
            })
        };
        use wgpu::BindingResource::{Sampler, TextureView as T};
        let u = constants.as_entire_binding();
        let passes = std::array::from_fn(|k| {
            let other = 1 - k;
            [
                group(
                    &p.layouts[0],
                    "fsr prepare inputs",
                    &[
                        u.clone(),
                        motion.as_entire_binding(),
                        T(&sources.depth),
                        T(&sources.velocity),
                        T(&color),
                        T(&i.dilated_depth),
                        T(&i.dilated_motion),
                        i.reconstructed_depth.as_entire_binding(),
                        T(&i.farthest_depth),
                        T(&i.luma[k]),
                    ],
                ),
                group(
                    &p.layouts[1],
                    "fsr pyramid",
                    &[
                        u.clone(),
                        T(&i.dilated_motion),
                        T(&i.luma[k]),
                        T(&i.luma[other]),
                        T(&i.farthest_depth),
                        T(&i.farthest_depth_mip1),
                        T(&i.shading_mips[0]),
                        T(&i.shading_mips[1]),
                        T(&i.shading_mips[2]),
                    ],
                ),
                group(
                    &p.layouts[2],
                    "fsr shading change",
                    &[
                        u.clone(),
                        Sampler(&p.sampler),
                        T(&i.shading_pyramid),
                        T(&i.shading_change),
                    ],
                ),
                group(&p.layouts[3], "fsr clear locks", &[u.clone(), T(&i.new_locks)]),
                group(
                    &p.layouts[4],
                    "fsr prepare reactivity",
                    &[
                        u.clone(),
                        Sampler(&p.sampler),
                        T(&i.dilated_motion),
                        T(&i.dilated_depth),
                        i.reconstructed_depth.as_entire_binding(),
                        T(&reactive),
                        T(&i.shading_change),
                        T(&i.accumulation[other]),
                        T(&i.luma[k]),
                        T(&i.dilated_reactive),
                        T(&i.accumulation[k]),
                        T(&i.new_locks),
                    ],
                ),
                group(
                    &p.layouts[5],
                    "fsr luma instability",
                    &[
                        u.clone(),
                        Sampler(&p.sampler),
                        T(&i.dilated_motion),
                        T(&i.dilated_reactive),
                        T(&i.luma[k]),
                        T(&i.luma_history[other]),
                        T(&i.luma_history[k]),
                        T(&i.luma_instability),
                    ],
                ),
                group(
                    &p.layouts[6],
                    "fsr accumulate",
                    &[
                        u.clone(),
                        Sampler(&p.sampler),
                        T(&color),
                        T(&i.dilated_motion),
                        T(&i.luma_instability),
                        T(&i.farthest_depth_mip1),
                        T(&i.dilated_reactive),
                        T(&i.history[other]),
                        T(&i.new_locks),
                        T(&i.history[k]),
                    ],
                ),
            ]
        });
        let rcas = std::array::from_fn(|k| group(&p.rcas_layout, "fsr rcas", &[u.clone(), T(&i.history[k])]));
        Groups { sources, passes, rcas }
    }

    /// Records this frame's upscaling into `encoder`, ending in `view` (the
    /// frame's output). Nothing while it is off.
    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let (true, Some(p), Some(i), Some(g)) = (self.on, &self.pipelines, &self.images, &self.groups) else {
            return;
        };
        let k = self.parity;
        let groups = |size: (u32, u32)| (size.0.div_ceil(8).max(1), size.1.div_ceil(8).max(1));
        let render = groups(i.render);
        let half = groups((i.render.0 / 2, i.render.1 / 2));
        let upscale = groups(i.upscale);
        encoder.clear_buffer(&i.reconstructed_depth, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fsr"),
                timestamp_writes: None,
            });
            for (n, size) in [render, half, half, upscale, render, render, upscale]
                .into_iter()
                .enumerate()
            {
                pass.set_pipeline(&p.compute[n]);
                pass.set_bind_group(0, &g.passes[k][n], &[]);
                pass.dispatch_workgroups(size.0, size.1, 1);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fsr rcas"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&p.rcas);
        pass.set_bind_group(0, &g.rcas[k], &[]);
        pass.draw(0..3, 0..1);
    }

    /// Counts its images as frame targets.
    pub(crate) fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        if let Some(i) = &self.images {
            for texture in &i.textures {
                t.texture(crate::render::memory::MemoryClass::FrameTargets, "fsr", texture);
            }
            t.buffer(
                crate::render::memory::MemoryClass::FrameTargets,
                "fsr reconstructed depth",
                &i.reconstructed_depth,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_third_rounded_down_still_counts_as_in_range() {
        assert!(super::takes(2560, 853));
        assert!(super::takes(1920, 640));
        assert!(super::takes(1920, 1920));
        assert!(super::takes(2560, 1280));
        assert!(!super::takes(2560, 852));
        assert!(!super::takes(1920, 600));
        assert!(!super::takes(1920, 1921));
    }

    use super::*;

    fn validate(label: &str, source: &str) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{label} parses: {}", e.emit_to_string(source)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{label} validates: {e:?}"));
    }

    #[test]
    fn every_pass_parses_and_validates() {
        for (label, source) in [
            ("prepare inputs", PREPARE_INPUTS.to_owned()),
            (
                "prepare inputs, one sample",
                PREPARE_INPUTS.replace("texture_depth_multisampled_2d", "texture_depth_2d"),
            ),
            ("pyramid", PYRAMID.to_owned()),
            ("shading change", SHADING_CHANGE.to_owned()),
            ("clear locks", CLEAR_LOCKS.to_owned()),
            ("prepare reactivity", PREPARE_REACTIVITY.to_owned()),
            ("luma instability", LUMA_INSTABILITY.to_owned()),
            ("accumulate", ACCUMULATE.to_owned()),
            ("rcas", RCAS.to_owned()),
        ] {
            validate(label, &format!("{COMMON}\n{source}"));
        }
    }

    /// The view-depth factors invert the engine's reversed projection.
    #[test]
    fn device_depth_maps_back_to_view_distance() {
        for far in [100.0, f32::INFINITY] {
            let proj = crate::three::reverse_z_perspective(1.0, 1.5, 0.3, far);
            let f = device_to_view((0.3, far));
            for distance in [0.3_f32, 1.0, 17.0, 90.0] {
                let clip = proj * glam::Vec4::new(0.0, 0.0, -distance, 1.0);
                let device = clip.z / clip.w;
                let back = f[1] / (device - f[0]);
                assert!(
                    (back - distance).abs() < distance * 1e-3,
                    "far {far}: {distance} came back as {back}"
                );
            }
        }
    }

    #[test]
    fn the_constants_match_the_shader_struct_size() {
        // 4 + 7 * 2 + 10 floats, as `Fsr` in common.wgsl (16-byte aligned).
        assert_eq!(std::mem::size_of::<Constants>(), 28 * 4);
    }
}
