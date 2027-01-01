//! wgpu setup, textures, and the instanced sprite pass.

use crate::render::shader_code::ShaderDevice as _;
use crate::render::traffic::{self, Counted, MAX_WRITES, NewBuffer, Upload};
use std::sync::Arc;

use glam::Mat4;
#[cfg(feature = "3d")]
use glam::UVec2;
use winit::window::Window;

use super::acquire::{Answer, Next, SwapChain};
use super::batch::{self, DrawList, PanelDraw, SpriteInstance};
use super::timer::GpuTimer;
use super::{FrameStatus, RenderStats, Screenshot};
use crate::color::Color;
use crate::error::Error;

#[path = "startup.rs"]
mod startup;
#[path = "ui_layers.rs"]
mod ui_layers;

#[path = "browser_gpu.rs"]
mod browser_gpu;

#[derive(Clone)]
#[doc(hidden)]
pub struct GpuTexture {
    #[doc(hidden)]
    pub bind_group: wgpu::BindGroup,
    #[doc(hidden)]
    pub texture: wgpu::Texture,
    /// Sampled with hard edges (pixel art).
    #[doc(hidden)]
    pub nearest: bool,
    /// Whether it has mipmaps (made once a 3D material uses it), and
    /// whether they average data (normals, ORM) rather than colors.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub mips: Option<bool>,
}

struct WindowSurface {
    window: Arc<Window>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    /// What the surface's display reports (HDR output) is asked through it.
    adapter: wgpu::Adapter,
    /// The presentation modes the surface offers.
    present_modes: Vec<wgpu::PresentMode>,
}

/// The window's surface as `acquire.rs` drives it.
struct WindowSwapChain<'a> {
    window: &'a mut WindowSurface,
    device: &'a wgpu::Device,
    config: &'a wgpu::SurfaceConfiguration,
    /// A new swap chain may start without HDR metadata.
    resend_hdr: &'a mut bool,
}

impl SwapChain for WindowSwapChain<'_> {
    type Image = wgpu::SurfaceTexture;

    fn acquire(&mut self) -> Answer<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture as Current;
        match self.window.surface.get_current_texture() {
            Current::Success(image) => Answer::Good(image),
            Current::Suboptimal(image) => Answer::Suboptimal(image),
            Current::Outdated => Answer::Outdated,
            Current::Lost => Answer::Lost,
            Current::Occluded => Answer::Occluded,
            Current::Timeout | Current::Validation => Answer::Nothing,
        }
    }

    fn configure(&mut self) {
        self.window.surface.configure(self.device, self.config);
        *self.resend_hdr = true;
    }

    fn recreate(&mut self) -> Result<(), String> {
        let window = self.window.window.clone();
        self.window.surface = self.window.instance.create_surface(window).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(feature = "3d")]
struct Render3DSettings {
    msaa: u32,
    requested_msaa: u32,
    /// The sample counts this GPU can draw the 3D frame with (see
    /// [`msaa_counts`]).
    msaa_counts: MsaaCounts,
    tiled: bool,
}

/// macOS: the display a variable refresh range was read for, and the range
/// (the shortest and longest frame time in seconds; `None` on a fixed-rate
/// display).
#[cfg(all(feature = "3d", target_os = "macos"))]
type AdaptiveRange = (Option<winit::monitor::MonitorHandle>, Option<(f64, f64)>);
#[cfg(feature = "3d")]
#[doc(hidden)]
pub struct WindowRenderSizes {
    backing: UVec2,
    panel: Option<UVec2>,
    scene: (u32, u32),
}

#[cfg(feature = "3d")]
impl std::fmt::Display for WindowRenderSizes {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Backing {}x{}  Panel ", self.backing.x, self.backing.y)?;
        if let Some(panel) = self.panel {
            write!(out, "{}x{}", panel.x, panel.y)?;
        } else {
            out.write_str("unknown")?;
        }
        write!(out, "  3D {}x{}", self.scene.0, self.scene.1)
    }
}

#[doc(hidden)]
pub struct Renderer {
    window_surface: Option<WindowSurface>,
    /// Pixels to a point where there is no window to ask: the host's scale
    /// for an embedded game, else 1.
    host_scale: f32,
    /// Android: the window's surface was destroyed with its native window
    /// while the app is in the background; what makes it again.
    #[cfg(target_os = "android")]
    released_surface: Option<(Arc<Window>, wgpu::Instance, wgpu::Adapter, Vec<wgpu::PresentMode>)>,
    lifecycle: super::surface_lifecycle::SurfaceLifecycle,
    /// The surface changed (see [`surface_event`](Self::surface_event)):
    /// the next 3D frame prepared makes its scene targets and history anew.
    /// Not the frame being drawn, which was prepared before `render` heard
    /// of the change.
    #[cfg(feature = "3d")]
    targets_stale: bool,
    #[cfg(feature = "3d")]
    window_render_scale_cap: f32,
    #[cfg(feature = "3d")]
    logged_window: Option<(UVec2, Option<UVec2>, bool)>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// The format we draw in: the surface's, or its sRGB view where the
    /// surface itself can't be sRGB (browser canvases).
    view_format: wgpu::TextureFormat,
    /// The extra view formats image textures declare: their linear
    /// (non-sRGB) twin, or none where the device can't reinterpret texture
    /// formats (WebGL2), so creating them doesn't fail validation there.
    image_view_formats: &'static [wgpu::TextureFormat],

    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    /// What `camera_buffer` and `ui_camera_buffer` hold: a camera that
    /// didn't move isn't uploaded again.
    camera_mirrors: [traffic::Mirror; 2],
    camera_bind_group: wgpu::BindGroup,
    /// Window-pixel projection for screen-space drawing (UI, text).
    ui_camera_buffer: wgpu::Buffer,
    ui_camera_bind_group: wgpu::BindGroup,
    /// For world-space UI panels: the sprite shader, its layout and the
    /// cameras' layout, a pipeline drawing into render targets (made on
    /// first use), and one camera per panel.
    sprite_shader: crate::render::shader_code::ShaderCode,
    sprite_layout: wgpu::PipelineLayout,
    camera_layout: wgpu::BindGroupLayout,
    panel_pipeline: Option<wgpu::RenderPipeline>,
    panel_cameras: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    /// The 2D views' cameras (`Ctx::views2d`, the main camera's first),
    /// made as views first need them.
    view_cameras2d: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    /// This frame's 2D views (beside `view_cameras2d`), kept between frames.
    sprite_views: Vec<super::views::SpriteView>,
    /// Textures UI groups fading as one image are drawn into
    /// (`DrawList::offscreen`, `ui_layers.rs`), made as first needed and
    /// fitted to their layers, and how many were made.
    ui_layers: Vec<ui_layers::UiLayerSlot>,
    ui_layers_made: u64,
    /// The layers' cameras, one per layer drawn this frame.
    ui_layer_cameras: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    /// Blend modes and sprite materials: their pipelines and bind groups.
    sprite_pipelines: super::sprite_pipelines::SpritePipelines,
    /// 2D lighting's passes, made the first frame lighting is on.
    lights2d: Option<super::lights2d::Lights2D>,
    /// Full-screen looks of 2D games, made when first used.
    post2d: Option<super::post2d::Post>,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    /// The same two for images that repeat: smooth, sharp.
    repeat_samplers: [wgpu::Sampler; 2],
    /// The textures that do.
    repeating: std::collections::HashSet<u32>,
    /// Textures by id; a freed texture's slot goes to the next one made.
    textures: super::gpu_textures::GpuTextures,
    /// CPU-uploaded alpha summaries (masks only where alpha-tested); unknown
    /// GPU-written textures stay conservative.
    #[cfg(feature = "3d")]
    texture_alpha: super::texture_alpha::TextureAlphas,
    /// Converts video frames to RGBA, made when the first one comes.
    #[cfg(all(feature = "video", not(target_arch = "wasm32")))]
    video_yuv: Option<super::video_yuv::YuvToRgba>,

    instance_buffer: wgpu::Buffer,
    /// Capacity of `instance_buffer`, in sprites.
    instance_capacity: usize,
    /// The last frame had more sprites than the device's largest buffer
    /// holds (reported once): none were drawn.
    too_many_sprites: bool,
    /// What `instance_buffer` holds: sprites that didn't change aren't
    /// uploaded again. Forgotten with the buffer it mirrors.
    sprite_mirror: traffic::Mirror,
    /// Gathers a frame's sprite and camera writes into buffers kept from
    /// frame to frame (see `traffic::WriteBatch`).
    sprite_writes: traffic::WriteBatch,

    timer: Option<GpuTimer>,
    /// Why there is no `timer` (no timestamp queries, or the query-set
    /// budget refused one).
    timer_refused: super::report::GpuUntimed,
    /// Whether the GPU is lost, told by the device's callbacks.
    loss: Arc<super::gpu_loss::Loss>,
    /// When the window's surface is configured (see `acquire.rs`).
    acquirer: super::acquire::Acquirer,
    /// The Direct3D 12 shader cache of the device, held here while the
    /// device lives (see `dx12_shaders`).
    #[cfg(windows)]
    dx12_shaders: Option<std::sync::Arc<super::dx12_shaders::Dx12Shaders>>,
    /// Time every frame's passes, whatever the game asks for
    /// ([`set_gpu_timing_every`](Self::set_gpu_timing_every)): the offscreen
    /// renderer of the GPU tests, so a test that asks for timestamps gets
    /// every frame's.
    #[doc(hidden)]
    pub gpu_timing_pinned: bool,
    /// Times the GPU's copies of the asset group and streaming steps'
    /// texture uploads; `None` without timestamp queries.
    upload_timer: Option<super::upload_timer::UploadTimer>,
    /// What this GPU can do and the fallbacks used (fixed once opened).
    capabilities: super::GpuCapabilities,
    /// Draw frames the window can't take into `hidden_target` instead of
    /// skipping them (benchmarks).
    draw_hidden: bool,
    /// Draw every frame into `hidden_target`, never to the window: the
    /// display's refresh rate then neither caps nor stalls a benchmark.
    only_hidden: bool,
    hidden_target: Option<wgpu::Texture>,
    /// An embedded game: `hidden_target` is sampled by the host, and may be
    /// viewed in these formats.
    #[cfg(not(target_arch = "wasm32"))]
    sampled_frame: Option<&'static [wgpu::TextureFormat]>,
    /// Offscreen frames still on the GPU, oldest first: no more than a
    /// window's swapchain would allow, so the CPU can't run ahead.
    hidden_in_flight: std::collections::VecDeque<wgpu::SubmissionIndex>,
    /// See [`take_hidden`](Self::take_hidden).
    #[cfg(not(target_arch = "wasm32"))]
    last_hidden: Option<wgpu::SubmissionIndex>,
    stats: RenderStats,
    /// Pipelines the last frame made and their ms (`RenderDetail::pipelines_created`).
    frame_pipelines: (usize, f32),
    /// In a browser on WebGPU: frames held back while its GPU process
    /// compiles the pipelines a frame made (see `compile_hold.rs`); `None`
    /// elsewhere.
    compile_hold: Option<super::compile_hold::CompileHold>,
    /// The 3D pass, made when the game first creates a mesh or material.
    /// Boxed: it is tens of kilobytes, and the renderer is moved through
    /// the windowed startup's stack frames (see `game/window.rs`).
    #[cfg(feature = "3d")]
    three: Option<Box<super::gpu3d::Renderer3D>>,
    /// Frame generation (`Graphics::set_frame_generation`, see
    /// `frame_gen.rs`).
    #[cfg(feature = "3d")]
    frame_gen: super::frame_gen::FrameGen,
    /// Frame generation's paced presentation (macOS, `paced_present.rs`),
    /// the generated image's drawable while a frame is drawn, and the
    /// interval between drawn frames (smoothed, seconds).
    #[cfg(all(feature = "3d", target_os = "macos"))]
    paced: super::paced_present::PacedPresent,
    #[cfg(all(feature = "3d", target_os = "macos"))]
    paced_drawable: Option<super::paced_present::Drawable>,
    #[cfg(feature = "3d")]
    drawn_interval: (Option<web_time::Instant>, f64),
    /// macOS, paced: the last frame's drawn image is still to present
    /// (at the start of this frame, so the game's own work overlaps the
    /// wait for a free image of the layer).
    #[cfg(all(feature = "3d", target_os = "macos"))]
    drawn_pending: bool,
    /// Elsewhere: the last frame's drawn image is still to present, in the
    /// middle of this frame's GPU work (see `late_frames`).
    #[cfg(all(feature = "3d", not(target_os = "macos")))]
    drawn_pending: bool,
    /// The 3D passes' command buffers of the frame being drawn: emptied
    /// into the submit and kept, so a frame allocates no list for them.
    buffers_3d: Vec<wgpu::CommandBuffer>,
    /// When generated and drawn images reached the screen (seconds), the
    /// newest last: frame generation's presented pacing.
    #[cfg(feature = "3d")]
    shown_times: std::collections::VecDeque<f64>,
    /// Direct3D 12: the swap chain's last presentation statistics (the
    /// present's count and the refresh it was shown on) and the intervals
    /// between images shown, in refreshes, from them.
    #[cfg(all(feature = "3d", windows))]
    dxgi_shown: (Option<(u32, u32)>, std::collections::VecDeque<u32>),
    /// The generator's last averaged GPU time per frame (ms).
    #[cfg(feature = "3d")]
    generation_gpu_ms: f32,
    /// The vsync the game asked for (frame generation presents with vsync
    /// while it is on, whatever this says).
    vsync_asked: (bool, bool),
    /// macOS, adaptive vsync on a variable refresh display: this frame's
    /// drawable, taken from the layer and presented paced
    /// (`paced_present.rs`) instead of through the swap chain.
    #[cfg(all(feature = "3d", target_os = "macos"))]
    paced_frame: Option<super::paced_present::Drawable>,
    /// macOS: the shortest and longest frame time of the window's display's
    /// variable refresh range (seconds; `None` on a fixed-rate display),
    /// and the display it was read for.
    #[cfg(all(feature = "3d", target_os = "macos"))]
    adaptive_range: Option<AdaptiveRange>,
    /// macOS, adaptive vsync: how long this frame stays on screen at least
    /// (seconds).
    #[cfg(all(feature = "3d", target_os = "macos"))]
    paced_hold: f64,
    /// The rate the game asked frames to be presented at
    /// (`Graphics::set_frame_limit`).
    present_rate: Option<f32>,
    /// A generated frame is to be the next screenshot (debugging).
    #[cfg(feature = "3d")]
    generated_shot: bool,
    /// That screenshot, read back after the frame.
    #[cfg(feature = "3d")]
    generated_capture: Option<Capture>,
    /// The game's reads of GPU buffers and render targets back to the CPU.
    #[cfg(feature = "3d")]
    readbacks: super::readback::Readbacks,
    /// Samples per pixel of the 3D frame.
    #[cfg(feature = "3d")]
    msaa: u32,
    /// The count the game asked for last (`Post::msaa`), taken or not.
    #[cfg(feature = "3d")]
    msaa_requested: u32,
    #[cfg(feature = "3d")]
    msaa_counts: MsaaCounts,
    /// The material sampler's anisotropic filtering the game asked for
    /// last (`Post::anisotropic_filtering`).
    #[cfg(feature = "3d")]
    anisotropy: u16,
    /// The GPU draws in tiles (see `Renderer3D::solid_prepass`).
    #[cfg(feature = "3d")]
    tiled: bool,
    #[cfg(feature = "3d")]
    mips: Option<super::mips::MipMaker>,
    /// Textures whose pixels changed since the last frame and whose
    /// mipmaps are made again at the start of the next frame's submit (one
    /// command buffer for all, however often each changed).
    #[cfg(feature = "3d")]
    mips_stale: Vec<u32>,
    /// Time spent collecting and uploading this frame's 3D models.
    #[cfg(feature = "3d")]
    prepare_3d_ms: f32,
    /// Of `prepare_3d_ms`, the time collecting models.
    #[cfg(feature = "3d")]
    collect_ms: f32,
    /// The last drawn frame's `prepare_3d_ms`, for `detail`.
    #[cfg(feature = "3d")]
    last_prepare_3d_ms: f32,
    /// How long the last frame waited for the window's next image.
    display_wait_ms: f32,
    /// The frames of a clip that is recorded.
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    clips: super::clip::Clips,
    /// The last captured frame, waiting to be picked up.
    screenshot: Option<Screenshot>,
    picture: Picture,
    /// Several cameras in the window: each 3D view's picture and where it
    /// goes, and the 2D views (see `views.rs`).
    views: super::views::WindowViews,

    /// The inspector's drawing for the next frame, and egui's renderer
    /// (made the first time the inspector opens).
    #[cfg(feature = "inspector")]
    overlay: Option<super::egui_overlay::Overlay>,
    #[cfg(feature = "inspector")]
    egui: Option<egui_wgpu::Renderer>,
    /// egui textures to free once the frame that last used them is submitted.
    #[cfg(feature = "inspector")]
    egui_free: Vec<egui::TextureId>,
    /// HDR output (`hdr_output.rs`): the settings, what the surface offered,
    /// and when the window opened with HDR on, the frame image everything is
    /// drawn into and the pass encoding it for the window.
    hdr: super::hdr_output::Hdr,
    /// A window that can't be drawn as sRGB (`srgb_output.rs`): the frame
    /// image everything is drawn into and the pass encoding it into the
    /// window.
    srgb_encode: Option<super::srgb_output::SrgbEncode>,
}

/// The sprite pipeline, drawing into `format`.
#[doc(hidden)]
pub fn sprite_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    sprite_pipeline_with(
        device,
        layout,
        shader,
        format,
        wgpu::BlendState::ALPHA_BLENDING,
        "fs_main",
        wgpu::VertexStepMode::Instance,
    )
}

/// A sprite pipeline drawing into `format` with fragment entry point
/// `fragment` and `blend` (blend modes and sprite materials). `step`:
/// `Instance` draws a quad per record, `Vertex` a triangle list with a
/// record per vertex (`batch::MESH`).
pub(super) fn sprite_pipeline_with(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    blend: wgpu::BlendState,
    fragment: &str,
    step: wgpu::VertexStepMode,
) -> wgpu::RenderPipeline {
    let instance_attributes = wgpu::vertex_attr_array![
        0 => Float32x2, // pos
        1 => Float32x2, // size
        2 => Float16x2, // pivot
        3 => Float32,   // rotation
        4 => Unorm8x4,  // color
        5 => Unorm16x4, // uv: u0, v0, width, height
    ];
    device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sprite pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<SpriteInstance>() as u64,
                step_mode: step,
                attributes: &instance_attributes,
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// What one sprite pass draws with.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct SpritePass<'a> {
    #[doc(hidden)]
    pub viewport: [u32; 2],
    #[doc(hidden)]
    pub scale: f32,
    #[doc(hidden)]
    pub pipeline: &'a wgpu::RenderPipeline,
    #[doc(hidden)]
    pub instances: &'a wgpu::Buffer,
    #[doc(hidden)]
    pub textures: &'a dyn super::gpu_textures::TextureTable,
    /// Camera, batches, and where the layer's instances start in `instances`.
    #[doc(hidden)]
    pub layers: &'a [(&'a wgpu::BindGroup, &'a [batch::Batch], u32)],
}

/// What 2D lighting draws over the world's sprites this frame.
#[doc(hidden)]
pub struct Lighting<'a> {
    #[doc(hidden)]
    pub lights: &'a super::lights2d::Lights2D,
    #[doc(hidden)]
    pub frame: &'a crate::light2d::LightFrame2D,
    #[doc(hidden)]
    pub normal_maps: &'a crate::light2d::NormalMaps,
}

/// The world without the UI, for a save's place in a menu: read back while
/// the game goes on.
#[derive(Default)]
struct Picture {
    wanted: bool,
    recorded: bool,
    /// The copy, and whether the GPU is done with it.
    coming: Option<(Capture, std::sync::Arc<std::sync::atomic::AtomicBool>)>,
}

/// An offscreen copy of one frame on its way back to the CPU.
struct Capture {
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
    bgra: bool,
}

impl Capture {
    fn new(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screenshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let padded_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("screenshot readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgra = matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        Self {
            texture,
            buffer,
            width,
            height,
            padded_row,
            bgra,
        }
    }

    fn copy(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Waits for the GPU and returns the pixels.
    fn read(self, device: &wgpu::Device) -> Screenshot {
        self.buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        super::gpu_loss::poll(device, wgpu::PollType::wait_indefinitely());
        self.pixels()
    }

    /// The pixels, once the buffer is mapped.
    fn pixels(self) -> Screenshot {
        let mut rgba = Vec::with_capacity((self.width * self.height * 4) as usize);
        if let Ok(view) = self.buffer.get_mapped_range(..) {
            for row in view.chunks_exact(self.padded_row as usize) {
                rgba.extend_from_slice(&row[..(self.width * 4) as usize]);
            }
        }
        if self.bgra {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        Screenshot {
            width: self.width,
            height: self.height,
            rgba,
        }
    }
}

/// Two changed sprites with up to this many unchanged ones between go in
/// one upload.
const SPRITE_BRIDGE: usize = 15;
const INITIAL_INSTANCE_CAPACITY: usize = 1024;

impl Renderer {
    /// What drawing the last frame cost.
    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    /// The pipeline cache's counters; all zero before any 3D.
    pub fn pipeline_stats(&self) -> super::PipelineStats {
        #[cfg(feature = "3d")]
        if let Some(three) = &self.three {
            return three.pipeline_stats();
        }
        super::PipelineStats::default()
    }

    /// See `Renderer3D::visit_mesh_costs`; visits nothing before any 3D.
    #[cfg(feature = "3d")]
    pub fn visit_mesh_costs(&self, visit: impl FnMut(u32, usize, usize, usize, usize)) {
        if let Some(three) = &self.three {
            three.visit_mesh_costs(visit);
        }
    }

    /// Draw frames that the window can't take offscreen instead of skipping
    /// them, so benchmarks measure every frame; with `always`, draw every
    /// frame offscreen.
    pub fn set_draw_hidden(&mut self, on: bool, always: bool) {
        self.draw_hidden = on || always;
        self.only_hidden = always;
        // Never presenting from now on: hidden from the start, so the first
        // frame drawn offscreen isn't a change of the surface's state.
        if always {
            self.surface_event(super::surface_lifecycle::SurfaceEvent::Occluded(true));
        }
    }

    /// Whether this frame waits for the browser's GPU process to compile
    /// what earlier frames made (see `compile_hold.rs`): a held frame is
    /// neither prepared nor drawn. Always `false` off WebGPU in a browser.
    fn compile_holding(&mut self) -> bool {
        let Some(hold) = &mut self.compile_hold else {
            return false;
        };
        let (waiting, held) = hold.holding();
        if let Some(line) = held.and_then(super::compile_hold::held_line) {
            #[cfg(target_arch = "wasm32")]
            web_sys::console::info_1(&wasm_bindgen::JsValue::from_str(&line));
            #[cfg(not(target_arch = "wasm32"))]
            let _ = line;
        }
        waiting
    }

    /// Pipelines the 3D renderer built or compiled since the last frame
    /// took their count (`take_pipelines_created`).
    fn pipelines_made_pending(&self) -> usize {
        #[cfg(feature = "3d")]
        return self.three.as_ref().map_or(0, |three| three.pipelines_created_pending());
        #[cfg(not(feature = "3d"))]
        0
    }

    /// A view of the offscreen stand-in for the window, made at its size.
    fn hidden_view(&mut self) -> wgpu::TextureView {
        let (width, height) = (self.config.width, self.config.height);
        let format = self.output_format();
        // With HDR output it can be read back (the GPU tests check what the
        // output pass wrote; the plain frame too, in tests, to compare
        // with); its format follows HDR switched on and off.
        let usage = if self.hdr.pass.is_some() || cfg!(any(test, feature = "test-support")) {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };
        // An embedded game's frame is shown by its host (`embed.rs`).
        #[cfg(not(target_arch = "wasm32"))]
        let usage = match self.sampled_frame {
            Some(_) => usage | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            None => usage,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let view_formats = self.sampled_frame.unwrap_or(&[]);
        #[cfg(target_arch = "wasm32")]
        let view_formats = &[];
        let fits = self
            .hidden_target
            .as_ref()
            .is_some_and(|t| t.width() == width && t.height() == height && t.format() == format);
        if !fits {
            self.hidden_target = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("offscreen frame"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats,
            }));
        }
        self.hidden_target
            .as_ref()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
            .expect("made above")
    }

    /// Times the passes of every `n`th frame from the next frame on (1:
    /// every frame). The game picks `n` before each frame
    /// (`Ctx::gpu_timing_every`).
    #[doc(hidden)]
    pub fn set_gpu_timing_every(&mut self, n: u32) {
        if let Some(timer) = &mut self.timer {
            timer.set_every(if self.gpu_timing_pinned { 1 } else { n });
        }
    }

    /// The GPU time of each pass, smoothed (empty without timestamp queries).
    pub fn gpu_passes(&self) -> &[super::report::GpuPass] {
        self.timer.as_ref().map_or(&[], |t| &t.passes)
    }

    /// The latest timed frame's passes whose timestamps didn't come back
    /// usable: not timed, rather than 0 ms.
    pub fn gpu_passes_not_timed(&self) -> &[&'static str] {
        self.timer.as_ref().map_or(&[], |t| &t.not_timed)
    }

    /// Passes of the latest timed frame the timer had no room for (they
    /// drew untimed), and how many passes a frame it can time now.
    pub fn gpu_pass_room(&self) -> (u32, u32) {
        self.timer.as_ref().map_or((0, 0), |t| (t.over_limit(), t.pass_limit()))
    }

    /// Why the latest frame has no usable GPU time, if it has none.
    pub fn gpu_untimed(&self) -> Option<super::report::GpuUntimed> {
        if self.loss.is_lost() {
            return Some(super::report::GpuUntimed::DeviceLost);
        }
        match &self.timer {
            Some(timer) => timer.untimed(),
            None => Some(self.timer_refused),
        }
    }

    /// The device (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "gpu-tests"))]
    #[doc(hidden)]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Why the GPU is lost, once it is. `None` in a browser, where the page
    /// is told instead (`web::device_lost`).
    #[doc(hidden)]
    pub fn gpu_lost(&self) -> Option<String> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        self.loss.why()
    }

    /// Tests lose the GPU on purpose.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn loss(&self) -> &Arc<super::gpu_loss::Loss> {
        &self.loss
    }

    /// What the render-pass inspector needs beyond [`RenderStats`].
    pub fn detail(&self) -> super::RenderDetail {
        super::RenderDetail {
            #[cfg(feature = "3d")]
            state_changes: self.three.as_ref().map(|r| r.state_changes()),
            #[cfg(not(feature = "3d"))]
            state_changes: None,
            #[cfg(feature = "3d")]
            see_through_changes: self.three.as_ref().map(|r| r.see_through_changes()),
            #[cfg(not(feature = "3d"))]
            see_through_changes: None,
            gpu_timestamps: self.timer.is_some(),
            gpu_frames_timed: self.timer.as_ref().map_or(0, |t| t.frames_read),
            #[cfg(feature = "3d")]
            prepare_ms: self.last_prepare_3d_ms,
            #[cfg(not(feature = "3d"))]
            prepare_ms: 0.0,
            gpu_latest: self.timer.as_ref().and_then(GpuTimer::latest_frame),
            gpu_untimed: self.gpu_untimed(),
            #[cfg(feature = "3d")]
            shadow_views_drawn: self.three.as_ref().map_or(0, |r| r.shadow_views_drawn()),
            #[cfg(not(feature = "3d"))]
            shadow_views_drawn: 0,
            pipelines_created: self.frame_pipelines.0,
            pipeline_ms: self.frame_pipelines.1,
        }
    }

    /// What this GPU can do, and what the renderer does where it can't.
    pub fn capabilities(&self) -> &super::GpuCapabilities {
        &self.capabilities
    }

    /// Read the last collected GPU quality sample before scene preparation.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn quality_sample(&self) -> Option<crate::three::autotune::Sample> {
        self.timer.as_ref()?.quality_sample()
    }

    /// The latest GPU frame's passes and how many frames the timer has read.
    pub fn gpu_frame(&self) -> Option<(&[super::report::PassSpan], u64)> {
        self.timer.as_ref().map(|t| (&t.last_frame[..], t.frames_read))
    }

    /// Draws the next frame's world once more, for [`take_picture`](Self::take_picture).
    #[doc(hidden)]
    pub fn want_picture(&mut self, wanted: bool) {
        self.picture.wanted = wanted && self.picture.coming.is_none();
    }

    /// Whether the last frame had it.
    #[doc(hidden)]
    pub fn picture_recorded(&mut self) -> bool {
        std::mem::take(&mut self.picture.recorded)
    }

    /// The picture, once the GPU is done with it; with `wait`, at once.
    #[doc(hidden)]
    pub fn take_picture(&mut self, wait: bool) -> Option<Screenshot> {
        let (_, done) = self.picture.coming.as_ref()?;
        let how = if wait {
            wgpu::PollType::wait_indefinitely()
        } else {
            wgpu::PollType::Poll
        };
        super::gpu_loss::poll(&self.device, how);
        // A browser's GPU can't be waited for.
        if !done.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        Some(self.picture.coming.take()?.0.pixels())
    }

    /// The next frame goes into a clip like this ([`take_clip_frame`](Self::take_clip_frame)).
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn want_clip_frame(&mut self, frame: Option<super::ClipFrame>) {
        self.clips.wanted = frame;
        self.clips.rest();
    }

    /// The window's size, in its own pixels.
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn frame_size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    /// Whether the last frame went into the clip.
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn clip_frame_recorded(&mut self) -> bool {
        self.clips.recorded()
    }

    /// The oldest frame for the clip, if the GPU is done with it; with
    /// `wait`, once it is. And how many are still on their way.
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn take_clip_frame(&mut self, wait: bool) -> (Option<Screenshot>, usize) {
        if self.clips.waiting() == 0 {
            return (None, 0);
        }
        let how = if wait {
            wgpu::PollType::wait_indefinitely()
        } else {
            wgpu::PollType::Poll
        };
        super::gpu_loss::poll(&self.device, how);
        let taken = self.clips.take();
        (taken, self.clips.waiting())
    }

    /// The last captured frame, if one is waiting.
    pub fn take_screenshot(&mut self) -> Option<Screenshot> {
        self.screenshot.take()
    }

    /// Tests: texture `id`'s pixels as the GPU holds them (a render
    /// target's: linear RGBA16F), read back.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn read_texture(&self, id: u32) -> Option<Vec<u8>> {
        let texture = &self.textures.get(id)?.texture;
        Some(super::render_test_support::read_texture(
            &self.device,
            &self.queue,
            texture,
        ))
    }

    /// Whether the 3D renderer runs the light shafts' own pass this frame
    /// (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn light_shaft_pass_on(&self) -> bool {
        self.three.as_ref().is_some_and(|t| t.light_shaft_pass_on())
    }

    /// Whether the last 3D frame drew its see-through surfaces in a pass
    /// of their own (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn transparent_split(&self) -> bool {
        self.three.as_ref().is_some_and(|t| t.transparent_split())
    }

    /// Tests: mip level `level` of texture `id` (a render target's: linear
    /// RGBA16F), read back, with its width and height; `None` past its
    /// last level.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn read_texture_level(&self, id: u32, level: u32) -> Option<(Vec<u8>, u32, u32)> {
        let texture = &self.textures.get(id)?.texture;
        (level < texture.mip_level_count())
            .then(|| super::render_test_support::read_texture_level(&self.device, &self.queue, texture, level))
    }

    /// Opens the GPU and sets up drawing to `window`, waiting for the GPU
    /// (desktop; the web build calls [`Self::new_async`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(
        window: Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
        vsync: bool,
        msaa: u32,
        hdr: super::HdrOutput,
    ) -> Result<Self, Error> {
        pollster::block_on(Self::new_async(window, display, vsync, msaa, hdr))
    }

    /// `on_lost` hears of a WebGPU device the browser loses.
    pub async fn new_async(
        window: Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
        vsync: bool,
        msaa: u32,
        hdr: super::HdrOutput,
        #[cfg(target_arch = "wasm32")] on_lost: fn(wgpu::DeviceLostReason, &str),
    ) -> Result<Self, Error> {
        // `PONKO_GPU_TIER` opens the device as a weaker GPU would be.
        let forced_tier = super::GpuTier::forced();
        if let Some(tier) = forced_tier {
            ponko_base::say!(Info, "PONKO_GPU_TIER forces the {tier} GPU tier");
        }
        let device_descriptor = |adapter: &wgpu::Adapter| device_descriptor(adapter, forced_tier);

        // In a browser: WebGPU where it works, else WebGL2 (`browser_gpu.rs`).
        #[cfg(target_arch = "wasm32")]
        let browser_gpu::Opened {
            instance,
            surface,
            adapter,
            device,
            queue,
        } = browser_gpu::open(window.clone(), display, &device_descriptor).await?;
        #[cfg(not(target_arch = "wasm32"))]
        let (instance, surface, adapter, device, queue) = {
            // A test takes one of the places GPU tests share (render_test_support).
            #[cfg(all(any(test, feature = "test-support"), feature = "window", feature = "3d"))]
            crate::render::render_test_support::take_gpu_place();
            let mut descriptor = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(display));
            // Direct3D 12: DXC wherever one is found (see `dx12_compiler`).
            descriptor.backend_options = super::dx12_compiler::backend_options();
            let instance = wgpu::Instance::new(descriptor);
            let surface = startup::result(instance.create_surface(window.clone()), startup::Step::Surface)?;
            let adapter = startup::result(
                instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        compatible_surface: Some(&surface),
                        ..Default::default()
                    })
                    .await,
                startup::Step::Adapter,
            )?;
            let (device, queue) = startup::result(
                adapter.request_device(&device_descriptor(&adapter)).await,
                startup::Step::Device,
            )?;
            (instance, surface, adapter, device, queue)
        };
        #[cfg(windows)]
        if adapter.get_info().backend == wgpu::Backend::Dx12
            && let Some(note) = super::dx12_compiler::fxc_note()
        {
            ponko_base::say!(Warn, "{note}");
        }
        // Before anything makes a pipeline: Direct3D 12 builds them from the
        // engine's cached bytecode (`dx12_shaders`).
        #[cfg(windows)]
        let dx12_shaders = super::dx12_shaders::Dx12Shaders::open(&adapter, &device);
        // In a browser, a WebGPU device lost while the game runs (the GPU
        // process crashed or was reset) stops it for good: the page hears
        // of it through `onPonkoFailure`, kind `DeviceLost`, with whether it
        // was destroyed or lost for another reason. Lost before startup
        // finished, it is the startup's error instead (`web::device_lost`). On WebGL2 the
        // canvas's lost context reports it instead (`ContextLost`).
        // On native the game hears of it, and then stops (`gpu_loss.rs`).
        // Everywhere, a lost device stops the GPU timing, and the profiler
        // says so (`GpuUntimed::DeviceLost`).
        let loss = Arc::new(super::gpu_loss::Loss::default());
        #[cfg(target_arch = "wasm32")]
        let report_to_page = adapter.get_info().backend == wgpu::Backend::BrowserWebGpu;
        #[cfg(target_arch = "wasm32")]
        {
            let loss = loss.clone();
            device.set_device_lost_callback(move |reason, message| {
                loss.mark();
                if report_to_page {
                    on_lost(reason, &message);
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        loss.watch(&device);

        // The 3D frame's samples per pixel: the game's choice where this GPU
        // can multisample both 3D targets that much, else the most below it
        // that it can (4 always works).
        let requested_msaa = msaa;
        #[cfg(feature = "3d")]
        let msaa_counts = msaa_counts(&adapter, &device);
        #[cfg(feature = "3d")]
        let msaa = match msaa_counts.pick(msaa) {
            Some(used) => {
                if used != msaa && msaa_counts != MsaaCounts::SINGLE {
                    ponko_base::say!(Warn, "this GPU can't do {msaa}x multisampling here; using {used}x");
                }
                used
            }
            None => {
                ponko_base::say!(Warn, "post.msaa takes 1, 2, 4 or 8 samples, not {msaa}; using 4x");
                msaa_counts.pick(4).unwrap_or(4)
            }
        };
        let mut capabilities = super::capabilities::of_device(&adapter.get_info(), &device, (requested_msaa, msaa));
        capabilities.forced_tier = forced_tier;
        // Apple's GPUs (Metal) draw in tiles and drop hidden solid fragments
        // themselves: there solid surfaces skip the depth prepass.
        #[cfg(feature = "3d")]
        let tiled = adapter.get_info().backend == wgpu::Backend::Metal;

        let size = crate::render::surface_size(&window);
        let mut config = startup::config(surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)))?;
        // Prefer an sRGB target so blending happens in linear light.
        let caps = surface.get_capabilities(&adapter);
        if let Some(srgb) = caps.formats.iter().copied().find(|f| f.is_srgb()) {
            config.format = srgb;
        }
        // HDR output, where the game turned it on and the surface offers an
        // HDR color space: its format and color space instead.
        let hdr_choice = super::hdr_output::choose_output_as(
            adapter.get_info().backend,
            &caps.format_capabilities,
            super::hdr_output::encoding_override(),
        );
        let sdr_format = config.format;
        let open_hdr = hdr_choice.filter(|_| hdr.enabled);
        if let Some(choice) = open_hdr {
            config.format = choice.format;
            config.color_space = choice.color_space;
        }
        // Browser canvases are never sRGB themselves; draw through an sRGB view.
        let views_allowed = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
        // Some OpenGL ES drivers (EGL without its sRGB color space, as on
        // the Android emulator) offer neither: the frame is drawn into an
        // sRGB image and encoded into the window by a last pass.
        let encode_srgb = open_hdr.is_none() && super::srgb_output::needed(config.format, views_allowed);
        let view_format = config.format.add_srgb_suffix();
        if view_format != config.format && views_allowed {
            config.view_formats.push(view_format);
        }
        config.present_mode = present_mode(vsync, false, &caps.present_modes);
        config.desired_maximum_frame_latency = 2;
        let present_modes = caps.present_modes.clone();
        surface.configure(&device, &config);

        let image_view_formats: &'static [wgpu::TextureFormat] = if adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VIEW_FORMATS)
        {
            &[wgpu::TextureFormat::Rgba8Unorm]
        } else {
            &[]
        };

        let hdr_state = super::hdr_output::Hdr::plain(hdr, hdr_choice, sdr_format, views_allowed);
        let mut renderer = Self::from_device(
            Some(WindowSurface {
                window,
                instance,
                surface,
                adapter: adapter.clone(),
                present_modes,
            }),
            (device, queue),
            config,
            capabilities,
            image_view_formats,
            #[cfg(feature = "3d")]
            Render3DSettings {
                msaa,
                requested_msaa,
                msaa_counts,
                tiled,
            },
        );
        renderer.loss = loss;
        #[cfg(windows)]
        {
            renderer.dx12_shaders = dx12_shaders;
        }
        if encode_srgb {
            ponko_base::say!(
                Info,
                "this GPU's window has no sRGB format ({:?}): the frame is drawn into an sRGB image and encoded into it",
                renderer.config.format
            );
            renderer = renderer.with_srgb_encode();
        }
        // A WebGPU device the browser loses as the game's canvas takes it
        // (configured, the first resources made) can't fall back to WebGL2
        // any more: wait for one round trip, so `on_lost` has heard of it
        // before setup would run on a dead device.
        #[cfg(target_arch = "wasm32")]
        if report_to_page {
            browser_gpu::round_trip(&renderer.queue).await;
        }
        Ok(renderer.with_hdr(hdr_state, open_hdr.is_some()))
    }

    /// Takes `hdr` as the window's HDR state; with `open`, the window was
    /// configured for HDR output: everything is drawn into the frame image
    /// (`hdr_output::FRAME_FORMAT`) from now on, encoded for the window by
    /// the output pass. Without, the plain drawing stays exactly as it is.
    fn with_hdr(mut self, mut hdr: super::hdr_output::Hdr, open: bool) -> Self {
        if open {
            let format = super::hdr_output::FRAME_FORMAT;
            hdr.pass = Some(super::hdr_output::HdrPass::new(&self.device, &self.queue));
            // Nothing else was made for the window's format yet: the sprite
            // pipeline alone is built up front.
            self.view_format = format;
            self.pipeline = sprite_pipeline(&self.device, &self.sprite_layout, &self.sprite_shader, format);
        }
        self.hdr = hdr;
        self.query_display();
        self
    }

    /// Draws into an sRGB frame image that the encode pass copies into the
    /// window ([`srgb_output`](super::srgb_output)), for a window whose
    /// format isn't sRGB and has no sRGB view. As with HDR output, only the
    /// sprite pipeline was made for the window's format yet.
    fn with_srgb_encode(mut self) -> Self {
        let format = super::srgb_output::FRAME_FORMAT;
        self.srgb_encode = Some(super::srgb_output::SrgbEncode::new(&self.device, self.config.format));
        self.view_format = format;
        self.pipeline = sprite_pipeline(&self.device, &self.sprite_layout, &self.sprite_shader, format);
        self
    }

    /// Tests: the device, the queue and texture `id` (a render target's),
    /// to read what the GPU left in it.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn texture_for_test(&self, id: u32) -> (&wgpu::Device, &wgpu::Queue, Option<&wgpu::Texture>) {
        (&self.device, &self.queue, self.textures.live(id).map(|t| &t.texture))
    }

    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn offscreen(gpu: super::render_test_support::TestGpu, size: (u32, u32)) -> Self {
        let (msaa, msaa_counts) = offscreen_msaa(gpu.info.backend);
        let capabilities = super::capabilities::of_device(&gpu.info, &gpu.device, (4, msaa));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.0,
            height: size.1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        let mut renderer = Self::from_device(
            None,
            (gpu.device, gpu.queue),
            config,
            capabilities,
            &[],
            Render3DSettings {
                msaa,
                requested_msaa: 4,
                msaa_counts,
                tiled: gpu.info.backend == wgpu::Backend::Metal,
            },
        );
        renderer.set_draw_hidden(true, true);
        renderer.gpu_timing_pinned = true;
        renderer
    }

    /// The window's renderer drawing every frame into a picture of `size` that
    /// is never shown, on the high-performance adapter, with the device
    /// features and limits a window asks for and 4x multisampling. What
    /// `Game::draw_offscreen` draws with. `Err`
    /// says why there is no GPU.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn without_window(size: (u32, u32)) -> Result<Self, String> {
        // A test takes one of the places GPU tests share (render_test_support).
        #[cfg(all(any(test, feature = "test-support"), feature = "window", feature = "3d"))]
        crate::render::render_test_support::take_gpu_place();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backend_options: super::dx12_compiler::backend_options(),
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
        });
        #[cfg(all(any(test, feature = "test-support"), feature = "window", feature = "3d"))]
        crate::render::render_test_support::keep_instance(&instance);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter ({e})"))?;
        let info = adapter.get_info();
        // As `new_async` opens the window's device (without a forced tier).
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("ponko device without a window"),
            required_features: adapter.features()
                & (wgpu::Features::TIMESTAMP_QUERY
                    | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                    | wgpu::Features::INDIRECT_FIRST_INSTANCE),
            required_limits: desktop_limits(&adapter),
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))
            .map_err(|e| format!("no GPU device on {} ({e})", info.name))?;
        #[cfg(feature = "3d")]
        let (msaa, msaa_counts) = offscreen_msaa(info.backend);
        #[cfg(not(feature = "3d"))]
        let msaa = 1;
        let capabilities = super::capabilities::of_device(&info, &device, (4, msaa));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.0,
            height: size.1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        let mut renderer = Self::from_device(
            None,
            (device, queue),
            config,
            capabilities,
            &[],
            #[cfg(feature = "3d")]
            Render3DSettings {
                msaa,
                requested_msaa: 4,
                msaa_counts,
                tiled: info.backend == wgpu::Backend::Metal,
            },
        );
        renderer.loss.watch(&renderer.device);
        renderer.set_draw_hidden(true, true);
        Ok(renderer)
    }

    /// Blocks until the GPU has finished everything submitted.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn wait_for_gpu(&self) {
        super::gpu_loss::poll(&self.device, wgpu::PollType::wait_indefinitely());
    }

    /// Benchmarks: the adapter's name and backend.
    #[cfg(all(feature = "3d", feature = "bench-internals", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn bench_adapter(&self) -> String {
        let info = self.device.adapter_info();
        format!("{} ({:?})", info.name, info.backend)
    }

    /// Tests: [`offscreen`](Self::offscreen) opened for HDR output as a
    /// window offering `choice` would be, with `settings`. The output pass
    /// draws into the offscreen frame, which [`read_output`](Self::read_output)
    /// reads back.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn offscreen_hdr(
        gpu: super::render_test_support::TestGpu,
        size: (u32, u32),
        choice: super::hdr_output::OutputChoice,
        settings: super::HdrOutput,
    ) -> Self {
        let mut renderer = Self::offscreen(gpu, size);
        renderer.config.format = choice.format;
        renderer.config.color_space = choice.color_space;
        let sdr = wgpu::TextureFormat::Rgba8UnormSrgb;
        renderer.with_hdr(super::hdr_output::Hdr::plain(settings, Some(choice), sdr, true), true)
    }

    /// Tests: [`offscreen`](Self::offscreen) as a window with no sRGB
    /// format and no views (OpenGL ES without EGL's sRGB color space): the
    /// frame is drawn into the sRGB frame image and encoded into the
    /// offscreen `Rgba8Unorm` frame, which [`read_output`](Self::read_output)
    /// reads back.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn offscreen_without_srgb(gpu: super::render_test_support::TestGpu, size: (u32, u32)) -> Self {
        let mut renderer = Self::offscreen(gpu, size);
        renderer.config.format = wgpu::TextureFormat::Rgba8Unorm;
        renderer.hdr = super::hdr_output::Hdr::plain(super::HdrOutput::default(), None, renderer.config.format, false);
        renderer.with_srgb_encode()
    }

    /// Tests: [`offscreen`](Self::offscreen) as a window offering `choice`
    /// for HDR output but opened without it (drawn the plain way), so
    /// `set_hdr_output` switches it on while the game runs.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn offscreen_offering_hdr(
        gpu: super::render_test_support::TestGpu,
        size: (u32, u32),
        choice: super::hdr_output::OutputChoice,
    ) -> Self {
        let mut renderer = Self::offscreen(gpu, size);
        let sdr = renderer.config.format;
        renderer.hdr = super::hdr_output::Hdr::plain(super::HdrOutput::default(), Some(choice), sdr, true);
        renderer
    }

    /// Tests: the last offscreen frame's format and bytes as drawn (with
    /// HDR output, what the output pass wrote), or `None` before one.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn read_output(&self) -> Option<(wgpu::TextureFormat, Vec<u8>)> {
        let target = self.hidden_target.as_ref()?;
        let bytes = super::render_test_support::read_texture(&self.device, &self.queue, target);
        Some((target.format(), bytes))
    }

    /// A renderer drawing every frame offscreen at `size` on a device the
    /// host opened, into a texture the host may sample: an embedded game's.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn embedded(gpu: &super::Gpu, size: (u32, u32)) -> Self {
        let info = gpu.adapter.get_info();
        #[cfg(feature = "3d")]
        let msaa_counts = msaa_counts(&gpu.adapter, &gpu.device);
        #[cfg(feature = "3d")]
        let msaa = msaa_counts.pick(4).unwrap_or(4);
        #[cfg(not(feature = "3d"))]
        let msaa = 4;
        let capabilities = super::capabilities::of_device(&info, &gpu.device, (4, msaa));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.0,
            height: size.1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        let views: &'static [wgpu::TextureFormat] = if gpu
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VIEW_FORMATS)
        {
            &[wgpu::TextureFormat::Rgba8Unorm]
        } else {
            &[]
        };
        let mut renderer = Self::from_device(
            None,
            (gpu.device.clone(), gpu.queue.clone()),
            config,
            capabilities,
            views,
            #[cfg(feature = "3d")]
            Render3DSettings {
                msaa,
                requested_msaa: 4,
                msaa_counts,
                tiled: info.backend == wgpu::Backend::Metal,
            },
        );
        renderer.sampled_frame = Some(views);
        renderer.set_draw_hidden(true, true);
        // One device, one lost-device callback: the one `Gpu::new` set.
        renderer.loss = gpu.loss.clone();
        #[cfg(windows)]
        {
            renderer.dx12_shaders = gpu.dx12_shaders.clone();
        }
        renderer
    }

    /// Draws the next frames into `texture`, or none at all.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn draw_into(&mut self, texture: Option<wgpu::Texture>) {
        self.draw_hidden = texture.is_some();
        self.only_hidden = texture.is_some();
        self.hidden_target = texture;
    }

    /// The last frame drawn without a window, to wait for. `None` if there
    /// was no other since this was asked last.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn take_hidden(&mut self) -> Option<wgpu::SubmissionIndex> {
        self.last_hidden.take()
    }

    /// The format the host samples the frame in ([`crate::embed::Embedded::view`]).
    #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn sampled_view_format(&self) -> Option<wgpu::TextureFormat> {
        self.sampled_frame.and_then(|formats| formats.first().copied())
    }

    /// The offscreen frame, once one was drawn.
    #[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
    #[doc(hidden)]
    pub fn frame_texture(&self) -> Option<&wgpu::Texture> {
        self.hidden_target.as_ref()
    }

    fn from_device(
        window_surface: Option<WindowSurface>,
        (device, queue): (wgpu::Device, wgpu::Queue),
        config: wgpu::SurfaceConfiguration,
        capabilities: super::GpuCapabilities,
        image_view_formats: &'static [wgpu::TextureFormat],
        #[cfg(feature = "3d")] settings: Render3DSettings,
    ) -> Self {
        let compile_hold = (device.adapter_info().backend == wgpu::Backend::BrowserWebGpu).then(Default::default);
        // The sRGB view where the window's format is sRGB or it may be
        // viewed as sRGB; else its own format.
        let srgb = config.format.add_srgb_suffix();
        let view_format = if srgb == config.format || config.view_formats.contains(&srgb) {
            srgb
        } else {
            config.format
        };
        let config_format = config.format;
        // --- pipeline ---
        let shader =
            crate::render::shader_code::ShaderCode::new(&device, Some("sprite.wgsl"), include_str!("sprite.wgsl"));

        let camera_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite pipeline layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let pipeline = sprite_pipeline(&device, &layout, &shader, view_format);
        let sprite_pipelines = super::sprite_pipelines::SpritePipelines::new(
            &device,
            &queue,
            &shader,
            &layout,
            &camera_layout,
            &texture_layout,
        );

        let camera = |label| {
            let buffer = device.new_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<Mat4>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &camera_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            (buffer, bind_group)
        };
        let (camera_buffer, camera_bind_group) = camera("camera");
        let (ui_camera_buffer, ui_camera_bind_group) = camera("ui camera");

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sprite sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pixel art sampler"),
            ..Default::default() // nearest
        });
        let repeat_samplers = [wgpu::FilterMode::Linear, wgpu::FilterMode::Nearest].map(|filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("repeating sprite sampler"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        });
        let instance_buffer = Self::create_instance_buffer(&device, INITIAL_INSTANCE_CAPACITY);
        let timer = GpuTimer::new(&device, &queue);
        let timer_refused = GpuTimer::why_none(&device);
        let upload_timer = super::upload_timer::UploadTimer::new(&device, &queue);

        Self {
            window_surface,
            host_scale: 1.0,
            #[cfg(target_os = "android")]
            released_surface: None,
            lifecycle: Default::default(),
            #[cfg(feature = "3d")]
            targets_stale: false,
            #[cfg(feature = "3d")]
            window_render_scale_cap: 1.0,
            #[cfg(feature = "3d")]
            logged_window: None,
            device,
            queue,
            config,
            view_format,
            image_view_formats,
            pipeline,
            camera_buffer,
            camera_mirrors: Default::default(),
            camera_bind_group,
            ui_camera_buffer,
            ui_camera_bind_group,
            sprite_shader: shader,
            sprite_layout: layout,
            camera_layout,
            panel_pipeline: None,
            panel_cameras: Vec::new(),
            view_cameras2d: Vec::new(),
            sprite_views: Vec::new(),
            ui_layers: Vec::new(),
            ui_layers_made: 0,
            ui_layer_cameras: Vec::new(),
            sprite_pipelines,
            lights2d: None,
            post2d: None,
            texture_layout,
            sampler,
            nearest_sampler,
            repeat_samplers,
            repeating: Default::default(),
            textures: Default::default(),
            #[cfg(feature = "3d")]
            texture_alpha: Default::default(),
            #[cfg(all(feature = "video", not(target_arch = "wasm32")))]
            video_yuv: None,
            instance_buffer,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            too_many_sprites: false,
            sprite_mirror: traffic::Mirror::default(),
            sprite_writes: traffic::WriteBatch::default(),
            timer,
            timer_refused,
            // Set by `new_async`'s device-lost callback; a renderer made
            // for the GPU tests registers none (the tests set their own).
            loss: Default::default(),
            acquirer: Default::default(),
            #[cfg(windows)]
            dx12_shaders: None,
            gpu_timing_pinned: false,
            upload_timer,
            capabilities,
            draw_hidden: false,
            only_hidden: false,
            hidden_target: None,
            #[cfg(not(target_arch = "wasm32"))]
            sampled_frame: None,
            hidden_in_flight: std::collections::VecDeque::with_capacity(4),
            #[cfg(not(target_arch = "wasm32"))]
            last_hidden: None,
            stats: RenderStats::default(),
            frame_pipelines: (0, 0.0),
            compile_hold,
            #[cfg(feature = "3d")]
            three: None,
            #[cfg(feature = "3d")]
            frame_gen: Default::default(),
            #[cfg(all(feature = "3d", target_os = "macos"))]
            paced: Default::default(),
            #[cfg(all(feature = "3d", target_os = "macos"))]
            paced_drawable: None,
            #[cfg(feature = "3d")]
            drawn_interval: (None, 1.0 / 60.0),
            #[cfg(all(feature = "3d", target_os = "macos"))]
            drawn_pending: false,
            #[cfg(all(feature = "3d", not(target_os = "macos")))]
            drawn_pending: false,
            buffers_3d: Vec::new(),
            #[cfg(feature = "3d")]
            shown_times: Default::default(),
            #[cfg(all(feature = "3d", windows))]
            dxgi_shown: Default::default(),
            #[cfg(feature = "3d")]
            generation_gpu_ms: 0.0,
            vsync_asked: (true, false),
            #[cfg(all(feature = "3d", target_os = "macos"))]
            paced_frame: None,
            #[cfg(all(feature = "3d", target_os = "macos"))]
            adaptive_range: None,
            #[cfg(all(feature = "3d", target_os = "macos"))]
            paced_hold: 0.0,
            present_rate: None,
            #[cfg(feature = "3d")]
            generated_shot: false,
            #[cfg(feature = "3d")]
            generated_capture: None,
            #[cfg(feature = "3d")]
            readbacks: Default::default(),
            #[cfg(feature = "3d")]
            msaa: settings.msaa,
            #[cfg(feature = "3d")]
            msaa_requested: settings.requested_msaa,
            #[cfg(feature = "3d")]
            msaa_counts: settings.msaa_counts,
            #[cfg(feature = "3d")]
            anisotropy: super::DEFAULT_ANISOTROPY,
            #[cfg(feature = "3d")]
            tiled: settings.tiled,
            #[cfg(feature = "3d")]
            mips: None,
            #[cfg(feature = "3d")]
            mips_stale: Vec::new(),
            display_wait_ms: 0.0,
            #[cfg(feature = "3d")]
            prepare_3d_ms: 0.0,
            #[cfg(feature = "3d")]
            collect_ms: 0.0,
            #[cfg(feature = "3d")]
            last_prepare_3d_ms: 0.0,
            screenshot: None,
            picture: Picture::default(),
            #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
            clips: Default::default(),
            views: Default::default(),
            #[cfg(feature = "inspector")]
            overlay: None,
            #[cfg(feature = "inspector")]
            egui: None,
            #[cfg(feature = "inspector")]
            egui_free: Vec::new(),
            hdr: super::hdr_output::Hdr::plain(super::HdrOutput::default(), None, config_format, true),
            srgb_encode: None,
        }
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite instances"),
            size: (capacity * size_of::<SpriteInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Compiles sprite shader `id` (new or hot reloaded) from its checked,
    /// composed WGSL. On an error the old version stays.
    pub fn set_sprite_shader(
        &mut self,
        id: u32,
        name: &str,
        composed: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        self.sprite_pipelines
            .set_shader(&self.device, id, name, composed, self.view_format)
    }

    /// Sprite shader `id` was freed.
    pub fn free_sprite_shader(&mut self, id: u32) {
        self.sprite_pipelines.free_shader(id);
    }

    /// Compiles 2D screen effect `id` (see `Post2D`).
    pub fn set_effect2d(&mut self, id: u32, name: &str, composed: &str) -> Result<(), Box<super::ShaderDiagnostic>> {
        let Self {
            device, queue, post2d, ..
        } = self;
        post2d
            .get_or_insert_with(|| super::post2d::Post::new(device, queue))
            .set_effect(device, id, name, composed)
    }

    /// 2D screen effect `id` was freed.
    pub fn free_effect2d(&mut self, id: u32) {
        if let Some(post) = &mut self.post2d {
            post.free_effect(id);
        }
    }

    /// Makes or changes sprite material `id`.
    pub fn set_sprite_material(
        &mut self,
        id: u32,
        shader: Option<u32>,
        params: &[glam::Vec4; 4],
        textures: [Option<u32>; 2],
    ) {
        self.sprite_pipelines
            .set_material(&self.device, &self.queue, id, shader, params, textures);
    }

    /// Sprite material `id` was freed.
    pub fn free_sprite_material(&mut self, id: u32) {
        self.sprite_pipelines.free_material(id);
    }

    /// Follows `Post::msaa`: switches the 3D frame and target cameras to
    /// `requested` samples, or the most below it this GPU can take (see
    /// [`MsaaCounts::pick`]), keeping meshes, materials and shaders
    /// (temporal history restarts). Before the 3D pass is made this only
    /// records the count, 1 (multisampling off) included. Once it is made,
    /// it switches between multisampled counts (2, 4 and 8) only: turning
    /// multisampling off or on changes how every pass reads the scene's
    /// depth, so it applies when the 3D pass is made with it (the next
    /// start); until then off is 2x (where the GPU has it), and on is FXAA. A count it can't take keeps the current one, says so once on
    /// stderr, and shows as the Multisampling fallback in the capabilities.
    /// While an asynchronous shader check is pending it waits, and the next
    /// call tries again.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn follow_msaa(&mut self, requested: u32) {
        if requested == self.msaa_requested {
            return;
        }
        match self.msaa_counts.pick(requested) {
            None => ponko_base::say!(
                Warn,
                "post.msaa takes 1, 2, 4 or 8 samples, not {requested}; keeping {}x",
                self.msaa
            ),
            Some(count) => {
                let webgl = self.msaa_counts == MsaaCounts::SINGLE;
                if count != requested && !webgl {
                    ponko_base::say!(
                        Warn,
                        "this GPU can't do {requested}x multisampling here; using {count}x"
                    );
                }
                // Off isn't possible any more once the 3D pass is made with
                // it: the cheapest multisampling there is, until the next start.
                let count = if count == 1 && self.msaa > 1 && self.three.is_some() {
                    self.msaa_counts.pick(2).unwrap_or(self.msaa).min(self.msaa)
                } else {
                    count
                };
                let crossing = (count == 1) != (self.msaa == 1);
                if count != self.msaa {
                    match &mut self.three {
                        // Turned on after it was made without: FXAA smooths
                        // the edges meanwhile (`set_missing_multisampling`).
                        Some(_) if crossing => {}
                        Some(three) => {
                            if !three.set_samples(&self.device, count) {
                                return;
                            }
                            self.msaa = count;
                        }
                        None => self.msaa = count,
                    }
                }
            }
        }
        self.msaa_requested = requested;
        super::capabilities::set_multisampling(&mut self.capabilities, requested, self.msaa);
    }

    /// Follows `Post::anisotropic_filtering`: the 3D materials'
    /// sampler filters with up to `level` samples (1: off), from the next
    /// frame. Before the 3D pass is made this only records the level.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn follow_anisotropy(&mut self, level: u16) {
        if level == self.anisotropy {
            return;
        }
        self.anisotropy = level;
        if let Some(three) = &mut self.three {
            three.set_anisotropy(&self.device, level);
        }
    }

    /// The material sampler's anisotropic filtering (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn anisotropy_in_use(&self) -> Option<u16> {
        self.three.as_ref().map(|three| three.anisotropy())
    }

    /// The 3D frame's samples per pixel (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn msaa_in_use(&self) -> u32 {
        self.msaa
    }

    /// Follows `Graphics::set_vsync`: presents with vsync on or off from
    /// the next frame, reconfiguring the window's surface (nothing else is
    /// made again). Without a window (offscreen), only the mode is kept.
    #[doc(hidden)]
    pub fn set_vsync(&mut self, vsync: bool, adaptive: bool) {
        self.vsync_asked = (vsync, adaptive);
        // Frame generation presents with plain vsync while it runs.
        #[cfg(feature = "3d")]
        let (vsync, adaptive) = if self.frame_gen.asked {
            (true, false)
        } else {
            (vsync, adaptive)
        };
        let offered = self.window_surface.as_ref().map_or(&[][..], |s| &s.present_modes[..]);
        let mode = present_mode(vsync, adaptive, offered);
        if mode == self.config.present_mode {
            return;
        }
        self.config.present_mode = mode;
        if !self.lifecycle.suspended() {
            self.configure_surface();
        }
    }

    /// Follows `Graphics::set_frame_generation`: from the next frame, a
    /// generated frame is shown between each two drawn ones where this
    /// device can make them (see `frame_gen.rs`), presented with vsync.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn set_frame_generation(&mut self, on: bool) {
        self.frame_gen.asked = on;
        self.frame_gen.drawn = 0;
        self.frame_gen.shown = 0;
        self.frame_gen.reset();
        let (vsync, adaptive) = self.vsync_asked;
        self.set_vsync(vsync, adaptive);
    }

    /// Frame generation's counts since it was turned on: frames drawn,
    /// frames shown (generated ones included), and whether the last frame
    /// showed a generated one.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn frame_generation_counts(&self) -> (u64, u64, bool) {
        (
            self.frame_gen.drawn,
            self.frame_gen.shown,
            self.frame_gen.generated_last,
        )
    }

    /// Elsewhere than macOS (no presented times from the system): notes
    /// when frame generation handed an image to the swap chain, the pacing
    /// the statistics report there (the display shows them on the following
    /// refreshes, in order).
    #[cfg(feature = "3d")]
    fn note_presented(&mut self) {
        // Direct3D 12: when images really reached the screen, from the swap
        // chain's statistics (the refresh each was shown on).
        #[cfg(windows)]
        if let Some((count, refresh)) = self.window_surface.as_ref().and_then(|s| dxgi_statistics(&s.surface)) {
            if let Some((last_count, last_refresh)) = self.dxgi_shown.0
                && count == last_count.wrapping_add(1)
            {
                if self.dxgi_shown.1.len() >= 240 {
                    self.dxgi_shown.1.pop_front();
                }
                self.dxgi_shown.1.push_back(refresh.wrapping_sub(last_refresh));
            }
            if self.dxgi_shown.0.is_none_or(|(c, _)| c != count) {
                self.dxgi_shown.0 = Some((count, refresh));
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
            let t = START.get_or_init(web_time::Instant::now).elapsed().as_secs_f64();
            if self.shown_times.len() >= 240 {
                self.shown_times.pop_front();
            }
            self.shown_times.push_back(t);
        }
    }

    /// The intervals (ms) between the images frame generation's paced
    /// presentation put on screen lately (macOS), oldest first: the
    /// display's real pacing.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn frame_generation_shown_intervals(&mut self) -> Vec<f32> {
        #[cfg(target_os = "macos")]
        {
            let mut fresh = Vec::new();
            self.paced.take_presented(&mut fresh);
            for t in fresh {
                if self.shown_times.len() >= 240 {
                    self.shown_times.pop_front();
                }
                self.shown_times.push_back(t);
            }
        }
        // Direct3D 12: the shown intervals, in refreshes of the display.
        #[cfg(windows)]
        if !self.dxgi_shown.1.is_empty() {
            let period = self
                .window_surface
                .as_ref()
                .and_then(|s| s.window.current_monitor())
                .and_then(|m| m.refresh_rate_millihertz())
                .map_or(1000.0 / 60.0, |mhz| 1_000_000.0 / mhz.max(1) as f32);
            return self.dxgi_shown.1.iter().map(|r| *r as f32 * period).collect();
        }
        let times: Vec<f64> = self.shown_times.iter().copied().collect();
        times.windows(2).map(|w| ((w[1] - w[0]) * 1000.0) as f32).collect()
    }

    /// The generator's GPU time per generated frame (ms), averaged over the
    /// frames since the last call; the last average when none were made.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn frame_generation_gpu_ms(&mut self) -> f32 {
        if let Some(three) = &self.three {
            let (ms, frames) = three.take_generation_gpu();
            if frames > 0 {
                self.generation_gpu_ms = ms as f32;
            }
        }
        self.generation_gpu_ms
    }

    /// Follows `Graphics::set_frame_limit`.
    #[doc(hidden)]
    pub fn set_present_rate(&mut self, rate: Option<f32>) {
        self.present_rate = rate;
    }

    /// macOS: how long this frame stays on screen at least with adaptive
    /// vsync on a variable refresh display in fullscreen (see
    /// `paced_present::adaptive_hold`), or `None` (no paced frames) without
    /// adaptive vsync, in a window, or on a fixed-rate display. The
    /// display's range is read again when the window moves to another one.
    #[cfg(all(feature = "3d", target_os = "macos"))]
    fn adaptive_hold(&mut self) -> Option<f64> {
        let window = &self.window_surface.as_ref()?.window;
        if !(self.vsync_asked.1 && self.vsync_asked.0) || window.fullscreen().is_none() {
            return None;
        }
        let monitor = window.current_monitor();
        let bounds = match &self.adaptive_range {
            Some((read_for, bounds)) if *read_for == monitor => *bounds,
            _ => {
                let bounds = monitor
                    .as_ref()
                    .and_then(super::refresh_range::of_monitor)
                    .map(|range| {
                        let min_hz = (range.min_millihertz.max(1) as f64) / 1000.0;
                        (1.0 / f64::from(range.frame_cap_hz()), 1.0 / min_hz)
                    });
                self.adaptive_range = Some((monitor, bounds));
                bounds
            }
        }?;
        Some(super::paced_present::adaptive_hold(self.present_rate, bounds))
    }

    /// How long the paced presentation keeps each image on screen at least
    /// (see `paced_present::min_duration`): the display's vsync alone on a
    /// fixed refresh rate.
    #[cfg(all(feature = "3d", target_os = "macos"))]
    fn paced_wait(&self) -> f64 {
        super::paced_present::min_duration(self.drawn_interval.1, false)
    }

    /// Makes the next generated frame the next screenshot (debugging).
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn shoot_generated_frame(&mut self) {
        self.generated_shot = true;
    }

    /// Frame generation's commands after the frame's own: the generator's
    /// (a generated frame from the last picture and this one) and the copy
    /// of its result into `view`, or, with nothing to generate from, this
    /// frame composed into `view`. Returns whether a frame was generated.
    #[cfg(feature = "3d")]
    fn record_generation(&mut self, view: &wgpu::TextureView, paced: bool) -> (bool, Vec<wgpu::CommandBuffer>) {
        let dt = self.frame_gen.delta_time();
        let generated = match (self.frame_gen.sources(), self.three.as_mut()) {
            (Some(sources), Some(three)) => {
                three.generate_frame((&self.device, &self.queue), sources, dt, self.frame_gen.uses_fsr())
            }
            _ => None,
        };
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame generation"),
        });
        let made = generated.is_some();
        // macOS, paced: the generated image (or, without one, this frame)
        // goes into a drawable taken from the layer now.
        #[cfg(target_os = "macos")]
        let paced_view = {
            let size = (self.config.width, self.config.height);
            if paced && let Some(surface) = &self.window_surface {
                self.paced_drawable = self
                    .paced
                    .acquire(&self.device, &surface.surface, self.config.format, size);
            }
            self.paced_drawable.as_ref().map(|d| {
                d.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.output_format()),
                    ..Default::default()
                })
            })
        };
        #[cfg(target_os = "macos")]
        let view = match &paced_view {
            Some(v) => v,
            // No drawable came (the window went away): nothing is shown.
            None if paced => return (false, generated.into_iter().collect()),
            None => view,
        };
        // Elsewhere, taken late: the copy into the window's image comes after
        // the submission (`present_late`); only a screenshot is recorded here.
        #[cfg(not(target_os = "macos"))]
        if paced {
            if made {
                self.record_generated_shot(&mut encoder);
            }
            return (made, generated.into_iter().chain([encoder.finish()]).collect());
        }
        if made {
            self.frame_gen.record_generated(&mut encoder, view);
            self.record_generated_shot(&mut encoder);
        } else {
            self.frame_gen.record_drawn(&mut encoder, view);
        }
        (made, generated.into_iter().chain([encoder.finish()]).collect())
    }

    /// The generated frame copied for a screenshot, when one was asked
    /// (`shoot_generated_frame`).
    #[cfg(feature = "3d")]
    fn record_generated_shot(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.generated_shot
            && let Some(output) = self.frame_gen.output()
        {
            // In the window's format: the copy pass writes that.
            let format = self.frame_gen.format().unwrap_or(output.format());
            let target = Capture::new(&self.device, output.width(), output.height(), format);
            // The copy pass, as into the window (the capture is a render
            // target, not a copy destination).
            let target_view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.frame_gen.record_generated(encoder, &target_view);
            target.copy(encoder);
            self.generated_capture = Some(target);
            self.generated_shot = false;
        }
    }

    /// Elsewhere than macOS, frame generation's images taken late: the
    /// generated image (or, without one, this frame) put into the window's
    /// next image and presented, after this frame's submission.
    #[cfg(all(feature = "3d", not(target_os = "macos")))]
    fn present_late(&mut self, generated: bool) {
        let Next::Image(next) = self.next_image() else {
            return;
        };
        let view = next.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.output_format()),
            ..Default::default()
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame generation late image"),
        });
        if generated {
            self.frame_gen.record_generated(&mut encoder, &view);
        } else {
            self.frame_gen.record_drawn(&mut encoder, &view);
        }
        self.queue.submit([encoder.finish()]);
        self.present(next);
        self.note_presented();
    }

    /// Takes the window's next image and presents this frame in it (frame
    /// generation, after the generated frame): the swap chain shows it on
    /// the refresh after the generated one.
    #[cfg(feature = "3d")]
    fn present_drawn_frame(&mut self, previous: bool) {
        // macOS: from a drawable of the layer, half a drawn frame after the
        // generated image.
        #[cfg(target_os = "macos")]
        {
            let Some(surface) = &self.window_surface else {
                return;
            };
            let size = (self.config.width, self.config.height);
            if let Some(drawable) = self
                .paced
                .acquire(&self.device, &surface.surface, self.config.format, size)
            {
                let view = drawable.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.output_format()),
                    ..Default::default()
                });
                let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("frame generation drawn frame"),
                });
                self.frame_gen.record_drawn_of(&mut encoder, &view, previous);
                self.queue.submit([encoder.finish()]);
                surface.window.pre_present_notify();
                let refresh = surface
                    .window
                    .current_monitor()
                    .and_then(|m| m.refresh_rate_millihertz())
                    .map_or(1.0 / 60.0, |mhz| 1000.0 / f64::from(mhz.max(1)));
                let wait = super::paced_present::drawn_wait(self.drawn_interval.1, refresh);
                self.paced.present(&self.device, &self.queue, drawable, wait);
                return;
            }
        }
        let Next::Image(next) = self.next_image() else {
            return;
        };
        let view = next.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.output_format()),
            ..Default::default()
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame generation drawn frame"),
        });
        self.frame_gen.record_drawn_of(&mut encoder, &view, previous);
        self.queue.submit([encoder.finish()]);
        self.present(next);
        self.note_presented();
    }

    /// Hands `image` to the window.
    fn present(&self, image: wgpu::SurfaceTexture) {
        if let Some(surface) = &self.window_surface {
            surface.window.pre_present_notify();
        }
        self.queue.present(image);
    }

    /// Which presentation modes the window's surface offers.
    #[doc(hidden)]
    pub fn present_support(&self) -> super::report::PresentSupport {
        let offered = self.window_surface.as_ref().map_or(&[][..], |s| &s.present_modes[..]);
        super::report::PresentSupport {
            adaptive: offered.contains(&wgpu::PresentMode::FifoRelaxed),
            immediate: offered.contains(&wgpu::PresentMode::Immediate),
            mailbox: offered.contains(&wgpu::PresentMode::Mailbox),
        }
    }

    /// Whether frames are presented with vsync (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn vsync(&self) -> bool {
        self.config.present_mode != wgpu::PresentMode::AutoNoVsync
    }

    /// The 3D pass, made on first use (with its white texture).
    #[cfg(feature = "3d")]
    fn three(&mut self) -> &mut super::gpu3d::Renderer3D {
        let three = match self.three.take() {
            Some(three) => three,
            None => self.make_three(),
        };
        self.three.insert(three)
    }

    /// Makes the 3D pass on the heap. Out of line and cold: its frame holds
    /// a whole `Renderer3D`, and it runs once.
    #[cfg(feature = "3d")]
    #[cold]
    #[inline(never)]
    fn make_three(&mut self) -> Box<super::gpu3d::Renderer3D> {
        let white = self.create_texture(1, 1, &[255; 4]);
        let white_array = self.upload_texture_array(1, 1, &[&[255; 4]], false);
        let mut renderer = Box::new(super::gpu3d::Renderer3D::new(
            &self.device,
            &self.texture_layout,
            self.view_format,
            white,
            &white_array,
            self.msaa,
            !self.tiled,
        ));
        // No view formats (WebGL2): sprite textures can't be read through a linear view.
        if self.image_view_formats.is_empty() {
            renderer.without_linear_views();
        }
        renderer.set_anisotropy(&self.device, self.anisotropy);
        renderer
    }

    /// Makes the terrain height map (see `gpu3d/terrain_height.rs`).
    ///
    /// # Errors
    ///
    /// Where the device has no texture slot for it, or the image is wider than its textures go.
    #[cfg(feature = "3d")]
    pub fn create_terrain_height_map(
        &mut self,
        desc: crate::three::TerrainHeightMapDesc,
    ) -> Result<(), crate::error::Error> {
        let device = self.device.clone();
        self.three().create_terrain_height_map(&device, desc)
    }

    /// Frees the terrain height map.
    #[cfg(feature = "3d")]
    pub fn free_terrain_height_map(&mut self) {
        let device = self.device.clone();
        if let Some(three) = &mut self.three {
            three.free_terrain_height_map(&device);
        }
    }

    /// Writes a block of the terrain height map's texels.
    #[cfg(feature = "3d")]
    pub fn write_terrain_heights(&mut self, at: [u32; 2], size: [u32; 2], texels: &[f32]) {
        let queue = self.queue.clone();
        if let Some(three) = &mut self.three {
            three.write_terrain_heights(&queue, at, size, texels);
        }
    }

    #[cfg(feature = "3d")]
    pub fn check_material_inputs(&self, desc: &crate::three::MaterialDesc) -> Result<(), Error> {
        if let Some(three) = &self.three {
            three.check_material_inputs(desc)?;
        }
        Ok(())
    }

    #[cfg(feature = "3d")]
    pub fn set_material_globals(&mut self, values: [[f32; 4]; 16]) {
        self.three().set_material_globals(values);
    }

    #[cfg(feature = "3d")]
    pub fn create_material(&mut self, id: u32, desc: &crate::three::GpuMaterialDesc) {
        self.material_mips(desc);
        let device = self.device.clone();
        self.three();
        let three = self.three.as_mut().expect("just made");
        three.create_material_at(&device, id, desc, &self.textures);
    }

    #[cfg(feature = "3d")]
    pub fn update_material(
        &mut self,
        id: u32,
        desc: &crate::three::GpuMaterialDesc,
        batches: &[Option<crate::three::instances::Batch>],
    ) {
        self.material_mips(desc);
        if let Some(three) = &mut self.three
            && three.update_material(&self.device, &self.queue, id, desc, &self.textures)
        {
            three.refresh_batch_material(&self.device, &self.queue, id, batches);
        }
    }

    /// Builds the 3D pipeline variants frames would build when first drawn
    /// (see `Renderer3D::warm_pipelines`).
    #[cfg(feature = "3d")]
    pub fn warm_pipelines(&mut self) {
        let device = self.device.clone();
        self.three().warm_pipelines(&device);
    }

    /// Builds unbuilt pipeline variants until `deadline` (see
    /// `Shaders::warm_step`): (built, total).
    #[cfg(feature = "3d")]
    pub fn warm_pipelines_until(&mut self, deadline: Option<crate::perf::Instant>) -> (usize, usize) {
        let device = self.device.clone();
        self.three().warm_pipelines_until(&device, deadline)
    }

    /// Builds the listed pipeline variants until `deadline` (see
    /// `Shaders::warm_listed`): (built, total).
    #[cfg(feature = "3d")]
    pub fn warm_pipelines_listed(
        &mut self,
        listed: &[(u64, u8)],
        deadline: Option<crate::perf::Instant>,
    ) -> (usize, usize) {
        let device = self.device.clone();
        self.three().warm_pipelines_listed(&device, listed, deadline)
    }

    /// The material shaders' rebuild for new parts, if one runs (see
    /// `Renderer3D::shader_rebuild_progress`): (sets built, sets).
    #[cfg(feature = "3d")]
    pub fn shader_rebuild_progress(&self) -> Option<(usize, usize)> {
        self.three.as_ref().and_then(|t| t.shader_rebuild_progress())
    }

    /// The pipeline variants built beyond the plain ones (see
    /// `Shaders::built_variants`).
    #[cfg(feature = "3d")]
    pub fn pipeline_variants(&self) -> Vec<(u64, u8)> {
        self.three.as_ref().map(|t| t.pipeline_variants()).unwrap_or_default()
    }

    /// Opens the driver's pipeline cache in `dir`.
    #[cfg(feature = "3d")]
    pub fn open_pipeline_cache(&mut self, dir: &std::path::Path) -> super::PipelineDiskCache {
        // Direct3D 12: the engine's shader cache, opened before the 3D
        // renderer (made on first use, here at the latest) builds anything.
        #[cfg(windows)]
        if let Some(shaders) = &self.dx12_shaders {
            let state = shaders.open_dir(dir);
            let _ = self.three();
            return state;
        }
        let device = self.device.clone();
        self.three().open_pipeline_cache(&device, dir)
    }

    /// Saves the driver's pipeline cache; the bytes written.
    #[cfg(feature = "3d")]
    pub fn save_pipeline_cache(&self) -> std::io::Result<usize> {
        #[cfg(windows)]
        if let Some(shaders) = &self.dx12_shaders {
            return shaders.save();
        }
        self.three.as_ref().map_or(Ok(0), |t| t.save_pipeline_cache())
    }

    /// Whether projected decals can be drawn (see `gpu3d::supports_decals`).
    #[cfg(feature = "3d")]
    pub fn supports_decals(&self) -> bool {
        super::gpu3d::supports_decals(&self.device)
    }

    /// Whether global illumination can be drawn (see `gpu3d::supports_gi`).
    #[cfg(feature = "3d")]
    pub fn supports_gi(&self) -> bool {
        super::gpu3d::supports_gi(&self.device)
    }

    /// Whether texture compute passes run as fragment passes here: the GPU
    /// has no compute shaders (WebGL2; see `gpu3d/compute_fragment.rs`).
    #[cfg(feature = "3d")]
    pub fn computes_as_fragments(&self) -> bool {
        !super::gpu3d::can_compute(&self.device)
    }

    /// The largest texture array this GPU takes: width and height, and layers.
    #[cfg(feature = "3d")]
    pub fn max_texture_array_size(&self) -> (u32, u32) {
        let limits = self.device.limits();
        (limits.max_texture_dimension_2d, limits.max_texture_array_layers)
    }

    /// Uploads a texture array (RGBA8, one image per layer, sRGB unless
    /// `linear`) with mipmaps; returns its id among the 3D arrays.
    #[cfg(feature = "3d")]
    pub fn create_texture_array(&mut self, slot: u32, width: u32, height: u32, layers: &[&[u8]], linear: bool) {
        let texture = self.upload_texture_array(width, height, layers, linear);
        self.three().add_texture_array_at(slot, &texture);
    }

    /// Writes `layers` (RGBA8) to the block of `size` texels at `at` of each
    /// layer of texture array `slot` and makes its mipmaps again.
    #[cfg(feature = "3d")]
    pub fn update_texture_array(&mut self, slot: u32, at: [u32; 2], size: [u32; 2], layers: &[&[u8]]) {
        let Some(texture) = self.three().resources.texture_array(slot).cloned() else {
            return;
        };
        let layers = &*stored_layers(layers, self.device.adapter_info().backend);
        for (i, rgba) in layers.iter().enumerate() {
            self.queue.uploading(Upload::Textures).write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: at[0],
                        y: at[1],
                        z: i as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size[0]),
                    rows_per_image: Some(size[1]),
                },
                wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
            );
        }
        let linear = texture.format() == wgpu::TextureFormat::Rgba8Unorm;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mips = self
            .mips
            .get_or_insert_with(|| super::mips::MipMaker::new(&self.device));
        mips.generate(&self.device, &mut encoder, &texture, linear);
        self.queue.submit([encoder.finish()]);
    }

    #[cfg(feature = "3d")]
    fn upload_texture_array(&mut self, width: u32, height: u32, layers: &[&[u8]], linear: bool) -> wgpu::Texture {
        let layers = &*stored_layers(layers, self.device.adapter_info().backend);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers.len() as u32,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d texture array"),
            size,
            mip_level_count: super::mips::levels(width, height),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if linear {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                wgpu::TextureFormat::Rgba8UnormSrgb
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        for (i, rgba) in layers.iter().enumerate() {
            self.queue.uploading(Upload::Textures).write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: i as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    depth_or_array_layers: 1,
                    ..size
                },
            );
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mips = self
            .mips
            .get_or_insert_with(|| super::mips::MipMaker::new(&self.device));
        mips.generate(&self.device, &mut encoder, &texture, linear);
        self.queue.submit([encoder.finish()]);
        texture
    }

    /// Mipmaps for the textures a material reads.
    #[cfg(feature = "3d")]
    fn material_mips(&mut self, desc: &crate::three::GpuMaterialDesc) {
        // Normal and ORM maps (the 2nd and 3rd) hold data, not colors, and
        // so do some of a layered material's images.
        let [layer0, layer1] = desc.linear_custom;
        let linear = [false, true, true, false, layer0, layer1];
        for (map, linear) in desc.textures.iter().zip(linear) {
            if let Some(id) = *map {
                self.ensure_mips(id, linear);
            }
        }
        if let Some(inputs) = &desc.inputs {
            for id in inputs.textures.into_iter().flatten() {
                self.ensure_mips(id, false);
            }
        }
    }

    #[cfg(feature = "3d")]
    pub fn create_gpu_buffer(&mut self, id: u32, len: u32, data: &[glam::Vec4]) {
        let device = self.device.clone();
        self.three().create_gpu_buffer(&device, id, len, data);
    }
    #[cfg(feature = "3d")]
    pub fn free_gpu_buffer(&mut self, id: u32) {
        self.three().free_gpu_buffer(id);
    }
    #[cfg(feature = "3d")]
    pub fn write_gpu_buffer(&mut self, id: u32, offset: u32, data: &[glam::Vec4]) {
        let queue = self.queue.clone();
        self.three().write_gpu_buffer(&queue, id, offset, data);
    }
    /// Queues read `read` of `len` elements of GPU buffer `id` from
    /// `offset`, copied at the end of the frame (`submit_readbacks`).
    #[cfg(feature = "3d")]
    pub fn read_gpu_buffer(&mut self, read: u32, id: u32, offset: u32, len: u32) {
        let buffer = self.three().gpu_buffer(id).cloned();
        self.readbacks.read_buffer(read, buffer.as_ref(), offset, len);
    }
    /// Queues read `read` of the `size` texels at `at` of render target
    /// `id` (a live one: the engine checked it).
    #[cfg(feature = "3d")]
    pub fn read_render_target(&mut self, read: u32, id: u32, at: [u32; 2], size: [u32; 2]) {
        if let Some(tex) = self.textures.live(id) {
            self.readbacks.read_texture(read, &tex.texture, at, size);
        }
    }
    /// Copies what this frame's reads asked for and starts mapping it.
    #[cfg(feature = "3d")]
    pub fn submit_readbacks(&mut self) {
        self.readbacks.submit(&self.device, &self.queue);
    }
    /// How many readback staging buffers there are (spare and in flight).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn readback_staging_buffers(&self) -> usize {
        self.readbacks.staging_buffers()
    }
    /// Hands over the reads that finished, without waiting.
    #[cfg(feature = "3d")]
    pub fn collect_readbacks(
        &mut self,
        done: impl FnMut(u32, Result<&[glam::Vec4], (crate::error::ErrorKind, &'static str)>),
    ) {
        self.readbacks.collect(&self.device, done);
    }
    #[cfg(feature = "3d")]
    pub fn set_gpu_buffer_motion(&mut self, id: u32, keep: bool) {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        self.three().set_gpu_buffer_motion(&device, &queue, id, keep);
    }
    /// Moves the renderer's own world-space state by `-delta` (see
    /// `Graphics::shift_origin`); `batches`: the engine's static batch
    /// rows, moved already. GPU-driven rows' records are not uploaded.
    #[cfg(feature = "3d")]
    pub fn shift_origin(&mut self, delta: glam::Vec3, batches: &[Option<crate::three::instances::Batch>]) {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        if let Some(three) = &mut self.three {
            three.shift_origin(&device, &queue, delta, batches);
        }
    }
    #[cfg(feature = "3d")]
    pub fn set_instance_batch(&mut self, id: u32, batch: Option<&crate::three::instances::Batch>) {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        self.three().set_instance_batch(&device, &queue, id, batch);
    }
    #[cfg(feature = "3d")]
    pub fn write_instance_records(&mut self, id: u32, batch: &crate::three::instances::Batch, changed: &[u32]) {
        let queue = self.queue.clone();
        self.three().write_instance_records(&queue, id, batch, changed);
    }
    #[cfg(feature = "3d")]
    pub fn move_instances(&mut self, moves: impl FnOnce(&mut dyn FnMut(u32, crate::three::instances::Moved<'_>))) {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        self.three().move_instances_gathered(&device, &queue, moves);
    }
    /// Whether path batch row `id` is placed by the GPU's compute pass
    /// (else the engine places its instances on the CPU).
    #[cfg(feature = "3d")]
    pub fn instance_paths_on_gpu(&self, id: u32) -> bool {
        self.three.as_ref().is_some_and(|t| t.instance_paths_on_gpu(id))
    }
    /// Hands path batch row `id` its frame (see `Graphics::flush_instance_paths`).
    #[cfg(feature = "3d")]
    pub fn advance_instance_paths(
        &mut self,
        id: u32,
        batch: &crate::three::instances::Batch,
        frame: &crate::three::paths::PathFrame<'_>,
    ) {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        self.three().advance_instance_paths(&device, &queue, id, batch, frame);
    }
    #[cfg(feature = "3d")]
    pub fn set_crowd(&mut self, id: u32, crowd: Option<&crate::three::crowd::CrowdData>) {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        self.three().set_crowd(&device, &queue, id, crowd);
    }
    #[cfg(feature = "3d")]
    pub fn set_crowd_looks(&mut self, id: u32, first: u32, looks: &[crate::three::crowd::CrowdLook]) {
        let queue = self.queue.clone();
        self.three().set_crowd_looks(&queue, id, first, looks);
    }
    #[cfg(feature = "3d")]
    pub fn set_mesh_gpu_buffer(&mut self, mesh: u32, b: u32, count: u32) {
        self.three().set_mesh_gpu_buffer(mesh, b, count);
    }
    /// Compiles a compute pass; its id, or the compiler's message.
    #[cfg(feature = "3d")]
    pub fn create_compute(
        &mut self,
        slot: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().create_compute_at(&device, slot, name, source)
    }

    /// Recompiles compute pass `id` in place (hot reload).
    #[cfg(feature = "3d")]
    pub fn replace_compute(
        &mut self,
        id: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().replace_compute(&device, id, name, source)
    }

    /// Compiles a sky shader; its id, or the compiler's message.
    #[cfg(feature = "3d")]
    pub fn create_sky_shader(&mut self, name: &str, source: &str) -> Result<u32, Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().create_sky_shader(&device, name, source)
    }

    /// Recompiles sky shader `id` (hot reload).
    #[cfg(feature = "3d")]
    pub fn replace_sky_shader(
        &mut self,
        id: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().replace_sky_shader(&device, id, name, source)
    }

    /// Compiles a screen effect; its id, or the compiler's message.
    #[cfg(feature = "3d")]
    pub fn create_effect(
        &mut self,
        slot: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().create_effect_at(&device, slot, name, source)
    }

    /// Recompiles screen effect `id` (hot reload).
    #[cfg(feature = "3d")]
    pub fn replace_effect(
        &mut self,
        id: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().replace_effect(&device, id, name, source)
    }

    /// Shaders whose pipelines the GPU rejected after they were put in use
    /// (a browser's WebGPU answers late): the previous ones are back.
    #[cfg(feature = "3d")]
    pub fn poll_shader_checks(&mut self, out: &mut Vec<super::gpu3d::LateShaderError>) {
        let device = self.device.clone();
        if let Some(three) = self.three.as_mut() {
            three.poll_shader_checks(&device, out);
        }
    }

    /// Compiles a material shader; its index, or the compiler's message.
    #[cfg(feature = "3d")]
    pub fn create_shader(
        &mut self,
        slot: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().create_shader_at(&device, slot, name, source)
    }

    #[cfg(feature = "3d")]
    pub fn replace_shader(
        &mut self,
        id: u32,
        name: &str,
        source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let device = self.device.clone();
        self.three().replace_shader(&device, id, name, source)
    }

    #[cfg(feature = "3d")]
    /// Makes 3D mesh `id`: a freed mesh's id, or the next new one.
    #[cfg(feature = "3d")]
    pub fn create_mesh(
        &mut self,
        id: u32,
        data: &crate::render::MeshData,
        parts: &[(std::ops::Range<u32>, crate::render::Material)],
        skinned: bool,
    ) {
        let device = self.device.clone();
        self.three().create_mesh_at(&device, id, data, parts, skinned);
    }

    /// The 3D renderer, once made (tests read its statistics).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn renderer3d(&self) -> Option<&super::gpu3d::Renderer3D> {
        self.three.as_deref()
    }

    /// Puts `data` in place of 3D mesh `id`'s geometry.
    #[cfg(feature = "3d")]
    pub fn update_mesh(
        &mut self,
        id: u32,
        data: &crate::render::MeshData,
        parts: &[(std::ops::Range<u32>, crate::render::Material)],
    ) {
        let device = self.device.clone();
        self.three().update_mesh(&device, id, data, parts);
    }

    /// Frees 3D mesh `id`'s GPU memory.
    #[cfg(feature = "3d")]
    pub fn free_mesh(&mut self, id: u32) {
        self.three().free_mesh(id);
    }

    /// Puts the newest depth grid for occlusion culling, if one came back,
    /// into `slot`, keeping the one it held to build a later one in.
    #[cfg(feature = "3d")]
    pub fn replace_occlusion(&mut self, slot: &mut Option<crate::three::occlusion::OcclusionGrid>) {
        if let Some(three) = self.three.as_mut() {
            three.replace_occlusion(slot);
        }
    }

    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn follow_window_render_scale(&mut self, cap: impl FnOnce(UVec2) -> f32) {
        self.window_render_scale_cap = cap(UVec2::new(self.config.width, self.config.height));
    }

    /// The largest render scale the window allows (1 without a native pixel
    /// cap).
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn window_render_scale_cap(&self) -> f32 {
        self.window_render_scale_cap
    }

    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn window_render_sizes(&self, panel: Option<UVec2>) -> Option<WindowRenderSizes> {
        Some(WindowRenderSizes {
            backing: UVec2::new(self.config.width, self.config.height),
            panel,
            scene: self.three.as_ref()?.scene_size()?,
        })
    }

    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn log_window_render_sizes(&mut self, panel: Option<UVec2>, native_cap: bool) {
        // Another program shows the picture at whatever size it likes, and
        // changes that as often: there is no display to say something of.
        if self.window_surface.is_none() {
            return;
        }
        let Some(sizes) = self.window_render_sizes(panel) else {
            return;
        };
        // Log display and preference changes. The HUD follows every 3D size,
        // including changes in render scale from automatic quality.
        let key = (sizes.backing, sizes.panel, native_cap);
        if self.logged_window != Some(key) {
            self.logged_window = Some(key);
            ponko_base::say!(Info, "{sizes}");
        }
    }

    /// Uploads the frame's 3D models, camera and light for the next `render`,
    /// which clears to `clear`. `collect_ms`: how long collecting the models
    /// took, counted in `cpu_ms`.
    /// Returns whether the frame was prepared: `false` while a held frame
    /// (see `compile_holding`) leaves what an earlier one prepared as it was.
    #[cfg(feature = "3d")]
    pub fn prepare_3d(&mut self, scene: &crate::three::Scene3D<'_>, clear: Color, collect_ms: f32) -> bool {
        if self.compile_holding() {
            return false;
        }
        let start = web_time::Instant::now();
        self.drop_stale_targets();
        let size = (self.config.width, self.config.height);
        let lut = scene.post.lut.and_then(|t| self.textures.lookup_table(t.id));
        if !scene.frame.debug_lines.is_empty() {
            self.three(); // debug lines draw in the 3D frame, even without models
        }
        let generating = self.frame_gen.asked && self.frame_gen.supported(&self.device);
        if let Some(three) = &mut self.three {
            three.window_render_scale_cap = self.window_render_scale_cap;
            three.set_frame_generation(generating);
            three.set_hdr_headroom(self.hdr.tonemap_headroom());
            three.set_missing_multisampling(self.msaa_requested > 1 && self.msaa == 1);
            three.set_background(crate::render::pixels::linear_wgpu(clear));
            let input = super::gpu3d::Prepare3D { scene, lut, size };
            three.prepare(&self.device, &self.queue, &input);
        }
        self.prepare_3d_ms = collect_ms + start.elapsed().as_secs_f32() * 1000.0;
        self.collect_ms = collect_ms;
        true
    }

    /// Draws the 3D frame of several cameras (`SceneSettings::views`), each
    /// into a picture of its rectangle's size, for `render` to copy into the
    /// window: the main camera's `main` into `main_rect`, then each of
    /// `views` (its frame, rectangle and clear color) in order. Each is
    /// prepared, drawn and submitted before the next is prepared; the main
    /// frame first, as it draws the shadow maps the others read.
    /// Returns whether they were prepared, as [`prepare_3d`](Self::prepare_3d).
    #[cfg(feature = "3d")]
    pub fn prepare_3d_views<'a>(
        &mut self,
        main: (&crate::three::Scene3D<'a>, super::viewport::Viewport, Color),
        views: impl ExactSizeIterator<Item = (crate::three::Scene3D<'a>, super::viewport::Viewport, Color)>,
        collect_ms: f32,
    ) -> bool {
        if self.compile_holding() {
            return false;
        }
        let start = web_time::Instant::now();
        self.drop_stale_targets();
        if !main.0.frame.debug_lines.is_empty() || main.0.frame.window_views.iter().any(|f| !f.debug_lines.is_empty()) {
            self.three(); // debug lines draw in the 3D frame, even without models
        }
        let Some(three) = &mut self.three else {
            self.views.frame3d.clear();
            return true;
        };
        three.window_render_scale_cap = self.window_render_scale_cap;
        three.set_hdr_headroom(self.hdr.tonemap_headroom());
        three.set_missing_multisampling(self.msaa_requested > 1 && self.msaa == 1);
        if let Some(timer) = &mut self.timer {
            timer.collect(&self.device);
            timer.begin_frame();
            self.views.timer_begun = true;
        }
        let textures = &self.textures;
        let lut = |post: &crate::three::Post| post.lut.and_then(|t| textures.lookup_table(t.id));
        self.views.draw_3d(
            &self.device,
            &self.queue,
            three,
            self.view_format,
            [self.config.width, self.config.height],
            (*main.0, main.1, main.2),
            views,
            &lut,
            textures,
            self.timer.as_ref(),
        );
        self.prepare_3d_ms = collect_ms + start.elapsed().as_secs_f32() * 1000.0;
        self.collect_ms = collect_ms;
        true
    }

    /// Forgets the 3D views' state and pictures: the frame has one camera
    /// filling the window again.
    #[cfg(feature = "3d")]
    pub fn drop_3d_views(&mut self) {
        if let Some(three) = &mut self.three
            && three.view_count() > 0
        {
            three.keep_views(&self.device, 0);
        }
        self.views.outputs.clear();
        self.views.frame3d.clear();
    }

    pub fn display_wait_ms(&self) -> f32 {
        self.display_wait_ms
    }

    /// What this renderer holds on the GPU, counted from its own tables
    /// (`Ctx::asset_inventory`).
    pub fn residency(&self) -> Option<super::report::GpuResidency> {
        #[cfg_attr(not(feature = "3d"), allow(unused_mut))]
        let mut r = super::report::GpuResidency {
            textures: self.textures.len(),
            texture_bytes: self.textures.iter().map(|t| texture_bytes(&t.texture)).sum(),
            ..Default::default()
        };
        #[cfg(feature = "3d")]
        if let Some(three) = &self.three {
            (r.meshes, r.mesh_bytes, r.gpu_buffers, r.gpu_buffer_bytes) = three.residency();
            r.mesh_cpu_bytes = three.mesh_arena_cpu_bytes();
        }
        Some(r)
    }

    /// The CPU memory kept about textures' alpha (see `texture_alpha`):
    /// `None` without the `3d` feature, which keeps none.
    pub fn texture_alpha_memory(&self) -> Option<super::report::TextureAlphaMemory> {
        #[cfg(feature = "3d")]
        {
            let m = self.texture_alpha.memory();
            Some(super::report::TextureAlphaMemory {
                summaries: m.summaries,
                masks: m.masks,
                mask_bytes: m.mask_bytes,
                bytes: m.bytes,
            })
        }
        #[cfg(not(feature = "3d"))]
        None
    }

    /// The GPU memory this renderer holds, by class, with the adapter's
    /// own figure where the platform reports one (see `memory.rs`). Built
    /// when asked for; never per frame.
    pub fn gpu_memory(&self) -> Option<super::report::GpuMemory> {
        Some(self.gpu_memory_listed(false).0)
    }

    /// What the system says about this GPU's own memory for the game (see
    /// `memory::video_memory`). Asks the system each call.
    pub fn video_memory(&self) -> Option<super::report::VideoMemory> {
        super::memory::video_memory(&self.device, &self.device.adapter_info())
    }

    /// [`gpu_memory`](Self::gpu_memory), and with `list`, every texture and
    /// buffer it counted, largest first (`perf.get`'s `gpu_allocations`).
    #[doc(hidden)]
    pub fn gpu_memory_listed(&self, list: bool) -> (super::report::GpuMemory, Vec<super::memory::GpuAllocation>) {
        use super::memory::{MemoryClass as C, MemoryTally};
        let mut t = if list {
            MemoryTally::listing()
        } else {
            MemoryTally::default()
        };
        #[cfg(feature = "3d")]
        if let Some(three) = &self.three {
            three.tally_memory(&mut t);
            self.frame_gen.tally_memory(&mut t);
        }
        if let Some(lights) = &self.lights2d {
            lights.tally_memory(&mut t);
        }
        #[cfg(feature = "3d")]
        self.readbacks.tally_memory(&mut t);
        if let Some(hidden) = &self.hidden_target {
            t.texture(C::FrameTargets, "offscreen frame", hidden);
        }
        if let Some(frame) = self
            .hdr
            .pass
            .as_ref()
            .and_then(super::hdr_output::HdrPass::frame_texture)
        {
            t.texture(C::FrameTargets, "hdr frame", frame);
        }
        if let Some(frame) = self
            .srgb_encode
            .as_ref()
            .and_then(super::srgb_output::SrgbEncode::frame_texture)
        {
            t.texture(C::FrameTargets, "srgb frame", frame);
        }
        if let Some(overlay) = self
            .hdr
            .pass
            .as_ref()
            .and_then(super::hdr_output::HdrPass::overlay_texture)
        {
            t.texture(C::FrameTargets, "hdr overlay", overlay);
        }
        t.buffer(C::InstanceBatches, "sprite instances", &self.instance_buffer);
        for buffer in [&self.camera_buffer, &self.ui_camera_buffer]
            .into_iter()
            .chain(self.panel_cameras.iter().map(|(b, _)| b))
            .chain(self.view_cameras2d.iter().map(|(b, _)| b))
        {
            t.buffer(C::Other, "2d camera", buffer);
        }
        self.sprite_pipelines.tally_memory(&mut t);
        if let Some(timer) = &self.timer {
            timer.tally_memory(&mut t);
        }
        for texture in self
            .textures
            .iter()
            .map(|t| &t.texture)
            .chain(self.textures.blank().map(|b| &b.texture))
        {
            t.texture(C::Textures, "texture", texture);
        }
        let (mut memory, allocations) = t.finish_listed();
        let (bytes, note) = super::memory::adapter_bytes(&self.device);
        memory.adapter_bytes = bytes;
        memory.adapter_note = note.into();
        (memory, allocations)
    }

    pub fn max_texture_size(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// A texture target cameras draw into (linear HDR); returns its id.
    #[cfg(feature = "3d")]
    /// `mips`: with a full mip chain (made again after each write, see
    /// `gpu3d/target_mips.rs`).
    pub fn create_render_target(&mut self, width: u32, height: u32, mips: bool) -> u32 {
        // Made first: making the 3D renderer adds textures of its own, and
        // the id below must be this one's.
        self.three();
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: if mips { super::mips::levels(width, height) } else { 1 },
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: super::gpu3d::HDR_FORMAT,
            // Drawn into by target cameras, copied into by compute passes.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let bind_group = self.sprite_bind_group(&texture, false, false);
        let id = self.textures.add(GpuTexture {
            bind_group,
            texture: texture.clone(),
            nearest: false,
            // Drawn fresh each frame: the renderer makes its levels (if
            // it has any), not the texture uploader.
            mips: Some(false),
        });
        self.three().add_render_target(id, &texture);
        id
    }

    /// Whether this GPU times the asset group and streaming steps' texture
    /// and mesh buffer uploads, and textures made outside them (it has
    /// timestamp queries).
    pub fn times_uploads(&self) -> bool {
        self.upload_timer.is_some() || super::upload_timer::active()
    }

    /// Times the texture and mesh buffer uploads made on this thread, as
    /// `step`'s, until [`end_timed_uploads`](Self::end_timed_uploads).
    pub fn begin_timed_uploads(&mut self, step: super::upload_timer::UploadStep) {
        if let Some(timer) = self.upload_timer.take() {
            super::upload_timer::activate(timer, step);
        }
    }

    /// Stops timing uploads; their GPU time comes back through
    /// [`collect_upload_times`](Self::collect_upload_times) a few frames
    /// later. Meshes made meanwhile are copied into the shared mesh arena
    /// first (the frame's draw would copy them anyway), so their copies are
    /// timed with the step's.
    pub fn end_timed_uploads(&mut self) {
        #[cfg(feature = "3d")]
        if super::upload_timer::active()
            && let Some(three) = &mut self.three
        {
            three.flush_mesh_arena(&self.device, &self.queue);
        }
        if let Some(timer) = super::upload_timer::deactivate() {
            self.upload_timer = Some(timer);
        }
    }

    /// Starts timing a texture made outside the steps, unless a step's
    /// uploads are being timed already (it is then theirs): whether it did.
    fn begin_created_upload(&mut self) -> bool {
        if self.upload_timer.is_none() {
            return false;
        }
        self.begin_timed_uploads(super::upload_timer::UploadStep::Created);
        true
    }

    /// Stops timing a made texture, if `timed` (`begin_created_upload`).
    fn end_created_upload(&mut self, timed: bool) {
        if timed && let Some(timer) = super::upload_timer::deactivate() {
            self.upload_timer = Some(timer);
        }
    }

    /// Calls `done` with each timed step whose GPU time came back.
    pub fn collect_upload_times(&mut self, done: impl FnMut(super::upload_timer::UploadStep, f32)) {
        if let Some(timer) = &mut self.upload_timer {
            timer.collect(done);
        }
    }

    /// Writes `texels` (RGBA half floats, 8 bytes each) into render target
    /// `id`, `width` x `height`: a field the CPU worked out.
    #[cfg(feature = "3d")]
    pub fn write_render_target(&mut self, id: u32, width: u32, height: u32, texels: &[u8]) {
        if self.textures.live(id).is_none() {
            return;
        }
        self.three().wrote_render_target(id);
        let Some(tex) = self.textures.live(id) else {
            return;
        };
        self.queue.uploading(Upload::Textures).write_texture(
            tex.texture.as_image_copy(),
            texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Uploads RGBA8 (sRGB) pixels and returns the texture's id.
    /// Outside the asset group and streaming steps, its upload is timed
    /// with the frame's other made textures ([`UploadStep::Created`](super::upload_timer::UploadStep::Created)).
    pub fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> u32 {
        let timed = self.begin_created_upload();
        let texture = self.upload_texture(width, height, rgba);
        self.end_created_upload(timed);
        let bind_group = self.sprite_bind_group(&texture, false, false);
        let id = self.textures.add(GpuTexture {
            bind_group,
            texture,
            nearest: false,
            #[cfg(feature = "3d")]
            mips: None,
        });
        #[cfg(feature = "3d")]
        self.texture_alpha.created(id, width, height, rgba);
        id
    }

    /// Uploads an RGBA8 (sRGB) texture with its whole mip chain, made by
    /// the caller (`chain`: the full size, then each level half as large,
    /// down to 1 × 1), and returns its id. 3D materials use these mips
    /// instead of making their own on the GPU (a copy, a pass per level
    /// and a submit), which for many small textures made a frame (terrain
    /// tiles) costs far more than writing the levels.
    #[cfg(feature = "3d")]
    pub fn create_texture_with_mips(&mut self, width: u32, height: u32, chain: &[u8]) -> u32 {
        let mut timed = self.begin_created_upload();
        let levels = super::mips::levels(width, height);
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("texture with mipmaps"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: self.image_view_formats,
        });
        let (mut w, mut h, mut at) = (width, height, 0);
        for level in 0..levels {
            let bytes = (w * h * 4) as usize;
            let Some(pixels) = chain.get(at..at + bytes) else { break };
            self.queue.uploading(Upload::Textures).write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            at += bytes;
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
            // Only the full-size level is timed: each timed copy is a
            // submission of its own, and the smaller levels (a third of the
            // bytes together) join the frame's batched writes instead.
            self.end_created_upload(timed);
            timed = false;
        }
        let bind_group = self.sprite_bind_group(&texture, false, false);
        let id = self.textures.add(GpuTexture {
            bind_group,
            texture,
            nearest: false,
            // Its colour mips are made: none to make for a material.
            mips: Some(false),
        });
        let full = (width * height * 4) as usize;
        self.texture_alpha
            .created(id, width, height, &chain[..full.min(chain.len())]);
        id
    }

    /// The block-compressed formats this device samples.
    #[cfg(feature = "compressed-textures")]
    pub fn compressed_formats(&self) -> super::block_format::GpuFormats {
        super::blocks::gpu_formats(self.device.features())
    }

    /// Uploads a block-compressed texture with its mipmaps and returns its
    /// id. It keeps its own mipmaps: none are made for 3D materials.
    #[cfg(feature = "compressed-textures")]
    pub fn create_compressed_texture(&mut self, image: &super::block_format::CompressedImage) -> u32 {
        let timed = self.begin_created_upload();
        let texture = super::blocks::upload(
            &self.device,
            &self.queue,
            "compressed texture",
            &[image],
            !self.image_view_formats.is_empty(),
        );
        self.end_created_upload(timed);
        let bind_group = self.sprite_bind_group(&texture, false, false);
        self.textures.add(GpuTexture {
            bind_group,
            texture,
            nearest: false,
            #[cfg(feature = "3d")]
            mips: Some(!image.srgb),
        })
    }

    /// Replaces texture `id` with a block-compressed image (resolution
    /// streaming, hot reload), like [`replace_texture`](Self::replace_texture).
    #[cfg(feature = "compressed-textures")]
    pub fn replace_compressed_texture(&mut self, id: u32, image: &super::block_format::CompressedImage) {
        let Some(old) = self.textures.live(id) else {
            return;
        };
        let nearest = old.nearest;
        let texture = super::blocks::upload(
            &self.device,
            &self.queue,
            "compressed texture",
            &[image],
            !self.image_view_formats.is_empty(),
        );
        let bind_group = self.sprite_bind_group(&texture, nearest, self.repeating.contains(&id));
        *self.textures.live_mut(id).expect("live") = GpuTexture {
            bind_group,
            texture,
            nearest,
            #[cfg(feature = "3d")]
            mips: Some(!image.srgb),
        };
        #[cfg(feature = "3d")]
        {
            // No CPU copy of its alpha to compare: count it as changed.
            self.texture_alpha.forget(id);
            if let Some(three) = &mut self.three {
                three.texture_alpha_changed(id, true);
                three.texture_replaced(&self.device, &self.textures, id);
            }
        }
    }

    /// Uploads a texture array of block-compressed layers (one size and
    /// format) with their mipmaps; returns its id among the 3D arrays.
    #[cfg(all(feature = "3d", feature = "compressed-textures"))]
    pub fn create_compressed_texture_array(&mut self, slot: u32, layers: &[&super::block_format::CompressedImage]) {
        let layers = &*stored_layers(layers, self.device.adapter_info().backend);
        let texture = super::blocks::upload(&self.device, &self.queue, "3d compressed texture array", layers, false);
        self.three().add_texture_array_at(slot, &texture);
    }

    /// Replaces texture `id` with `rgba` at a new size (resolution
    /// streaming): the same id, sampling and mipmap kind, so sprites and
    /// materials showing it see the new pixels at once.
    pub fn replace_texture(&mut self, id: u32, width: u32, height: u32, rgba: &[u8]) {
        let Some(old) = self.textures.live(id) else {
            return;
        };
        let nearest = old.nearest;
        #[cfg(feature = "3d")]
        let mips = old.mips;
        let texture = self.upload_texture(width, height, rgba);
        let bind_group = self.sprite_bind_group(&texture, nearest, self.repeating.contains(&id));
        *self.textures.live_mut(id).expect("live") = GpuTexture {
            bind_group,
            texture,
            nearest,
            #[cfg(feature = "3d")]
            mips: None,
        };
        #[cfg(feature = "3d")]
        {
            if let Some(linear) = mips {
                self.ensure_mips(id, linear);
            }
            let alpha_changed = self.texture_alpha.replaced(id, width, height, rgba);
            if let Some(three) = &mut self.three {
                three.texture_alpha_changed(id, alpha_changed);
                three.texture_replaced(&self.device, &self.textures, id);
            }
        }
    }

    /// Frees texture `id`: it shows a 1x1 white texture from now on, so
    /// sprites and materials still showing it draw white, and target
    /// cameras and compute passes let go of it if it was a render target.
    /// Its slot goes to the next texture made, under a new id.
    pub fn free_texture(&mut self, id: u32) {
        if self.textures.live(id).is_none() {
            return;
        }
        if self.textures.blank().is_none() {
            let texture = self.upload_texture(1, 1, &[255; 4]);
            let bind_group = self.sprite_bind_group(&texture, false, false);
            self.textures.set_blank(GpuTexture {
                bind_group,
                texture,
                nearest: false,
                // 1x1: no mipmaps to make.
                #[cfg(feature = "3d")]
                mips: Some(false),
            });
        }
        self.textures.free(id);
        #[cfg(feature = "3d")]
        self.texture_alpha.forget(id);
        #[cfg(feature = "3d")]
        if let Some(three) = &mut self.three {
            three.free_render_target(id);
            three.rebind_materials(&self.device, &self.queue, &self.textures, Some(id), None);
        }
    }

    /// Material `id` was freed (see `Renderer3D::free_material`).
    #[cfg(feature = "3d")]
    pub fn free_material(&mut self, id: u32) {
        if let Some(three) = &mut self.three {
            three.free_material(&self.device, &self.queue, id, &self.textures);
        }
    }

    /// Material shader `id` was freed (see `Renderer3D::free_shader`).
    #[cfg(feature = "3d")]
    pub fn free_shader(&mut self, id: u32) {
        if let Some(three) = &mut self.three {
            three.free_shader(id);
        }
    }

    /// Sky shader `id` was freed (see `Renderer3D::free_sky_shader`).
    #[cfg(feature = "3d")]
    pub fn free_sky_shader(&mut self, id: u32) {
        if let Some(three) = &mut self.three {
            three.free_sky_shader(id);
        }
    }

    /// Compute pass `id` was freed (see `Renderer3D::free_compute`).
    #[cfg(feature = "3d")]
    pub fn free_compute(&mut self, id: u32) {
        if let Some(three) = &mut self.three {
            three.free_compute(id);
        }
    }

    /// Drops a freed effect's shader module and its pipelines.
    #[cfg(feature = "3d")]
    pub fn free_effect(&mut self, slot: u32) {
        if let Some(three) = self.three.as_mut() {
            three.free_effect(slot);
        }
    }

    /// Draws with baked lighting (`BakedLighting::gpu_layers`), or without.
    #[cfg(feature = "3d")]
    pub fn set_baked_lighting(&mut self, layers: Option<&crate::three::bake::GpuBaked>) {
        self.three();
        if let Some(three) = &mut self.three {
            three.set_baked_lighting(&self.device, &self.queue, layers, &self.textures);
        }
    }

    /// Texture array `id` was freed (see `Renderer3D::free_texture_array`).
    #[cfg(feature = "3d")]
    pub fn free_texture_array(&mut self, id: u32) {
        if let Some(three) = &mut self.three {
            three.free_texture_array(&self.device, &self.queue, id, &self.textures);
        }
    }

    /// An RGBA8 (sRGB) texture of `rgba`, not yet in `textures`.
    fn upload_texture(&self, width: u32, height: u32, rgba: &[u8]) -> wgpu::Texture {
        debug_assert_eq!(rgba.len(), (width * height * 4) as usize);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprite texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            // Copied from when a 3D material first uses it and it gets mipmaps.
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            // Materials read normal maps (data, not colors) without sRGB decoding.
            view_formats: self.image_view_formats,
        });
        self.queue.uploading(Upload::Textures).write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            size,
        );
        texture
    }

    /// The bind group sprites draw a texture with: its full-size level only,
    /// so mipmaps made for 3D don't change how sprites look.
    fn sprite_bind_group(&self, texture: &wgpu::Texture, nearest: bool, repeat: bool) -> wgpu::BindGroup {
        // Its own format: sRGB for images, HDR for render targets.
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(1),
            ..Default::default()
        });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite texture"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(match (repeat, nearest) {
                        (true, _) => &self.repeat_samplers[usize::from(nearest)],
                        (false, true) => &self.nearest_sampler,
                        (false, false) => &self.sampler,
                    }),
                },
            ],
        })
    }

    /// Gives texture `id` mipmaps, so 3D materials far away or at a slant
    /// read it smoothly instead of shimmering. `linear`: it holds data
    /// (normals, ORM), averaged as stored rather than as light. A texture
    /// that came with its mipmaps (a compressed one) keeps them, and is read
    /// as data through a linear view.
    #[cfg(feature = "3d")]
    fn ensure_mips(&mut self, id: u32, linear: bool) {
        let Some(tex) = self.textures.live(id) else {
            return;
        };
        // Without view formats (WebGL2) a data texture can't be read through
        // a linear view of its sRGB texture: it is remade as a linear one,
        // also a compressed one, whose own mipmaps are a color's.
        let remake_as_data = linear && self.image_view_formats.is_empty();
        let format = tex.texture.format();
        if tex.mips.is_some() && !(remake_as_data && format.is_compressed() && format.is_srgb()) {
            return;
        }
        let (width, height) = (tex.texture.width(), tex.texture.height());
        let levels = super::mips::levels(width, height);
        if levels == 1 && !remake_as_data {
            if let Some(tex) = self.textures.live_mut(id) {
                tex.mips = Some(linear);
            }
            return;
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mips = self
            .mips
            .get_or_insert_with(|| super::mips::MipMaker::new(&self.device));
        let Some(GpuTexture {
            texture: old, nearest, ..
        }) = self.textures.live(id).cloned()
        else {
            return;
        };
        let texture = if remake_as_data {
            mips.data_texture(&self.device, &mut encoder, &old, levels)
        } else {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("material texture"),
                size,
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: self.image_view_formats,
            });
            encoder.copy_texture_to_texture(old.as_image_copy(), texture.as_image_copy(), size);
            mips.generate(&self.device, &mut encoder, &texture, linear);
            texture
        };
        self.queue.submit([encoder.finish()]);
        let bind_group = self.sprite_bind_group(&texture, nearest, self.repeating.contains(&id));
        let tex = self.textures.live_mut(id).expect("still live");
        tex.texture = texture;
        tex.bind_group = bind_group;
        tex.mips = Some(linear);
    }

    /// Remakes texture `id`'s mipmaps after its pixels changed: with the
    /// next frame (see [`stale_mips`](Self::stale_mips)), so a texture
    /// changed every frame, or several times in one, costs one command
    /// buffer a frame and no submit of its own.
    fn refresh_mips(&mut self, id: u32) {
        #[cfg(feature = "3d")]
        if self.mips.is_some()
            && self.textures.live(id).is_some_and(|tex| tex.mips.is_some())
            && !self.mips_stale.contains(&id)
        {
            self.mips_stale.push(id);
        }
        #[cfg(not(feature = "3d"))]
        let _ = id;
    }

    /// The mipmaps of the textures changed since the last frame, made again
    /// (from their pixels as written by then: queue writes land before the
    /// submit's first command buffer), or `None` if none changed.
    fn stale_mips(&mut self) -> Option<wgpu::CommandBuffer> {
        #[cfg(feature = "3d")]
        if !self.mips_stale.is_empty()
            && let Some(mips) = &self.mips
        {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("mipmaps") });
            for id in self.mips_stale.drain(..) {
                if let Some(tex) = self.textures.live(id)
                    && let Some(linear) = tex.mips
                {
                    mips.generate(&self.device, &mut encoder, &tex.texture, linear);
                }
            }
            return Some(encoder.finish());
        }
        None
    }

    /// Replaces every pixel of texture `id` (an RGBA8 texture of their
    /// size) with a video frame's planes, converted to RGBA on the GPU.
    /// Its alpha stays as it was: opaque, as videos are made.
    #[cfg(all(feature = "video", not(target_arch = "wasm32")))]
    pub fn update_texture_yuv(&mut self, id: u32, planes: &crate::video::yuv::Planes<'_>) {
        let Some(tex) = self.textures.live(id) else {
            return;
        };
        let size = tex.texture.size();
        if tex.texture.format() != wgpu::TextureFormat::Rgba8UnormSrgb
            || (size.width as usize, size.height as usize) != (planes.width, planes.height)
        {
            return;
        }
        let converter = self
            .video_yuv
            .get_or_insert_with(|| super::video_yuv::YuvToRgba::new(&self.device));
        converter.convert(&self.device, &self.queue, planes, &tex.texture);
        self.refresh_mips(id);
    }

    /// Replaces every pixel of texture `id` (same size as created).
    pub fn update_texture(&mut self, id: u32, width: u32, height: u32, rgba: &[u8]) {
        debug_assert_eq!(rgba.len(), (width * height * 4) as usize);
        let Some(tex) = self.textures.live(id) else {
            return;
        };
        // A block-compressed texture can't take pixels: it becomes RGBA8.
        if tex.texture.format().is_compressed() {
            self.replace_texture(id, width, height, rgba);
            return;
        }
        self.queue.uploading(Upload::Textures).write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        #[cfg(feature = "3d")]
        {
            let changed = self.texture_alpha.replaced(id, width, height, rgba);
            if let Some(three) = &mut self.three {
                three.texture_alpha_changed(id, changed);
            }
        }
        self.refresh_mips(id);
    }

    /// Whether a region upload (not written yet) changes texture `id`'s
    /// alpha. A texture a cutout material reads as its base map has its
    /// mask read back from the GPU the first time (see `texture_alpha`).
    #[cfg(feature = "3d")]
    fn region_alpha_changed(&mut self, id: u32, at: [u32; 2], size: [u32; 2], rgba: &[u8]) -> bool {
        let alpha_tested = self.three.as_ref().is_some_and(|three| three.alpha_tested(id));
        let Some(texture) = self.textures.live(id).map(|t| &t.texture) else {
            return false;
        };
        let (device, queue) = (&self.device, &self.queue);
        self.texture_alpha.region(id, at, size, rgba, alpha_tested, |_, _| {
            super::texture_alpha::read_alpha(device, queue, texture)
        })
    }

    /// Switches texture `id` between smooth and hard-edged sampling.
    pub fn set_sampling(&mut self, id: u32, nearest: bool, repeat: bool) {
        let Some(tex) = self.textures.live(id) else {
            return;
        };
        let bind_group = self.sprite_bind_group(&tex.texture, nearest, repeat);
        if repeat {
            self.repeating.insert(id);
        } else {
            self.repeating.remove(&id);
        }
        let tex = self.textures.live_mut(id).expect("live");
        tex.bind_group = bind_group;
        tex.nearest = nearest;
    }

    /// Replaces a `width` × `height` block of texture `id` at `(x, y)`.
    pub fn update_texture_region(&mut self, id: u32, at: [u32; 2], size: [u32; 2], rgba: &[u8]) {
        debug_assert_eq!(rgba.len(), (size[0] * size[1] * 4) as usize);
        // Compared before the write: a first mask is read back as it was.
        #[cfg(feature = "3d")]
        let alpha_changed = self.region_alpha_changed(id, at, size, rgba);
        let Some(tex) = self.textures.live(id) else {
            return;
        };
        self.queue.uploading(Upload::Textures).write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: at[0],
                    y: at[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size[0]),
                rows_per_image: Some(size[1]),
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        #[cfg(feature = "3d")]
        if let Some(three) = &mut self.three {
            three.texture_alpha_changed(id, alpha_changed);
        }
        self.refresh_mips(id);
    }

    #[doc(hidden)]
    pub fn surface_event(&mut self, event: super::surface_lifecycle::SurfaceEvent) {
        if self.lifecycle.update(event) {
            // `render` hears of it after the frame was prepared: dropping
            // the targets now would leave that frame without a 3D picture.
            #[cfg(feature = "3d")]
            {
                self.targets_stale = true;
            }
        }
    }

    /// Android destroys the window's native surface when the app goes to
    /// the background: the GPU surface made on it goes first (the device,
    /// textures and pipelines stay).
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn release_window_surface(&mut self) {
        if let Some(WindowSurface {
            window,
            instance,
            surface,
            adapter,
            present_modes,
        }) = self.window_surface.take()
        {
            drop(surface);
            self.released_surface = Some((window, instance, adapter, present_modes));
        }
    }

    /// Back in front with a new native surface: a GPU surface on it,
    /// configured as the last one was. A surface that can't be made is
    /// reported, and frames are drawn to nothing until the next resume.
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn restore_window_surface(&mut self) {
        let Some((window, instance, adapter, present_modes)) = self.released_surface.take() else {
            return;
        };
        match instance.create_surface(window.clone()) {
            Ok(surface) => {
                self.window_surface = Some(WindowSurface {
                    window,
                    instance,
                    surface,
                    adapter,
                    present_modes,
                });
                self.surface_event(super::surface_lifecycle::SurfaceEvent::Recreated);
                self.configure_surface();
            }
            Err(e) => {
                ponko_base::say!(Error, "could not make the GPU surface again: {e}");
                self.released_surface = Some((window, instance, adapter, present_modes));
            }
        }
    }

    /// Before a 3D frame is prepared: the targets made before a change of
    /// the surface are dropped (see `targets_stale`).
    #[cfg(feature = "3d")]
    fn drop_stale_targets(&mut self) {
        if std::mem::take(&mut self.targets_stale)
            && let Some(three) = &mut self.three
        {
            three.invalidate_targets();
        }
    }

    /// As [`resize`](Self::resize) for an embedded game, whose host says how
    /// many pixels a point has: the UI's clip rectangles are in points.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn resize_embedded(&mut self, width: u32, height: u32, scale: f32) {
        self.host_scale = scale;
        self.resize(width, height);
    }

    /// Call when the window's physical size changes.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.surface_event(super::surface_lifecycle::SurfaceEvent::Occluded(
            width == 0 || height == 0,
        ));
        let Some((width, height)) = super::surface_lifecycle::SurfaceLifecycle::nonzero_size(width, height) else {
            return; // Keep the last nonzero dimensions for offscreen capture.
        };
        // A window can be made taller or wider than the GPU's largest
        // texture (a tool resizing it, a display arrangement): the swap
        // chain stops at that size instead of failing validation.
        let max = self.device.limits().max_texture_dimension_2d;
        self.config.width = width.min(max);
        self.config.height = height.min(max);
        if !self.lifecycle.suspended() {
            self.configure_surface();
        }
        self.hdr.frames_to_query = 0;
    }

    fn configure_surface(&mut self) {
        if let Some(window_surface) = &self.window_surface {
            window_surface.surface.configure(&self.device, &self.config);
            self.acquirer.configured();
            // A new swap chain may start without HDR metadata.
            self.hdr.resend = true;
        }
    }

    /// The window's next image, for every path that presents one: the
    /// surface is configured (or made) again when it has to be, never while
    /// an image is held. A surface that is gone for good loses the GPU.
    fn next_image(&mut self) -> Next<wgpu::SurfaceTexture> {
        let Some(window) = &mut self.window_surface else {
            return Next::Occluded;
        };
        let taken = self.acquirer.next(&mut WindowSwapChain {
            window,
            device: &self.device,
            config: &self.config,
            resend_hdr: &mut self.hdr.resend,
        });
        if taken.changed {
            self.surface_event(super::surface_lifecycle::SurfaceEvent::Recreated);
        }
        if let Next::Gone(why) = taken.next {
            self.loss.lose(format!(
                "the window's drawing surface was lost and could not be made again ({why}): the display session or \
                 the graphics driver stopped; start the game again"
            ));
            return Next::Skipped;
        }
        taken.next
    }

    /// The format of the window's image as drawn into: the plain drawing's
    /// format, or with HDR output, what the output pass writes.
    fn output_format(&self) -> wgpu::TextureFormat {
        if self.hdr.pass.is_some() {
            self.hdr.surface_target().2
        } else if let Some(encode) = &self.srgb_encode {
            encode.target()
        } else {
            self.view_format
        }
    }

    /// Changes the HDR output settings (`Graphics::set_hdr_output`).
    /// Switching it on or off reconfigures the surface and switches
    /// between the HDR frame image and the original SDR drawing path.
    pub fn set_hdr_output(&mut self, settings: super::HdrOutput) {
        self.hdr.settings = settings;
        let use_hdr = settings.enabled && self.hdr.choice.is_some();
        if use_hdr == self.hdr.pass.is_some() {
            return;
        }

        self.hdr.pass = use_hdr.then(|| super::hdr_output::HdrPass::new(&self.device, &self.queue));
        self.hdr.sent = None;
        let (format, color_space, view) = self.hdr.surface_target();
        let encode_srgb = !use_hdr && super::srgb_output::needed(format, self.hdr.sdr_views_allowed);
        self.srgb_encode = encode_srgb.then(|| super::srgb_output::SrgbEncode::new(&self.device, format));
        let draw_format = if use_hdr {
            super::hdr_output::FRAME_FORMAT
        } else if encode_srgb {
            super::srgb_output::FRAME_FORMAT
        } else {
            view
        };
        self.set_draw_format(draw_format);
        if (format, color_space) != (self.config.format, self.config.color_space) {
            self.config.format = format;
            self.config.color_space = color_space;
            self.config.view_formats = if view == format { Vec::new() } else { vec![view] };
            if !self.lifecycle.suspended() {
                self.configure_surface();
            }
        }
        self.query_display();
    }

    /// Retargets the sprite, 2D lighting and 3D output pipelines. The
    /// inspector keeps its SDR-format pipeline and textures in both modes.
    fn set_draw_format(&mut self, format: wgpu::TextureFormat) {
        self.view_format = format;
        self.pipeline = sprite_pipeline(&self.device, &self.sprite_layout, &self.sprite_shader, format);
        self.lights2d = None;
        #[cfg(feature = "3d")]
        if let Some(three) = &mut self.three {
            three.set_output_format(&self.device, format);
        }
    }

    /// Gives the display the HDR10 metadata the settings call for, when it
    /// changed or the swap chain may be new (`hdr_metadata.rs`). Where the
    /// platform takes none, nothing is sent and the status says `None`.
    fn send_hdr_metadata(&mut self) {
        let want = self.hdr.metadata();
        if want == self.hdr.sent && !self.hdr.resend {
            return;
        }
        self.hdr.resend = false;
        let sent = match (want, self.hdr.choice, &self.window_surface) {
            (Some(metadata), Some(choice), Some(window_surface)) => super::hdr_metadata::send(
                &window_surface.surface,
                window_surface.adapter.get_info().backend,
                choice.encoding,
                &metadata,
            )
            .then_some(metadata),
            _ => None,
        };
        self.hdr.sent = sent;
    }

    /// Tests: HDR metadata as a window that takes it would hold it.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn hdr_metadata_wanted(&self) -> Option<super::HdrMetadata> {
        self.hdr.metadata()
    }

    /// Tests: the formats drawn into now: the window's view format (the
    /// frame image's with HDR), the 3D frame's output, and the image the
    /// window gets (the surface's).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    #[doc(hidden)]
    pub fn formats_for_test(&self) -> (wgpu::TextureFormat, Option<wgpu::TextureFormat>, wgpu::TextureFormat) {
        (
            self.view_format,
            self.three.as_deref().map(super::gpu3d::Renderer3D::output_format),
            self.output_format(),
        )
    }

    /// What the window does with the HDR settings (`Graphics::hdr_status`).
    pub fn hdr_status(&self) -> super::HdrStatus {
        self.hdr.status()
    }

    /// Asks the display for its peak and headroom (HDR output only), which
    /// change as the window moves between screens and brightness changes.
    fn query_display(&mut self) {
        if self.hdr.pass.is_none() {
            return;
        }
        if let Some(window_surface) = &self.window_surface {
            let info = window_surface.surface.display_hdr_info(&window_surface.adapter);
            self.hdr.display = super::hdr_output::display_report(&info);
        }
        self.hdr.frames_to_query = super::hdr_output::QUERY_EVERY;
    }

    /// Draws everything in `list` and presents. `list` is left as-is; the caller clears it.
    ///
    /// With `capture`, the frame is also read back into `self.screenshot`
    /// (this waits for the GPU, so only do it when asked).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        world: &mut DrawList,
        ui: &mut DrawList,
        panels: &mut [PanelDraw],
        clear: Color,
        world_view: Mat4,
        ui_view: Mat4,
        capture: bool,
        lights: &crate::light2d::Lighting2D,
        cameras2d: &[super::viewport::Camera2DFrame],
        (post2d, seconds): (&crate::post2d::Post2D, f32),
        masks: &super::masks::MaskTable,
    ) -> FrameStatus {
        // Nothing can be drawn any more: the game is told and stops
        // (`Ctx::notice_gpu_loss`).
        if self.loss.is_lost() {
            return FrameStatus::Skipped;
        }
        let _frame = super::shader_code::InFrame::enter();
        // HDR output: the display's peak and headroom, asked now and then,
        // and the HDR10 metadata that follows from them.
        if self.hdr.pass.is_some() {
            match self.hdr.frames_to_query.checked_sub(1) {
                Some(left) => self.hdr.frames_to_query = left,
                None => self.query_display(),
            }
            self.send_hdr_metadata();
        }
        // In a browser on WebGPU: no frame while its GPU process compiles
        // what an earlier frame made, and a frame that may make pipelines
        // is drawn offscreen, not presented (see `compile_hold.rs`).
        if self.compile_holding() {
            return FrameStatus::Skipped;
        }
        let made = self.pipelines_made_pending();
        #[cfg(feature = "3d")]
        let has_3d = self.three.is_some();
        #[cfg(not(feature = "3d"))]
        let has_3d = false;
        let compile_offscreen = !self.lifecycle.suspended()
            && self
                .compile_hold
                .as_mut()
                .is_some_and(|hold| hold.offscreen(made, has_3d));
        // Nobody has to see the window for a picture of it.
        let must = capture;
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let must = must || self.clips.wanted.is_some_and(|c| c.must);
        // `None` when the window can't be drawn to right now; a requested
        // screenshot is still drawn (offscreen), so it never waits on the
        // window being visible.
        let acquire_start = web_time::Instant::now();
        // Frame generation on macOS presents both images itself (paced):
        // the generated one goes into a drawable taken from the layer only
        // when it is recorded (`record_generation`), not the swap chain's
        // next image taken here: taking it this early would hold the frame
        // until the display frees one of the layer's three images, while the
        // GPU waits.
        #[cfg(all(feature = "3d", target_os = "macos"))]
        let paced = {
            self.paced_drawable = None;
            self.frame_gen.asked
                && self.frame_gen.generated_last
                && !must
                && !self.only_hidden
                && self.window_surface.is_some()
                && self.frame_gen.output().is_some()
        };
        // Elsewhere (Vulkan, Direct3D 12, ...), frame generation takes the
        // swap chain's images late as well (`late_frames`): the last frame's
        // drawn image is presented in the middle of this frame's GPU work,
        // then the generated one at its end.
        #[cfg(all(feature = "3d", not(target_os = "macos")))]
        let paced = late_frames()
            && self.frame_gen.asked
            && self.frame_gen.generated_last
            && !must
            && !self.only_hidden
            && self.window_surface.is_some()
            && self.frame_gen.output().is_some();
        #[cfg(not(feature = "3d"))]
        let paced = false;
        // Not taking images late this frame: the last drawn image now.
        #[cfg(all(feature = "3d", not(target_os = "macos")))]
        if !paced && std::mem::take(&mut self.drawn_pending) {
            self.present_drawn_frame(true);
        }
        // macOS, adaptive vsync on a variable refresh display: this frame
        // goes into a drawable of the layer, presented after the last one
        // has been on screen at least the display's frame cap interval
        // (`presentDrawable:afterMinimumDuration:`), so in fullscreen the
        // display refreshes when each frame is ready instead of on its
        // fixed 120 Hz grid. Not with frame generation (which paces its
        // own images) or for a screenshot.
        #[cfg(all(feature = "3d", target_os = "macos"))]
        let own_frame = {
            self.paced_frame = None;
            let hold = if paced || self.frame_gen.asked || must || self.only_hidden || self.lifecycle.suspended() {
                None
            } else {
                self.adaptive_hold()
            };
            self.paced_hold = hold.unwrap_or(0.0);
            if let (Some(_), Some(surface)) = (hold, &self.window_surface) {
                let size = (self.config.width, self.config.height);
                self.paced_frame = self
                    .paced
                    .acquire(&self.device, &surface.surface, self.config.format, size);
            }
            self.paced_frame.is_some()
        };
        #[cfg(not(all(feature = "3d", target_os = "macos")))]
        let own_frame = false;
        // The last frame's drawn image, paced (see `drawn_pending`).
        #[cfg(all(feature = "3d", target_os = "macos"))]
        if std::mem::take(&mut self.drawn_pending) {
            self.present_drawn_frame(true);
        }
        // Paced: the generated image's drawable is taken later.
        let acquired = if paced || own_frame || compile_offscreen || self.only_hidden || self.lifecycle.suspended() {
            Next::Occluded
        } else {
            self.next_image()
        };
        self.display_wait_ms = acquire_start.elapsed().as_secs_f32() * 1000.0;
        let (frame, status) = match acquired {
            Next::Image(t) => {
                self.surface_event(super::surface_lifecycle::SurfaceEvent::Occluded(false));
                (Some(t), FrameStatus::Presented)
            }
            Next::Occluded if paced || own_frame => (None, FrameStatus::Presented),
            Next::Occluded if compile_offscreen => (None, FrameStatus::Offscreen),
            Next::Occluded => {
                self.surface_event(super::surface_lifecycle::SurfaceEvent::Occluded(true));
                (None, FrameStatus::Occluded)
            }
            Next::Skipped | Next::Gone(_) => (None, FrameStatus::Skipped),
        };
        if !super::surface_lifecycle::SurfaceLifecycle::draw(
            frame.is_some() || paced || own_frame || compile_offscreen,
            must,
            self.draw_hidden,
        ) {
            return status;
        }
        let hidden = frame.is_none() && !paced && !own_frame && (self.draw_hidden || compile_offscreen);
        let status = if hidden { FrameStatus::Offscreen } else { status };
        let mut hidden_view = hidden.then(|| self.hidden_view());
        if hidden {
            // As a swapchain would: wait while two frames are on the GPU.
            let wait = web_time::Instant::now();
            while self.hidden_in_flight.len() >= 2 {
                if let Some(oldest) = self.hidden_in_flight.pop_front() {
                    let wait = wgpu::PollType::Wait {
                        submission_index: Some(oldest),
                        timeout: Some(std::time::Duration::from_secs(1)),
                    };
                    super::gpu_loss::poll(&self.device, wait);
                }
            }
            self.display_wait_ms += wait.elapsed().as_secs_f32() * 1000.0;
        }

        let cpu_start = web_time::Instant::now();
        // Drawing the 3D views began the timer's frame already.
        if let Some(timer) = self
            .timer
            .as_mut()
            .filter(|_| !std::mem::take(&mut self.views.timer_begun))
        {
            timer.collect(&self.device);
            timer.begin_frame();
        }
        let (world, world_batches) = world.finish();
        let (ui, ui_batches, offscreen) = ui.finish_with_offscreen();
        let (panels, panel_layers): (Vec<_>, Vec<_>) = panels
            .iter_mut()
            .filter(|p| self.textures.live(p.texture).is_some())
            .map(|p| {
                let (sprites, batches, layers) = p.list.finish_with_offscreen();
                ((p.texture, p.size, (sprites, batches)), layers)
            })
            .unzip();
        // Panels draw into render targets, which only 3D makes.
        #[cfg(feature = "3d")]
        let panel_format = super::gpu3d::HDR_FORMAT;
        #[cfg(feature = "3d")]
        for &(texture, _, _) in &panels {
            self.three().wrote_render_target(texture);
        }
        #[cfg(not(feature = "3d"))]
        let panel_format = self.view_format;
        // Fading UI groups' layers: the screen's, then each panel's.
        for layer in offscreen {
            self.fit_ui_layer(layer, self.view_format);
        }
        for layer in panel_layers.iter().flat_map(|l| l.iter()) {
            self.fit_ui_layer(layer, panel_format);
        }
        let panel_sprites: usize = panels.iter().map(|(_, _, (sprites, _))| sprites.len()).sum();
        let layer_sprites: usize = offscreen
            .iter()
            .chain(panel_layers.iter().flat_map(|l| l.iter()))
            .map(|l| l.finished().0.len())
            .sum();
        let total = world.len() + ui.len() + panel_sprites + layer_sprites;
        self.stats.sprites = total;
        self.stats.draw_calls = world_batches.len()
            + ui_batches.len()
            + panels.iter().map(|(_, _, (_, batches))| batches.len()).sum::<usize>()
            + offscreen
                .iter()
                .chain(panel_layers.iter().flat_map(|l| l.iter()))
                .map(|l| l.finished().1.len())
                .sum::<usize>();
        #[cfg(feature = "3d")]
        if let Some(three) = &self.three {
            self.stats.draw_calls += three.draw_calls() + self.views.draw_calls;
            let [(instances, triangles), (shadow_instances, shadow_triangles)] = three.counts();
            self.stats.instances = instances;
            self.stats.triangles = triangles;
            self.stats.shadow_instances = shadow_instances;
            self.stats.shadow_triangles = shadow_triangles;
            self.stats.occluded = three.occluded;
            self.stats.pipelines_built = three.take_pipelines_built();
            self.frame_pipelines = three.take_pipelines_created();
            self.stats.instance_batches = three.instance_batch_stats();
            self.stats.collect_ms = self.collect_ms;
        }

        let size = size_of::<SpriteInstance>();
        let most = traffic::most_bytes(&self.device, wgpu::BufferUsages::VERTEX) / size;
        if traffic::outgrown(&mut self.instance_capacity, total, most) {
            self.instance_buffer = Self::create_instance_buffer(&self.device, self.instance_capacity);
            self.sprite_mirror.forget();
        }
        // More sprites than the device's largest buffer holds: reported,
        // and none drawn.
        let too_many = total > self.instance_capacity;
        if too_many && !self.too_many_sprites {
            traffic::too_big("sprites", total * size, most * size, "no sprites are drawn");
        }
        self.too_many_sprites = too_many;
        let (world, world_batches, ui, ui_batches, panels, panel_layers, offscreen) = if too_many {
            (&[][..], &[][..], &[][..], &[][..], Vec::new(), Vec::new(), &[][..])
        } else {
            (world, world_batches, ui, ui_batches, panels, panel_layers, offscreen)
        };
        // The sprites and cameras go through kept buffers; the frame's first
        // command buffer copies them into place.
        let gathering = traffic::begin_batch(std::mem::take(&mut self.sprite_writes), &self.device);
        // Only the sprites that changed since the last frame are uploaded,
        // with the few unchanged ones between two of them, in at most
        // `MAX_WRITES` writes a list.
        let page = size_of::<SpriteInstance>();
        let mut upload_sprites = |at: usize, sprites: &[SpriteInstance]| {
            let (buffer, uploads) = (&self.instance_buffer, self.queue.uploading(Upload::Sprites));
            let bytes = bytemuck::cast_slice(sprites);
            self.sprite_mirror
                .sync_capped(at, bytes, (page, SPRITE_BRIDGE), MAX_WRITES, |at, bytes| {
                    uploads.write_buffer(buffer, at as u64, bytes);
                });
        };
        upload_sprites(0, world);
        upload_sprites(std::mem::size_of_val(world), ui);
        // World-space UI panels' sprites go after the screen's, each panel
        // with a camera of its own pixels.
        let mut panel_base = (world.len() + ui.len()) as u32;
        let mut panel_starts = Vec::with_capacity(panels.len());
        for (i, (_, size, (sprites, _))) in panels.iter().enumerate() {
            if !sprites.is_empty() {
                let offset = panel_base as usize * page;
                let (buffer, uploads) = (&self.instance_buffer, self.queue.uploading(Upload::Sprites));
                self.sprite_mirror.sync_capped(
                    offset,
                    bytemuck::cast_slice(sprites),
                    (page, SPRITE_BRIDGE),
                    MAX_WRITES,
                    |at, bytes| {
                        uploads.write_buffer(buffer, at as u64, bytes);
                    },
                );
            }
            if i == self.panel_cameras.len() {
                self.panel_cameras.push(self.make_camera("ui panel camera"));
            }
            let view = crate::render::screen_projection(glam::Vec2::new(size[0] as f32, size[1] as f32));
            self.queue.uploading(Upload::Uniforms).write_buffer(
                &self.panel_cameras[i].0,
                0,
                bytemuck::cast_slice(&view.to_cols_array()),
            );
            panel_starts.push(panel_base);
            panel_base += sprites.len() as u32;
        }
        // Fading UI groups' sprites go after the panels': the screen's
        // layers, then each panel's, each with a camera of its own.
        let mut layer_starts = Vec::with_capacity(offscreen.len());
        let all_layers = offscreen.iter().chain(panel_layers.iter().flat_map(|l| l.iter()));
        for (i, layer) in all_layers.enumerate() {
            self.ui_layer_camera(i, layer);
            let sprites = layer.finished().0;
            if !sprites.is_empty() {
                let (buffer, uploads) = (&self.instance_buffer, self.queue.uploading(Upload::Sprites));
                self.sprite_mirror.sync_capped(
                    panel_base as usize * page,
                    bytemuck::cast_slice(sprites),
                    (page, SPRITE_BRIDGE),
                    MAX_WRITES,
                    |at, bytes| {
                        uploads.write_buffer(buffer, at as u64, bytes);
                    },
                );
            }
            layer_starts.push(panel_base);
            panel_base += sprites.len() as u32;
        }
        if !panels.is_empty() && self.panel_pipeline.is_none() {
            self.panel_pipeline = Some(sprite_pipeline(
                &self.device,
                &self.sprite_layout,
                &self.sprite_shader,
                panel_format,
            ));
        }
        let [world_mirror, ui_mirror] = &mut self.camera_mirrors;
        let world_camera = world_view.to_cols_array();
        world_mirror.upload(
            &self.queue,
            Upload::Uniforms,
            &self.camera_buffer,
            0,
            bytemuck::cast_slice(&world_camera),
        );
        let ui_camera = ui_view.to_cols_array();
        ui_mirror.upload(
            &self.queue,
            Upload::Uniforms,
            &self.ui_camera_buffer,
            0,
            bytemuck::cast_slice(&ui_camera),
        );
        if gathering {
            self.sprite_writes = traffic::end_batch();
            self.sprite_writes.upload(&self.device, &self.queue);
        }
        // Full-screen looks: the world is drawn into an image of its own.
        let looks = post2d.is_on();
        if looks {
            self.prepare_post2d((post2d, seconds), world_view, cameras2d);
        }
        let world_format = if looks { super::post2d::FORMAT } else { self.view_format };
        let ui_format = if looks && post2d.include_ui {
            world_format
        } else {
            self.view_format
        };
        self.sprite_pipelines
            .prepare_masks(&self.device, &self.queue, &self.textures, masks);
        // Blend modes and sprite materials: their pipelines and bind groups.
        let layers_styled = offscreen.iter().any(|l| DrawList::batches_styled(l.finished().1));
        if DrawList::batches_styled(world_batches) || DrawList::batches_styled(ui_batches) || layers_styled {
            let layer_batches = offscreen.iter().map(|l| (l.finished().1, self.view_format));
            let lists = [(world_batches, world_format), (ui_batches, ui_format)];
            for (batches, format) in lists.into_iter().chain(layer_batches) {
                self.sprite_pipelines
                    .prepare(&self.device, &self.textures, batches, format);
            }
        }
        let panel_layer_batches = panel_layers.iter().flat_map(|l| l.iter()).map(|l| l.finished().1);
        for batches in panels
            .iter()
            .map(|(_, _, (_, batches))| *batches)
            .chain(panel_layer_batches)
        {
            if DrawList::batches_styled(batches) {
                self.sprite_pipelines
                    .prepare(&self.device, &self.textures, batches, panel_format);
            }
        }
        // 2D lighting: its lights and shadows, for the passes after the
        // world's sprites. Nothing at all while it's off.
        let lit = lights.frame.on;
        if lit {
            if self.lights2d.as_ref().is_some_and(|l| l.format() != world_format) {
                self.lights2d = None;
            }
            let lights2d = self.lights2d.get_or_insert_with(|| {
                super::lights2d::Lights2D::new(
                    &self.device,
                    &self.queue,
                    world_format,
                    &self.camera_layout,
                    &self.texture_layout,
                )
            });
            lights2d.prepare(
                &self.device,
                &self.queue,
                &lights.frame,
                world_view,
                cameras2d.iter().map(|c| c.view_proj),
                [self.config.width, self.config.height],
                &lights.normal_maps,
                &self.textures,
                world_batches,
            );
        }
        // 2D views: each camera's matrix, rectangle, layers and clear.
        let window = [self.config.width, self.config.height];
        while self.view_cameras2d.len() < cameras2d.len() {
            self.view_cameras2d.push(self.make_camera("2d view camera"));
        }
        for (camera, (buffer, _)) in cameras2d.iter().zip(&self.view_cameras2d) {
            let matrix = camera.view_proj.to_cols_array();
            self.queue
                .uploading(Upload::Uniforms)
                .write_buffer(buffer, 0, bytemuck::cast_slice(&matrix));
        }
        if cameras2d.iter().any(|c| c.clear.is_some()) {
            self.views.pipelines(&self.device, self.view_format);
        }
        #[cfg(feature = "3d")]
        let behind = looks && (!self.views.frame3d.is_empty() || self.three.as_ref().is_some_and(|t| t.has_draws()));
        #[cfg(feature = "3d")]
        if behind && let Some(post) = &mut self.post2d {
            post.make_under(&self.device, self.views.pipelines(&self.device, self.view_format));
        }
        self.sprite_views.clear();
        self.sprite_views
            .extend(cameras2d.iter().map(|c| super::views::SpriteView {
                rect: c.rect.physical(window),
                layers: c.layers,
                clear: c.clear,
            }));
        let views2d = (
            &self.sprite_views[..],
            &self.view_cameras2d[..],
            self.views.pipelines.as_ref(),
        );
        let lighting = self.lights2d.as_ref().filter(|_| lit).map(|l| Lighting {
            lights: l,
            frame: &lights.frame,
            normal_maps: &lights.normal_maps,
        });
        // World sprites first, then the UI on top.
        let layers = [
            (&self.camera_bind_group, world_batches, 0),
            (&self.ui_camera_bind_group, ui_batches, world.len() as u32),
        ];
        let pass = SpritePass {
            viewport: [self.config.width, self.config.height],
            scale: self
                .window_surface
                .as_ref()
                .map_or(self.host_scale, |s| s.window.scale_factor() as f32),
            pipeline: &self.pipeline,
            instances: &self.instance_buffer,
            textures: &self.textures,
            layers: &layers,
        };
        // Panels are drawn first, in buffers of their own: the 3D frame
        // samples them.
        // Fading UI groups' layers: each with where its sprites start and
        // its camera, the screen's first, then each panel's.
        let layer_jobs: Vec<_> = offscreen
            .iter()
            .chain(panel_layers.iter().flat_map(|l| l.iter()))
            .zip(&layer_starts)
            .enumerate()
            .map(|(i, (layer, &start))| (layer, start, i))
            .collect();
        let (screen_jobs, mut panel_jobs) = layer_jobs.split_at(offscreen.len());
        let mut sprite_writes = std::mem::take(&mut self.sprite_writes);
        let panel_commands = self
            .panel_pipeline
            .as_ref()
            .filter(|_| !panels.is_empty())
            .map(|pipeline| {
                let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("ui panels"),
                });
                sprite_writes.record(&mut encoder);
                for (i, (texture, size, (_, batches))) in panels.iter().enumerate() {
                    // Its fading groups' layers first, in its format.
                    let (jobs, rest) = panel_jobs.split_at(panel_layers[i].len());
                    panel_jobs = rest;
                    let layer_pass = SpritePass {
                        viewport: *size,
                        scale: 1.0,
                        pipeline,
                        instances: &self.instance_buffer,
                        textures: &self.textures,
                        layers: &[],
                    };
                    self.draw_ui_layers(&mut encoder, jobs, &layer_pass, panel_format);
                    // Its first level (a mipmapped target's levels are made
                    // again in the next target camera stage).
                    let view = super::gpu_textures::first_level(
                        &self.textures.live(*texture).expect("a live panel target").texture,
                    );
                    let layers = [(&self.panel_cameras[i].1, *batches, panel_starts[i])];
                    let pass = SpritePass {
                        viewport: *size,
                        scale: 1.0,
                        pipeline,
                        instances: &self.instance_buffer,
                        textures: &self.textures,
                        layers: &layers,
                    };
                    Self::sprite_pass_with(
                        &mut encoder,
                        &view,
                        Some(Color::TRANSPARENT),
                        None,
                        &pass,
                        Some((&self.sprite_pipelines, panel_format)),
                    );
                }
                encoder.finish()
            });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        // Nothing left when the panels' buffer, submitted before, took them.
        sprite_writes.record(&mut encoder);
        // Fading UI groups are drawn first, each into its texture as onto
        // the window where it is; the UI's sprites (or an enclosing
        // group's) show them.
        self.draw_ui_layers(&mut encoder, screen_jobs, &pass, self.view_format);
        let view = match &frame {
            Some(frame) => Some(frame.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.output_format()),
                ..Default::default()
            })),
            #[cfg(feature = "3d")]
            // A stand-in until the drawable (or late image) is taken: frame
            // generation draws the 3D picture and UI into images of its own,
            // and the generated image into the drawable.
            None if paced => self.frame_gen.output().map(|o| o.create_view(&Default::default())),
            #[cfg(all(feature = "3d", target_os = "macos"))]
            None if own_frame => self.paced_frame.as_ref().map(|d| {
                d.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.output_format()),
                    ..Default::default()
                })
            }),
            None => hidden_view.take(),
        };
        // HDR output: everything is drawn into the frame image, which the
        // output pass then encodes into the window's image (`hdr_target`),
        // and a screenshot reads in SDR.
        // The inspector is laid over the frame by the output pass.
        #[cfg(feature = "inspector")]
        let overlaid = self.overlay.is_some();
        #[cfg(not(feature = "inspector"))]
        let overlaid = false;
        let (view, hdr_target) = match self.hdr.presentation(overlaid) {
            Some((pass, output, uniform)) => {
                pass.write(&self.queue, uniform);
                pass.prepare_pipeline(&self.device, output);
                if capture {
                    pass.prepare_pipeline(&self.device, super::hdr_output::SCREENSHOT_FORMAT);
                }
                let size = (self.config.width, self.config.height);
                (Some(pass.frame_view(&self.device, size)), view.map(|v| (v, output)))
            }
            None => (view, None),
        };
        // A window that can't be sRGB: everything is drawn into the sRGB
        // frame image, which the encode pass writes into the window last.
        let (view, encode_target) = match (self.srgb_encode.as_mut(), view) {
            (Some(encode), Some(target)) => (
                Some(encode.frame_view(&self.device, (self.config.width, self.config.height))),
                Some(target),
            ),
            (_, view) => (view, None),
        };
        // Frame generation: the 3D picture and the UI go into images of
        // their own, composed into the window's (see `frame_gen.rs`).
        #[cfg(feature = "3d")]
        let generating = {
            let shot = capture && self.generated_shot;
            let size = (self.config.width, self.config.height);
            let format = self.output_format();
            self.frame_gen.asked
                && !looks
                && view.is_some()
                && (frame.is_some() || paced)
                && (!capture || shot)
                && !overlaid
                && hdr_target.is_none()
                && encode_target.is_none()
                && self.views.frame3d.is_empty()
                && self.three.as_ref().is_some_and(|t| t.has_draws())
                && self.frame_gen.supported(&self.device)
                && self.frame_gen.prepare(&self.device, size, format)
        };
        #[cfg(not(feature = "3d"))]
        let generating = false;
        // A generated frame asked as the screenshot takes the place of
        // the usual capture.
        #[cfg(feature = "3d")]
        let capture = capture && !(generating && self.generated_shot);
        #[cfg(feature = "3d")]
        let (view_3d, view_ui) = match (generating, self.frame_gen.scene_view(), self.frame_gen.ui_view()) {
            (true, Some(scene), Some(ui)) => (Some(scene.clone()), Some(ui.clone())),
            _ => (view.clone(), view.clone()),
        };
        #[cfg(not(feature = "3d"))]
        let (view_3d, view_ui) = (view.clone(), view.clone());
        // A frame for a clip is drawn into an image that can be read, and
        // shown from there.
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let clip = self.clips.wanted.take().filter(|_| view.is_some());
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let shown_by_clip = clip.is_some_and(|c| !c.world_only) && !generating && hdr_target.is_none();
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let (view_3d, view_ui, clip_shows) = if shown_by_clip {
            let size = [self.config.width, self.config.height];
            let full = self.clips.full(&self.device, size, self.view_format);
            (Some(full.clone()), Some(full), view.as_ref())
        } else {
            (view_3d, view_ui, None)
        };
        // The 3D passes come in command buffers of their own (recorded in
        // parallel), submitted before `encoder`'s sprites go on top.
        let mut buffers_3d = std::mem::take(&mut self.buffers_3d);
        buffers_3d.clear();
        let record_start = web_time::Instant::now();
        static RECORD: crate::perf::ProfileScope = crate::perf::ProfileScope::new("render/record");
        let record = RECORD.begin();
        if let (Some(view), Some(view_ui)) = (&view_3d, &view_ui) {
            let timer = self.timer.as_ref();
            if looks {
                self.draw_with_looks(
                    &mut buffers_3d,
                    &mut encoder,
                    view,
                    clear,
                    timer,
                    &pass,
                    lighting.as_ref(),
                    views2d,
                );
            } else {
                let sprite_clear = self.draw_3d_views(&mut buffers_3d, &mut encoder, view, clear, timer);
                // Frame generation's UI goes over a transparent image.
                let sprite_clear = if generating {
                    Some(Color::TRANSPARENT)
                } else {
                    sprite_clear
                };
                Self::sprites_in_views(
                    &mut encoder,
                    view_ui,
                    sprite_clear,
                    timer,
                    &pass,
                    Some((&self.sprite_pipelines, self.view_format)),
                    lighting.as_ref(),
                    views2d,
                );
            }
        }
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        if let Some(clip) = clip {
            if let Some(window) = clip_shows {
                self.clips.show(&mut encoder, window);
            } else {
                let size = [self.config.width, self.config.height];
                let full = self.clips.full(&self.device, size, self.view_format);
                let pass = SpritePass {
                    layers: if clip.world_only { &layers[..1] } else { &layers },
                    ..pass
                };
                if looks {
                    self.draw_with_looks(
                        &mut buffers_3d,
                        &mut encoder,
                        &full,
                        clear,
                        None,
                        &pass,
                        lighting.as_ref(),
                        views2d,
                    );
                } else {
                    let sprite_clear = self.draw_3d_views(&mut buffers_3d, &mut encoder, &full, clear, None);
                    Self::sprites_in_views(
                        &mut encoder,
                        &full,
                        sprite_clear,
                        None,
                        &pass,
                        Some((&self.sprite_pipelines, self.view_format)),
                        lighting.as_ref(),
                        views2d,
                    );
                }
            }
            self.clips.record(&self.device, &mut encoder, clip);
        }
        // With HDR output a screenshot is the frame image in SDR: white and
        // what is brighter clip, as on an SDR display.
        let hdr_capture = match (&self.hdr.pass, &view) {
            (Some(pass), Some(_)) if capture => {
                let format = super::hdr_output::SCREENSHOT_FORMAT;
                let target = Capture::new(&self.device, self.config.width, self.config.height, format);
                let target_view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());
                pass.record(&mut encoder, &target_view, format, true, None);
                target.copy(&mut encoder);
                Some(target)
            }
            _ => None,
        };
        let capture = capture && hdr_capture.is_none();
        // A screenshot draws the same sprites a second time, into a texture
        // that can be copied (the window's surface can't, on some GPUs).
        let capture = capture.then(|| {
            let target = Capture::new(&self.device, self.config.width, self.config.height, self.view_format);
            let target_view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());
            if looks {
                self.draw_with_looks(
                    &mut buffers_3d,
                    &mut encoder,
                    &target_view,
                    clear,
                    None,
                    &pass,
                    lighting.as_ref(),
                    views2d,
                );
            } else {
                let sprite_clear = self.draw_3d_views(&mut buffers_3d, &mut encoder, &target_view, clear, None);
                Self::sprites_in_views(
                    &mut encoder,
                    &target_view,
                    sprite_clear,
                    None,
                    &pass,
                    Some((&self.sprite_pipelines, self.view_format)),
                    lighting.as_ref(),
                    views2d,
                );
            }
            target.copy(&mut encoder);
            target
        });
        let picture = (self.picture.wanted && view.is_some()).then(|| {
            let target = Capture::new(&self.device, self.config.width, self.config.height, self.view_format);
            let target_view = target.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let world = SpritePass {
                layers: &layers[..1],
                ..pass
            };
            if looks {
                self.draw_with_looks(
                    &mut buffers_3d,
                    &mut encoder,
                    &target_view,
                    clear,
                    None,
                    &world,
                    lighting.as_ref(),
                    views2d,
                );
            } else {
                let sprite_clear = self.draw_3d_views(&mut buffers_3d, &mut encoder, &target_view, clear, None);
                Self::sprites_in_views(
                    &mut encoder,
                    &target_view,
                    sprite_clear,
                    None,
                    &world,
                    Some((&self.sprite_pipelines, self.view_format)),
                    lighting.as_ref(),
                    views2d,
                );
            }
            target.copy(&mut encoder);
            target
        });
        // The inspector goes on the window only, not into screenshots.
        #[cfg(feature = "inspector")]
        let overlay_commands = match &view {
            Some(view) => self.draw_overlay(&mut encoder, view),
            None => Vec::new(),
        };
        #[cfg(not(feature = "inspector"))]
        let overlay_commands: [wgpu::CommandBuffer; 0] = [];
        let capture = capture.or(hdr_capture);
        if let (Some(pass), Some((target, format))) = (&self.hdr.pass, &hdr_target) {
            let timestamps = self.timer.as_ref().and_then(|t| t.pass("hdr output"));
            pass.record(&mut encoder, target, *format, false, timestamps);
        }
        if let (Some(encode), Some(target)) = (&self.srgb_encode, &encode_target) {
            let timestamps = self.timer.as_ref().and_then(|t| t.pass("srgb encode"));
            encode.record(&mut encoder, target, timestamps);
        }
        if let Some(timer) = &mut self.timer {
            timer.resolve(&mut encoder);
        }
        let finished = encoder.finish();
        self.stats.record_ms = record_start.elapsed().as_secs_f32() * 1000.0;
        RECORD.end(record);
        static SUBMIT: crate::perf::ProfileScope = crate::perf::ProfileScope::new("render/submit");
        let submit = SUBMIT.begin();
        let submit_start = web_time::Instant::now();
        let mipmaps = self.stale_mips();
        // Frame generation: the generated frame (or, without a last picture,
        // the drawn one) into the window's image, after everything above.
        #[cfg(feature = "3d")]
        let (generated, generation_tail) = match (generating, &view) {
            (true, Some(view)) => self.record_generation(view, paced),
            _ => (false, Vec::new()),
        };
        #[cfg(not(feature = "3d"))]
        let (generated, generation_tail): (bool, Vec<wgpu::CommandBuffer>) = (false, Vec::new());
        // Frame generation's images taken late (not macOS): the last
        // frame's drawn image is presented between the first half of this
        // frame's 3D work and the rest, so on the GPU it is ready about half
        // a frame after the last generated one and half a frame before the
        // next: the swap chain shows the two evenly, whatever the present
        // mode, as the GPU's order paces them.
        #[cfg(all(feature = "3d", not(target_os = "macos")))]
        let (mipmaps, panel_commands, overlay_commands) = if paced && std::mem::take(&mut self.drawn_pending) {
            let half = buffers_3d.len() / 2;
            self.queue.submit(
                mipmaps
                    .into_iter()
                    .chain(panel_commands)
                    .chain(overlay_commands)
                    .chain(buffers_3d.drain(..half)),
            );
            self.present_drawn_frame(true);
            (Default::default(), Default::default(), Default::default())
        } else {
            (mipmaps, panel_commands, overlay_commands)
        };
        let submitted = self.queue.submit(
            mipmaps
                .into_iter()
                .chain(panel_commands)
                .chain(overlay_commands)
                .chain(buffers_3d.drain(..))
                .chain([finished])
                .chain(generation_tail),
        );
        self.buffers_3d = buffers_3d;
        self.sprite_writes = sprite_writes;
        self.stats.submit_ms = submit_start.elapsed().as_secs_f32() * 1000.0;
        SUBMIT.end(submit);
        if hidden {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.last_hidden = Some(submitted.clone());
            }
            self.hidden_in_flight.push_back(submitted);
        }
        // A frame that made pipelines: the next ones wait until the browser
        // has compiled them (see `compile_hold.rs`). The offscreen stand-in
        // for the window goes, unless the game draws hidden frames anyway.
        let made_now = self.pipelines_made_pending();
        if let Some(hold) = &mut self.compile_hold
            && (compile_offscreen || made_now > 0)
        {
            hold.hold(&self.queue);
            if compile_offscreen && !self.draw_hidden {
                self.hidden_target = None;
            }
        }
        #[cfg(feature = "3d")]
        if generated && let Some(three) = &self.three {
            three.generation_submitted();
        }
        // With 3D views, the main 3D frame was submitted (and its occlusion
        // readback started) when they were drawn.
        #[cfg(feature = "3d")]
        if let Some(three) = self.three.as_mut().filter(|_| self.views.frame3d.is_empty()) {
            three.submitted();
        }
        if let Some(timer) = &mut self.timer {
            timer.submitted();
            self.stats.gpu_ms = timer.smoothed_ms;
        }
        self.stats.cpu_ms = cpu_start.elapsed().as_secs_f32() * 1000.0;
        self.stats.uploads = super::traffic::take();
        #[cfg(feature = "3d")]
        {
            self.last_prepare_3d_ms = std::mem::take(&mut self.prepare_3d_ms);
            self.stats.cpu_ms += self.last_prepare_3d_ms;
        }
        if let Some(frame) = frame {
            self.present(frame);
            #[cfg(feature = "3d")]
            if generating {
                self.note_presented();
            }
        }
        // Adaptive vsync's paced frame (macOS).
        #[cfg(all(feature = "3d", target_os = "macos"))]
        if let Some(drawable) = self.paced_frame.take() {
            if let Some(window_surface) = &self.window_surface {
                window_surface.window.pre_present_notify();
            }
            self.paced.present(&self.device, &self.queue, drawable, self.paced_hold);
        }
        // The paced generated image (macOS), half a drawn frame after the
        // last drawn one.
        #[cfg(all(feature = "3d", target_os = "macos"))]
        if let Some(drawable) = self.paced_drawable.take() {
            let wait = self.paced_wait();
            self.paced.present(&self.device, &self.queue, drawable, wait);
        }
        // Taken late (not macOS): the generated image now.
        #[cfg(all(feature = "3d", not(target_os = "macos")))]
        if paced {
            self.present_late(generated);
        }
        // After the generated frame, the drawn one, on the next refresh.
        #[cfg(feature = "3d")]
        if generating {
            let now = web_time::Instant::now();
            if let Some(last) = self.drawn_interval.0 {
                let dt = now.duration_since(last).as_secs_f64().min(0.25);
                self.drawn_interval.1 += (dt - self.drawn_interval.1) * 0.1;
            }
            self.drawn_interval.0 = Some(now);
            #[cfg(target_os = "macos")]
            let deferred = paced;
            // Elsewhere the drawn image always waits for the middle of the
            // next frame's GPU work (or its start, if that frame isn't taken
            // late).
            #[cfg(not(target_os = "macos"))]
            let deferred = late_frames();
            if generated && deferred {
                self.drawn_pending = true;
            } else if generated {
                self.present_drawn_frame(false);
            }
            self.frame_gen.advance();
            self.frame_gen.drawn += 1;
            self.frame_gen.shown += if generated { 2 } else { 1 };
            self.frame_gen.generated_last = generated;
        }
        let _ = generated;
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        self.clips.submitted();
        if let Some(picture) = picture {
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let tell = done.clone();
            picture.buffer.map_async(wgpu::MapMode::Read, .., move |_| {
                tell.store(true, std::sync::atomic::Ordering::Release);
            });
            self.picture.recorded = true;
            self.picture.coming = Some((picture, done));
        }
        if let Some(capture) = capture {
            self.screenshot = Some(capture.read(&self.device));
        }
        #[cfg(feature = "3d")]
        if let Some(capture) = self.generated_capture.take() {
            self.screenshot = Some(capture.read(&self.device));
        }
        // What later frames will draw with, now that this one is done.
        #[cfg(feature = "3d")]
        if let Some(three) = &mut self.three {
            three.build_ahead();
        }
        status
    }

    /// Builds 3D pipelines ahead of the frames that draw with them, as in a
    /// game (offscreen tests build them in the frame, else).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d", feature = "gpu-tests"))]
    #[doc(hidden)]
    pub fn build_pipelines_ahead(&mut self) {
        self.three().build_parts_off_frame(true);
    }

    /// Waits until everything the last frame's content can need is built.
    #[cfg(all(any(test, feature = "test-support"), feature = "3d", feature = "gpu-tests"))]
    #[doc(hidden)]
    pub fn finish_pipelines_ahead(&mut self) {
        self.three().finish_ahead();
    }

    /// Hands the renderer the inspector's drawing for the next frame. A
    /// drawing that wasn't shown yet (the window was hidden) is replaced,
    /// but its texture changes are kept.
    #[cfg(feature = "inspector")]
    pub fn set_overlay(&mut self, mut overlay: super::egui_overlay::Overlay) {
        if let Some(older) = self.overlay.take() {
            overlay.merge_older(older);
        }
        self.overlay = Some(overlay);
    }

    /// Records the inspector's pass on top of the frame. Returns egui's
    /// extra command buffers, to submit before the frame's.
    #[cfg(feature = "inspector")]
    fn draw_overlay(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(overlay) = self.overlay.take() else {
            return Vec::new();
        };
        // With HDR output the inspector draws into the overlay image, in
        // the window's SDR format, as it would into an SDR window; the
        // output pass lays it over the frame. Its format is the plain
        // window's view format either way, so its renderer stays.
        let format = if self.hdr.pass.is_some() {
            self.hdr.overlay_format()
        } else {
            self.view_format
        };
        let (view, load) = match self.hdr.pass.as_mut() {
            Some(pass) => match pass.overlay_view(&self.device, format) {
                Some(overlay_view) => (overlay_view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)),
                None => return Vec::new(),
            },
            None => (view.clone(), wgpu::LoadOp::Load),
        };
        let renderer = self.egui.get_or_insert_with(|| {
            let options = egui_wgpu::RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                dithering: true,
                predictable_texture_filtering: false,
            };
            egui_wgpu::Renderer::new(&self.device, format, options)
        });
        for id in self.egui_free.drain(..) {
            renderer.free_texture(&id);
        }
        for (id, deltas) in &overlay.textures.set {
            for delta in deltas {
                renderer.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        self.egui_free.extend(overlay.textures.free.iter().copied());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: overlay.pixels_per_point,
        };
        let commands = renderer.update_buffers(&self.device, &self.queue, encoder, &overlay.primitives, &screen);
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("inspector"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        renderer.render(&mut pass, &overlay.primitives, &screen);
        commands
    }

    /// Draws the frame's 3D models (clearing to `clear`) when there are
    /// any. Returns the color the sprite pass should clear to: `None` when
    /// it draws over the 3D models.
    #[cfg_attr(not(feature = "3d"), allow(clippy::unused_self))]
    /// Adds the 3D frame's command buffers to `buffers`; the clear color
    /// the sprite pass still needs (none if 3D drew the background).
    fn draw_3d(
        &self,
        buffers: &mut Vec<wgpu::CommandBuffer>,
        view: &wgpu::TextureView,
        clear: Color,
        timer: Option<&GpuTimer>,
    ) -> Option<Color> {
        #[cfg(feature = "3d")]
        if let Some(three) = self.three.as_ref().filter(|t| t.has_draws()) {
            buffers.extend(three.draw(
                &self.device,
                view,
                crate::render::pixels::linear_wgpu(clear),
                &self.textures,
                timer,
            ));
            return None;
        }
        let _ = (buffers, view, timer);
        Some(clear)
    }

    /// [`draw_3d`](Self::draw_3d), or with 3D views (see
    /// [`prepare_3d_views`](Self::prepare_3d_views)) their pictures copied
    /// into their rectangles of `view`, the rest cleared to `clear`.
    fn draw_3d_views(
        &self,
        buffers: &mut Vec<wgpu::CommandBuffer>,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Color,
        timer: Option<&GpuTimer>,
    ) -> Option<Color> {
        if self.views.frame3d.is_empty() {
            return self.draw_3d(buffers, view, clear, timer);
        }
        let size = [self.config.width, self.config.height];
        let writes = timer.and_then(|t| t.pass("window views"));
        self.views.composite(encoder, view, size, clear, writes);
        None
    }

    /// Makes what the frame's full-screen looks (`ctx.gfx.post2d`) need.
    fn prepare_post2d(
        &mut self,
        post: (&crate::post2d::Post2D, f32),
        world_view: Mat4,
        cameras: &[super::viewport::Camera2DFrame],
    ) {
        let size = [self.config.width, self.config.height];
        let whole = super::post2d::Part {
            rect: [0, 0, size[0], size[1]],
            view_proj: world_view,
        };
        let parts = cameras.iter().map(|c| super::post2d::Part {
            rect: c.rect.physical(size),
            view_proj: c.view_proj,
        });
        let scale = self
            .window_surface
            .as_ref()
            .map_or(self.host_scale, |s| s.window.scale_factor() as f32);
        let effects = self
            .post2d
            .get_or_insert_with(|| super::post2d::Post::new(&self.device, &self.queue));
        effects.prepare(
            &self.device,
            &self.queue,
            post,
            cameras.is_empty().then_some(whole).into_iter().chain(parts),
            (self.view_format, size, scale),
            &self.textures,
            || {
                sprite_pipeline(
                    &self.device,
                    &self.sprite_layout,
                    &self.sprite_shader,
                    super::post2d::FORMAT,
                )
            },
        );
    }

    /// The frame with full-screen looks: the 3D scene and the world's sprites
    /// into an image, the looks over it into `view`, the UI on top (or into
    /// the image, where it takes the look too).
    #[allow(clippy::too_many_arguments)]
    fn draw_with_looks(
        &self,
        buffers: &mut Vec<wgpu::CommandBuffer>,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Color,
        timer: Option<&GpuTimer>,
        pass: &SpritePass<'_>,
        lighting: Option<&Lighting<'_>>,
        (views, cameras, _): (
            &[super::views::SpriteView],
            &[(wgpu::Buffer, wgpu::BindGroup)],
            Option<&super::views::ViewPipelines>,
        ),
    ) {
        let Some((post, (world, pipeline, fill))) = self.post2d.as_ref().and_then(|p| Some((p, p.world()?))) else {
            return;
        };
        let mut world_clear = Some(clear);
        #[cfg(feature = "3d")]
        if let Some(under) = post
            .under()
            .filter(|_| !self.views.frame3d.is_empty() || self.three.as_ref().is_some_and(|t| t.has_draws()))
        {
            world_clear = self.draw_3d_views(buffers, encoder, under, clear, timer);
            if world_clear.is_none() {
                post.copy_under(encoder);
            }
        }
        #[cfg(not(feature = "3d"))]
        let _ = buffers;
        let (below, above) = pass.layers.split_at(if post.with_ui { pass.layers.len() } else { 1 });
        let format = super::post2d::FORMAT;
        Self::sprites_in_views(
            encoder,
            world,
            world_clear.take(),
            timer,
            &SpritePass {
                pipeline,
                layers: below,
                ..*pass
            },
            Some((&self.sprite_pipelines, format)),
            lighting,
            (views, cameras, Some(fill)),
        );
        post.draw(encoder, view, clear, timer);
        if !above.iter().all(|(_, batches, _)| batches.is_empty()) {
            let ui = SpritePass { layers: above, ..*pass };
            let looks = Some((&self.sprite_pipelines, self.view_format));
            Self::sprite_pass_with(encoder, view, None, None, &ui, looks);
        }
    }

    /// A camera uniform and its bind group for the sprite pipeline.
    fn make_camera(&self, label: &str) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buffer = self.device.new_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size_of::<Mat4>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        (buffer, bind_group)
    }

    #[cfg_attr(not(all(test, feature = "3d")), allow(dead_code))]
    #[doc(hidden)]
    pub fn sprite_pass(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Option<Color>,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
        p: &SpritePass<'_>,
    ) {
        Self::sprite_pass_with(encoder, view, clear, timestamp_writes, p, None);
    }

    /// The sprite pass, lit: without `lighting`, exactly
    /// [`sprite_pass_with`](Self::sprite_pass_with); with it, the first
    /// layer (the world), the 2D lighting passes over it, then the other
    /// layers (the UI) unlit on top.
    #[doc(hidden)]
    pub fn sprites_lit(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Option<Color>,
        timer: Option<&GpuTimer>,
        p: &SpritePass<'_>,
        looks: Option<(&super::sprite_pipelines::SpritePipelines, wgpu::TextureFormat)>,
        lighting: Option<&Lighting<'_>>,
    ) {
        let (Some(lighting), Some((world, rest))) = (lighting, p.layers.split_first()) else {
            Self::sprite_pass_with(encoder, view, clear, timer.and_then(|t| t.pass("sprites")), p, looks);
            return;
        };
        let world_only = SpritePass {
            layers: std::slice::from_ref(world),
            ..*p
        };
        Self::sprite_pass_with(
            encoder,
            view,
            clear,
            timer.and_then(|t| t.pass("sprites")),
            &world_only,
            looks,
        );
        lighting.lights.draw(
            encoder,
            view,
            lighting.frame,
            *world,
            p.instances,
            p.textures,
            lighting.normal_maps,
            timer.and_then(|t| t.pass("2d lights")),
            None,
        );
        let rest = SpritePass { layers: rest, ..*p };
        if !rest.layers.iter().all(|(_, batches, _)| batches.is_empty()) {
            Self::sprite_pass_with(encoder, view, None, None, &rest, looks);
        }
    }

    /// [`sprite_pass`](Self::sprite_pass) with the blend modes' and sprite
    /// materials' pipelines for `view`'s format; without them, batches with
    /// a look draw plain.
    #[doc(hidden)]
    pub fn sprite_pass_with(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Option<Color>,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
        p: &SpritePass<'_>,
        looks: Option<(&super::sprite_pipelines::SpritePipelines, wgpu::TextureFormat)>,
    ) {
        Self::sprite_pass_from(encoder, view, clear, timestamp_writes, p, looks, [0.0, 0.0]);
    }

    /// [`sprite_pass_with`](Self::sprite_pass_with) into a target whose top-
    /// left pixel is pixel `origin` of the one the sprites' clips are in (a
    /// UI layer's texture).
    pub(super) fn sprite_pass_from(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Option<Color>,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
        p: &SpritePass<'_>,
        looks: Option<(&super::sprite_pipelines::SpritePipelines, wgpu::TextureFormat)>,
        origin: [f32; 2],
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sprites"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: clear.map_or(wgpu::LoadOp::Load, |c| {
                        wgpu::LoadOp::Clear(crate::render::pixels::linear_wgpu(c))
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if p.layers.iter().all(|(_, batches, _)| batches.is_empty()) {
            return;
        }
        pass.set_pipeline(p.pipeline);
        pass.set_vertex_buffer(0, p.instances.slice(..));
        // The look the pass draws with now: plain sprites (0) until a batch
        // with a blend mode or material, a mask, or a mesh, comes.
        let mut look = (0, false, 0);
        let [width, height] = p.viewport;
        for &(camera, batches, base) in p.layers {
            pass.set_bind_group(0, camera, &[]);
            Self::sprite_batches(
                &mut pass,
                p,
                (batches, base),
                ([0, 0, width, height], (u32::MAX, batch::ALL_VIEWS), origin),
                looks,
                &mut look,
            );
        }
    }

    /// Draws `batches` (their instances from `base` on) with the bound
    /// camera, inside `area` (`[x, y, width, height]` of the target, in
    /// pixels): those `camera` draws (render layers, view), each clipped to its
    /// own clip too (moved by `origin` pixels: the clips' pixel at `origin`
    /// is the target's top-left one). `look` is the pipeline the pass has set.
    fn sprite_batches(
        pass: &mut wgpu::RenderPass<'_>,
        p: &SpritePass<'_>,
        (batches, base): (&[batch::Batch], u32),
        (area, camera, [ox, oy]): ([u32; 4], (u32, u32), [f32; 2]),
        looks: Option<(&super::sprite_pipelines::SpritePipelines, wgpu::TextureFormat)>,
        look: &mut (u32, bool, u32),
    ) {
        let [ax, ay, aw, ah] = area;
        let (right, bottom) = (ax + aw, ay + ah);
        for batch in batches {
            if !batch.drawn_by(camera.0, camera.1) {
                continue;
            }
            let (x, y, w, h) = batch.clip.map_or((ax, ay, aw, ah), |r| {
                // Whole pixels before moving: the same pixels as on the
                // target the clips are in.
                let x = ((r.min.x * p.scale).floor() - ox).clamp(ax as f32, right as f32) as u32;
                let y = ((r.min.y * p.scale).floor() - oy).clamp(ay as f32, bottom as f32) as u32;
                let r_x = ((r.max.x * p.scale).ceil() - ox).clamp(x as f32, right as f32) as u32;
                let b_y = ((r.max.y * p.scale).ceil() - oy).clamp(y as f32, bottom as f32) as u32;
                (x, y, r_x - x, b_y - y)
            });
            if w == 0 || h == 0 {
                continue;
            }
            pass.set_scissor_rect(x, y, w, h);
            // `Texture::NONE` (no texture) draws nothing.
            let Some(texture) = p.textures.texture(batch.texture) else {
                continue;
            };
            if (batch.material, batch.mesh, batch.mask) != *look {
                match looks.filter(|_| batch.material != 0 || batch.mesh || batch.mask != 0) {
                    Some((looks, format)) => {
                        // Not made (a GPU error): skipped.
                        let kind = (batch.mesh, batch.mask != 0);
                        let Some((pipeline, material)) = looks.get(batch.material, format, kind) else {
                            continue;
                        };
                        if batch.mask != 0 {
                            let Some((masks, at)) = looks.mask(batch.mask) else {
                                continue;
                            };
                            pass.set_bind_group(3, masks, &[at]);
                        }
                        pass.set_pipeline(pipeline);
                        if let Some(material) = material {
                            pass.set_bind_group(2, material, &[]);
                        }
                    }
                    // Meshes need their own pipeline: without it, none.
                    None if batch.mesh => continue,
                    None => pass.set_pipeline(p.pipeline),
                }
                *look = (batch.material, batch.mesh, batch.mask);
            }
            pass.set_bind_group(1, &texture.bind_group, &[]);
            if batch.mesh {
                pass.draw(base + batch.start..base + batch.end, 0..1);
            } else {
                pass.draw(0..6, base + batch.start..base + batch.end);
            }
        }
    }

    /// [`sprites_lit`](Self::sprites_lit), or with 2D views (`views` not
    /// empty: the main camera first, each with its camera at the same
    /// index of `cameras`) the world's sprites once per view, each through
    /// its camera, into its rectangle, on its layers (after its clear, if
    /// it has one), then the other layers (the UI) over the whole target,
    /// unlit. With `lighting`, each view's sprites are lit (normals, light
    /// map and composite in its rectangle, through its camera) before the
    /// next view draws over its own part, so a view drawn on top of
    /// another (a minimap) is lit once, by its own camera's light.
    #[allow(clippy::too_many_arguments)]
    #[doc(hidden)]
    pub fn sprites_in_views(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Option<Color>,
        timer: Option<&GpuTimer>,
        p: &SpritePass<'_>,
        looks: Option<(&super::sprite_pipelines::SpritePipelines, wgpu::TextureFormat)>,
        lighting: Option<&Lighting<'_>>,
        (views, cameras, fill): (
            &[super::views::SpriteView],
            &[(wgpu::Buffer, wgpu::BindGroup)],
            Option<&super::views::ViewPipelines>,
        ),
    ) {
        let (false, Some((&(_, world, base), rest))) = (views.is_empty(), p.layers.split_first()) else {
            Self::sprites_lit(encoder, view, clear, timer, p, looks, lighting);
            return;
        };
        // The encoder stays locked while a pass is open (`forget_lifetime`),
        // which lets the lighting passes come between two views'.
        let begin = |encoder: &mut wgpu::CommandEncoder, clear: Option<Color>| -> wgpu::RenderPass<'static> {
            encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sprites"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: clear.map_or(wgpu::LoadOp::Load, |c| {
                                wgpu::LoadOp::Clear(crate::render::pixels::linear_wgpu(c))
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: timer.and_then(|t| t.pass("sprites")),
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime()
        };
        let window = p.viewport;
        let mut clear = clear;
        let mut pass: Option<wgpu::RenderPass<'static>> = None;
        for (i, (v, (_, camera))) in views.iter().zip(cameras).enumerate() {
            let Some(rect) = super::views::clip_rect(v.rect, window) else {
                continue;
            };
            let open = pass.get_or_insert_with(|| begin(encoder, clear.take()));
            if let (Some(color), Some(fill)) = (v.clear, fill) {
                fill.fill(open, rect, color);
            }
            if !world.is_empty() {
                let [x, y, w, h] = rect;
                open.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
                open.set_pipeline(p.pipeline);
                open.set_vertex_buffer(0, p.instances.slice(..));
                open.set_bind_group(0, camera, &[]);
                let mut look = (0, false, 0);
                let camera = (v.layers, batch::view_bit(i));
                Self::sprite_batches(open, p, (world, base), (rect, camera, [0.0, 0.0]), looks, &mut look);
            }
            if let Some(lighting) = lighting {
                drop(pass.take());
                lighting.lights.draw(
                    encoder,
                    view,
                    lighting.frame,
                    (camera, world, base),
                    p.instances,
                    p.textures,
                    lighting.normal_maps,
                    timer.and_then(|t| t.pass("2d lights")),
                    Some(&super::lights2d::LitView {
                        index: i,
                        camera,
                        rect,
                        layers: v.layers,
                    }),
                );
            }
        }
        // Every view off the window: the clear still happens.
        if clear.is_some() {
            pass.get_or_insert_with(|| begin(encoder, clear.take()));
        }
        drop(pass);
        let rest = SpritePass { layers: rest, ..*p };
        if !rest.layers.iter().all(|(_, batches, _)| batches.is_empty()) {
            Self::sprite_pass_with(encoder, view, None, None, &rest, looks);
        }
    }
}

/// Bytes `texture` takes on the GPU, every mipmap level and layer
/// (block-compressed formats by whole blocks).
#[doc(hidden)]
pub fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let block = u64::from(texture.format().block_copy_size(None).unwrap_or(4));
    let (bw, bh) = texture.format().block_dimensions();
    let layers = u64::from(texture.depth_or_array_layers());
    let samples = u64::from(texture.sample_count());
    (0..texture.mip_level_count())
        .map(|level| {
            let w = u64::from((texture.width() >> level).max(1).div_ceil(bw));
            let h = u64::from((texture.height() >> level).max(1).div_ceil(bh));
            w * h * block
        })
        .sum::<u64>()
        * layers
        * samples
}

/// The present mode of a window with vsync on or off: the platform's
/// choice of each (FIFO, or mailbox or immediate without vsync).
fn present_mode(vsync: bool, adaptive: bool, offered: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    if vsync && adaptive && offered.contains(&wgpu::PresentMode::FifoRelaxed) {
        wgpu::PresentMode::FifoRelaxed
    } else if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

/// The sample counts (1, 2, 4 and 8) a GPU can draw the 3D frame with, one
/// bit per count.
#[cfg(feature = "3d")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MsaaCounts(u32);

#[cfg(feature = "3d")]
impl MsaaCounts {
    /// One sample only: a browser's WebGL2, which has no multisampled textures.
    pub(crate) const SINGLE: Self = Self(1);
    /// What every other GPU takes: 1 and 4 (WebGPU guarantees 4).
    pub(crate) const BASIC: Self = Self(1 | 4);

    #[doc(hidden)]
    pub fn with(self, count: u32, on: bool) -> Self {
        if on { Self(self.0 | count) } else { self }
    }

    fn has(self, count: u32) -> bool {
        count.is_power_of_two() && count <= 8 && self.0 & count != 0
    }

    /// The count the 3D frame takes when the game asks for `wanted`: it,
    /// where the GPU can take it, else the most below it that it can
    /// (multisampled: 4 where 8 and 2 are missing, never off for a
    /// multisampled request where 4 works), and 1 on WebGL2. `None` for a
    /// count that isn't 1, 2, 4 or 8.
    #[doc(hidden)]
    pub fn pick(self, wanted: u32) -> Option<u32> {
        if !matches!(wanted, 1 | 2 | 4 | 8) {
            return None;
        }
        if self == Self::SINGLE {
            return Some(1);
        }
        if self.has(wanted) {
            return Some(wanted);
        }
        // Below it first, then 4, which always works.
        [8, 4, 2].into_iter().find(|&c| c < wanted && self.has(c)).or(Some(4))
    }
}

/// The largest buffer, and the largest binding of one, the engine asks a GPU
/// for: four and eight times wgpu's defaults. The meshes that don't fit the
/// buffer they share are bound one by one, and a batch past a binding is
/// culled on the CPU. Not more, because a buffer that grows is there twice
/// while it is copied, and the culling shader reads a batch's length from a
/// float, exact to 16 million (8 million records fit here).
const MOST_BUFFER_BYTES: u64 = 1 << 30;

/// The limits a device outside a browser is opened with, when no tier is
/// forced: never better than the adapter's (the iOS simulator's Metal device
/// has 15 inter-stage variables, not 16; the tier then follows the device's
/// real limits).
fn desktop_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let has = adapter.limits();
    let defaults = wgpu::Limits::default();
    if let Some(tier) = super::GpuTier::of_backend(adapter.get_info().backend) {
        // Native OpenGL draws as WebGL2 does (see `of_backend`), with a
        // surface as large as the window.
        return tier.window_limits(defaults.or_worse_values_from(&has));
    }
    wgpu::Limits {
        // One more than the default 16: projected decals' images.
        max_sampled_textures_per_shader_stage: 24,
        max_buffer_size: MOST_BUFFER_BYTES,
        max_storage_buffer_binding_size: MOST_BUFFER_BYTES,
        ..defaults
    }
    .or_worse_values_from(&has)
}

/// What the engine asks of a device: the features and limits it draws with,
/// where `adapter` has them. `forced_tier` opens it as a weaker GPU would be.
#[doc(hidden)]
pub fn device_descriptor(
    adapter: &wgpu::Adapter,
    forced_tier: Option<super::GpuTier>,
) -> wgpu::DeviceDescriptor<'static> {
    #[cfg_attr(not(feature = "compressed-textures"), allow(unused_mut))]
    // A first instance in indirect draws: an instance batch's cells are
    // drawn together where the device has it (`gpu3d/instances.rs`).
    let mut required_features = adapter.features()
        & (wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
            | wgpu::Features::INDIRECT_FIRST_INSTANCE
            // A pipeline cache saved between launches (Vulkan only).
            | wgpu::Features::PIPELINE_CACHE);
    // Direct3D 12: pipelines of the engine's cached bytecode (`dx12_shaders`).
    if adapter.get_info().backend == wgpu::Backend::Dx12 {
        required_features |= adapter.features() & wgpu::Features::PASSTHROUGH_SHADERS;
    }
    // Block-compressed textures upload as they are where the GPU samples them.
    #[cfg(feature = "compressed-textures")]
    {
        required_features |= adapter.features() & super::blocks::FEATURES;
    }
    wgpu::DeviceDescriptor {
        label: Some("ponko device"),
        required_features: forced_tier.map_or(required_features, |t| t.device_features(required_features)),
        // The defaults ask for more than WebGL2 has; we need little.
        required_limits: if let Some(tier) = forced_tier {
            // The tier's limits, but a surface as large as the window.
            tier.window_limits(wgpu::Limits {
                max_sampled_textures_per_shader_stage: adapter
                    .limits()
                    .max_sampled_textures_per_shader_stage
                    .clamp(16, 24),
                ..wgpu::Limits::default()
            })
        } else if cfg!(target_arch = "wasm32") {
            adapter.limits()
        } else {
            desktop_limits(adapter)
        },
        ..Default::default()
    }
}

/// The 3D frame's samples and the counts on offer for a renderer drawing
/// offscreen at 4x (tests, benchmarks, thumbnails): 4, or one where the
/// window's renderer draws with one (wgpu's GL backend, see [`msaa_counts`]).
#[cfg(all(feature = "3d", any(test, feature = "test-support", not(target_arch = "wasm32"))))]
fn offscreen_msaa(backend: wgpu::Backend) -> (u32, MsaaCounts) {
    if super::gpu3d::gl_has_no_multisampled_textures(backend) {
        (1, MsaaCounts::SINGLE)
    } else {
        (4, MsaaCounts::BASIC)
    }
}

/// The sample counts this adapter can draw the 3D frame with: 1 everywhere,
/// 4 except on wgpu's OpenGL backend (WebGL2 and native OpenGL: only 1), and 2 and 8 where the device
/// reads the adapter's own format features and every 3D target format
/// takes them.
#[cfg(feature = "3d")]
fn msaa_counts(adapter: &wgpu::Adapter, device: &wgpu::Device) -> MsaaCounts {
    if super::gpu3d::gl_has_no_multisampled_textures(adapter.get_info().backend) {
        // wgpu's GL backend (WebGL2, native OpenGL) can't make the frame's
        // multisampled textures: draw the 3D frame unsmoothed, and leave
        // edges to FXAA or SMAA.
        return MsaaCounts::SINGLE;
    }
    let specific = device
        .features()
        .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
    MsaaCounts::BASIC
        .with(2, specific && super::gpu3d::multisamples(adapter, 2))
        .with(8, specific && super::gpu3d::multisamples(adapter, 8))
}

#[cfg(all(test, feature = "3d"))]
mod msaa_tests {
    use super::MsaaCounts;

    #[test]
    fn msaa_takes_each_count_the_gpu_has_and_falls_back_below_it() {
        let all = MsaaCounts::BASIC.with(2, true).with(8, true);
        for wanted in [1, 2, 4, 8] {
            assert_eq!(all.pick(wanted), Some(wanted), "{wanted}x");
        }
        let basic = MsaaCounts::BASIC;
        assert_eq!(basic.pick(8), Some(4), "8 falls back to the most below it");
        assert_eq!(basic.pick(2), Some(4), "2 keeps 4 rather than turning it off");
        assert_eq!(basic.pick(1), Some(1), "off works everywhere");
        let no_eight = MsaaCounts::BASIC.with(2, true);
        assert_eq!(no_eight.pick(8), Some(4));
        for wanted in [0, 3, 6, 16] {
            assert_eq!(all.pick(wanted), None, "{wanted} samples");
        }
    }

    #[test]
    fn webgl2_draws_one_sample_whatever_is_asked() {
        for wanted in [1, 2, 4, 8] {
            assert_eq!(MsaaCounts::SINGLE.pick(wanted), Some(1));
        }
        assert_eq!(MsaaCounts::SINGLE.pick(5), None);
    }
}

/// The layers a texture array is made with: `layers`, and on wgpu's GL
/// backend (WebGL2, `gl`), which makes an array of one layer or of six
/// something shaders can't read as an array (see `gpu3d::array_layers`), a
/// copy of the last, which a read past the last layer returns anyway.
#[cfg(feature = "3d")]
pub(super) fn stored_layers<T: Copy>(layers: &[T], backend: wgpu::Backend) -> std::borrow::Cow<'_, [T]> {
    let count = super::gpu3d::array_layers(backend, layers.len() as u32) as usize;
    match layers.last() {
        Some(&last) if count > layers.len() => {
            let mut stored = layers.to_vec();
            stored.resize(count, last);
            std::borrow::Cow::Owned(stored)
        }
        _ => std::borrow::Cow::Borrowed(layers),
    }
}

#[cfg(all(test, feature = "3d"))]
mod stored_layer_tests {
    use super::stored_layers;

    #[test]
    fn arrays_gl_would_take_for_something_else_get_their_last_layer_twice() {
        use wgpu::Backend::{Gl, Metal};
        assert_eq!(&*stored_layers(&['a'], Gl), &['a', 'a']);
        assert_eq!(&*stored_layers(&['a'], Metal), &['a']);
        assert_eq!(
            &*stored_layers(&['a', 'b'], Gl),
            &['a', 'b'],
            "two layers are an array already"
        );
        let six = ['a', 'b', 'c', 'd', 'e', 'f'];
        assert_eq!(&*stored_layers(&six, Gl), &['a', 'b', 'c', 'd', 'e', 'f', 'f']);
        assert_eq!(&*stored_layers(&six, Metal), &six);
    }
}

#[cfg(all(test, feature = "3d"))]
mod window_render_sizes_tests {
    use super::*;

    #[test]
    fn sizes_line_names_backing_panel_and_3d_view() {
        let mut sizes = WindowRenderSizes {
            backing: UVec2::new(3600, 2338),
            panel: Some(UVec2::new(3024, 1964)),
            scene: (3024, 1964),
        };
        assert_eq!(sizes.to_string(), "Backing 3600x2338  Panel 3024x1964  3D 3024x1964");
        sizes.panel = None;
        assert_eq!(sizes.to_string(), "Backing 3600x2338  Panel unknown  3D 3024x1964");
    }
}
/// Direct3D 12: the swap chain's presentation statistics for `surface`:
/// the count of the last present that reached the screen and the refresh
/// it was shown on. `None` on other backends or where the swap chain has
/// none yet.
#[cfg(all(feature = "3d", windows))]
fn dxgi_statistics(surface: &wgpu::Surface<'_>) -> Option<(u32, u32)> {
    // SAFETY: the swap chain is wgpu's DX12 surface's own, borrowed for this
    // call only; GetFrameStatistics only reads the swap chain's counters.
    unsafe {
        let hal = surface.as_hal::<wgpu::hal::api::Dx12>()?;
        let chain = hal.swap_chain()?;
        let mut stats = windows::Win32::Graphics::Dxgi::DXGI_FRAME_STATISTICS::default();
        chain.GetFrameStatistics(&mut stats).ok()?;
        (stats.PresentCount != 0).then_some((stats.PresentCount, stats.PresentRefreshCount))
    }
}

/// Frame generation off macOS: whether its images are taken late and the
/// drawn one presented in the middle of the next frame's GPU work (the
/// default), or (`PONKO_FRAME_GENERATION_PACING=immediate`) both presented
/// back to back at the end of the frame, as before (for comparing).
#[cfg(all(feature = "3d", not(target_os = "macos")))]
fn late_frames() -> bool {
    static LATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LATE.get_or_init(|| std::env::var("PONKO_FRAME_GENERATION_PACING").map_or(true, |v| v != "immediate"))
}

#[cfg(all(test, feature = "3d", windows))]
mod dxgi_statistics_tests {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: the arguments are the system's, passed on unchanged.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// `dxgi_statistics` on a real Direct3D 12 swap chain (a window that is
    /// never shown): it reads the swap chain's counters without failing,
    /// before and after a few presents, and answers `None` on a surface of
    /// another backend. A hidden window's presents may never reach a screen,
    /// so either answer is accepted after them; on a shown window the
    /// counts are what frame generation reads (checked by running a game).
    #[test]
    fn swap_chain_statistics_are_read_without_failing() {
        let backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
        if !backends.contains(wgpu::Backends::DX12) {
            eprintln!("skipped: WGPU_BACKEND leaves out Direct3D 12");
            return;
        }
        crate::render::render_test_support::take_gpu_place();
        // SAFETY: plain Win32 calls with valid arguments; the class is
        // registered once per process (a second registration fails, which
        // is fine: the first one stands). The window outlives the surface.
        let window = unsafe {
            let instance = GetModuleHandleW(None).expect("the program's module");
            let class = w!("PonkoDxgiStatisticsTest");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            });
            CreateWindowExW(
                Default::default(),
                class,
                w!("dxgi statistics"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                64,
                64,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .expect("a window")
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let hwnd = std::num::NonZeroIsize::new(window.0 as isize).expect("a window handle");
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(
                wgpu::rwh::WindowsDisplayHandle::new(),
            )),
            raw_window_handle: wgpu::rwh::RawWindowHandle::Win32(wgpu::rwh::Win32WindowHandle::new(hwnd)),
        };
        // SAFETY: the window is alive until after the surface is dropped.
        let surface = unsafe { instance.create_surface_unsafe(target) }.expect("a Direct3D 12 surface");
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        })) else {
            eprintln!("skipped: no Direct3D 12 adapter");
            // SAFETY: the window made above, destroyed once.
            let _ = unsafe { DestroyWindow(window) };
            return;
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
        // No swap chain yet: nothing to read.
        assert_eq!(super::dxgi_statistics(&surface), None);
        let format = surface.get_capabilities(&adapter).formats[0];
        surface.configure(
            &device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: 64,
                height: 64,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
                color_space: wgpu::SurfaceColorSpace::Auto,
            },
        );
        let mut answers = Vec::new();
        for _ in 0..4 {
            match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                    queue.present(t)
                }
                _ => {}
            }
            answers.push(super::dxgi_statistics(&surface));
        }
        eprintln!("dxgi statistics after each present: {answers:?}");
        // A count the swap chain reports is one of its presents.
        assert!(
            answers.iter().flatten().all(|(count, _)| (1..=4).contains(count)),
            "{answers:?}"
        );
        drop(surface);
        // SAFETY: the window made above, destroyed once, after its surface.
        let _ = unsafe { DestroyWindow(window) };
    }
}
