//! MetalFX through the Metal objects behind wgpu's (see the parent module).
//!
//! The framework is loaded when first asked for (`dlopen`), so the engine
//! doesn't link it and runs on systems without it; its classes are then
//! reached by name and spoken to with plain Objective-C messages
//! (`msg_send!`), each one a method of the macOS 13 SDK's MetalFX headers.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use objc2_06::msg_send;
use objc2_06::rc::Retained;
use objc2_06::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};

use super::FrameInput;
use crate::render::memory::{MemoryClass, MemoryTally};

type Metal = wgpu::hal::api::Metal;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
}

/// `RTLD_LAZY | RTLD_LOCAL` on Apple's platforms.
const RTLD_LAZY_LOCAL: c_int = 0x1 | 0x4;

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

/// One spatial scaler, made for one input size, output size and format.
struct Spatial {
    scaler: Fx,
    /// Input size, output size, format.
    key: ((u32, u32), (u32, u32), wgpu::TextureFormat),
    /// What the scaler writes: the window's size, in the output's format.
    output: wgpu::Texture,
    /// The copy pass's group, reading `output`.
    group: wgpu::BindGroup,
    /// The frame's input texture (the post chain's tone mapped frame).
    input: wgpu::Texture,
}

/// The copy pass, made for one output format.
struct Copy {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// The platform upscaler's state, kept by the 3D renderer: the scaler for
/// the current sizes, made when first on and again when a size changes.
#[derive(Default)]
pub(crate) struct PlatformUpscale {
    spatial: Option<Spatial>,
    copy: Option<Copy>,
    /// Scalers replaced in the last frames: the command buffers recorded
    /// with them may still be on the GPU (wgpu's Metal backend doesn't
    /// always retain what a command buffer references), so they are kept a
    /// few frames more. (frames left, scaler)
    retired: Vec<(u8, Spatial)>,
    /// Why the last attempt failed, logged once.
    failed: Option<&'static str>,
}

impl PlatformUpscale {
    /// Makes (or keeps) the scaler for this frame's `frame`, or drops it
    /// when `frame` is `None`. Returns whether it scales this frame; when it
    /// can't (an unsupported GPU or format), the frame is stretched instead
    /// and the reason is logged once.
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, frame: Option<FrameInput<'_>>) -> bool {
        self.retired.retain_mut(|(left, _)| {
            *left = left.saturating_sub(1);
            *left > 0
        });
        let Some(frame) = frame else {
            if let Some(old) = self.spatial.take() {
                self.retired.push((3, old));
            }
            return false;
        };
        let input_size = (frame.input.width(), frame.input.height());
        let key = (input_size, frame.window, frame.output_format);
        if self
            .spatial
            .as_ref()
            .is_some_and(|s| s.key == key && s.input == *frame.input)
        {
            return true;
        }
        if let Some(old) = self.spatial.take() {
            self.retired.push((3, old));
        }
        match self.make(device, &frame, key) {
            Ok(spatial) => {
                self.spatial = Some(spatial);
                self.failed = None;
                true
            }
            Err(reason) => {
                if self.failed != Some(reason) {
                    eprintln!("ponko: MetalFX spatial upscaling is off, the frame is stretched instead: {reason}");
                    self.failed = Some(reason);
                }
                false
            }
        }
    }

    fn make(
        &mut self,
        device: &wgpu::Device,
        frame: &FrameInput<'_>,
        key: ((u32, u32), (u32, u32), wgpu::TextureFormat),
    ) -> Result<Spatial, &'static str> {
        spatial_support(device)?;
        let descriptor_class = class(c"MTLFXSpatialScalerDescriptor").ok_or("MetalFX is not available")?;
        let ((in_w, in_h), (out_w, out_h), format) = key;
        // The input's Metal format and usage, read from its texture.
        // SAFETY: only reads two properties of the texture wgpu made; the
        // guard is dropped right after.
        let (pixel_format, input_usage) = unsafe {
            let hal = frame.input.as_hal::<Metal>().ok_or("the frame isn't a Metal texture")?;
            (hal.raw_handle().pixelFormat(), hal.raw_handle().usage())
        };
        let mode = color_processing_mode(format).ok_or("the frame's output format has no MetalFX color mode")?;
        let scaler = with_device(device, |raw| {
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
        .ok_or("MetalFX couldn't make a spatial scaler for these sizes and format")?;
        // SAFETY: two readonly MTLTextureUsage (NSUInteger) properties of
        // the scaler (MTLFXSpatialScalerBase).
        let (color_usage, output_usage): (MTLTextureUsage, MTLTextureUsage) = unsafe {
            (
                msg_send![&*scaler, colorTextureUsage],
                msg_send![&*scaler, outputTextureUsage],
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
        Ok(Spatial {
            scaler: Fx(scaler),
            key,
            output,
            group,
            input: frame.input.clone(),
        })
    }

    /// The copy pass for `format`, made when first needed or when the
    /// output's format changes.
    fn copy_for(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &Copy {
        if self.copy.as_ref().is_none_or(|c| c.format != format) {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("metalfx copy"),
                source: wgpu::ShaderSource::Wgsl(super::COPY_SHADER.into()),
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("metalfx copy"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("metalfx copy"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("metalfx copy"),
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
                    entry_point: Some("fs_copy"),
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
            self.copy = Some(Copy {
                format,
                layout,
                pipeline,
            });
        }
        self.copy.as_ref().expect("made just above")
    }

    /// Records this frame's scaling into `buffers`: MetalFX's command
    /// buffer (the input to the scaler's output), then the copy into
    /// `view`. Nothing while the scaler is off.
    pub(crate) fn record(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        buffers: &mut Vec<wgpu::CommandBuffer>,
    ) {
        let (Some(spatial), Some(copy)) = (&self.spatial, &self.copy) else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("metalfx spatial"),
        });
        let ((in_w, in_h), _, _) = spatial.key;
        // SAFETY: the raw command buffer is only given MetalFX's work, and
        // wgpu doesn't touch this encoder until the closure returns (it is
        // used for raw commands only, as wgpu requires). The textures are
        // wgpu's own, alive for this frame's submission: the input is
        // written by the 3D passes submitted before this buffer, the output
        // read by the copy submitted after it (Metal tracks both hazards:
        // wgpu's textures are created tracked). The setters are
        // MTLFXSpatialScalerBase's (macOS 13).
        unsafe {
            let (Some(input), Some(output)) = (spatial.input.as_hal::<Metal>(), spatial.output.as_hal::<Metal>())
            else {
                return;
            };
            encoder.as_hal_mut::<Metal, _, _>(|hal| {
                let Some(command_buffer) = hal.and_then(|h| h.raw_command_buffer()) else {
                    return;
                };
                let scaler = &*spatial.scaler.0;
                let _: () = msg_send![scaler, setColorTexture: input.raw_handle()];
                let _: () = msg_send![scaler, setOutputTexture: output.raw_handle()];
                let _: () = msg_send![scaler, setInputContentWidth: in_w as usize];
                let _: () = msg_send![scaler, setInputContentHeight: in_h as usize];
                let _: () = msg_send![scaler, encodeToCommandBuffer: command_buffer];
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
            pass.set_bind_group(0, &spatial.group, &[]);
            pass.draw(0..3, 0..1);
        }
        buffers.push(encoder.finish());
    }

    /// Counts the scaler's output texture as a frame target (MetalFX's own
    /// working memory isn't reported by the system).
    pub(crate) fn tally_memory(&self, t: &mut MemoryTally) {
        if let Some(spatial) = &self.spatial {
            t.texture(MemoryClass::FrameTargets, "metalfx output", &spatial.output);
        }
    }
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
}
