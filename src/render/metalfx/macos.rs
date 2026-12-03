//! MetalFX through the Metal objects behind wgpu's (see the parent module).
//!
//! The framework is loaded when first asked for (`dlopen`), so the engine
//! doesn't link it and runs on systems without it; its classes are then
//! reached by name and spoken to with plain Objective-C messages
//! (`msg_send!`), each one a method of the macOS 13 SDK's MetalFX headers
//! (`MTLFXSpatialScaler.h`, `MTLFXTemporalScaler.h`) unless noted.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use objc2_06::msg_send;
use objc2_06::rc::Retained;
use objc2_06::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};

use super::{FrameInput, MotionUniform, TemporalInput};
use crate::render::memory::{MemoryClass, MemoryTally};

type Metal = wgpu::hal::api::Metal;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
}

/// `RTLD_LAZY | RTLD_LOCAL` on Apple's platforms.
const RTLD_LAZY_LOCAL: c_int = 0x1 | 0x4;

/// The motion texture's format: two half floats per pixel.
const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// The depth texture's format, written by the motion pass.
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Whether the MetalFX framework is loaded (it is, from macOS 13 on).
fn framework_loaded() -> bool {
    static LOADED: OnceLock<bool> = OnceLock::new();
    *LOADED.get_or_init(|| {
        // SAFETY: a constant, NUL-terminated path; the handle stays open for
        // the process's life (it is never closed), so its classes stay valid.
        let handle = unsafe {
            dlopen(
                c"/System/Library/Frameworks/MetalFX.framework/MetalFX".as_ptr(),
                RTLD_LAZY_LOCAL,
            )
        };
        !handle.is_null()
    })
}

/// The MetalFX class `name`, once the framework is loaded.
fn class(name: &CStr) -> Option<&'static AnyClass> {
    if framework_loaded() { AnyClass::get(name) } else { None }
}

/// Runs `f` with the Metal device behind `device`, on the Metal backend.
fn with_device<R>(device: &wgpu::Device, f: impl FnOnce(&ProtocolObject<dyn MTLDevice>) -> R) -> Option<R> {
    // SAFETY: the device is only read (MetalFX queries and object
    // creation); the guard is dropped before wgpu is used again.
    unsafe {
        let hal = device.as_hal::<Metal>()?;
        Some(f(hal.raw_device()))
    }
}

/// Why the spatial scaler can't run on `device` (`Err`), or `Ok`.
pub(crate) fn spatial_support(device: &wgpu::Device) -> Result<(), &'static str> {
    let Some(descriptor) = class(c"MTLFXSpatialScalerDescriptor") else {
        return Err("MetalFX is not available: it needs macOS 13 or later");
    };
    // SAFETY: `+supportsDevice:` takes a Metal device and returns a BOOL.
    match with_device(device, |raw| unsafe { msg_send![descriptor, supportsDevice: raw] }) {
        None => Err("the GPU is not driven through Metal"),
        Some(false) => Err("MetalFX's spatial scaler doesn't support this GPU"),
        Some(true) => Ok(()),
    }
}

/// Why the temporal scaler can't run on `device` (`Err`), or the smallest
/// and largest input-to-output scales it supports.
pub(crate) fn temporal_support(device: &wgpu::Device) -> Result<(f32, f32), &'static str> {
    let Some(descriptor) = class(c"MTLFXTemporalScalerDescriptor") else {
        return Err("MetalFX is not available: it needs macOS 13 or later");
    };
    // SAFETY: `+supportsDevice:` returns a BOOL; the two scale queries
    // (macOS 14) return floats, and are sent only when the class answers
    // them.
    let answer = with_device(device, |raw| unsafe {
        let supported: bool = msg_send![descriptor, supportsDevice: raw];
        // Class methods: the metaclass answers for them.
        let ranged = descriptor
            .metaclass()
            .responds_to(objc2_06::sel!(supportedInputContentMinScaleForDevice:));
        let range: (f32, f32) = if ranged {
            (
                msg_send![descriptor, supportedInputContentMinScaleForDevice: raw],
                msg_send![descriptor, supportedInputContentMaxScaleForDevice: raw],
            )
        } else {
            // macOS 13 states no range: MetalFX's documented 1x to 2x.
            (1.0, 2.0)
        };
        (supported, range)
    });
    match answer {
        None => Err("the GPU is not driven through Metal"),
        Some((false, _)) => Err("MetalFX's temporal scaler doesn't support this GPU"),
        Some((true, range)) => Ok(range),
    }
}

/// A MetalFX object, shared by reference with the renderer's recording
/// threads.
struct Fx(Retained<AnyObject>);

// SAFETY: Metal and MetalFX objects may be referenced from any thread; the
// renderer configures and encodes a scaler from one thread at a time (its
// `prepare` takes `&mut`, and `record` runs once per frame, after the
// parallel recording has finished, on the thread that submits the frame).
unsafe impl Send for Fx {}
// SAFETY: as above: shared references only read the handle; every message
// to the scaler is sent from the one thread recording the frame.
unsafe impl Sync for Fx {}

/// What a scaler was made for: input size, output size, output format and
/// whether it is the temporal one.
/// (input size, output size, output format, temporal, with a reactive mask)
type Key = ((u32, u32), (u32, u32), wgpu::TextureFormat, bool, bool);

/// The temporal scaler's own images and per-frame state.
struct Temporal {
    /// Where the motion pass writes, at the render size.
    motion: wgpu::Texture,
    depth: wgpu::Texture,
    motion_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    /// The motion pass's group: the frame's depth and velocity, the uniform.
    group: wgpu::BindGroup,
    /// The frame's depth and velocity the group reads (remade with them).
    sources: (wgpu::TextureView, wgpu::TextureView),
    /// This frame's jitter (render pixels) and whether to drop the history.
    jitter: [f32; 2],
    reset: bool,
    /// This frame's reactive mask, where the scaler was made to read one.
    reactive: Option<wgpu::Texture>,
}

/// One scaler, made for one [`Key`].
struct Scaler {
    fx: Fx,
    key: Key,
    /// What the scaler writes: the window's size, in the output's format.
    output: wgpu::Texture,
    /// The copy pass's group, reading `output`.
    group: wgpu::BindGroup,
    /// The frame's input texture (the post chain's tone mapped frame).
    input: wgpu::Texture,
    temporal: Option<Temporal>,
    /// Whether the (temporal) scaler was made to read a reactive mask.
    reads_reactive: bool,
}

/// The copy pass, made for one output format.
struct Copy {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// The motion pass, made when the temporal scaler is first on.
struct MotionPass {
    /// Whether it reads a multisampled depth (the scene's sample count).
    multisampled: bool,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
}

/// The platform upscaler's state, kept by the 3D renderer: the scaler for
/// the current sizes, made when first on and again when a size changes.
#[derive(Default)]
pub(crate) struct PlatformUpscale {
    scaler: Option<Scaler>,
    copy: Option<Copy>,
    motion: Option<MotionPass>,
    /// Scalers replaced in the last frames: the command buffers recorded
    /// with them may still be on the GPU (wgpu's Metal backend doesn't
    /// always retain what a command buffer references), so they are kept a
    /// few frames more. (frames left, scaler)
    retired: Vec<(u8, Scaler)>,
    /// Why the last attempt failed, logged once.
    failed: Option<&'static str>,
}

impl PlatformUpscale {
    /// Makes (or keeps) the scaler for this frame's `frame`, or drops it
    /// when `frame` is `None`. Returns whether it scales this frame; when it
    /// can't (an unsupported GPU or format), the frame is stretched instead
    /// and the reason is logged once.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: Option<FrameInput<'_>>,
    ) -> bool {
        self.retired.retain_mut(|(left, _)| {
            *left = left.saturating_sub(1);
            *left > 0
        });
        let Some(frame) = frame else {
            self.retire();
            return false;
        };
        let input_size = (frame.input.width(), frame.input.height());
        let reactive = frame.temporal.as_ref().is_some_and(|t| t.reactive.is_some());
        let key = (
            input_size,
            frame.window,
            frame.output_format,
            frame.temporal.is_some(),
            reactive,
        );
        let kept = self
            .scaler
            .as_ref()
            .is_some_and(|s| s.key == key && s.input == *frame.input);
        if !kept {
            self.retire();
            match self.make(device, &frame, key) {
                Ok(scaler) => {
                    self.scaler = Some(scaler);
                    self.failed = None;
                }
                Err(reason) => {
                    if self.failed != Some(reason) {
                        eprintln!("ponko: MetalFX upscaling is off, the frame is stretched instead: {reason}");
                        self.failed = Some(reason);
                    }
                    return false;
                }
            }
        }
        if let Some(t) = &frame.temporal {
            self.prepare_temporal(device, queue, t, input_size, !kept);
        }
        true
    }

    /// Moves the current scaler to the retired ones.
    fn retire(&mut self) {
        if let Some(old) = self.scaler.take() {
            self.retired.push((3, old));
        }
    }

    /// The temporal scaler's frame: the motion pass's uniform and group
    /// (again when the frame's depth or velocity image changed), the
    /// jitter, and a history reset when asked or the scaler is new.
    fn prepare_temporal(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: &TemporalInput<'_>,
        size: (u32, u32),
        made: bool,
    ) {
        let motion = motion_pass(&mut self.motion, device, t.depth);
        queue.write_buffer(&motion.uniform, 0, bytemuck::bytes_of(&MotionUniform::of(t, size)));
        let Some(temporal) = self.scaler.as_mut().and_then(|s| s.temporal.as_mut()) else {
            return;
        };
        if made || temporal.sources.0 != *t.depth || temporal.sources.1 != *t.velocity {
            temporal.group = motion.group(device, t.depth, t.velocity);
            temporal.sources = (t.depth.clone(), t.velocity.clone());
        }
        temporal.jitter = t.jitter;
        temporal.reset = t.reset || made;
        let reads_mask = self.scaler.as_ref().is_some_and(|s| s.reads_reactive);
        if let Some(temporal) = self.scaler.as_mut().and_then(|s| s.temporal.as_mut()) {
            temporal.reactive = t.reactive.filter(|_| reads_mask).cloned();
        }
    }

    fn make(&mut self, device: &wgpu::Device, frame: &FrameInput<'_>, key: Key) -> Result<Scaler, &'static str> {
        let ((in_w, in_h), (out_w, out_h), format, temporal, reactive) = key;
        if temporal {
            let (low, high) = temporal_support(device)?;
            let scale = out_w as f32 / in_w.max(1) as f32;
            if !(low - 1e-3..=high + 1e-3).contains(&scale) {
                return Err("the render scale is outside the temporal scaler's supported range");
            }
        } else {
            spatial_support(device)?;
        }
        // The input's Metal format and usage, read from its texture.
        // SAFETY: only reads two properties of the texture wgpu made; the
        // guard is dropped right after.
        let (pixel_format, input_usage) = unsafe {
            let hal = frame.input.as_hal::<Metal>().ok_or("the frame isn't a Metal texture")?;
            (hal.raw_handle().pixelFormat(), hal.raw_handle().usage())
        };
        let (fx, reads_reactive) = if temporal {
            make_temporal(device, pixel_format, (in_w, in_h), (out_w, out_h), reactive)?
        } else {
            let mode = color_processing_mode(format).ok_or("the frame's output format has no MetalFX color mode")?;
            (
                make_spatial(device, pixel_format, (in_w, in_h), (out_w, out_h), mode)?,
                false,
            )
        };
        // SAFETY: two readonly MTLTextureUsage (NSUInteger) properties both
        // scalers have (MTLFXSpatialScalerBase, MTLFXTemporalScalerBase).
        let (color_usage, output_usage): (MTLTextureUsage, MTLTextureUsage) = unsafe {
            (
                msg_send![&*fx.0, colorTextureUsage],
                msg_send![&*fx.0, outputTextureUsage],
            )
        };
        if !input_usage.contains(color_usage) {
            return Err("the frame's texture lacks a usage MetalFX needs");
        }
        let output = make_output(device, (out_w, out_h), format, pixel_format, output_usage)
            .ok_or("couldn't make the scaler's output texture")?;
        let copy = self.copy_for(device, format);
        let view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("metalfx copy"),
            layout: &copy.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let temporal = match (temporal, &frame.temporal) {
            (true, Some(t)) => Some(self.temporal_images(device, &fx, (in_w, in_h), t)?),
            _ => None,
        };
        Ok(Scaler {
            fx,
            key,
            output,
            group,
            input: frame.input.clone(),
            temporal,
            reads_reactive,
        })
    }

    /// The temporal scaler's motion and depth images at the render size,
    /// with the usages it asks for.
    fn temporal_images(
        &mut self,
        device: &wgpu::Device,
        fx: &Fx,
        size: (u32, u32),
        t: &TemporalInput<'_>,
    ) -> Result<Temporal, &'static str> {
        // SAFETY: readonly MTLTextureUsage properties of the temporal
        // scaler (MTLFXTemporalScalerBase).
        let (depth_usage, motion_usage): (MTLTextureUsage, MTLTextureUsage) = unsafe {
            (
                msg_send![&*fx.0, depthTextureUsage],
                msg_send![&*fx.0, motionTextureUsage],
            )
        };
        // Render targets the scaler samples: wgpu's usages give RenderTarget
        // and ShaderRead, which is what MetalFX asks for on these inputs.
        let available = MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead;
        if !available.contains(depth_usage) || !available.contains(motion_usage) {
            return Err("MetalFX asks for a usage the motion and depth images can't have");
        }
        let image = |label, format| {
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
        let motion = image("metalfx motion", MOTION_FORMAT);
        let depth = image("metalfx depth", DEPTH_FORMAT);
        let pass = motion_pass(&mut self.motion, device, t.depth);
        let group = pass.group(device, t.depth, t.velocity);
        Ok(Temporal {
            motion_view: motion.create_view(&wgpu::TextureViewDescriptor::default()),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            motion,
            depth,
            group,
            sources: (t.depth.clone(), t.velocity.clone()),
            jitter: t.jitter,
            reset: true,
            reactive: None,
        })
    }

    /// The copy pass for `format`, made when first needed or when the
    /// output's format changes.
    fn copy_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &Copy {
        if self.copy.as_ref().is_none_or(|c| c.format != format) {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("metalfx copy"),
                entries: &[texture_entry(
                    0,
                    wgpu::TextureSampleType::Float { filterable: false },
                    false,
                )],
            });
            let pipeline = full_screen_pipeline(
                device,
                "metalfx copy",
                super::COPY_SHADER,
                ("fs_copy", &layout),
                &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                None,
            );
            self.copy = Some(Copy {
                format,
                layout,
                pipeline,
            });
        }
        self.copy.as_ref().expect("made just above")
    }

    /// Records this frame's scaling into `buffers`: the temporal scaler's
    /// motion pass, MetalFX's command buffer (the input to the scaler's
    /// output), then the copy into `view`. Nothing while the scaler is off.
    pub(crate) fn record(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        buffers: &mut Vec<wgpu::CommandBuffer>,
    ) {
        let (Some(scaler), Some(copy)) = (&self.scaler, &self.copy) else {
            return;
        };
        if let (Some(t), Some(pass)) = (&scaler.temporal, &self.motion) {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("metalfx motion"),
            });
            pass.record(&mut encoder, t);
            buffers.push(encoder.finish());
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("metalfx scale"),
        });
        let ((in_w, in_h), _, _, _, _) = scaler.key;
        // SAFETY: the raw command buffer is only given MetalFX's work, and
        // wgpu doesn't touch this encoder until the closure returns (it is
        // used for raw commands only, as wgpu requires). The textures are
        // wgpu's own, alive for this frame's submission: the inputs are
        // written by the passes submitted before this buffer, the output
        // read by the copy submitted after it (Metal tracks both hazards:
        // wgpu's textures are created tracked). The setters are those of
        // MTLFXSpatialScalerBase and MTLFXTemporalScalerBase (macOS 13).
        unsafe {
            let (Some(input), Some(output)) = (scaler.input.as_hal::<Metal>(), scaler.output.as_hal::<Metal>()) else {
                return;
            };
            let temporal = scaler
                .temporal
                .as_ref()
                .and_then(|t| Some((t, t.depth.as_hal::<Metal>()?, t.motion.as_hal::<Metal>()?)));
            let reactive = scaler
                .temporal
                .as_ref()
                .and_then(|t| t.reactive.as_ref())
                .and_then(|m| m.as_hal::<Metal>());
            encoder.as_hal_mut::<Metal, _, _>(|hal| {
                let Some(command_buffer) = hal.and_then(|h| h.raw_command_buffer()) else {
                    return;
                };
                let fx = &*scaler.fx.0;
                let _: () = msg_send![fx, setColorTexture: input.raw_handle()];
                let _: () = msg_send![fx, setOutputTexture: output.raw_handle()];
                let _: () = msg_send![fx, setInputContentWidth: in_w as usize];
                let _: () = msg_send![fx, setInputContentHeight: in_h as usize];
                if let Some((t, depth, motion)) = &temporal {
                    let _: () = msg_send![fx, setDepthTexture: depth.raw_handle()];
                    let _: () = msg_send![fx, setMotionTexture: motion.raw_handle()];
                    // The motion is in UV: the render size makes it pixels.
                    let _: () = msg_send![fx, setMotionVectorScaleX: in_w as f32];
                    let _: () = msg_send![fx, setMotionVectorScaleY: in_h as f32];
                    let [x, y] = jitter_offset(t.jitter);
                    let _: () = msg_send![fx, setJitterOffsetX: x];
                    let _: () = msg_send![fx, setJitterOffsetY: y];
                    let _: () = msg_send![fx, setDepthReversed: true];
                    let _: () = msg_send![fx, setReset: t.reset];
                    // MTLFXTemporalScalerBase (macOS 14.4), only on a scaler
                    // made with `reactiveMaskTextureEnabled`.
                    if let Some(mask) = &reactive {
                        let _: () = msg_send![fx, setReactiveMaskTexture: mask.raw_handle()];
                    }
                }
                let _: () = msg_send![fx, encodeToCommandBuffer: command_buffer];
            });
        }
        buffers.push(encoder.finish());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("metalfx copy"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("metalfx copy"),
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
            pass.set_pipeline(&copy.pipeline);
            pass.set_bind_group(0, &scaler.group, &[]);
            pass.draw(0..3, 0..1);
        }
        buffers.push(encoder.finish());
    }

    /// Counts the scaler's own images as frame targets (MetalFX's own
    /// working memory isn't reported by the system).
    pub(crate) fn tally_memory(&self, t: &mut MemoryTally) {
        if let Some(scaler) = &self.scaler {
            t.texture(MemoryClass::FrameTargets, "metalfx output", &scaler.output);
            if let Some(temporal) = &scaler.temporal {
                t.texture(MemoryClass::FrameTargets, "metalfx motion", &temporal.motion);
                t.texture(MemoryClass::FrameTargets, "metalfx depth", &temporal.depth);
            }
        }
    }
}

/// MetalFX's jitter offset for a frame drawn with `jitter` (render pixels,
/// +x right, +y down, as the projection moved the picture): the same
/// numbers. Measured on an Apple M4 Pro (macOS 27.2): with these, a still
/// scene converges to within 0.2 to 0.4 levels of the native picture; with
/// the opposite sign it stays 1.1 to 1.7 levels off and visibly soft.
fn jitter_offset(jitter: [f32; 2]) -> [f32; 2] {
    jitter
}

impl MotionPass {
    /// The pass for a scene depth that is `multisampled` or not.
    fn new(device: &wgpu::Device, multisampled: bool) -> Self {
        let source = if multisampled {
            super::MOTION_SHADER.to_owned()
        } else {
            super::MOTION_SHADER.replace("texture_depth_multisampled_2d", "texture_depth_2d")
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("metalfx motion"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled,
                    },
                    count: None,
                },
                texture_entry(1, wgpu::TextureSampleType::Float { filterable: false }, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline = full_screen_pipeline(
            device,
            "metalfx motion",
            &source,
            ("fs_motion", &layout),
            &[Some(MOTION_FORMAT.into())],
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
        );
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("metalfx motion"),
            size: size_of::<MotionUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            multisampled,
            layout,
            pipeline,
            uniform,
        }
    }

    fn group(&self, device: &wgpu::Device, depth: &wgpu::TextureView, velocity: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("metalfx motion"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(velocity),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        })
    }

    fn record(&self, encoder: &mut wgpu::CommandEncoder, t: &Temporal) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("metalfx motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.motion_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &t.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The motion pass for the scene depth `depth` (multisampled or not),
/// made again when the scene's sample count changes.
fn motion_pass<'a>(
    slot: &'a mut Option<MotionPass>,
    device: &wgpu::Device,
    depth: &wgpu::TextureView,
) -> &'a MotionPass {
    let multisampled = depth.texture().sample_count() > 1;
    if slot.as_ref().is_none_or(|p| p.multisampled != multisampled) {
        *slot = Some(MotionPass::new(device, multisampled));
    }
    slot.as_ref().expect("made just above")
}

/// A fragment-stage texture binding.
fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType, multisampled: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        },
        count: None,
    }
}

/// A full-screen triangle pipeline of `source` (`vs_full` and the fragment
/// entry point given with its one bind group layout).
fn full_screen_pipeline(
    device: &wgpu::Device,
    label: &'static str,
    source: &str,
    (entry, layout): (&'static str, &wgpu::BindGroupLayout),
    targets: &[Option<wgpu::ColorTargetState>],
    depth_stencil: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.to_owned().into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_full"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A spatial scaler for these formats and sizes.
fn make_spatial(
    device: &wgpu::Device,
    pixel_format: MTLPixelFormat,
    (in_w, in_h): (u32, u32),
    (out_w, out_h): (u32, u32),
    mode: isize,
) -> Result<Fx, &'static str> {
    let descriptor_class = class(c"MTLFXSpatialScalerDescriptor").ok_or("MetalFX is not available")?;
    with_device(device, |raw| {
        // SAFETY: the descriptor's setters and factory as declared in
        // MTLFXSpatialScaler.h (macOS 13): NSUInteger sizes, an
        // MTLPixelFormat, an NSInteger mode; `newSpatialScalerWithDevice:`
        // returns a +1 object or nil.
        unsafe {
            let descriptor: Retained<AnyObject> = msg_send![descriptor_class, new];
            let _: () = msg_send![&*descriptor, setColorTextureFormat: pixel_format];
            let _: () = msg_send![&*descriptor, setOutputTextureFormat: pixel_format];
            let _: () = msg_send![&*descriptor, setInputWidth: in_w as usize];
            let _: () = msg_send![&*descriptor, setInputHeight: in_h as usize];
            let _: () = msg_send![&*descriptor, setOutputWidth: out_w as usize];
            let _: () = msg_send![&*descriptor, setOutputHeight: out_h as usize];
            let _: () = msg_send![&*descriptor, setColorProcessingMode: mode];
            let scaler: Option<Retained<AnyObject>> = msg_send![&*descriptor, newSpatialScalerWithDevice: raw];
            scaler
        }
    })
    .flatten()
    .map(Fx)
    .ok_or("MetalFX couldn't make a spatial scaler for these sizes and format")
}

/// A temporal scaler for these sizes, reading the frame in `pixel_format`,
/// the motion pass's depth and motion images, no exposure (the frame is
/// tone mapped already: an exposure of 1) and, with `reactive`, the
/// renderer's reactive mask (`R8Unorm`; macOS 14.4 and later, where the
/// descriptor has `reactiveMaskTextureEnabled`: earlier the mask is left
/// out, and see-through surfaces that move can trail).
fn make_temporal(
    device: &wgpu::Device,
    pixel_format: MTLPixelFormat,
    (in_w, in_h): (u32, u32),
    (out_w, out_h): (u32, u32),
    reactive: bool,
) -> Result<(Fx, bool), &'static str> {
    let descriptor_class = class(c"MTLFXTemporalScalerDescriptor").ok_or("MetalFX is not available")?;
    with_device(device, |raw| {
        // SAFETY: the descriptor's setters and factory as declared in
        // MTLFXTemporalScaler.h (macOS 13): MTLPixelFormats, NSUInteger
        // sizes, BOOL auto exposure; `newTemporalScalerWithDevice:` returns
        // a +1 object or nil.
        unsafe {
            let descriptor: Retained<AnyObject> = msg_send![descriptor_class, new];
            let _: () = msg_send![&*descriptor, setColorTextureFormat: pixel_format];
            let _: () = msg_send![&*descriptor, setOutputTextureFormat: pixel_format];
            let _: () = msg_send![&*descriptor, setDepthTextureFormat: MTLPixelFormat::Depth32Float];
            let _: () = msg_send![&*descriptor, setMotionTextureFormat: MTLPixelFormat::RG16Float];
            let _: () = msg_send![&*descriptor, setInputWidth: in_w as usize];
            let _: () = msg_send![&*descriptor, setInputHeight: in_h as usize];
            let _: () = msg_send![&*descriptor, setOutputWidth: out_w as usize];
            let _: () = msg_send![&*descriptor, setOutputHeight: out_h as usize];
            let _: () = msg_send![&*descriptor, setAutoExposureEnabled: false];
            let masked = reactive && descriptor_class.responds_to(objc2_06::sel!(setReactiveMaskTextureEnabled:));
            if masked {
                // MTLFXTemporalScalerDescriptor (macOS 14.4): BOOL, MTLPixelFormat.
                let _: () = msg_send![&*descriptor, setReactiveMaskTextureEnabled: true];
                let _: () = msg_send![&*descriptor, setReactiveMaskTextureFormat: MTLPixelFormat::R8Unorm];
            }
            let scaler: Option<Retained<AnyObject>> = msg_send![&*descriptor, newTemporalScalerWithDevice: raw];
            scaler.map(|s| (Fx(s), masked))
        }
    })
    .flatten()
    .ok_or("MetalFX couldn't make a temporal scaler for these sizes and format")
}

/// MetalFX's color processing mode for a frame stored in `format`
/// (`MTLFXSpatialScalerColorProcessingMode`): sRGB-encoded 8-bit formats
/// hold perceptual values, plain 8 and 10-bit ones the post chain's
/// display-encoded values too (it encodes when the window isn't sRGB), and
/// float formats HDR output's linear values above 1.
fn color_processing_mode(format: wgpu::TextureFormat) -> Option<isize> {
    use wgpu::TextureFormat as F;
    const PERCEPTUAL: isize = 0;
    const HDR: isize = 2;
    match format {
        F::Bgra8UnormSrgb | F::Rgba8UnormSrgb | F::Bgra8Unorm | F::Rgba8Unorm | F::Rgb10a2Unorm => Some(PERCEPTUAL),
        F::Rgba16Float | F::Rgba32Float | F::Rg11b10Ufloat => Some(HDR),
        _ => None,
    }
}

/// The scaler's output: a private Metal texture of the window's size with
/// the usage MetalFX asks for (it writes it, which wgpu doesn't allow for
/// sRGB formats), wrapped as a wgpu texture the copy pass samples.
fn make_output(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    pixel_format: MTLPixelFormat,
    usage: MTLTextureUsage,
) -> Option<wgpu::Texture> {
    let raw = with_device(device, |raw| {
        let descriptor = MTLTextureDescriptor::new();
        descriptor.setTextureType(MTLTextureType::Type2D);
        descriptor.setPixelFormat(pixel_format);
        // SAFETY: sizes within the device's limits (the window's, which
        // wgpu already made a surface of).
        unsafe {
            descriptor.setWidth(width as usize);
            descriptor.setHeight(height as usize);
        }
        descriptor.setStorageMode(MTLStorageMode::Private);
        descriptor.setUsage(usage | MTLTextureUsage::ShaderRead);
        raw.newTextureWithDescriptor(&descriptor)
    })??;
    let desc = wgpu::TextureDescriptor {
        label: Some("metalfx output"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    // SAFETY: the texture was made on this device's Metal device, as `desc`
    // describes (2D, one level and layer, `format`'s Metal format, a usage
    // that includes ShaderRead for TEXTURE_BINDING). wgpu counts it as
    // initialized; MetalFX writes all of it before the copy reads it. Metal
    // has no image layouts, so the initial state only names a read use.
    unsafe {
        let hal = wgpu::hal::metal::Device::texture_from_raw(
            raw,
            format,
            MTLTextureType::Type2D,
            1,
            1,
            wgpu::hal::CopyExtent {
                width,
                height,
                depth: 1,
            },
            None,
        );
        Some(device.create_texture_from_hal::<Metal>(hal, &desc, wgpu::TextureUses::RESOURCE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_format_has_a_color_mode() {
        use wgpu::TextureFormat as F;
        for format in [
            F::Bgra8UnormSrgb,
            F::Rgba8UnormSrgb,
            F::Bgra8Unorm,
            F::Rgba16Float,
            F::Rgb10a2Unorm,
        ] {
            assert!(color_processing_mode(format).is_some(), "{format:?}");
        }
        assert_eq!(color_processing_mode(F::Bgra8UnormSrgb), Some(0));
        assert_eq!(color_processing_mode(F::Rgba16Float), Some(2));
        assert_eq!(color_processing_mode(F::Depth32Float), None);
    }

    #[test]
    fn the_jitter_offset_is_the_jitter_the_frame_was_drawn_with() {
        assert_eq!(jitter_offset([0.25, -0.125]), [0.25, -0.125]);
    }
}
