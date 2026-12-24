//! NVIDIA DLSS Super Resolution (cargo feature `dlss`, experimental):
//! `Upscaler::Dlss`, on Vulkan, through NGX (the runtime behind DLSS in
//! NVIDIA's driver), and whether it can run (`GpuFeature::DlssSuperResolution`).
//!
//! **Untested on supported hardware.** It is built, linked and run on a
//! machine without an RTX GPU, where it reports DLSS unavailable on both
//! Vulkan and Direct3D 12 and the frame is upscaled by FSR instead. Nobody
//! has seen it upscale yet.
//!
//! Why Vulkan: DLSS records its work into the application's command
//! buffer. wgpu hands out its Vulkan command buffers (in an encoder that
//! records nothing else) and the Vulkan handles of its textures, and lets
//! the engine add the instance and device extensions NGX asks for when it
//! creates them; it doesn't hand out its Direct3D 12 command lists. So with
//! the feature on, the window's GPU is opened on Vulkan with NGX's
//! extensions where Vulkan is among the backends (`vulkan_instance`,
//! `request_vulkan_device`); on Direct3D 12 DLSS is only detected.
//!
//! Each upscaled frame:
//! 1. a compute pass writes DLSS's inputs at the render size: the depth
//!    (one sample per pixel, reversed: 1 near), the motion (where each pixel
//!    was in the last frame, in UV: the camera's from the depth, plus moved
//!    models' own, as for the other temporal upscalers), and the tone mapped
//!    frame (sRGB-encoded when the window's format is sRGB, the perceptual
//!    values DLSS takes for a picture that isn't HDR);
//! 2. a raw Vulkan command buffer moves those images into the shader read
//!    layout, has NGX create the DLSS feature when the sizes changed, and
//!    evaluates it into an output image at the window's size; then moves
//!    the images back to the layouts wgpu tracked them in;
//! 3. a pass copies the output into the frame's output, where the UI goes on
//!    top.
//!
//! Its inputs follow DLSS's conventions: motion vectors at the render size
//! (`MVLowRes`), scaled to render pixels; the jitter in render pixels, the
//! same numbers FSR and MetalFX take; reversed depth (`DepthInverted`); a
//! reset on camera cuts, teleports and size changes. Textures are sampled
//! with the temporal upscalers' negative mip bias.
//!
//! Nothing of NVIDIA's is part of the engine: with the feature on, the
//! build reads the developer's own copy of the SDK (`PONKO_DLSS_SDK`),
//! generates the declarations used here into the build output and links
//! NGX's library from there (`build/dlss.rs`). The engine never ships or
//! downloads NVIDIA's DLSS runtime library, and never starts DLSS where NGX
//! says it isn't available.

/// Why DLSS can't run on `device` (`Err`), or `Ok`: asked of NGX on the
/// device (started and shut down again for the question).
#[cfg(windows)]
#[doc(hidden)]
pub fn support(device: &wgpu::Device) -> Result<(), &'static str> {
    // SAFETY: only reads the device behind wgpu's, for the duration of the
    // query; NGX is started and shut down on it inside.
    unsafe {
        if let Some(hal) = device.as_hal::<wgpu::hal::api::Vulkan>() {
            return vk::query(&hal);
        }
        let Some(hal) = device.as_hal::<wgpu::hal::api::Dx12>() else {
            return Err(NOT_VULKAN_OR_DIRECT3D12);
        };
        let raw = windows::core::Interface::as_raw(hal.raw_device());
        ngx_query_d3d12(raw)
    }
}

/// Elsewhere DLSS doesn't exist.
#[cfg(not(windows))]
#[doc(hidden)]
pub fn support(_: &wgpu::Device) -> Result<(), &'static str> {
    Err(NOT_WINDOWS)
}

/// The answer off Windows.
#[cfg_attr(windows, allow(dead_code))]
const NOT_WINDOWS: &str = "DLSS runs on Windows only (Vulkan or Direct3D 12)";
/// The answer on Windows for a device on another backend (GL).
#[cfg_attr(not(windows), allow(dead_code))]
const NOT_VULKAN_OR_DIRECT3D12: &str = "DLSS runs on Vulkan and Direct3D 12 only";
/// NGX's answers on a Vulkan or Direct3D 12 device.
#[cfg_attr(not(windows), allow(dead_code))]
const NGX_DIDNT_START: &str = "NVIDIA NGX didn't start on this GPU: not an NVIDIA RTX GPU, or no NGX in its driver";
#[cfg_attr(not(windows), allow(dead_code))]
const NO_CAPABILITIES: &str = "NVIDIA NGX gave no capabilities on this GPU";
#[cfg_attr(not(windows), allow(dead_code))]
const DENIED: &str = "NVIDIA's driver turned DLSS off for this application";
#[cfg_attr(not(windows), allow(dead_code))]
const NEEDS_NEWER_DRIVER: &str = "DLSS needs a newer NVIDIA driver";
#[cfg_attr(not(windows), allow(dead_code))]
const NOT_AVAILABLE: &str = "DLSS is not available on this GPU (it needs an NVIDIA RTX GPU)";

#[cfg(windows)]
#[allow(clippy::all, unsafe_op_in_unsafe_fn, unused_unsafe, dead_code)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ngx.rs"));
}

/// Whether an NGX call succeeded (NGX's failures all carry one prefix).
#[cfg(windows)]
fn ok(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

/// The folder NGX writes its logs to (it must be writable).
#[cfg(windows)]
fn data_path() -> Vec<u16> {
    std::env::temp_dir()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// The project identifier NGX is started with: `PONKO_DLSS_PROJECT_ID` (a
/// GUID-shaped ID a game gets for itself) where set, else the engine's.
#[cfg(windows)]
fn project_id() -> std::ffi::CString {
    const ENGINE: &str = "4b0d7c2e-91a6-4f3d-8e15-6c2a9f70b3d8";
    let id = std::env::var("PONKO_DLSS_PROJECT_ID").unwrap_or_else(|_| ENGINE.to_owned());
    std::ffi::CString::new(id).unwrap_or_else(|_| c"4b0d7c2e-91a6-4f3d-8e15-6c2a9f70b3d8".to_owned())
}

/// Starts NGX on the Direct3D 12 device `raw`, reads whether super sampling
/// is available, and shuts NGX down again.
///
/// # Safety
/// `raw` must be a live `ID3D12Device`.
#[cfg(windows)]
unsafe fn ngx_query_d3d12(raw: *mut std::ffi::c_void) -> Result<(), &'static str> {
    use generated::ngx::*;
    let path = data_path();
    // SAFETY: a live device, a NUL-terminated wide path and no feature
    // information; application ID 0 is NGX's for applications without an
    // NVIDIA ID.
    let init = unsafe { NVSDK_NGX_D3D12_Init(0, path.as_ptr(), raw, std::ptr::null(), NVSDK_NGX_Version_API) };
    if !ok(init) {
        return Err(NGX_DIDNT_START);
    }
    let mut params: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: NGX is started; it owns the parameter block, released below.
    unsafe {
        let answer = if ok(NVSDK_NGX_D3D12_GetCapabilityParameters(&mut params)) && !params.is_null() {
            let answer = availability(params);
            NVSDK_NGX_D3D12_DestroyParameters(params);
            answer
        } else {
            Err(NO_CAPABILITIES)
        };
        NVSDK_NGX_D3D12_Shutdown1(raw);
        answer
    }
}

/// What NGX's capability block `params` says of super sampling.
///
/// # Safety
/// `params` must be a live NGX parameter block.
#[cfg(windows)]
unsafe fn availability(params: *mut std::ffi::c_void) -> Result<(), &'static str> {
    use generated::ngx::*;
    let (mut available, mut needs_driver, mut init_result) = (0i32, 0i32, 0i32);
    // SAFETY: a live block; missing entries leave the zeros.
    unsafe {
        NVSDK_NGX_Parameter_GetI(
            params,
            NVSDK_NGX_Parameter_SuperSampling_Available.as_ptr(),
            &mut available,
        );
        NVSDK_NGX_Parameter_GetI(
            params,
            NVSDK_NGX_Parameter_SuperSampling_NeedsUpdatedDriver.as_ptr(),
            &mut needs_driver,
        );
        NVSDK_NGX_Parameter_GetI(
            params,
            NVSDK_NGX_Parameter_SuperSampling_FeatureInitResult.as_ptr(),
            &mut init_result,
        );
    }
    match (available != 0, needs_driver != 0, init_result != 0) {
        (true, _, true) => Ok(()),
        (true, _, false) => Err(DENIED),
        (false, true, _) => Err(NEEDS_NEWER_DRIVER),
        (false, false, _) => Err(NOT_AVAILABLE),
    }
}

/// What DLSS reads this frame (the same inputs as FSR). Off Windows the
/// stand-in takes it and reads none of it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct DlssInput<'a> {
    /// The tone mapped frame at the render size.
    pub color: &'a wgpu::Texture,
    /// The scene depth (multisampled or not, reversed: 1 near, 0 far).
    pub depth: &'a wgpu::TextureView,
    /// Moved models' own motion (backward, in UV), resolved.
    pub velocity: &'a wgpu::TextureView,
    /// The window's size: the output's.
    pub window: (u32, u32),
    pub output_format: wgpu::TextureFormat,
    /// The jittered camera, the same without jitter, and last frame's.
    pub jittered: glam::Mat4,
    pub current: glam::Mat4,
    pub previous: glam::Mat4,
    /// The jitter in render pixels (+x right, +y down).
    pub jitter: [f32; 2],
    /// Seconds since the last frame.
    pub delta_time: f32,
    /// Drop the history.
    pub reset: bool,
}

#[cfg(windows)]
pub(crate) use vk::{Dlss, request_vulkan_device, vulkan_instance};

/// Stand-in where the engine has no DLSS: never available, never on.
#[cfg(not(windows))]
#[derive(Default)]
pub(crate) struct Dlss;

#[cfg(not(windows))]
impl Dlss {
    #[doc(hidden)]
    pub fn usable(&mut self, _: &wgpu::Device) -> bool {
        false
    }
    #[doc(hidden)]
    pub fn prepare(&mut self, _: &wgpu::Device, _: &wgpu::Queue, _: Option<&DlssInput<'_>>) -> bool {
        false
    }
    #[doc(hidden)]
    pub fn record(&self, _: &wgpu::Device, _: &wgpu::TextureView, _: &mut impl Extend<wgpu::CommandBuffer>) {}
    #[doc(hidden)]
    pub fn tally_memory(&self, _: &mut crate::render::memory::MemoryTally) {}
}

/// DLSS's input pass: depth, motion and colour at the render size, in the
/// images and forms DLSS reads. `DEPTH` is the depth's texture type.
#[cfg_attr(not(windows), allow(dead_code))]
const INPUTS_SHADER: &str = r"
struct Inputs {
    // Jittered clip space back to the world (the depth was drawn jittered).
    inv_view_proj: mat4x4<f32>,
    // The camera now and last frame, without jitter.
    view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
    // width, height, then their inverses
    size: vec4<f32>,
    // x: sRGB-encode the colour
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> m: Inputs;
@group(0) @binding(1) var depth: DEPTH;
@group(0) @binding(2) var velocity: texture_2d<f32>;
@group(0) @binding(3) var color: texture_2d<f32>;
@group(0) @binding(4) var depth_out: texture_storage_2d<r32float, write>;
@group(0) @binding(5) var motion_out: texture_storage_2d<rg32float, write>;
@group(0) @binding(6) var color_out: texture_storage_2d<rgba16float, write>;
// DLSS's output: bound here so it is in the storage layout when DLSS
// writes it; never written by this pass.
@group(0) @binding(7) var output: texture_storage_2d<rgba16float, write>;

fn encode_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

@compute @workgroup_size(8, 8, 1)
fn cs_inputs(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<u32>(m.size.xy);
    if id.x >= size.x || id.y >= size.y {
        if id.x == 0xffffffffu {
            textureStore(output, vec2<i32>(0), vec4<f32>(0.0));
        }
        return;
    }
    let pixel = vec2<i32>(id.xy);
    let d = textureLoad(depth, pixel, 0);
    let uv = (vec2<f32>(pixel) + 0.5) * m.size.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let world = m.inv_view_proj * vec4<f32>(ndc, d, 1.0);
    let now = m.view_proj * world;
    let before = m.previous_view_proj * world;
    var motion = vec2<f32>(0.0);
    if now.w > 1e-6 && before.w > 1e-6 {
        let a = now.xy / now.w;
        let b = before.xy / before.w;
        motion = vec2<f32>((b.x - a.x) * 0.5, (a.y - b.y) * 0.5);
    }
    motion += textureLoad(velocity, pixel, 0).xy;
    textureStore(depth_out, pixel, vec4<f32>(d, 0.0, 0.0, 0.0));
    textureStore(motion_out, pixel, vec4<f32>(motion, 0.0, 0.0));
    var c = textureLoad(color, pixel, 0);
    if m.flags.x > 0.5 {
        c = vec4<f32>(encode_srgb(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0))), c.a);
    }
    textureStore(color_out, pixel, c);
}
";

/// Copies DLSS's output into the frame's output, pixel for pixel
/// (`fs_decode` undoes the input pass's sRGB encoding).
#[cfg_attr(not(windows), allow(dead_code))]
const COPY_SHADER: &str = r"
@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_copy(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(source, vec2<i32>(at.xy), 0).rgb, 1.0);
}

@fragment
fn fs_decode(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = clamp(textureLoad(source, vec2<i32>(at.xy), 0).rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(high, low, c <= vec3<f32>(0.04045)), 1.0);
}
";

/// The input pass's uniform (`Inputs` in [`INPUTS_SHADER`]).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[cfg_attr(not(windows), allow(dead_code))]
struct InputsUniform {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    previous_view_proj: [[f32; 4]; 4],
    size: [f32; 4],
    flags: [f32; 4],
}

/// The DLSS quality mode NGX is asked for at a render `scale` (render width
/// over window width): the mode whose render size is closest at or below
/// it, as `NVSDK_NGX_PerfQuality_Value` numbers (DLAA 5, Quality 2,
/// Balanced 1, Performance 0, Ultra Performance 3).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn quality_for_scale(scale: f32) -> u32 {
    match scale {
        s if s >= 0.99 => 5,
        s if s >= 0.66 => 2,
        s if s >= 0.57 => 1,
        s if s >= 0.49 => 0,
        _ => 3,
    }
}

#[cfg(windows)]
mod vk {
    use super::generated::ngx::*;
    use super::{DlssInput, InputsUniform, ok};
    use ash::vk::{self as raw, Handle};
    use std::ffi::{CStr, c_void};

    type Vulkan = wgpu::hal::api::Vulkan;

    /// The instance and device extensions NGX asks for (asked once; it
    /// needs no NGX start for this).
    fn required_extensions() -> Option<&'static (Vec<&'static CStr>, Vec<&'static CStr>)> {
        static EXTENSIONS: std::sync::OnceLock<Option<(Vec<&'static CStr>, Vec<&'static CStr>)>> =
            std::sync::OnceLock::new();
        EXTENSIONS
            .get_or_init(|| {
                let (mut instance_count, mut device_count) = (0u32, 0u32);
                let (mut instance, mut device): (*const *const std::ffi::c_char, *const *const std::ffi::c_char) =
                    (std::ptr::null(), std::ptr::null());
                // SAFETY: NGX fills the counts and points at its own static
                // arrays of NUL-terminated names, alive for the process.
                unsafe {
                    if !ok(NVSDK_NGX_VULKAN_RequiredExtensions(
                        &mut instance_count,
                        &mut instance,
                        &mut device_count,
                        &mut device,
                    )) {
                        return None;
                    }
                    let names = |list: *const *const std::ffi::c_char, count: u32| -> Vec<&'static CStr> {
                        if list.is_null() {
                            return Vec::new();
                        }
                        (0..count as usize)
                            .map(|i| *list.add(i))
                            .filter(|p| !p.is_null())
                            .map(|p| CStr::from_ptr(p))
                            .collect()
                    };
                    Some((names(instance, instance_count), names(device, device_count)))
                }
            })
            .as_ref()
    }

    /// A Vulkan-only wgpu instance with the instance extensions NGX asks
    /// for (those the system has), or `None` where Vulkan isn't among the
    /// backends asked for (`WGPU_BACKEND`), NGX gives no list, or Vulkan
    /// doesn't start: the caller then makes its usual instance.
    pub(crate) fn vulkan_instance() -> Option<wgpu::Instance> {
        let backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all());
        if !backends.contains(wgpu::Backends::VULKAN) {
            return None;
        }
        let wanted = required_extensions()?.0.clone();
        let descriptor = wgpu::hal::InstanceDescriptor {
            name: "ponko",
            flags: wgpu::InstanceFlags::from_env_or_default(),
            memory_budget_thresholds: Default::default(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
            telemetry: None,
            display: None,
        };
        let callback: Box<wgpu::hal::vulkan::CreateInstanceCallback<'static>> = Box::new(move |args| {
            // SAFETY: a query of the loader's extensions.
            let available = unsafe { args.entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
            for name in wanted {
                let offered = available
                    .iter()
                    .any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == name));
                if offered && !args.extensions.contains(&name) {
                    args.extensions.push(name);
                }
            }
        });
        // SAFETY: the callback only adds extensions the loader offers; the
        // instance is handed to wgpu whole.
        let hal = unsafe { wgpu::hal::vulkan::Instance::init_with_callback(&descriptor, Some(callback)) }.ok()?;
        // SAFETY: a freshly made Vulkan instance, owned by wgpu from here.
        Some(unsafe { wgpu::Instance::from_hal::<Vulkan>(hal) })
    }

    /// Opens `adapter`'s device with the device extensions NGX asks for
    /// (those the GPU has), for a Vulkan adapter; `None` elsewhere (the
    /// caller then opens it as usual).
    pub(crate) fn request_vulkan_device(
        adapter: &wgpu::Adapter,
        descriptor: &wgpu::DeviceDescriptor<'_>,
    ) -> Option<Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError>> {
        if adapter.get_info().backend != wgpu::Backend::Vulkan {
            return None;
        }
        let wanted = &required_extensions()?.1;
        // SAFETY: the adapter is wgpu's Vulkan one; the extensions added are
        // ones its physical device offers, and the opened device is handed
        // to wgpu with the same features, limits and hints.
        unsafe {
            let open = {
                let hal = adapter.as_hal::<Vulkan>()?;
                let instance = hal.shared_instance().raw_instance();
                let available = instance
                    .enumerate_device_extension_properties(hal.raw_physical_device())
                    .ok()?;
                let extra: Vec<&'static CStr> = wanted
                    .iter()
                    .copied()
                    .filter(|name| {
                        available
                            .iter()
                            .any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == *name))
                    })
                    .collect();
                let callback: Box<wgpu::hal::vulkan::CreateDeviceCallback<'static>> = Box::new(move |args| {
                    for name in extra {
                        if !args.extensions.contains(&name) {
                            args.extensions.push(name);
                        }
                    }
                });
                hal.open_with_callback(
                    descriptor.required_features,
                    &descriptor.required_limits,
                    &descriptor.memory_hints,
                    Some(callback),
                )
                .ok()?
            };
            Some(adapter.create_device_from_hal::<Vulkan>(open, descriptor))
        }
    }

    /// The raw handles NGX is started with: instance, physical device,
    /// device.
    fn handles(hal: &wgpu::hal::vulkan::Device) -> (u64, u64, u64) {
        (
            hal.shared_instance().raw_instance().handle().as_raw(),
            hal.raw_physical_device().as_raw(),
            hal.raw_device().handle().as_raw(),
        )
    }

    /// Starts NGX on the Vulkan device `(instance, physical, device)`.
    ///
    /// # Safety
    /// The handles must be live and belong together.
    unsafe fn start((instance, physical, device): (u64, u64, u64)) -> Result<(), &'static str> {
        let path = super::data_path();
        let id = super::project_id();
        // SAFETY: live handles, NUL-terminated strings, no loader entry
        // points (NGX finds them) and no feature information.
        let init = unsafe {
            NVSDK_NGX_VULKAN_Init_with_ProjectID(
                id.as_ptr(),
                NVSDK_NGX_ENGINE_TYPE_CUSTOM,
                c"0".as_ptr(),
                path.as_ptr(),
                instance,
                physical,
                device,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                NVSDK_NGX_Version_API,
            )
        };
        if ok(init) { Ok(()) } else { Err(super::NGX_DIDNT_START) }
    }

    /// Whether super sampling is available on `hal` (NGX started and shut
    /// down for the question).
    ///
    /// # Safety
    /// `hal` must be wgpu's live Vulkan device.
    #[doc(hidden)]
    pub unsafe fn query(hal: &wgpu::hal::vulkan::Device) -> Result<(), &'static str> {
        let handles = handles(hal);
        // SAFETY: wgpu's live device; NGX shut down again before returning.
        unsafe {
            start(handles)?;
            let mut caps: *mut c_void = std::ptr::null_mut();
            let answer = if ok(NVSDK_NGX_VULKAN_GetCapabilityParameters(&mut caps)) && !caps.is_null() {
                let answer = super::availability(caps);
                NVSDK_NGX_VULKAN_DestroyParameters(caps);
                answer
            } else {
                Err(super::NO_CAPABILITIES)
            };
            NVSDK_NGX_VULKAN_Shutdown1(handles.2);
            answer
        }
    }

    /// NGX started on the window's device, with its capability block and
    /// the parameter block DLSS is created and evaluated with.
    struct Session {
        device: wgpu::Device,
        raw: ash::Device,
        caps: *mut c_void,
        params: *mut c_void,
    }

    // SAFETY: the blocks are NGX's, used from the render thread only (the
    // renderer is moved between threads, never shared).
    unsafe impl Send for Session {}
    unsafe impl Sync for Session {}

    /// A created DLSS feature and what it was created for.
    struct Feature {
        handle: *mut c_void,
        render: (u32, u32),
        window: (u32, u32),
        quality: u32,
        hdr: bool,
    }

    // SAFETY: as `Session`'s.
    unsafe impl Send for Feature {}
    unsafe impl Sync for Feature {}

    /// DLSS's images: its inputs at the render size, its output at the
    /// window's.
    struct Images {
        render: (u32, u32),
        window: (u32, u32),
        depth: wgpu::Texture,
        motion: wgpu::Texture,
        color: wgpu::Texture,
        output: wgpu::Texture,
        views: [wgpu::TextureView; 4],
    }

    /// The input pass, made for one depth kind, and the copy pass for one
    /// output format.
    struct Passes {
        multisampled: bool,
        format: wgpu::TextureFormat,
        layout: wgpu::BindGroupLayout,
        inputs: wgpu::ComputePipeline,
        copy_layout: wgpu::BindGroupLayout,
        copy: wgpu::RenderPipeline,
    }

    /// What this frame's input pass reads.
    #[derive(PartialEq)]
    struct Sources {
        color: wgpu::Texture,
        depth: wgpu::TextureView,
        velocity: wgpu::TextureView,
    }

    /// This frame's evaluation settings.
    #[derive(Clone, Copy)]
    struct Frame {
        jitter: [f32; 2],
        reset: bool,
        delta_ms: f32,
    }

    /// The upscaler's state, kept by the 3D renderer.
    #[derive(Default)]
    pub(crate) struct Dlss {
        session: Option<Session>,
        /// Why it can't run here (asked once), printed once.
        failed: Option<&'static str>,
        /// The created feature (recording creates it, from a shared
        /// reference), and whether an evaluation failed.
        feature: std::sync::Mutex<Option<Feature>>,
        eval_failed: std::sync::atomic::AtomicBool,
        images: Option<Images>,
        passes: Option<Passes>,
        groups: Option<(Sources, wgpu::BindGroup, wgpu::BindGroup)>,
        uniform: Option<wgpu::Buffer>,
        /// The quality mode and HDR-ness this frame asks for.
        want: (u32, bool),
        frame: Option<Frame>,
    }

    impl Drop for Dlss {
        fn drop(&mut self) {
            let Some(session) = self.session.take() else {
                return;
            };
            // NGX releases a feature only once the GPU is done with it.
            crate::render::gpu_loss::poll(&session.device, wgpu::PollType::wait_indefinitely());
            // SAFETY: NGX's own handle and blocks, released once, then NGX
            // shut down on the device it was started on.
            unsafe {
                if let Some(feature) = self.feature.get_mut().ok().and_then(Option::take) {
                    NVSDK_NGX_VULKAN_ReleaseFeature(feature.handle);
                }
                NVSDK_NGX_VULKAN_DestroyParameters(session.params);
                NVSDK_NGX_VULKAN_DestroyParameters(session.caps);
                NVSDK_NGX_VULKAN_Shutdown1(session.raw.handle().as_raw());
            }
        }
    }

    impl Dlss {
        /// Whether DLSS can run on `device` (NGX is started on it the first
        /// time and kept). The reason it can't is printed once.
        #[doc(hidden)]
        pub fn usable(&mut self, device: &wgpu::Device) -> bool {
            if self.eval_failed.load(std::sync::atomic::Ordering::Acquire) && self.failed.is_none() {
                self.failed = Some("DLSS failed to evaluate");
            }
            if self.failed.is_some() {
                return false;
            }
            if self.session.is_some() {
                return true;
            }
            match Self::open(device) {
                Ok(session) => {
                    self.session = Some(session);
                    true
                }
                Err(reason) => {
                    ponko_base::say!(Warn, "DLSS is off: {reason}; FSR upscales instead");
                    self.failed = Some(reason);
                    false
                }
            }
        }

        fn open(device: &wgpu::Device) -> Result<Session, &'static str> {
            // SAFETY: wgpu's live Vulkan device; NGX is started on it and
            // shut down again on failure (or when the upscaler is dropped).
            unsafe {
                let Some(hal) = device.as_hal::<Vulkan>() else {
                    return Err("DLSS upscales on Vulkan only (this GPU runs another backend)");
                };
                let handles = handles(&hal);
                start(handles)?;
                let shut = |reason| {
                    NVSDK_NGX_VULKAN_Shutdown1(handles.2);
                    Err(reason)
                };
                let mut caps: *mut c_void = std::ptr::null_mut();
                if !ok(NVSDK_NGX_VULKAN_GetCapabilityParameters(&mut caps)) || caps.is_null() {
                    return shut(super::NO_CAPABILITIES);
                }
                if let Err(reason) = super::availability(caps) {
                    NVSDK_NGX_VULKAN_DestroyParameters(caps);
                    return shut(reason);
                }
                let mut params: *mut c_void = std::ptr::null_mut();
                if !ok(NVSDK_NGX_VULKAN_AllocateParameters(&mut params)) || params.is_null() {
                    NVSDK_NGX_VULKAN_DestroyParameters(caps);
                    return shut("NVIDIA NGX gave no parameter block");
                }
                Ok(Session {
                    device: device.clone(),
                    raw: hal.raw_device().clone(),
                    caps,
                    params,
                })
            }
        }

        /// Whether DLSS takes a `render`-sized frame for a `window`-sized
        /// output in `quality` mode: within the render sizes NGX reports for
        /// that mode.
        fn takes(&self, quality: u32, render: (u32, u32), window: (u32, u32)) -> bool {
            let Some(session) = &self.session else {
                return false;
            };
            type Settings = unsafe extern "C" fn(*mut c_void) -> u32;
            // SAFETY: NGX's capability block; its optimal-settings callback
            // reads the sizes and mode set on it and writes the render sizes.
            unsafe {
                let caps = session.caps;
                let mut callback: *mut c_void = std::ptr::null_mut();
                NVSDK_NGX_Parameter_GetVoidPointer(
                    caps,
                    NVSDK_NGX_Parameter_DLSSOptimalSettingsCallback.as_ptr(),
                    &mut callback,
                );
                if callback.is_null() {
                    return false;
                }
                NVSDK_NGX_Parameter_SetUI(caps, NVSDK_NGX_Parameter_Width.as_ptr(), window.0);
                NVSDK_NGX_Parameter_SetUI(caps, NVSDK_NGX_Parameter_Height.as_ptr(), window.1);
                NVSDK_NGX_Parameter_SetI(caps, NVSDK_NGX_Parameter_PerfQualityValue.as_ptr(), quality as i32);
                NVSDK_NGX_Parameter_SetI(caps, NVSDK_NGX_Parameter_RTXValue.as_ptr(), 0);
                let settings: Settings = std::mem::transmute::<*mut c_void, Settings>(callback);
                if !ok(settings(caps)) {
                    return false;
                }
                let get = |name: &CStr| {
                    let mut v = 0u32;
                    NVSDK_NGX_Parameter_GetUI(caps, name.as_ptr(), &mut v);
                    v
                };
                let optimal = (get(NVSDK_NGX_Parameter_OutWidth), get(NVSDK_NGX_Parameter_OutHeight));
                if optimal.0 == 0 || optimal.1 == 0 {
                    return false;
                }
                let or = |v: u32, d: u32| if v == 0 { d } else { v };
                let low = (
                    or(get(NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Min_Render_Width), optimal.0),
                    or(get(NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Min_Render_Height), optimal.1),
                );
                let high = (
                    or(get(NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Max_Render_Width), optimal.0),
                    or(get(NVSDK_NGX_Parameter_DLSS_Get_Dynamic_Max_Render_Height), optimal.1),
                );
                (low.0..=high.0).contains(&render.0) && (low.1..=high.1).contains(&render.1)
            }
        }

        /// Makes (or keeps) everything for this frame's `input`, or turns it
        /// off with `None`. Returns whether it upscales this frame.
        #[doc(hidden)]
        pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: Option<&DlssInput<'_>>) -> bool {
            self.frame = None;
            let Some(input) = input else {
                return false;
            };
            if !self.usable(device) {
                return false;
            }
            let render = (input.color.width(), input.color.height());
            let window = input.window;
            let quality = super::quality_for_scale(render.0 as f32 / window.0.max(1) as f32);
            let hdr = !input.output_format.is_srgb()
                && input.output_format != wgpu::TextureFormat::Bgra8Unorm
                && input.output_format != wgpu::TextureFormat::Rgba8Unorm;
            let fresh = self.feature.get_mut().map_or(true, |f| {
                f.as_ref()
                    .is_none_or(|f| f.render != render || f.window != window || f.quality != quality || f.hdr != hdr)
            });
            if fresh && !self.takes(quality, render, window) {
                if self.failed.is_none() {
                    ponko_base::say!(
                        Warn,
                        "DLSS doesn't take a {}x{} frame for {}x{}: FSR upscales instead",
                        render.0,
                        render.1,
                        window.0,
                        window.1
                    );
                    self.failed = Some("DLSS doesn't take this render scale");
                }
                return false;
            }
            self.want = (quality, hdr);
            let multisampled = input.depth.texture().sample_count() > 1;
            if self
                .passes
                .as_ref()
                .is_none_or(|p| p.multisampled != multisampled || p.format != input.output_format)
            {
                self.passes = Some(Passes::new(device, multisampled, input.output_format));
                self.groups = None;
            }
            if self
                .images
                .as_ref()
                .is_none_or(|i| i.render != render || i.window != window)
            {
                self.images = Some(Images::new(device, render, window));
                self.groups = None;
            }
            let uniform = self
                .uniform
                .get_or_insert_with(|| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("dlss inputs"),
                        size: std::mem::size_of::<InputsUniform>() as u64,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                })
                .clone();
            let sources = Sources {
                color: input.color.clone(),
                depth: input.depth.clone(),
                velocity: input.velocity.clone(),
            };
            if self.groups.as_ref().is_none_or(|g| g.0 != sources) {
                let (Some(p), Some(i)) = (&self.passes, &self.images) else {
                    return false;
                };
                let color = sources.color.create_view(&Default::default());
                use wgpu::BindingResource::TextureView as T;
                let resources = [
                    uniform.as_entire_binding(),
                    T(&sources.depth),
                    T(&sources.velocity),
                    T(&color),
                    T(&i.views[0]),
                    T(&i.views[1]),
                    T(&i.views[2]),
                    T(&i.views[3]),
                ];
                let entries: Vec<_> = resources
                    .into_iter()
                    .enumerate()
                    .map(|(n, resource)| wgpu::BindGroupEntry {
                        binding: n as u32,
                        resource,
                    })
                    .collect();
                let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("dlss inputs"),
                    layout: &p.layout,
                    entries: &entries,
                });
                let copy = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("dlss copy"),
                    layout: &p.copy_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: T(&i.views[3]),
                    }],
                });
                self.groups = Some((sources, inputs, copy));
            }
            let (w, h) = (render.0.max(1) as f32, render.1.max(1) as f32);
            let u = InputsUniform {
                inv_view_proj: input.jittered.inverse().to_cols_array_2d(),
                view_proj: input.current.to_cols_array_2d(),
                previous_view_proj: input.previous.to_cols_array_2d(),
                size: [w, h, 1.0 / w, 1.0 / h],
                flags: [if input.output_format.is_srgb() { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            };
            queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&u));
            self.frame = Some(Frame {
                jitter: input.jitter,
                reset: input.reset,
                delta_ms: input.delta_time.clamp(0.0, 1.0) * 1000.0,
            });
            true
        }

        /// Records this frame's upscaling, ending in `view` (the frame's
        /// output), as command buffers to submit in order. Nothing while it
        /// is off.
        #[doc(hidden)]
        pub fn record(
            &self,
            device: &wgpu::Device,
            view: &wgpu::TextureView,
            buffers: &mut impl Extend<wgpu::CommandBuffer>,
        ) {
            let (Some(frame), Some(p), Some(i), Some(g), Some(_)) =
                (self.frame, &self.passes, &self.images, &self.groups, &self.session)
            else {
                return;
            };
            // 1. The inputs.
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dlss inputs"),
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("dlss inputs"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&p.inputs);
                pass.set_bind_group(0, &g.1, &[]);
                pass.dispatch_workgroups(i.render.0.div_ceil(8), i.render.1.div_ceil(8), 1);
            }
            buffers.extend([encoder.finish()]);
            // 2. DLSS itself, in a raw command buffer.
            let mut raw = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("dlss") });
            if !self.evaluate(&mut raw, frame) {
                return;
            }
            buffers.extend([raw.finish()]);
            // 3. The copy into the frame's output.
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dlss copy"),
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dlss copy"),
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
                pass.set_pipeline(&p.copy);
                pass.set_bind_group(0, &g.2, &[]);
                pass.draw(0..3, 0..1);
            }
            buffers.extend([encoder.finish()]);
        }

        /// Records DLSS's evaluation (and, for new sizes, its creation) into
        /// the raw-only `encoder`. `false` when NGX refused: DLSS stops for
        /// good (FSR takes over) and the frame shows what the stretch drew.
        fn evaluate(&self, encoder: &mut wgpu::CommandEncoder, frame: Frame) -> bool {
            let (Some(session), Some(i), Ok(mut feature)) = (&self.session, &self.images, self.feature.lock()) else {
                return false;
            };
            let (quality, hdr) = self.want;
            let stale = feature
                .as_ref()
                .is_some_and(|f| f.render != i.render || f.window != i.window || f.quality != quality || f.hdr != hdr);
            if stale {
                // A new size or mode: the old feature goes once the GPU is
                // done with it (rare: a resize or a settings change).
                crate::render::gpu_loss::poll(&session.device, wgpu::PollType::wait_indefinitely());
                if let Some(old) = feature.take() {
                    // SAFETY: NGX's handle, unused by any pending work.
                    unsafe { NVSDK_NGX_VULKAN_ReleaseFeature(old.handle) };
                }
            }
            // SAFETY: the textures are wgpu's Vulkan ones, alive for this
            // submission; their layouts are the ones wgpu tracked them in
            // after the input pass (storage: GENERAL; the colour read there:
            // SHADER_READ_ONLY_OPTIMAL), changed for DLSS and changed back.
            // The command buffer is a raw-only encoder's, begun by wgpu.
            unsafe {
                let raw_image = |t: &wgpu::Texture| t.as_hal::<Vulkan>().map(|h| h.raw_handle());
                let raw_view = |v: &wgpu::TextureView| v.as_hal::<Vulkan>().map(|h| h.raw_handle());
                let (Some(depth), Some(motion), Some(color), Some(output)) = (
                    raw_image(&i.depth),
                    raw_image(&i.motion),
                    raw_image(&i.color),
                    raw_image(&i.output),
                ) else {
                    return false;
                };
                let (Some(depth_view), Some(motion_view), Some(color_view), Some(output_view)) = (
                    raw_view(&i.views[0]),
                    raw_view(&i.views[1]),
                    raw_view(&i.views[2]),
                    raw_view(&i.views[3]),
                ) else {
                    return false;
                };
                let resource =
                    |view: raw::ImageView, image: raw::Image, format: raw::Format, size: (u32, u32), write| {
                        ResourceVk {
                            info: ImageViewInfo {
                                view: view.as_raw(),
                                image: image.as_raw(),
                                aspect: raw::ImageAspectFlags::COLOR.as_raw(),
                                base_mip: 0,
                                mips: 1,
                                base_layer: 0,
                                layers: 1,
                                format: format.as_raw(),
                                width: size.0,
                                height: size.1,
                            },
                            kind: NVSDK_NGX_RESOURCE_VK_TYPE_VK_IMAGEVIEW,
                            read_write: write,
                        }
                    };
                let mut depth_r = resource(depth_view, depth, raw::Format::R32_SFLOAT, i.render, false);
                let mut motion_r = resource(motion_view, motion, raw::Format::R32G32_SFLOAT, i.render, false);
                let mut color_r = resource(color_view, color, raw::Format::R16G16B16A16_SFLOAT, i.render, false);
                let mut output_r = resource(output_view, output, raw::Format::R16G16B16A16_SFLOAT, i.window, true);
                let inputs = [depth, motion, color];
                let params = session.params;
                let device_handle = session.raw.handle().as_raw();
                let mut created = feature.as_ref().map(|f| f.handle);
                let mut evaluated = false;
                encoder.as_hal_mut::<Vulkan, _, _>(|hal| {
                    let Some(hal) = hal else { return };
                    let cmd = hal.raw_handle();
                    barriers(
                        &session.raw,
                        cmd,
                        &inputs,
                        raw::ImageLayout::GENERAL,
                        raw::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    );
                    if created.is_none() {
                        let set_ui = |name: &CStr, v: u32| NVSDK_NGX_Parameter_SetUI(params, name.as_ptr(), v);
                        let set_i = |name: &CStr, v: i32| NVSDK_NGX_Parameter_SetI(params, name.as_ptr(), v);
                        set_ui(NVSDK_NGX_Parameter_CreationNodeMask, 1);
                        set_ui(NVSDK_NGX_Parameter_VisibilityNodeMask, 1);
                        set_ui(NVSDK_NGX_Parameter_Width, i.render.0);
                        set_ui(NVSDK_NGX_Parameter_Height, i.render.1);
                        set_ui(NVSDK_NGX_Parameter_OutWidth, i.window.0);
                        set_ui(NVSDK_NGX_Parameter_OutHeight, i.window.1);
                        set_i(NVSDK_NGX_Parameter_PerfQualityValue, quality as i32);
                        let flags = NVSDK_NGX_DLSS_Feature_Flags_MVLowRes
                            | NVSDK_NGX_DLSS_Feature_Flags_DepthInverted
                            | if hdr { NVSDK_NGX_DLSS_Feature_Flags_IsHDR } else { 0 };
                        set_i(NVSDK_NGX_Parameter_DLSS_Feature_Create_Flags, flags as i32);
                        set_i(NVSDK_NGX_Parameter_DLSS_Enable_Output_Subrects, 0);
                        let mut handle: *mut c_void = std::ptr::null_mut();
                        if ok(NVSDK_NGX_VULKAN_CreateFeature1(
                            device_handle,
                            cmd.as_raw(),
                            NVSDK_NGX_Feature_SuperSampling,
                            params,
                            &mut handle,
                        )) && !handle.is_null()
                        {
                            created = Some(handle);
                        }
                    }
                    if let Some(handle) = created {
                        let set_ptr = |name: &CStr, v: *mut ResourceVk| {
                            NVSDK_NGX_Parameter_SetVoidPointer(params, name.as_ptr(), v.cast())
                        };
                        set_ptr(NVSDK_NGX_Parameter_Color, &mut color_r);
                        set_ptr(NVSDK_NGX_Parameter_Output, &mut output_r);
                        set_ptr(NVSDK_NGX_Parameter_Depth, &mut depth_r);
                        set_ptr(NVSDK_NGX_Parameter_MotionVectors, &mut motion_r);
                        let set_f = |name: &CStr, v: f32| NVSDK_NGX_Parameter_SetF(params, name.as_ptr(), v);
                        set_f(NVSDK_NGX_Parameter_Jitter_Offset_X, frame.jitter[0]);
                        set_f(NVSDK_NGX_Parameter_Jitter_Offset_Y, frame.jitter[1]);
                        // Motion is in UV: render pixels are UV times the size.
                        set_f(NVSDK_NGX_Parameter_MV_Scale_X, i.render.0 as f32);
                        set_f(NVSDK_NGX_Parameter_MV_Scale_Y, i.render.1 as f32);
                        set_f(NVSDK_NGX_Parameter_DLSS_Pre_Exposure, 1.0);
                        set_f(NVSDK_NGX_Parameter_DLSS_Exposure_Scale, 1.0);
                        set_f(NVSDK_NGX_Parameter_FrameTimeDeltaInMsec, frame.delta_ms);
                        NVSDK_NGX_Parameter_SetI(params, NVSDK_NGX_Parameter_Reset.as_ptr(), i32::from(frame.reset));
                        NVSDK_NGX_Parameter_SetUI(
                            params,
                            NVSDK_NGX_Parameter_DLSS_Render_Subrect_Dimensions_Width.as_ptr(),
                            i.render.0,
                        );
                        NVSDK_NGX_Parameter_SetUI(
                            params,
                            NVSDK_NGX_Parameter_DLSS_Render_Subrect_Dimensions_Height.as_ptr(),
                            i.render.1,
                        );
                        NVSDK_NGX_Parameter_SetVoidPointer(
                            params,
                            NVSDK_NGX_Parameter_DLSS_Input_Bias_Current_Color_Mask.as_ptr(),
                            std::ptr::null_mut(),
                        );
                        evaluated = ok(NVSDK_NGX_VULKAN_EvaluateFeature_C(
                            cmd.as_raw(),
                            handle,
                            params,
                            std::ptr::null_mut(),
                        ));
                    }
                    barriers(
                        &session.raw,
                        cmd,
                        &inputs,
                        raw::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        raw::ImageLayout::GENERAL,
                    );
                });
                if feature.is_none()
                    && let Some(handle) = created
                {
                    *feature = Some(Feature {
                        handle,
                        render: i.render,
                        window: i.window,
                        quality,
                        hdr,
                    });
                }
                if !evaluated {
                    ponko_base::say!(Warn, "DLSS failed to evaluate: FSR upscales instead");
                    self.eval_failed.store(true, std::sync::atomic::Ordering::Release);
                    // Keep the session for the drop's orderly shutdown, but
                    // never use it again.
                }
                evaluated
            }
        }

        /// Counts its images as frame targets (NGX's own working memory
        /// isn't reported to the engine).
        #[doc(hidden)]
        pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
            if let Some(i) = &self.images {
                for (texture, label) in [
                    (&i.depth, "dlss depth"),
                    (&i.motion, "dlss motion"),
                    (&i.color, "dlss colour"),
                    (&i.output, "dlss output"),
                ] {
                    t.texture(crate::render::memory::MemoryClass::FrameTargets, label, texture);
                }
            }
        }
    }

    /// Moves `images` (single-mip colour images) from layout `from` to `to`,
    /// after everything before (and before everything after) in the queue:
    /// wgpu records no barriers around raw command buffers.
    ///
    /// # Safety
    /// `cmd` must be recording; the images must be in `from`.
    unsafe fn barriers(
        device: &ash::Device,
        cmd: raw::CommandBuffer,
        images: &[raw::Image],
        from: raw::ImageLayout,
        to: raw::ImageLayout,
    ) {
        let range = raw::ImageSubresourceRange::default()
            .aspect_mask(raw::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let all = raw::AccessFlags::MEMORY_READ | raw::AccessFlags::MEMORY_WRITE;
        let barriers: Vec<raw::ImageMemoryBarrier<'_>> = images
            .iter()
            .map(|&image| {
                raw::ImageMemoryBarrier::default()
                    .src_access_mask(all)
                    .dst_access_mask(all)
                    .old_layout(from)
                    .new_layout(to)
                    .src_queue_family_index(raw::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(raw::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(range)
            })
            .collect();
        let memory = [raw::MemoryBarrier::default().src_access_mask(all).dst_access_mask(all)];
        // SAFETY: as the caller promises.
        unsafe {
            device.cmd_pipeline_barrier(
                cmd,
                raw::PipelineStageFlags::ALL_COMMANDS,
                raw::PipelineStageFlags::ALL_COMMANDS,
                raw::DependencyFlags::empty(),
                &memory,
                &[],
                &barriers,
            );
        }
    }

    impl Images {
        fn new(device: &wgpu::Device, render: (u32, u32), window: (u32, u32)) -> Self {
            let image = |label, size: (u32, u32), format| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0.max(1),
                        height: size.1.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            };
            use wgpu::TextureFormat as F;
            let depth = image("dlss depth", render, F::R32Float);
            let motion = image("dlss motion", render, F::Rg32Float);
            let color = image("dlss colour", render, F::Rgba16Float);
            let output = image("dlss output", window, F::Rgba16Float);
            let view = |t: &wgpu::Texture| t.create_view(&Default::default());
            let views = [view(&depth), view(&motion), view(&color), view(&output)];
            Self {
                render,
                window,
                depth,
                motion,
                color,
                output,
                views,
            }
        }
    }

    impl Passes {
        fn new(device: &wgpu::Device, multisampled: bool, format: wgpu::TextureFormat) -> Self {
            let texture = |binding, sample_type, multisampled| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                },
                count: None,
            };
            let storage = |binding, format| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            };
            let unfiltered = wgpu::TextureSampleType::Float { filterable: false };
            use wgpu::TextureFormat as F;
            let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("dlss inputs"),
                entries: &[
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
                    texture(1, wgpu::TextureSampleType::Depth, multisampled),
                    texture(2, unfiltered, false),
                    texture(3, unfiltered, false),
                    storage(4, F::R32Float),
                    storage(5, F::Rg32Float),
                    storage(6, F::Rgba16Float),
                    storage(7, F::Rgba16Float),
                ],
            });
            let depth_type = if multisampled {
                "texture_depth_multisampled_2d"
            } else {
                "texture_depth_2d"
            };
            let module = crate::render::shader_code::ShaderCode::new(
                &device,
                Some("dlss inputs"),
                super::INPUTS_SHADER.replace("DEPTH", depth_type),
            );
            let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("dlss inputs"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let inputs = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("dlss inputs"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("cs_inputs"),
                compilation_options: Default::default(),
                cache: None,
            });
            let copy_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("dlss copy"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: unfiltered,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
            let copy_module =
                crate::render::shader_code::ShaderCode::new(&device, Some("dlss copy"), super::COPY_SHADER);
            let copy_pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("dlss copy"),
                bind_group_layouts: &[Some(&copy_layout)],
                immediate_size: 0,
            });
            let copy = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("dlss copy"),
                layout: Some(&copy_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &copy_module,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &copy_module,
                    entry_point: Some(if format.is_srgb() { "fs_decode" } else { "fs_copy" }),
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
            Self {
                multisampled,
                format,
                layout,
                inputs,
                copy_layout,
                copy,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source).expect("the shader parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the shader validates");
    }

    #[test]
    fn the_input_and_copy_shaders_parse_and_validate() {
        validate(&super::INPUTS_SHADER.replace("DEPTH", "texture_depth_2d"));
        validate(&super::INPUTS_SHADER.replace("DEPTH", "texture_depth_multisampled_2d"));
        validate(super::COPY_SHADER);
    }

    #[test]
    fn render_scales_map_to_dlss_quality_modes() {
        assert_eq!(super::quality_for_scale(1.0), 5, "DLAA");
        assert_eq!(super::quality_for_scale(0.67), 2, "Quality");
        assert_eq!(super::quality_for_scale(0.58), 1, "Balanced");
        assert_eq!(super::quality_for_scale(0.5), 0, "Performance");
        assert_eq!(super::quality_for_scale(1.0 / 3.0), 3, "Ultra Performance");
    }

    /// What each machine must answer, and that asking never fails or
    /// crashes. On Windows with Direct3D 12 (`WGPU_BACKEND=dx12`) this runs
    /// `support` and `ngx_query_d3d12`; on Vulkan (`WGPU_BACKEND=vulkan`)
    /// `support` and `vk::query`: NGX is started on the device behind wgpu's,
    /// asked and shut down. Without an NVIDIA RTX GPU (as this project's
    /// test machines) NGX doesn't start, so the block that reads its
    /// capability parameters runs only on an RTX GPU. On GL the answer comes
    /// before NGX; off Windows there is no unsafe code.
    #[test]
    fn asking_for_dlss_answers_without_crashing() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        let answer = support(&gpu.device);
        eprintln!("DLSS on {} ({:?}): {answer:?}", gpu.info.name, gpu.info.backend);
        if cfg!(not(windows)) {
            assert_eq!(answer, Err(NOT_WINDOWS));
        } else if !matches!(gpu.info.backend, wgpu::Backend::Dx12 | wgpu::Backend::Vulkan) {
            assert_eq!(answer, Err(NOT_VULKAN_OR_DIRECT3D12));
        } else {
            let ngx_answers = [
                Ok(()),
                Err(NGX_DIDNT_START),
                Err(NO_CAPABILITIES),
                Err(DENIED),
                Err(NEEDS_NEWER_DRIVER),
                Err(NOT_AVAILABLE),
            ];
            assert!(ngx_answers.contains(&answer), "not one of NGX's answers: {answer:?}");
        }
    }

    /// Asking twice on the same device works: NGX is shut down after each
    /// query, so the second start finds it as the first did.
    #[test]
    fn asking_for_dlss_twice_gives_the_same_answer() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        assert_eq!(support(&gpu.device), support(&gpu.device));
    }

    /// With the feature, the window's GPU is opened on Vulkan with the
    /// extensions NGX asks for (those the system offers): the instance and
    /// device open, or step aside (`None`) so the usual ones are made, and
    /// a device opened this way works as wgpu's own.
    #[cfg(windows)]
    #[test]
    fn vulkan_with_ngx_extensions_opens_or_steps_aside() {
        crate::render::render_test_support::take_gpu_place();
        let Some(instance) = vulkan_instance() else {
            eprintln!("no Vulkan instance with NGX's extensions here: the usual instance is made");
            return;
        };
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("no Vulkan adapter here");
            return;
        };
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Vulkan);
        let descriptor = wgpu::DeviceDescriptor::default();
        let Some(opened) = request_vulkan_device(&adapter, &descriptor) else {
            eprintln!("NGX lists no device extensions here: the usual device is opened");
            return;
        };
        let (device, queue) = opened.expect("a Vulkan device with NGX's extensions");
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, &[1; 16]);
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        eprintln!("DLSS on this Vulkan device: {:?}", support(&device));
    }

    /// The upscaler on a GPU without DLSS: not usable, nothing prepared or
    /// recorded, and dropping it is harmless.
    #[test]
    fn without_dlss_the_upscaler_stays_off() {
        let Some(gpu) = crate::render::render_test_support::gpu() else {
            return;
        };
        // The stand-in off Windows is a unit struct; on Windows it is not.
        #[cfg_attr(not(windows), allow(clippy::default_constructed_unit_structs))]
        let mut dlss = super::Dlss::default();
        if super::support(&gpu.device).is_ok() {
            eprintln!("DLSS available on {}: nothing to check here", gpu.info.name);
            return;
        }
        assert!(!dlss.usable(&gpu.device));
        assert!(!dlss.prepare(&gpu.device, &gpu.queue, None));
    }
}
