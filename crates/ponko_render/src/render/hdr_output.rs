//! HDR output on the GPU: which surface format and color space a window
//! takes for HDR ([`choose_output`]), and the pass that encodes the frame
//! for it ([`HdrPass`]).
//!
//! With HDR on, the renderer draws everything (the 3D frame, sprites, UI)
//! into one `Rgba16Float` image where 1.0 is SDR (paper) white, instead of
//! into the window. [`HdrPass`] then draws that image into the window in
//! the display's encoding: scRGB, extended sRGB or PQ, or SDR when the
//! player turned HDR off while the game runs. Without HDR none of this
//! exists and the window is drawn as it always was.
//!
//! wgpu 30 does the platform work: it sets Metal's extended dynamic range
//! and the layer's color space, DXGI's `SetColorSpace1`, Vulkan's
//! `VkColorSpaceKHR` and the canvas's `toneMapping` from
//! `SurfaceConfiguration::color_space`, and reports the display's peak or
//! headroom (`Surface::display_hdr_info`). It writes no HDR metadata; the
//! engine sets it itself where the platform API is in reach
//! (`hdr_metadata.rs`).
//!
//! The inspector (egui) is authored for an sRGB window: it blends in linear
//! light into an sRGB image. With HDR output it draws into an image of the
//! window's SDR format instead (the overlay), which the output pass lays
//! over the frame before encoding it, so it looks as it does in SDR, at
//! paper white.

use super::hdr::{DisplayReport, HdrEncoding, HdrMetadata, HdrOffReason, HdrOutput, HdrStatus, SCRGB_NITS, brightness};
use crate::render::shader_code::ShaderDevice as _;

/// The surface format and color space HDR output takes on a window, and
/// how the frame is encoded for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub struct OutputChoice {
    pub format: wgpu::TextureFormat,
    pub color_space: wgpu::SurfaceColorSpace,
    pub encoding: HdrEncoding,
    /// 1.0 is the system's SDR white (Apple's extended dynamic range, a
    /// browser's HDR canvas) rather than 80 nits: the system sets paper
    /// white, and its headroom is over it. For PQ on Metal, paper white is
    /// written at [`APPLE_PQ_SDR_WHITE_NITS`], where macOS puts its SDR
    /// white.
    pub relative: bool,
}

/// Where macOS maps SDR white in a PQ layer: 100 nits, the optical output
/// scale of the HDR10 metadata the engine gives it (`hdr_metadata.rs`).
/// Measured on a Liquid Retina XDR: PQ at 200 nits composited at 1.98 times
/// SDR white, at 100 nits at SDR white.
pub(crate) const APPLE_PQ_SDR_WHITE_NITS: f32 = 100.0;

/// The HDR outputs to try on `backend`, best first: linear scRGB where the
/// system composites in it (Windows, macOS), PQ in 10 bits next, extended
/// sRGB on the web (the only HDR canvas there is).
fn candidates(backend: wgpu::Backend) -> &'static [OutputChoice] {
    use HdrEncoding::{ExtendedSrgb, Pq, ScRgb};
    use wgpu::SurfaceColorSpace as Cs;
    use wgpu::TextureFormat::{Rgb10a2Unorm, Rgba16Float};
    const fn c(format: wgpu::TextureFormat, color_space: Cs, encoding: HdrEncoding, relative: bool) -> OutputChoice {
        OutputChoice {
            format,
            color_space,
            encoding,
            relative,
        }
    }
    match backend {
        wgpu::Backend::Metal => {
            &const {
                [
                    c(Rgba16Float, Cs::ExtendedSrgbLinear, ScRgb, true),
                    c(Rgba16Float, Cs::ExtendedSrgb, ExtendedSrgb, true),
                    c(Rgb10a2Unorm, Cs::Bt2100Pq, Pq, true),
                ]
            }
        }
        wgpu::Backend::Dx12 => {
            &const {
                [
                    c(Rgba16Float, Cs::ExtendedSrgbLinear, ScRgb, false),
                    c(Rgb10a2Unorm, Cs::Bt2100Pq, Pq, false),
                ]
            }
        }
        wgpu::Backend::Vulkan => {
            &const {
                [
                    c(Rgba16Float, Cs::ExtendedSrgbLinear, ScRgb, false),
                    c(Rgb10a2Unorm, Cs::Bt2100Pq, Pq, false),
                    c(Rgba16Float, Cs::Bt2100Pq, Pq, false),
                    c(Rgba16Float, Cs::ExtendedSrgb, ExtendedSrgb, false),
                ]
            }
        }
        wgpu::Backend::BrowserWebGpu => &const { [c(Rgba16Float, Cs::ExtendedSrgb, ExtendedSrgb, true)] },
        // OpenGL/WebGL2 offer sRGB only; the no-op backend draws nothing.
        _ => &[],
    }
}

/// The HDR output a surface offering `formats` takes on `backend`, or none
/// (tests; the renderer goes through [`choose_output_as`]).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn choose_output(
    backend: wgpu::Backend,
    formats: &[wgpu::SurfaceFormatCapabilities],
) -> Option<OutputChoice> {
    choose_output_as(backend, formats, None)
}

/// The environment variable that pins the HDR encoding a window may take,
/// for checking one display path on a real display: `scrgb`, `pq` (also
/// `hdr10`), `extended-srgb`, or `sdr` for none (the automatic fallback,
/// as on a display system without HDR). Unset, the renderer picks.
pub(crate) const ENCODING_VAR: &str = "PONKO_HDR_ENCODING";

/// The encoding `value` of [`ENCODING_VAR`] names, or what it should say.
pub(crate) fn parse_encoding(value: &str) -> Result<HdrEncoding, String> {
    match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "scrgb" => Ok(HdrEncoding::ScRgb),
        "pq" | "hdr10" => Ok(HdrEncoding::Pq),
        "extended-srgb" | "extendedsrgb" => Ok(HdrEncoding::ExtendedSrgb),
        "sdr" => Ok(HdrEncoding::Sdr),
        other => Err(format!(
            "{ENCODING_VAR} takes scrgb, pq, extended-srgb or sdr, not {other:?}; the renderer picks"
        )),
    }
}

/// The encoding [`ENCODING_VAR`] pins, if set and valid (a bad value is
/// reported once and ignored).
pub(crate) fn encoding_override() -> Option<HdrEncoding> {
    let value = std::env::var(ENCODING_VAR).ok()?;
    match parse_encoding(&value) {
        Ok(encoding) => {
            ponko_base::say!(Info, "{ENCODING_VAR} limits HDR output to {encoding:?}");
            Some(encoding)
        }
        Err(message) => {
            ponko_base::say!(Warn, "{message}");
            None
        }
    }
}

/// As [`choose_output`], taking only outputs in `only` when it is set
/// (none for [`HdrEncoding::Sdr`]): the first of the backend's candidates
/// in that encoding the surface offers.
pub(crate) fn choose_output_as(
    backend: wgpu::Backend,
    formats: &[wgpu::SurfaceFormatCapabilities],
    only: Option<HdrEncoding>,
) -> Option<OutputChoice> {
    let allowed = |choice: &OutputChoice| only.is_none_or(|only| only == choice.encoding);
    candidates(backend).iter().copied().filter(allowed).find(|choice| {
        let flag = choice.color_space.to_color_spaces();
        formats
            .iter()
            .any(|f| f.format == choice.format && flag.is_some_and(|flag| f.color_spaces.contains(flag)))
    })
}

/// The HDR10 metadata output in `choice` takes with `settings` on a display
/// reporting `display`: for an encoding with absolute brightness (PQ, and
/// scRGB where 1.0 is 80 nits); `None` for Apple's relative scRGB and
/// browsers' extended sRGB. PQ relative to the system's SDR white (macOS)
/// writes paper white at [`APPLE_PQ_SDR_WHITE_NITS`], so its metadata is
/// in those nits too.
pub(crate) fn output_metadata(
    choice: &OutputChoice,
    settings: &HdrOutput,
    display: DisplayReport,
) -> Option<HdrMetadata> {
    let absolute = matches!(choice.encoding, HdrEncoding::Pq) || !choice.relative;
    if !absolute {
        return None;
    }
    let (paper, peak, _) = brightness(settings, choice.relative, display);
    let mut metadata = HdrMetadata::for_output(settings, peak);
    if choice.relative {
        let k = APPLE_PQ_SDR_WHITE_NITS / paper;
        metadata.min_mastering_nits *= k;
        metadata.max_mastering_nits *= k;
        metadata.max_content_light_nits *= k;
        metadata.max_frame_average_nits *= k;
    }
    Some(metadata)
}

/// What wgpu says of the display, as the brightness math takes it.
pub(crate) fn display_report(info: &wgpu::DisplayHdrInfo) -> DisplayReport {
    DisplayReport {
        peak_nits: info.luminance.and_then(|l| l.max_nits),
        headroom: info.tone_map_headroom(),
    }
}

/// The output pass's settings, as `hdr_output.wgsl` reads them.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct OutputUniform {
    /// x: the encoding ([`HdrEncoding`] as a number); y: 1 when the
    /// overlay (the inspector) is laid over the frame.
    pub mode: [u32; 4],
    /// x: what 1.0 becomes before scRGB or extended sRGB encoding; y: paper
    /// white in nits (PQ).
    pub params: [f32; 4],
}

impl OutputUniform {
    /// SDR output: clamped to white, into an sRGB view.
    pub const SDR: Self = Self {
        mode: [HdrEncoding::Sdr as u32, 0, 0, 0],
        params: [1.0, 0.0, 0.0, 0.0],
    };

    /// `choice`'s encoding with paper white at `paper` nits.
    pub fn new(choice: &OutputChoice, paper: f32) -> Self {
        let scale = if choice.relative { 1.0 } else { paper / SCRGB_NITS };
        let pq_paper = if choice.relative {
            APPLE_PQ_SDR_WHITE_NITS
        } else {
            paper
        };
        Self {
            mode: [choice.encoding as u32, 0, 0, 0],
            params: [scale, pq_paper, 0.0, 0.0],
        }
    }

    /// With the overlay laid over the frame, or not.
    #[must_use]
    pub fn with_overlay(mut self, on: bool) -> Self {
        self.mode[1] = u32::from(on);
        self
    }
}

/// The window's HDR state: the settings, what the surface offered, and
/// (when the window opened with HDR on) the frame image and its pass.
#[doc(hidden)]
pub struct Hdr {
    pub settings: HdrOutput,
    /// The HDR output the surface offered when the window opened.
    pub choice: Option<OutputChoice>,
    /// The original format of the SDR surface.
    pub sdr_format: wgpu::TextureFormat,
    /// Whether the surface allows alternate views of its SDR format.
    pub sdr_views_allowed: bool,
    /// Allocated while drawing in HDR.
    pub pass: Option<HdrPass>,
    /// What the display reported last, and frames until it is asked again.
    pub display: DisplayReport,
    pub frames_to_query: u32,
    /// The HDR10 metadata the display was given last (`hdr_metadata.rs`),
    /// and whether the surface was configured since (wgpu may make a new
    /// swap chain then, which starts without).
    pub sent: Option<HdrMetadata>,
    pub resend: bool,
}

/// The display is asked again every this many frames (it moves between
/// screens, its brightness changes) and whenever the window is resized.
pub(crate) const QUERY_EVERY: u32 = 120;

impl Hdr {
    /// A window drawn the plain way: SDR, with what HDR would have taken.
    pub fn plain(
        settings: HdrOutput,
        choice: Option<OutputChoice>,
        sdr_format: wgpu::TextureFormat,
        sdr_views_allowed: bool,
    ) -> Self {
        Self {
            settings,
            choice,
            sdr_format,
            sdr_views_allowed,
            pass: None,
            display: DisplayReport::default(),
            frames_to_query: 0,
            sent: None,
            resend: false,
        }
    }

    /// The overlay's format: the window's SDR format as an sRGB view
    /// draws it, the format the inspector draws in without HDR output.
    #[cfg_attr(not(feature = "inspector"), allow(dead_code))]
    pub fn overlay_format(&self) -> wgpu::TextureFormat {
        if super::srgb_output::needed(self.sdr_format, self.sdr_views_allowed) {
            super::srgb_output::FRAME_FORMAT
        } else {
            self.sdr_format.add_srgb_suffix()
        }
    }

    /// The HDR10 metadata the display should have now: while HDR is active,
    /// as [`output_metadata`] has it; `None` otherwise.
    pub fn metadata(&self) -> Option<HdrMetadata> {
        let choice = self.choice.filter(|_| self.active())?;
        output_metadata(&choice, &self.settings, self.display)
    }

    /// Frames go out in HDR now.
    pub fn active(&self) -> bool {
        self.pass.is_some() && self.settings.enabled && self.choice.is_some()
    }

    /// The 3D frame's headroom over SDR white while HDR is active; `None`
    /// tone maps for SDR (exactly as without HDR).
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub fn tonemap_headroom(&self) -> Option<f32> {
        self.active().then(|| self.brightness().2)
    }

    /// Paper white, peak and headroom as used.
    pub fn brightness(&self) -> (f32, f32, f32) {
        brightness(&self.settings, self.choice.is_some_and(|c| c.relative), self.display)
    }

    /// The surface's format, color space and view format for the output
    /// as the settings are now.
    pub fn surface_target(&self) -> (wgpu::TextureFormat, wgpu::SurfaceColorSpace, wgpu::TextureFormat) {
        match self.choice.filter(|_| self.active()) {
            Some(c) => (c.format, c.color_space, c.format),
            None => (
                self.sdr_format,
                wgpu::SurfaceColorSpace::Auto,
                if self.sdr_views_allowed {
                    self.sdr_format.add_srgb_suffix()
                } else {
                    self.sdr_format
                },
            ),
        }
    }

    /// The pass and settings used to present an HDR frame.
    pub fn presentation(&mut self, overlaid: bool) -> Option<(&mut HdrPass, wgpu::TextureFormat, OutputUniform)> {
        let pass = self.pass.as_mut()?;
        let choice = self.choice?;
        let paper = brightness(&self.settings, choice.relative, self.display).0;
        let uniform = OutputUniform::new(&choice, paper).with_overlay(overlaid);
        Some((pass, choice.format, uniform))
    }

    /// What the game reads back (`Graphics::hdr_status`).
    pub fn status(&self) -> HdrStatus {
        let available = self.choice.is_some();
        let reason = if self.choice.is_none() {
            Some(HdrOffReason::Unsupported)
        } else if !self.settings.enabled {
            Some(HdrOffReason::Off)
        } else if self.pass.is_none() {
            // Only between the settings and the renderer taking them.
            Some(HdrOffReason::NotRequested)
        } else {
            None
        };
        let (paper, peak, headroom) = self.brightness();
        let mut status = match reason {
            Some(reason) => HdrStatus::sdr(available, reason),
            None => HdrStatus {
                available,
                active: true,
                encoding: self.choice.map_or(HdrEncoding::Sdr, |c| c.encoding),
                paper_white_nits: paper,
                peak_nits: peak,
                headroom,
                display_peak_nits: None,
                display_headroom: None,
                reason: None,
                metadata: self.sent,
            },
        };
        status.display_peak_nits = self.display.peak_nits;
        status.display_headroom = self.display.headroom;
        status
    }
}

/// The frame image HDR output draws into, and the pass that encodes it.
#[doc(hidden)]
pub struct HdrPass {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    shader: crate::render::shader_code::ShaderCode,
    /// One pipeline per target format (the window's, a screenshot's).
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The window's settings, and SDR for screenshots.
    uniform: wgpu::Buffer,
    sdr_uniform: wgpu::Buffer,
    /// What `uniform` holds.
    written: Option<OutputUniform>,
    /// Bound as the overlay where there is none: one transparent pixel.
    no_overlay: wgpu::TextureView,
    /// The frame image and the bind groups reading it (window, screenshot).
    frame: Option<FrameImage>,
}

struct FrameImage {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The inspector's image, made the first time it draws.
    overlay: Option<(wgpu::Texture, wgpu::TextureView)>,
    window: wgpu::BindGroup,
    sdr: wgpu::BindGroup,
}

/// The frame image's format: linear, above 1 for highlights.
pub(crate) const FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Screenshots of an HDR frame are read back in SDR, in this format.
pub(crate) const SCREENSHOT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

impl HdrPass {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hdr output layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hdr output pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = crate::render::shader_code::ShaderCode::new(
            device,
            Some("hdr_output.wgsl"),
            include_str!("hdr_output.wgsl"),
        );
        let buffer = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<OutputUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniform = buffer("hdr output settings");
        let sdr_uniform = buffer("hdr output settings (sdr)");
        queue.write_buffer(&sdr_uniform, 0, bytemuck::bytes_of(&OutputUniform::SDR));
        let no_overlay = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("hdr output: no overlay"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            layout,
            pipeline_layout,
            shader,
            pipelines: Vec::new(),
            uniform,
            sdr_uniform,
            written: None,
            no_overlay,
            frame: None,
        }
    }

    /// The pipeline drawing into `format`, made on first use.
    pub fn prepare_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.pipelines.iter().any(|(f, _)| *f == format) {
            return;
        }
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hdr output"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_full"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_output"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push((format, pipeline));
    }

    /// Writes the window's output settings when they changed.
    pub fn write(&mut self, queue: &wgpu::Queue, uniform: OutputUniform) {
        if self.written != Some(uniform) {
            queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
            self.written = Some(uniform);
        }
    }

    /// A view of the frame image at `size`, made again when the size changed.
    pub fn frame_view(&mut self, device: &wgpu::Device, (width, height): (u32, u32)) -> wgpu::TextureView {
        if let Some(f) = &self.frame
            && f.texture.width() == width
            && f.texture.height() == height
        {
            return f.view.clone();
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FRAME_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let window = self.group(device, &view, &self.uniform, &self.no_overlay);
        let sdr = self.group(device, &view, &self.sdr_uniform, &self.no_overlay);
        self.frame = Some(FrameImage {
            texture,
            view: view.clone(),
            overlay: None,
            window,
            sdr,
        });
        view
    }

    /// A bind group reading `frame` with the settings in `buffer` and
    /// `overlay` laid over it.
    fn group(
        &self,
        device: &wgpu::Device,
        frame: &wgpu::TextureView,
        buffer: &wgpu::Buffer,
        overlay: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hdr output"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(frame),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(overlay),
                },
            ],
        })
    }

    /// The overlay image (in `format`, the frame image's size) the
    /// inspector draws into, made the first time; `None` before the frame
    /// image exists. The window's output pass lays it over the frame while
    /// its settings say so ([`OutputUniform::with_overlay`]); screenshots
    /// never show it.
    #[cfg_attr(not(feature = "inspector"), allow(dead_code))]
    pub fn overlay_view(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> Option<wgpu::TextureView> {
        let frame = self.frame.as_ref()?;
        if let Some((texture, view)) = &frame.overlay
            && texture.format() == format
        {
            return Some(view.clone());
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr overlay"),
            size: frame.texture.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let window = self.group(device, &frame.view, &self.uniform, &view);
        let frame = self.frame.as_mut()?;
        frame.window = window;
        frame.overlay = Some((texture, view.clone()));
        Some(view)
    }

    /// The overlay image, once made (the memory report).
    pub fn overlay_texture(&self) -> Option<&wgpu::Texture> {
        self.frame.as_ref()?.overlay.as_ref().map(|(t, _)| t)
    }

    /// Records the pass drawing the frame image into `target` (of `format`,
    /// whose pipeline was prepared): in the window's encoding, or in SDR
    /// (`sdr`, for screenshots).
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        sdr: bool,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let (Some(frame), Some((_, pipeline))) = (&self.frame, self.pipelines.iter().find(|(f, _)| *f == format))
        else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("hdr output"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, if sdr { &frame.sdr } else { &frame.window }, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The frame image, for the memory report and the GPU tests.
    pub fn frame_texture(&self) -> Option<&wgpu::Texture> {
        self.frame.as_ref().map(|f| &f.texture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::SurfaceColorSpaces as S;
    use wgpu::TextureFormat as F;

    fn caps(list: &[(F, S)]) -> Vec<wgpu::SurfaceFormatCapabilities> {
        list.iter()
            .map(|&(format, color_spaces)| wgpu::SurfaceFormatCapabilities { format, color_spaces })
            .collect()
    }

    /// What wgpu-hal 30's Metal backend reports (`metal/adapter.rs`).
    fn metal() -> Vec<wgpu::SurfaceFormatCapabilities> {
        let base = S::SRGB | S::DISPLAY_P3;
        let pq = S::BT2100_PQ | S::BT2100_HLG;
        caps(&[
            (F::Bgra8Unorm, base),
            (F::Bgra8UnormSrgb, base),
            (
                F::Rgba16Float,
                base | S::EXTENDED_SRGB_LINEAR | S::EXTENDED_SRGB | S::EXTENDED_DISPLAY_P3 | pq,
            ),
            (F::Rgb10a2Unorm, base | pq),
        ])
    }

    /// What wgpu-hal 30's DX12 backend reports (`dx12/adapter.rs`).
    fn dx12() -> Vec<wgpu::SurfaceFormatCapabilities> {
        caps(&[
            (F::Bgra8UnormSrgb, S::SRGB),
            (F::Bgra8Unorm, S::SRGB),
            (F::Rgba8UnormSrgb, S::SRGB),
            (F::Rgba8Unorm, S::SRGB),
            (F::Rgb10a2Unorm, S::SRGB | S::BT2100_PQ),
            (F::Rgba16Float, S::EXTENDED_SRGB_LINEAR),
        ])
    }

    #[test]
    fn macos_takes_extended_dynamic_range_in_scrgb() {
        let choice = choose_output(wgpu::Backend::Metal, &metal()).expect("Metal offers EDR");
        assert_eq!(
            (choice.format, choice.color_space, choice.encoding, choice.relative),
            (
                F::Rgba16Float,
                wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
                HdrEncoding::ScRgb,
                true
            )
        );
    }

    #[test]
    fn windows_takes_scrgb_then_hdr10() {
        let choice = choose_output(wgpu::Backend::Dx12, &dx12()).expect("DXGI offers scRGB");
        assert_eq!(
            (choice.format, choice.encoding, choice.relative),
            (F::Rgba16Float, HdrEncoding::ScRgb, false)
        );
        let no_float = caps(&[(F::Bgra8UnormSrgb, S::SRGB), (F::Rgb10a2Unorm, S::SRGB | S::BT2100_PQ)]);
        let choice = choose_output(wgpu::Backend::Dx12, &no_float).expect("HDR10 next");
        assert_eq!(
            (choice.format, choice.color_space, choice.encoding),
            (F::Rgb10a2Unorm, wgpu::SurfaceColorSpace::Bt2100Pq, HdrEncoding::Pq)
        );
    }

    #[test]
    fn vulkan_takes_what_the_driver_exposes() {
        let sdr_only = caps(&[(F::Bgra8UnormSrgb, S::SRGB), (F::Bgra8Unorm, S::SRGB)]);
        assert_eq!(
            choose_output(wgpu::Backend::Vulkan, &sdr_only),
            None,
            "no HDR color space"
        );
        let hdr10 = caps(&[(F::Bgra8UnormSrgb, S::SRGB), (F::Rgb10a2Unorm, S::SRGB | S::BT2100_PQ)]);
        assert_eq!(
            choose_output(wgpu::Backend::Vulkan, &hdr10).map(|c| c.encoding),
            Some(HdrEncoding::Pq)
        );
        let both = caps(&[
            (F::Rgb10a2Unorm, S::BT2100_PQ),
            (F::Rgba16Float, S::EXTENDED_SRGB_LINEAR),
        ]);
        assert_eq!(
            choose_output(wgpu::Backend::Vulkan, &both).map(|c| c.encoding),
            Some(HdrEncoding::ScRgb),
            "scRGB before PQ"
        );
    }

    #[test]
    fn the_web_takes_the_extended_srgb_canvas_and_webgl2_nothing() {
        let webgpu = caps(&[
            (F::Bgra8Unorm, S::SRGB | S::DISPLAY_P3),
            (
                F::Rgba16Float,
                S::SRGB | S::DISPLAY_P3 | S::EXTENDED_SRGB | S::EXTENDED_DISPLAY_P3,
            ),
        ]);
        let choice = choose_output(wgpu::Backend::BrowserWebGpu, &webgpu).expect("an HDR canvas");
        assert_eq!(
            (choice.format, choice.color_space, choice.encoding, choice.relative),
            (
                F::Rgba16Float,
                wgpu::SurfaceColorSpace::ExtendedSrgb,
                HdrEncoding::ExtendedSrgb,
                true
            )
        );
        let canvas_without_hdr = caps(&[(F::Rgba16Float, S::SRGB | S::DISPLAY_P3)]);
        assert_eq!(choose_output(wgpu::Backend::BrowserWebGpu, &canvas_without_hdr), None);
        let gl = caps(&[(F::Rgba8UnormSrgb, S::SRGB), (F::Rgba16Float, S::SRGB)]);
        assert_eq!(choose_output(wgpu::Backend::Gl, &gl), None, "OpenGL reports sRGB only");
    }

    #[test]
    fn a_pinned_encoding_takes_its_own_pair_or_none() {
        use wgpu::SurfaceColorSpace as Cs;
        let pick = |backend, formats: &[wgpu::SurfaceFormatCapabilities], only| {
            choose_output_as(backend, formats, Some(only)).map(|c| (c.format, c.color_space, c.encoding))
        };
        assert_eq!(
            pick(wgpu::Backend::Dx12, &dx12(), HdrEncoding::Pq),
            Some((F::Rgb10a2Unorm, Cs::Bt2100Pq, HdrEncoding::Pq)),
            "HDR10 on Windows, for its metadata check"
        );
        assert_eq!(
            pick(wgpu::Backend::Metal, &metal(), HdrEncoding::Pq),
            Some((F::Rgb10a2Unorm, Cs::Bt2100Pq, HdrEncoding::Pq)),
            "PQ with EDR metadata on macOS"
        );
        assert_eq!(
            pick(wgpu::Backend::Metal, &metal(), HdrEncoding::ExtendedSrgb),
            Some((F::Rgba16Float, Cs::ExtendedSrgb, HdrEncoding::ExtendedSrgb))
        );
        let vulkan_float_pq = caps(&[(F::Rgba16Float, S::BT2100_PQ | S::EXTENDED_SRGB_LINEAR)]);
        assert_eq!(
            pick(wgpu::Backend::Vulkan, &vulkan_float_pq, HdrEncoding::Pq),
            Some((F::Rgba16Float, Cs::Bt2100Pq, HdrEncoding::Pq)),
            "float PQ where the driver has no 10-bit pair"
        );
        assert_eq!(
            pick(wgpu::Backend::Dx12, &dx12(), HdrEncoding::ExtendedSrgb),
            None,
            "DXGI has no extended sRGB: the window stays SDR"
        );
        for backend in [wgpu::Backend::Metal, wgpu::Backend::Dx12, wgpu::Backend::Vulkan] {
            assert_eq!(
                choose_output_as(backend, &metal(), Some(HdrEncoding::Sdr)),
                None,
                "sdr is the fallback"
            );
        }
        assert_eq!(
            choose_output_as(wgpu::Backend::Dx12, &dx12(), None),
            choose_output(wgpu::Backend::Dx12, &dx12()),
            "unpinned is the renderer's own choice"
        );
    }

    #[test]
    fn the_encoding_variable_names_the_encodings_and_rejects_the_rest() {
        assert_eq!(parse_encoding("pq"), Ok(HdrEncoding::Pq));
        assert_eq!(parse_encoding(" HDR10 "), Ok(HdrEncoding::Pq));
        assert_eq!(parse_encoding("scRGB"), Ok(HdrEncoding::ScRgb));
        assert_eq!(parse_encoding("extended_srgb"), Ok(HdrEncoding::ExtendedSrgb));
        assert_eq!(parse_encoding("sdr"), Ok(HdrEncoding::Sdr));
        let error = parse_encoding("hlg").unwrap_err();
        assert!(error.contains("PONKO_HDR_ENCODING") && error.contains("pq"), "{error}");
    }

    /// The macOS path on a real `CAMetalLayer` with no window or display:
    /// each HDR output the renderer takes there (and the pinned ones)
    /// turns on the layer's extended dynamic range in its pixel format,
    /// and the SDR fallback turns it off again, as a live switch does.
    #[cfg(all(target_os = "macos", feature = "3d"))]
    #[test]
    fn a_metal_layer_takes_edr_for_each_hdr_output_and_drops_it_for_sdr() {
        use objc2_metal::MTLPixelFormat;
        use objc2_quartz_core::CAMetalLayer;
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::METAL;
        crate::render::render_test_support::take_gpu_place();
        let instance = wgpu::Instance::new(descriptor);
        let layer = CAMetalLayer::new();
        // SAFETY: the layer outlives the surface (dropped at the end).
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                std::ptr::from_ref::<CAMetalLayer>(&layer).cast_mut().cast(),
            ))
        }
        .expect("a surface on a CAMetalLayer");
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        })) else {
            crate::render::render_test_support::no_gpu(format_args!("no Metal adapter for a CAMetalLayer"));
            return;
        };
        let (device, _queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
        let offered = surface.get_capabilities(&adapter).format_capabilities;
        let mut config = surface
            .get_default_config(&adapter, 16, 16)
            .expect("the layer takes a configuration");
        let sdr = config.clone();
        let mut configure = |format, color_space| {
            config.format = format;
            config.color_space = color_space;
            surface.configure(&device, &config);
            (layer.wantsExtendedDynamicRangeContent(), layer.pixelFormat())
        };
        let automatic = choose_output(wgpu::Backend::Metal, &offered).expect("Metal offers EDR");
        assert_eq!(automatic.encoding, HdrEncoding::ScRgb);
        let pinned = [HdrEncoding::ScRgb, HdrEncoding::ExtendedSrgb, HdrEncoding::Pq]
            .map(|only| choose_output_as(wgpu::Backend::Metal, &offered, Some(only)).expect("offered on Metal"));
        for choice in pinned {
            let want = if choice.format == F::Rgb10a2Unorm {
                MTLPixelFormat::RGB10A2Unorm
            } else {
                MTLPixelFormat::RGBA16Float
            };
            assert_eq!(
                configure(choice.format, choice.color_space),
                (true, want),
                "{:?} draws in EDR",
                choice.encoding
            );
            assert!(
                !configure(sdr.format, sdr.color_space).0,
                "back to SDR after {:?}",
                choice.encoding
            );
        }
        assert_eq!(
            choose_output_as(wgpu::Backend::Metal, &offered, Some(HdrEncoding::Sdr)),
            None
        );
        drop(surface);
        drop(layer);
    }

    #[test]
    fn pq_on_macos_puts_paper_white_at_the_systems_sdr_white() {
        let pq = choose_output_as(wgpu::Backend::Metal, &metal(), Some(HdrEncoding::Pq)).unwrap();
        assert!(pq.relative, "macOS composites PQ against its own SDR white");
        assert_eq!(
            OutputUniform::new(&pq, 200.0).params[1],
            APPLE_PQ_SDR_WHITE_NITS,
            "whatever paper white the game asks for"
        );
        let windows = choose_output_as(wgpu::Backend::Dx12, &dx12(), Some(HdrEncoding::Pq)).unwrap();
        assert_eq!(
            OutputUniform::new(&windows, 200.0).params[1],
            200.0,
            "absolute elsewhere"
        );

        // Its peak and metadata follow the headroom over SDR white, in the
        // nits the layer is written in: 4x headroom is 400 nits there.
        let display = DisplayReport {
            peak_nits: None,
            headroom: Some(4.0),
        };
        let m = output_metadata(&pq, &HdrOutput::on(), display).expect("PQ takes metadata");
        assert_eq!(
            (m.max_mastering_nits, m.max_content_light_nits, m.max_frame_average_nits),
            (400.0, 400.0, 100.0)
        );
        let display = DisplayReport {
            peak_nits: Some(800.0),
            headroom: None,
        };
        let m = output_metadata(&windows, &HdrOutput::on(), display).unwrap();
        assert_eq!(
            (m.max_mastering_nits, m.max_frame_average_nits),
            (800.0, 200.0),
            "Windows: the panel's nits and paper white"
        );
        let scrgb = choose_output(wgpu::Backend::Metal, &metal()).unwrap();
        assert_eq!(output_metadata(&scrgb, &HdrOutput::on(), display), None);
    }

    #[test]
    fn an_absolute_scrgb_output_scales_paper_white_from_80_nits() {
        let windows = choose_output(wgpu::Backend::Dx12, &dx12()).unwrap();
        assert_eq!(OutputUniform::new(&windows, 200.0).params[0], 2.5);
        let mac = choose_output(wgpu::Backend::Metal, &metal()).unwrap();
        assert_eq!(
            OutputUniform::new(&mac, 200.0).params[0],
            1.0,
            "macOS sets SDR white itself"
        );
    }

    #[test]
    fn hdr_status_says_why_it_is_off() {
        let windows = choose_output(wgpu::Backend::Dx12, &dx12());
        let plain = Hdr::plain(HdrOutput::on(), windows, F::Bgra8UnormSrgb, true);
        let status = plain.status();
        assert!(status.available && !status.active);
        assert_eq!(status.reason, Some(HdrOffReason::NotRequested));
        assert_eq!(plain.tonemap_headroom(), None, "SDR tone mapping");
        let mut off = HdrOutput::on();
        off.enabled = false;
        assert_eq!(
            Hdr::plain(off, windows, F::Bgra8UnormSrgb, true).status().reason,
            Some(HdrOffReason::Off),
            "off is off, whether or not the window ever was in HDR"
        );
        let none = Hdr::plain(HdrOutput::on(), None, F::Bgra8UnormSrgb, true);
        assert_eq!(none.status().reason, Some(HdrOffReason::Unsupported));
        assert_eq!(
            none.surface_target(),
            (F::Bgra8UnormSrgb, wgpu::SurfaceColorSpace::Auto, F::Bgra8UnormSrgb)
        );
    }
}
