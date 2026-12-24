//! MetalFX through the Metal objects behind wgpu's (see the parent module).
//!
//! The framework is loaded when first asked for (`dlopen`), so the engine
//! doesn't link it and runs on systems without it; its classes are then
//! reached by name and spoken to with plain Objective-C messages
//! (`msg_send!`), each one a method of the macOS 13 SDK's MetalFX headers
//! (`MTLFXSpatialScaler.h`, `MTLFXTemporalScaler.h`) or, for frame
//! interpolation, the macOS 26 one (`MTLFXFrameInterpolator.h`), unless
//! noted.
//!
//! # Reaching wgpu's Metal objects
//!
//! wgpu's `as_hal` guard of a texture (as of a buffer or a texture view)
//! holds its device's snatch lock for reading until the guard is dropped
//! (wgpu-core 30, `as_hal.rs`). A second guard taken while one is alive
//! takes that lock again on the same thread: a debug build of wgpu panics
//! ("attempted to acquire a snatch lock recursively"), and a release build,
//! which has no such check, can deadlock once another thread waits to write
//! the lock (destroying a buffer or texture does), because a read lock isn't
//! reentrant while a writer waits. So, in this module:
//!
//! - each texture is reached through [`metal_texture`] only: its guard lives
//!   in that function's own short scope, and the Metal texture is kept past
//!   it by retaining it (Metal objects are reference counted, so it stays
//!   valid even if wgpu destroys its texture meanwhile);
//! - a pass takes every texture it needs first, one after another in a fixed
//!   order, and only then opens the command encoder with `as_hal_mut`;
//! - no guard (texture, device or encoder) is alive while wgpu is called:
//!   inside a guard's scope or an `as_hal_mut` closure there are Metal and
//!   MetalFX messages only.
//!
//! The device guard ([`with_device`]) takes no lock, but follows the same
//! rule, so the code reads one way.

use crate::render::shader_code::ShaderDevice as _;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use objc2_06::rc::Retained;
use objc2_06::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2_06::{Message as _, msg_send};
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};

use super::{FrameInput, InterpolateInput, MotionInput, MotionUniform};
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

/// The Metal texture behind `texture`, retained, or `None` off the Metal
/// backend (or once the texture was destroyed).
///
/// The only way this module reaches a texture's Metal object (see the
/// module docs): the `as_hal` guard, which holds the device's snatch lock,
/// is dropped before this returns, so any number of textures can be taken
/// one after another, and wgpu called while they are held.
fn metal_texture(texture: &wgpu::Texture) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
    // SAFETY: the texture is wgpu's own and only retained here (never
    // destroyed or changed through this handle); the guard ends with this
    // statement, so no snatch lock outlives the call.
    unsafe { texture.as_hal::<Metal>().map(|hal| hal.raw_handle().retain()) }
}

/// Asks `+supportsDevice:` of the MetalFX descriptor class `name`.
fn device_supported(device: &wgpu::Device, name: &CStr, what: &'static str) -> Result<(), &'static str> {
    let Some(descriptor) = class(name) else {
        return Err(what);
    };
    // SAFETY: `+supportsDevice:` takes a Metal device and returns a BOOL.
    match with_device(device, |raw| unsafe { msg_send![descriptor, supportsDevice: raw] }) {
        None => Err("the GPU is not driven through Metal"),
        Some(false) => Err("MetalFX doesn't support this GPU"),
        Some(true) => Ok(()),
    }
}

/// Why the spatial scaler can't run on `device` (`Err`), or `Ok`.
#[doc(hidden)]
pub fn spatial_support(device: &wgpu::Device) -> Result<(), &'static str> {
    device_supported(
        device,
        c"MTLFXSpatialScalerDescriptor",
        "MetalFX is not available: it needs macOS 13 or later",
    )
}

/// Why frame interpolation can't run on `device` (`Err`), or `Ok`.
#[doc(hidden)]
pub fn interpolation_support(device: &wgpu::Device) -> Result<(), &'static str> {
    device_supported(
        device,
        c"MTLFXFrameInterpolatorDescriptor",
        "MetalFX frame interpolation is not available: it needs macOS 26 or later",
    )
}

/// Why the temporal scaler can't run on `device` (`Err`), or the smallest
/// and largest input-to-output scales it supports.
#[doc(hidden)]
pub fn temporal_support(device: &wgpu::Device) -> Result<(f32, f32), &'static str> {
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

/// What a scaler was made for: input size, output size, output format,
/// whether it is the temporal one, and whether it reads a reactive mask.
type Key = ((u32, u32), (u32, u32), wgpu::TextureFormat, bool, bool);

/// The motion and depth images the temporal scaler and frame interpolation
/// read, at the render size, and this frame's state for them.
struct MotionImages {
    size: (u32, u32),
    /// Whether its group reads a multisampled depth.
    multisampled: bool,
    motion: wgpu::Texture,
    depth: wgpu::Texture,
    motion_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    /// The motion pass's group: the frame's depth and velocity, the uniform.
    group: wgpu::BindGroup,
    /// The frame's depth and velocity the group reads (remade with them).
    sources: (wgpu::TextureView, wgpu::TextureView),
    /// This frame's jitter (render pixels) and whether to drop histories.
    jitter: [f32; 2],
    reset: bool,
    /// This frame's reactive mask, where the renderer makes one.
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
    /// Whether the (temporal) scaler was made to read a reactive mask.
    reads_reactive: bool,
}

/// The frame interpolator, made for one set of sizes and formats.
struct Interpolator {
    fx: Fx,
    /// Motion size, output size, color format, UI format.
    key: ((u32, u32), (u32, u32), wgpu::TextureFormat, wgpu::TextureFormat),
}

/// The copy pass, made for one output format.
struct Copy {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// The motion pass, made when first needed.
struct MotionPass {
    /// Whether it reads a multisampled depth (the scene's sample count).
    multisampled: bool,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
}

/// The platform's MetalFX state, kept by the 3D renderer: the scaler for
/// the current sizes, the motion images, and the frame interpolator, each
/// made when first on and again when a size changes.
#[derive(Default)]
#[doc(hidden)]
pub struct PlatformUpscale {
    scaler: Option<Scaler>,
    copy: Option<Copy>,
    motion_pass: Option<MotionPass>,
    motion: Option<MotionImages>,
    /// Whether the motion pass runs this frame.
    motion_on: bool,
    interpolator: Option<Interpolator>,
    /// Objects replaced in the last frames: the command buffers recorded
    /// with them may still be on the GPU (wgpu's Metal backend doesn't
    /// always retain what a command buffer references), so they are kept a
    /// few frames more. (frames left, object)
    retired: Vec<(u8, Retired)>,
    /// Why the last attempt failed, logged once.
    failed: Option<&'static str>,
    /// The frame interpolator's GPU time: milliseconds summed and the
    /// number of frames, filled by its command buffers' completion
    /// handlers.
    interpolation_gpu: std::sync::Arc<std::sync::Mutex<(f64, u32)>>,
}

/// Something kept a few frames after it was replaced.
#[allow(dead_code)] // only held, so it is dropped late
enum Retired {
    Scaler(Scaler),
    // Boxed: the images are several times the size of the other variants,
    // and replaced only when the picture's size or depth format changes.
    Motion(Box<MotionImages>),
    Interpolator(Interpolator),
}

impl PlatformUpscale {
    /// Makes (or keeps) the scaler for this frame's `frame`, or drops it
    /// when `frame` is `None`, and the motion images for `motion` (the
    /// temporal scaler's and frame interpolation's), or drops them. Returns
    /// whether the scaler scales this frame; when it can't (an unsupported
    /// GPU or format), the frame is stretched instead and the reason is
    /// logged once.
    #[doc(hidden)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: Option<FrameInput<'_>>,
        motion: Option<MotionInput<'_>>,
    ) -> bool {
        self.retired.retain_mut(|(left, _)| {
            *left = left.saturating_sub(1);
            *left > 0
        });
        self.prepare_motion(device, queue, motion.as_ref());
        let Some(frame) = frame else {
            self.retire_scaler();
            return false;
        };
        let input_size = (frame.input.width(), frame.input.height());
        let reactive = frame.temporal && motion.as_ref().is_some_and(|m| m.reactive.is_some());
        let key = (input_size, frame.window, frame.output_format, frame.temporal, reactive);
        let kept = self
            .scaler
            .as_ref()
            .is_some_and(|s| s.key == key && s.input == *frame.input);
        if !kept {
            self.retire_scaler();
            let made = if frame.temporal && !self.motion_on {
                Err("the temporal scaler has no motion this frame")
            } else {
                self.make(device, &frame, key)
            };
            match made {
                Ok(scaler) => {
                    self.scaler = Some(scaler);
                    self.failed = None;
                    // A new scaler starts without history.
                    if let Some(m) = &mut self.motion {
                        m.reset = true;
                    }
                }
                Err(reason) => {
                    if self.failed != Some(reason) {
                        ponko_base::say!(
                            Warn,
                            "MetalFX upscaling is off, the frame is stretched instead: {reason}"
                        );
                        self.failed = Some(reason);
                    }
                    return false;
                }
            }
        }
        true
    }

    /// Moves the current scaler to the retired ones.
    fn retire_scaler(&mut self) {
        if let Some(old) = self.scaler.take() {
            self.retired.push((3, Retired::Scaler(old)));
        }
    }

    /// The motion pass's frame: its images at the render size (made again
    /// for a new size), its uniform and group (again when the frame's depth
    /// or velocity image changed), the jitter, and a history reset when
    /// asked or the images are new.
    fn prepare_motion(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: Option<&MotionInput<'_>>) {
        self.motion_on = false;
        let Some(t) = input else {
            if let Some(old) = self.motion.take() {
                self.retired.push((3, Retired::Motion(Box::new(old))));
            }
            return;
        };
        let size = (t.velocity.texture().width(), t.velocity.texture().height());
        let pass = motion_pass(&mut self.motion_pass, device, t.depth);
        if made_for_other_depth(&self.motion, pass)
            && let Some(old) = self.motion.take()
        {
            self.retired.push((3, Retired::Motion(Box::new(old))));
        }
        queue.write_buffer(&pass.uniform, 0, bytemuck::bytes_of(&MotionUniform::of(t, size)));
        let made = self.motion.as_ref().is_none_or(|m| m.size != size);
        if made {
            if let Some(old) = self.motion.take() {
                self.retired.push((3, Retired::Motion(Box::new(old))));
            }
            self.motion = Some(MotionImages::new(device, pass, size, t));
        }
        let Some(images) = self.motion.as_mut() else {
            return;
        };
        if images.sources.0 != *t.depth || images.sources.1 != *t.velocity {
            images.group = pass.group(device, t.depth, t.velocity);
            images.sources = (t.depth.clone(), t.velocity.clone());
        }
        images.jitter = t.jitter;
        images.reset = t.reset || made;
        images.reactive = t.reactive.cloned();
        self.motion_on = true;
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
        let input = metal_texture(frame.input).ok_or("the frame isn't a Metal texture")?;
        let (pixel_format, input_usage) = (input.pixelFormat(), input.usage());
        drop(input);
        let (fx, reads_reactive) = if temporal {
            make_temporal(device, pixel_format, (in_w, in_h), (out_w, out_h), reactive)?
        } else {
            let mode = color_processing_mode(format).ok_or("the frame's output format has no MetalFX color mode")?;
            (
                make_spatial(device, pixel_format, (in_w, in_h), (out_w, out_h), mode)?,
                false,
            )
        };
        // SAFETY: readonly MTLTextureUsage (NSUInteger) properties both
        // scalers have (MTLFXSpatialScalerBase, MTLFXTemporalScalerBase);
        // the depth and motion ones only the temporal scaler.
        let (color_usage, output_usage): (MTLTextureUsage, MTLTextureUsage) = unsafe {
            (
                msg_send![&*fx.0, colorTextureUsage],
                msg_send![&*fx.0, outputTextureUsage],
            )
        };
        if !input_usage.contains(color_usage) {
            return Err("the frame's texture lacks a usage MetalFX needs");
        }
        if temporal {
            // SAFETY: as above, on the temporal scaler.
            let (depth_usage, motion_usage): (MTLTextureUsage, MTLTextureUsage) = unsafe {
                (
                    msg_send![&*fx.0, depthTextureUsage],
                    msg_send![&*fx.0, motionTextureUsage],
                )
            };
            if !MOTION_USAGE.contains(depth_usage) || !MOTION_USAGE.contains(motion_usage) {
                return Err("MetalFX asks for a usage the motion and depth images can't have");
            }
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
        Ok(Scaler {
            fx,
            key,
            output,
            group,
            input: frame.input.clone(),
            reads_reactive,
        })
    }

    /// The copy pass for `format`, made when first needed or when the
    /// output's format changes.
    fn copy_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &Copy {
        if self.copy.as_ref().is_none_or(|c| c.format != format) {
            let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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

    /// Whether the motion pass runs this frame (for the frame's checks: it
    /// reads the scene depth and the motion vectors after the frame).
    #[doc(hidden)]
    pub fn motion_on(&self) -> bool {
        self.motion_on
    }

    /// Records this frame's MetalFX work into `buffers`: the motion pass,
    /// then (while the scaler is on) MetalFX's command buffer, the input to
    /// the scaler's output, and the copy into `view`.
    #[doc(hidden)]
    pub fn record(&self, device: &wgpu::Device, view: &wgpu::TextureView, buffers: &mut Vec<wgpu::CommandBuffer>) {
        if let (Some(images), Some(pass), true) = (&self.motion, &self.motion_pass, self.motion_on) {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("metalfx motion"),
            });
            pass.record(&mut encoder, images);
            buffers.push(encoder.finish());
        }
        let (Some(scaler), Some(copy)) = (&self.scaler, &self.copy) else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("metalfx scale"),
        });
        let ((in_w, in_h), _, _, temporal, _) = scaler.key;
        // The Metal textures, each taken on its own (see the module docs),
        // before the encoder is opened.
        let (Some(input), Some(output)) = (metal_texture(&scaler.input), metal_texture(&scaler.output)) else {
            return;
        };
        let motion = self
            .motion
            .as_ref()
            .filter(|_| temporal && self.motion_on)
            .and_then(|m| Some((m, metal_texture(&m.depth)?, metal_texture(&m.motion)?)));
        let reactive = self
            .motion
            .as_ref()
            .filter(|_| scaler.reads_reactive)
            .and_then(|m| m.reactive.as_ref())
            .and_then(metal_texture);
        // SAFETY: the raw command buffer is only given MetalFX's work, and
        // wgpu doesn't touch this encoder until the closure returns (it is
        // used for raw commands only, as wgpu requires). The textures are
        // wgpu's own, alive for this frame's submission: the inputs are
        // written by the passes submitted before this buffer, the output
        // read by the copy submitted after it (Metal tracks both hazards:
        // wgpu's textures are created tracked). The setters are those of
        // MTLFXSpatialScalerBase and MTLFXTemporalScalerBase (macOS 13). No
        // texture guard is alive here: the textures are retained handles.
        unsafe {
            encoder.as_hal_mut::<Metal, _, _>(|hal| {
                let Some(command_buffer) = hal.and_then(|h| h.raw_command_buffer()) else {
                    return;
                };
                let fx = &*scaler.fx.0;
                let _: () = msg_send![fx, setColorTexture: &*input];
                let _: () = msg_send![fx, setOutputTexture: &*output];
                let _: () = msg_send![fx, setInputContentWidth: in_w as usize];
                let _: () = msg_send![fx, setInputContentHeight: in_h as usize];
                if let Some((m, depth, motion)) = &motion {
                    let _: () = msg_send![fx, setDepthTexture: &**depth];
                    let _: () = msg_send![fx, setMotionTexture: &**motion];
                    // The motion is in UV: the render size makes it pixels.
                    let _: () = msg_send![fx, setMotionVectorScaleX: in_w as f32];
                    let _: () = msg_send![fx, setMotionVectorScaleY: in_h as f32];
                    let [x, y] = jitter_offset(m.jitter);
                    let _: () = msg_send![fx, setJitterOffsetX: x];
                    let _: () = msg_send![fx, setJitterOffsetY: y];
                    let _: () = msg_send![fx, setDepthReversed: true];
                    let _: () = msg_send![fx, setReset: m.reset];
                    // MTLFXTemporalScalerBase (macOS 14.4), only on a scaler
                    // made with `reactiveMaskTextureEnabled`.
                    if let Some(mask) = &reactive {
                        let _: () = msg_send![fx, setReactiveMaskTexture: &**mask];
                    }
                }
                let _: () = msg_send![fx, encodeToCommandBuffer: command_buffer];
            });
        }
        buffers.push(encoder.finish());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("metalfx copy"),
        });
        copy_pass(&mut encoder, &copy.pipeline, &scaler.group, view);
        buffers.push(encoder.finish());
    }

    /// One generated frame between `input.previous` and `input.current`
    /// (the 3D pictures of the last and this frame, at the window's size),
    /// with `input.ui` laid over it, written into `input.output`: MetalFX's
    /// frame interpolator, in a command buffer of its own. `None` when it
    /// can't run (the reason is printed once) or this frame has no motion.
    #[doc(hidden)]
    pub fn interpolate(&mut self, device: &wgpu::Device, input: &InterpolateInput<'_>) -> Option<wgpu::CommandBuffer> {
        let images = self.motion.as_ref().filter(|_| self.motion_on)?;
        let out = (input.output.width(), input.output.height());
        let key = (images.size, out, input.current.format(), input.ui.format());
        if self.interpolator.as_ref().is_none_or(|i| i.key != key) {
            if let Some(old) = self.interpolator.take() {
                self.retired.push((3, Retired::Interpolator(old)));
            }
            match make_interpolator(device, input, images.size) {
                Ok(fx) => self.interpolator = Some(Interpolator { fx, key }),
                Err(reason) => {
                    if self.failed != Some(reason) {
                        ponko_base::say!(Warn, "frame generation is off: {reason}");
                        self.failed = Some(reason);
                    }
                    return None;
                }
            }
        }
        let fx = &self.interpolator.as_ref()?.fx;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("metalfx interpolate"),
        });
        let camera = &input.camera;
        let (motion_w, motion_h) = images.size;
        let reset = input.reset || images.reset;
        // The Metal textures, each taken on its own (see the module docs),
        // before the encoder is opened.
        let previous = metal_texture(input.previous)?;
        let current = metal_texture(input.current)?;
        let ui = metal_texture(input.ui)?;
        let output = metal_texture(input.output)?;
        let depth = metal_texture(&images.depth)?;
        let motion = metal_texture(&images.motion)?;
        // SAFETY: as in `record`: a raw-only encoder given MetalFX's work;
        // the textures are wgpu's, alive for this submission, written by
        // buffers submitted before it and read after it, and reached through
        // retained handles (no texture guard is alive here). The setters are
        // MTLFXFrameInterpolatorBase's (macOS 26). Its macOS 27 camera
        // matrices are left unset: they take `simd_float4x4`, passed in
        // vector registers, and the camera's planes, field of view and
        // aspect describe the same projection.
        unsafe {
            encoder.as_hal_mut::<Metal, _, _>(|hal| {
                let Some(command_buffer) = hal.and_then(|h| h.raw_command_buffer()) else {
                    return;
                };
                let fx = &*fx.0;
                let _: () = msg_send![fx, setColorTexture: &*current];
                let _: () = msg_send![fx, setPrevColorTexture: &*previous];
                let _: () = msg_send![fx, setDepthTexture: &*depth];
                let _: () = msg_send![fx, setMotionTexture: &*motion];
                let _: () = msg_send![fx, setUITexture: &*ui];
                let _: () = msg_send![fx, setIsUITextureComposited: false];
                let _: () = msg_send![fx, setOutputTexture: &*output];
                let _: () = msg_send![fx, setMotionVectorScaleX: motion_w as f32];
                let _: () = msg_send![fx, setMotionVectorScaleY: motion_h as f32];
                let [x, y] = jitter_offset(images.jitter);
                let _: () = msg_send![fx, setJitterOffsetX: x];
                let _: () = msg_send![fx, setJitterOffsetY: y];
                let _: () = msg_send![fx, setDeltaTime: input.delta_time];
                let _: () = msg_send![fx, setNearPlane: camera.near];
                let _: () = msg_send![fx, setFarPlane: camera.far];
                let _: () = msg_send![fx, setFieldOfView: camera.fov_y_degrees];
                let _: () = msg_send![fx, setAspectRatio: camera.aspect];
                let _: () = msg_send![fx, setDepthReversed: true];
                let _: () = msg_send![fx, setShouldResetHistory: reset];
                let _: () = msg_send![fx, encodeToCommandBuffer: command_buffer];
                // The interpolator's GPU time (MTLCommandBuffer's
                // GPUStartTime and GPUEndTime, in seconds), when it is done.
                let gpu = self.interpolation_gpu.clone();
                let done = block2::RcBlock::new(move |buffer: std::ptr::NonNull<AnyObject>| {
                    let (start, end): (f64, f64) = (
                        msg_send![buffer.as_ref(), GPUStartTime],
                        msg_send![buffer.as_ref(), GPUEndTime],
                    );
                    if end > start
                        && let Ok(mut g) = gpu.lock()
                    {
                        g.0 += (end - start) * 1000.0;
                        g.1 += 1;
                    }
                });
                let _: () = msg_send![command_buffer, addCompletedHandler: &*done];
            });
        }
        Some(encoder.finish())
    }

    /// The frame interpolator's mean GPU time per generated frame (ms)
    /// since the last call, and how many frames that covers.
    pub(crate) fn take_interpolation_gpu(&self) -> (f64, u32) {
        let Ok(mut g) = self.interpolation_gpu.lock() else {
            return (0.0, 0);
        };
        let taken = *g;
        *g = (0.0, 0);
        (if taken.1 > 0 { taken.0 / f64::from(taken.1) } else { 0.0 }, taken.1)
    }

    /// Counts the images made here as frame targets (MetalFX's own working
    /// memory isn't reported by the system).
    #[doc(hidden)]
    pub fn tally_memory(&self, t: &mut MemoryTally) {
        if let Some(scaler) = &self.scaler {
            t.texture(MemoryClass::FrameTargets, "metalfx output", &scaler.output);
        }
        if let Some(m) = &self.motion {
            t.texture(MemoryClass::FrameTargets, "metalfx motion", &m.motion);
            t.texture(MemoryClass::FrameTargets, "metalfx depth", &m.depth);
        }
    }
}

/// What the images the motion pass writes may be used as: wgpu's render
/// targets that are sampled are RenderTarget and ShaderRead.
const MOTION_USAGE: MTLTextureUsage = MTLTextureUsage(MTLTextureUsage::RenderTarget.0 | MTLTextureUsage::ShaderRead.0);

/// Whether `images` were made with another motion pass than `pass` (the
/// scene's sample count changed): their group fits the old layout.
fn made_for_other_depth(images: &Option<MotionImages>, pass: &MotionPass) -> bool {
    images.as_ref().is_some_and(|m| m.multisampled != pass.multisampled)
}

impl MotionImages {
    fn new(device: &wgpu::Device, pass: &MotionPass, size: (u32, u32), t: &MotionInput<'_>) -> Self {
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
        Self {
            size,
            multisampled: pass.multisampled,
            motion_view: motion.create_view(&wgpu::TextureViewDescriptor::default()),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            motion,
            depth,
            group: pass.group(device, t.depth, t.velocity),
            sources: (t.depth.clone(), t.velocity.clone()),
            jitter: t.jitter,
            reset: true,
            reactive: t.reactive.cloned(),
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

/// A full-screen pass drawing `group`'s texture into `view` with
/// `pipeline`.
fn copy_pass(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
    view: &wgpu::TextureView,
) {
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
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}

impl MotionPass {
    /// The pass for a scene depth that is `multisampled` or not.
    fn new(device: &wgpu::Device, multisampled: bool) -> Self {
        let source = if multisampled {
            super::MOTION_SHADER.to_owned()
        } else {
            super::MOTION_SHADER.replace("texture_depth_multisampled_2d", "texture_depth_2d")
        };
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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

    fn record(&self, encoder: &mut wgpu::CommandEncoder, m: &MotionImages) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("metalfx motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &m.motion_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &m.depth_view,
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
        pass.set_bind_group(0, &m.group, &[]);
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
    let module = crate::render::shader_code::ShaderCode::new(device, Some(label), source.to_owned());
    let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
/// out, and see-through surfaces that move can trail). Returns the scaler
/// and whether it reads the mask.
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

/// A frame interpolator for `input`'s textures and motion of `motion_size`,
/// after checking that each texture has the usage it asks for.
fn make_interpolator(
    device: &wgpu::Device,
    input: &InterpolateInput<'_>,
    motion_size: (u32, u32),
) -> Result<Fx, &'static str> {
    interpolation_support(device)?;
    let descriptor_class = class(c"MTLFXFrameInterpolatorDescriptor").ok_or("MetalFX is not available")?;
    // The Metal formats and usages of wgpu's textures.
    let (color, ui, output, usages) = {
        let read = |t: &wgpu::Texture| metal_texture(t).map(|raw| (raw.pixelFormat(), raw.usage()));
        let (Some(color), Some(ui), Some(output), Some(previous)) = (
            read(input.current),
            read(input.ui),
            read(input.output),
            read(input.previous),
        ) else {
            return Err("the frame isn't made of Metal textures");
        };
        (color, ui, output, previous.1)
    };
    let (out_w, out_h) = (input.output.width(), input.output.height());
    let fx = with_device(device, |raw| {
        // SAFETY: the descriptor's setters and factory as declared in
        // MTLFXFrameInterpolator.h (macOS 26): MTLPixelFormats and
        // NSUInteger sizes; `newFrameInterpolatorWithDevice:` returns a +1
        // object or nil.
        unsafe {
            let descriptor: Retained<AnyObject> = msg_send![descriptor_class, new];
            let _: () = msg_send![&*descriptor, setColorTextureFormat: color.0];
            let _: () = msg_send![&*descriptor, setOutputTextureFormat: output.0];
            let _: () = msg_send![&*descriptor, setDepthTextureFormat: MTLPixelFormat::Depth32Float];
            let _: () = msg_send![&*descriptor, setMotionTextureFormat: MTLPixelFormat::RG16Float];
            let _: () = msg_send![&*descriptor, setUITextureFormat: ui.0];
            let _: () = msg_send![&*descriptor, setInputWidth: motion_size.0 as usize];
            let _: () = msg_send![&*descriptor, setInputHeight: motion_size.1 as usize];
            let _: () = msg_send![&*descriptor, setOutputWidth: out_w as usize];
            let _: () = msg_send![&*descriptor, setOutputHeight: out_h as usize];
            let fx: Option<Retained<AnyObject>> = msg_send![&*descriptor, newFrameInterpolatorWithDevice: raw];
            fx
        }
    })
    .flatten()
    .map(Fx)
    .ok_or("MetalFX couldn't make a frame interpolator for these sizes and formats")?;
    // SAFETY: readonly MTLTextureUsage properties of the interpolator
    // (MTLFXFrameInterpolatorBase).
    let (color_usage, output_usage, ui_usage, depth_usage, motion_usage): (
        MTLTextureUsage,
        MTLTextureUsage,
        MTLTextureUsage,
        MTLTextureUsage,
        MTLTextureUsage,
    ) = unsafe {
        (
            msg_send![&*fx.0, colorTextureUsage],
            msg_send![&*fx.0, outputTextureUsage],
            msg_send![&*fx.0, uiTextureUsage],
            msg_send![&*fx.0, depthTextureUsage],
            msg_send![&*fx.0, motionTextureUsage],
        )
    };
    let fits = color.1.contains(color_usage)
        && usages.contains(color_usage)
        && ui.1.contains(ui_usage)
        && output.1.contains(output_usage)
        && MOTION_USAGE.contains(depth_usage)
        && MOTION_USAGE.contains(motion_usage);
    if fits {
        Ok(fx)
    } else {
        Err("a frame texture lacks a usage the frame interpolator needs")
    }
}

/// The usage frame interpolation's output texture is made with: what
/// MetalFX's interpolator writes with (checked against its
/// `outputTextureUsage` when it is made), and what the copy reads with.
#[doc(hidden)]
pub const INTERPOLATION_OUTPUT_USAGE: MTLTextureUsage =
    MTLTextureUsage(MTLTextureUsage::ShaderWrite.0 | MTLTextureUsage::ShaderRead.0 | MTLTextureUsage::RenderTarget.0);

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

/// A private Metal texture of `size` in `format` with `usage` and
/// ShaderRead (MetalFX writes it, which wgpu doesn't allow for sRGB
/// formats), wrapped as a wgpu texture with `wgpu_usage` (only usages
/// `usage` covers: TEXTURE_BINDING, and RENDER_ATTACHMENT or COPY_SRC
/// where asked).
#[doc(hidden)]
pub fn make_metal_texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    pixel_format: MTLPixelFormat,
    usage: MTLTextureUsage,
    wgpu_usage: wgpu::TextureUsages,
    label: &'static str,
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
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu_usage,
        view_formats: &[],
    };
    // SAFETY: the texture was made on this device's Metal device, as `desc`
    // describes (2D, one level and layer, `format`'s Metal format, a usage
    // that covers `wgpu_usage`: Metal needs no usage bit for copies).
    // wgpu counts it as initialized; MetalFX writes all of it before it is
    // read. Metal has no image layouts, so the initial state only names a
    // read use.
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

/// The scaler's output: the window's size, in the frame's format.
fn make_output(
    device: &wgpu::Device,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    pixel_format: MTLPixelFormat,
    usage: MTLTextureUsage,
) -> Option<wgpu::Texture> {
    make_metal_texture(
        device,
        size,
        format,
        pixel_format,
        usage,
        wgpu::TextureUsages::TEXTURE_BINDING,
        "metalfx output",
    )
}

/// The Metal pixel format of `texture`.
#[doc(hidden)]
pub fn pixel_format(texture: &wgpu::Texture) -> Option<MTLPixelFormat> {
    metal_texture(texture).map(|raw| raw.pixelFormat())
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

    /// `metal_texture` drops wgpu's guard before it returns: textures taken
    /// one after another, all still held, leave the device's snatch lock
    /// free, so wgpu can take it again (here to write it, destroying one of
    /// them), and the retained Metal texture stays valid after that.
    #[test]
    fn textures_reached_one_after_another_leave_no_lock_held() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        if gpu.info.backend != wgpu::Backend::Metal {
            crate::render::render_test_support::skip("MetalFX reaches Metal textures only");
            return;
        }
        let texture = |label| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: 8,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let (a, b) = (texture("a"), texture("b"));
        let raw_a = metal_texture(&a).expect("a Metal texture");
        let raw_b = metal_texture(&b).expect("a Metal texture");
        assert_eq!(pixel_format(&a), Some(MTLPixelFormat::RGBA8Unorm));
        // Takes the snatch lock for writing: a guard still alive on this
        // thread would panic in a debug build and could deadlock in release.
        a.destroy();
        assert_eq!(
            (raw_a.width(), raw_a.height()),
            (8, 4),
            "the retained texture outlives wgpu's"
        );
        assert_eq!(raw_b.width(), 8);
        assert!(metal_texture(&a).is_none(), "a destroyed texture has no Metal object");
        // The negative control: two of wgpu's guards alive at once is what
        // the check above would catch (a debug build of wgpu panics).
        let nested = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: both guards only read; the second one's lock is what
            // is being shown to fail.
            unsafe {
                let _first = b.as_hal::<Metal>();
                let _second = b.as_hal::<Metal>();
            }
        }));
        if cfg!(debug_assertions) {
            let message = nested.expect_err("nested guards panic in a debug build");
            let text = message
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| message.downcast_ref::<&str>().copied())
                .unwrap_or_default();
            assert!(text.contains("snatch lock recursively"), "{text}");
        }
    }

    #[test]
    fn the_jitter_offset_is_the_jitter_the_frame_was_drawn_with() {
        assert_eq!(jitter_offset([0.25, -0.125]), [0.25, -0.125]);
    }
}
