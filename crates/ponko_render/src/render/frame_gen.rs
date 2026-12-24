//! Frame generation (`Graphics::set_frame_generation`): one generated
//! frame shown between each two the game draws, so the window shows twice
//! as many as are drawn.
//!
//! The frame is drawn as usual, except that the 3D picture and the UI go
//! into images of their own instead of the window's. Then:
//!
//! 1. The generator (a back end: MetalFX's frame interpolator on macOS,
//!    AMD's FSR frame generation ported to WGSL elsewhere, `fsr_fg.rs`)
//!    makes the picture halfway between the last frame's 3D picture and
//!    this one's, from both, this frame's depth and motion and the camera,
//!    and lays this frame's UI over it (so text and the HUD never smear).
//!    It is copied into the window's image and presented.
//! 2. The window's next image is taken, this frame's 3D picture and UI are
//!    composed into it, and it is presented.
//!
//! Both are presented with vsync (frame generation turns it on while it
//! runs), so the display shows them on consecutive refreshes: at a drawn
//! rate of half the display's, evenly. The drawn frame reaches the screen
//! one refresh later than without frame generation, after the generated
//! one. The first frame, or the first after a camera cut or a resize, has
//! nothing to generate from and is shown alone.
//!
//! The back ends share one interface (`Renderer3D::generate_frame`): the
//! two 3D pictures, the UI image, the output, the camera and the time
//! between the frames; the motion and depth are the 3D renderer's own.

use crate::render::shader_code::ShaderDevice as _;
use web_time::Instant;

/// The images a generated frame is made from and into, for one window
/// size and format.
struct Images {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    /// This frame's 3D picture and the last frame's, alternating.
    scene: [wgpu::Texture; 2],
    scene_views: [wgpu::TextureView; 2],
    /// This frame's UI, over a transparent background (premultiplied by
    /// the sprites' alpha blending).
    ui: wgpu::Texture,
    ui_view: wgpu::TextureView,
    /// Where the generator writes.
    output: wgpu::Texture,
    /// `compose[i]` reads `scene[i]` and the UI; `copy` reads `output`.
    compose: [wgpu::BindGroup; 2],
    copy: wgpu::BindGroup,
}

/// The compose and copy passes, made for one output format.
struct Passes {
    format: wgpu::TextureFormat,
    compose_layout: wgpu::BindGroupLayout,
    copy_layout: wgpu::BindGroupLayout,
    compose: wgpu::RenderPipeline,
    copy: wgpu::RenderPipeline,
}

/// The window renderer's frame generation state.
#[derive(Default)]
pub(crate) struct FrameGen {
    /// What the game asked for.
    pub asked: bool,
    /// Whether this device can generate frames, asked once.
    supported: Option<bool>,
    /// Whether AMD's generator (`fsr_fg.rs`) makes the frames rather than
    /// MetalFX's.
    fsr: bool,
    images: Option<Images>,
    passes: Option<Passes>,
    /// Which of the two scene images this frame draws into.
    current: usize,
    /// Whether the other scene image holds the last frame's picture.
    has_previous: bool,
    /// When the last frame was drawn (the time between two frames).
    last: Option<Instant>,
    /// Frames drawn and frames shown with frame generation on (the shown
    /// ones include the generated ones), since it was turned on.
    pub drawn: u64,
    pub shown: u64,
    /// Whether the last frame showed a generated frame.
    pub generated_last: bool,
}

/// Composes this frame's 3D picture and UI (`fs_compose`, the UI's
/// premultiplied color over the picture), or copies an image
/// (`fs_copy`).
const SHADER: &str = r"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var ui: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_compose(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let over = textureLoad(ui, p, 0);
    return vec4<f32>(over.rgb + textureLoad(picture, p, 0).rgb * (1.0 - over.a), 1.0);
}

@fragment
fn fs_copy(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(picture, vec2<i32>(at.xy), 0).rgb, 1.0);
}
";

impl FrameGen {
    /// Whether this device can generate frames (asked once).
    /// MetalFX's interpolator where it runs (macOS), else AMD's generator
    /// where the GPU has compute shaders; `PONKO_FRAME_GENERATION=fsr`
    /// picks AMD's where both run.
    #[doc(hidden)]
    pub fn supported(&mut self, device: &wgpu::Device) -> bool {
        if let Some(s) = self.supported {
            return s;
        }
        let force_fsr = std::env::var("PONKO_FRAME_GENERATION").is_ok_and(|v| v.eq_ignore_ascii_case("fsr"));
        let metalfx = !force_fsr && crate::render::metalfx::interpolation_support(device).is_ok();
        let fsr = !metalfx && crate::render::fsr_fg::support(device).is_ok();
        self.fsr = fsr;
        self.supported = Some(metalfx || fsr);
        metalfx || fsr
    }

    /// Whether AMD's generator makes the frames (after `supported`).
    pub(crate) fn uses_fsr(&self) -> bool {
        self.fsr
    }

    /// The window format the images were made for.
    #[doc(hidden)]
    pub fn format(&self) -> Option<wgpu::TextureFormat> {
        self.images.as_ref().map(|i| i.format)
    }

    /// Forgets the last frame's picture: the next frame is shown alone.
    #[doc(hidden)]
    pub fn reset(&mut self) {
        self.has_previous = false;
    }

    /// The images for a `size` window in `format`, made when first needed
    /// and again when either changes (forgetting the last picture).
    /// `None` where the generator's output can't be made.
    #[doc(hidden)]
    pub fn prepare(&mut self, device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) -> bool {
        if self
            .images
            .as_ref()
            .is_some_and(|i| i.size == size && i.format == format)
        {
            return true;
        }
        self.has_previous = false;
        self.images = None;
        if self.passes.as_ref().is_none_or(|p| p.format != format) {
            self.passes = Some(Passes::new(device, format));
        }
        let Some(passes) = &self.passes else {
            return false;
        };
        self.images = Images::new(device, passes, size, format, self.fsr);
        self.images.is_some()
    }

    /// The image this frame's 3D picture is drawn into.
    pub(crate) fn scene_view(&self) -> Option<&wgpu::TextureView> {
        self.images.as_ref().map(|i| &i.scene_views[self.current])
    }

    /// The image this frame's UI is drawn into (cleared to transparent).
    #[doc(hidden)]
    pub fn ui_view(&self) -> Option<&wgpu::TextureView> {
        self.images.as_ref().map(|i| &i.ui_view)
    }

    /// The textures a generated frame is made from and into: the last
    /// picture, this one, the UI and the output. `None` without a last
    /// picture.
    #[doc(hidden)]
    pub fn sources(&self) -> Option<(&wgpu::Texture, &wgpu::Texture, &wgpu::Texture, &wgpu::Texture)> {
        let i = self.images.as_ref().filter(|_| self.has_previous)?;
        Some((&i.scene[1 - self.current], &i.scene[self.current], &i.ui, &i.output))
    }

    /// The seconds since the last drawn frame (0.0 for the first), and
    /// notes this one.
    pub(crate) fn delta_time(&mut self) -> f32 {
        let now = Instant::now();
        let dt = self.last.map_or(0.0, |l| now.duration_since(l).as_secs_f32());
        self.last = Some(now);
        dt
    }

    /// Records the copy of the generated frame into `view`.
    pub(crate) fn record_generated(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        if let (Some(i), Some(p)) = (&self.images, &self.passes) {
            pass(encoder, view, &p.copy, &i.copy, "generated frame");
        }
    }

    /// Records this frame's 3D picture and UI composed into `view`.
    pub(crate) fn record_drawn(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        self.record_drawn_of(encoder, view, false);
    }

    /// [`record_drawn`](Self::record_drawn) for the last frame instead of
    /// this one (`previous`), after [`advance`](Self::advance): the drawn
    /// image presented at the start of the next frame.
    pub(crate) fn record_drawn_of(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, previous: bool) {
        if let (Some(i), Some(p)) = (&self.images, &self.passes) {
            let index = if previous { 1 - self.current } else { self.current };
            pass(encoder, view, &p.compose, &i.compose[index], "drawn frame");
        }
    }

    /// After the frame: this picture becomes the last one.
    #[doc(hidden)]
    pub fn advance(&mut self) {
        self.current = 1 - self.current;
        self.has_previous = true;
    }

    /// Counts the images (frame targets).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        if let Some(i) = &self.images {
            for s in &i.scene {
                t.texture(C::FrameTargets, "frame generation picture", s);
            }
            t.texture(C::FrameTargets, "frame generation ui", &i.ui);
            t.texture(C::FrameTargets, "frame generation output", &i.output);
        }
    }

    /// The generated frame's output (the debug screenshot reads it).
    #[doc(hidden)]
    pub fn output(&self) -> Option<&wgpu::Texture> {
        self.images.as_ref().map(|i| &i.output)
    }
}

/// A full-screen pass into `view`.
fn pass(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
    label: &'static str,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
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
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}

impl Passes {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let compose_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame generation compose"),
            entries: &[entry(0), entry(1)],
        });
        let copy_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame generation copy"),
            entries: &[entry(0)],
        });
        let module = crate::render::shader_code::ShaderCode::new(device, Some("frame generation"), SHADER);
        let pipeline = |layout: &wgpu::BindGroupLayout, entry: &str| {
            let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("frame generation"),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("frame generation"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            format,
            compose: pipeline(&compose_layout, "fs_compose"),
            copy: pipeline(&copy_layout, "fs_copy"),
            compose_layout,
            copy_layout,
        }
    }
}

impl Images {
    fn new(
        device: &wgpu::Device,
        passes: &Passes,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        fsr: bool,
    ) -> Option<Self> {
        let image = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let scene = [image("frame generation picture"), image("frame generation picture")];
        let ui = image("frame generation ui");
        let output = if fsr {
            fsr_output_texture(device, size)
        } else {
            output_texture(device, size, format, &scene[0])?
        };
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_views = [view(&scene[0]), view(&scene[1])];
        let ui_view = view(&ui);
        let compose = |i: usize| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("frame generation compose"),
                layout: &passes.compose_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&scene_views[i]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&ui_view),
                    },
                ],
            })
        };
        let copy = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame generation copy"),
            layout: &passes.copy_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view(&output)),
            }],
        });
        Some(Self {
            size,
            format,
            compose: [compose(0), compose(1)],
            copy,
            scene,
            scene_views,
            ui,
            ui_view,
            output,
        })
    }
}

/// AMD's generator's output: four half floats (linear), written by a
/// compute pass and copied into the window's image.
fn fsr_output_texture(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("frame generation output"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The generator's output: written by MetalFX on macOS (a Metal texture
/// with the usage it writes with); elsewhere there is no generator.
#[cfg(target_os = "macos")]
fn output_texture(
    device: &wgpu::Device,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    like: &wgpu::Texture,
) -> Option<wgpu::Texture> {
    use crate::render::metalfx as fx;
    fx::make_metal_texture(
        device,
        size,
        format,
        fx::pixel_format(like)?,
        fx::INTERPOLATION_OUTPUT_USAGE,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        "frame generation output",
    )
}

#[cfg(not(target_os = "macos"))]
fn output_texture(_: &wgpu::Device, _: (u32, u32), _: wgpu::TextureFormat, _: &wgpu::Texture) -> Option<wgpu::Texture> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_compose_and_copy_shader_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(super::SHADER).expect("the shader parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the shader validates");
    }

    #[test]
    fn a_new_generator_has_no_last_picture_until_a_frame_is_drawn() {
        let mut fg = super::FrameGen::default();
        assert!(fg.sources().is_none());
        assert_eq!(fg.delta_time(), 0.0);
        fg.advance();
        fg.reset();
        assert!(fg.sources().is_none());
    }
}
