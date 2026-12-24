//! Apple's MetalFX upscalers (`Upscaler::MetalFxSpatial`,
//! `Upscaler::MetalFxTemporal`): the 3D frame, tone mapped at the render
//! size, scaled to the window's size by the system's scaler instead of the
//! engine's own stretch or temporal upscaler.
//!
//! MetalFX works on Metal objects, so it records into a command buffer of
//! its own (wgpu doesn't allow raw commands in an encoder that records wgpu
//! ones), submitted between the 3D passes and the UI that goes on top. Its
//! output is a texture the engine makes for it; one small pass copies that
//! into the frame's output, where the UI is then drawn at full resolution.
//!
//! The temporal scaler also reads each pixel's motion and depth: a small
//! pass before it writes both in the form MetalFX takes (see
//! [`MOTION_SHADER`]), from the frame's depth, its camera matrices and the
//! moved models' own motion vectors.
//!
//! Only macOS has it: everywhere else [`PlatformUpscale`] never runs, and
//! the frame is stretched as with `Upscaler::Bilinear`.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use macos::{INTERPOLATION_OUTPUT_USAGE, make_metal_texture, pixel_format};
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use macos::{PlatformUpscale, interpolation_support, spatial_support, temporal_support};

/// Stand-in where MetalFX doesn't exist: nothing is ever made or recorded.
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
#[doc(hidden)]
pub struct PlatformUpscale;

#[cfg(not(target_os = "macos"))]
impl PlatformUpscale {
    /// Never on: the frame is stretched as with `Upscaler::Bilinear`.
    #[doc(hidden)]
    pub fn prepare(
        &mut self,
        _: &wgpu::Device,
        _: &wgpu::Queue,
        _: Option<FrameInput<'_>>,
        _: Option<MotionInput<'_>>,
    ) -> bool {
        false
    }

    /// Never on.
    #[doc(hidden)]
    pub fn motion_on(&self) -> bool {
        false
    }

    /// No generated frames.
    pub(crate) fn take_interpolation_gpu(&self) -> (f64, u32) {
        (0.0, 0)
    }

    #[doc(hidden)]
    pub fn interpolate(&mut self, _: &wgpu::Device, _: &InterpolateInput<'_>) -> Option<wgpu::CommandBuffer> {
        None
    }

    /// Nothing to record.
    #[doc(hidden)]
    pub fn record(&self, _: &wgpu::Device, _: &wgpu::TextureView, _: &mut Vec<wgpu::CommandBuffer>) {}

    /// Nothing held.
    #[doc(hidden)]
    pub fn tally_memory(&self, _: &mut crate::render::memory::MemoryTally) {}
}

/// Why the spatial scaler can't run here (`Err`), or `Ok`.
#[cfg(not(target_os = "macos"))]
#[doc(hidden)]
pub fn spatial_support(_: &wgpu::Device) -> Result<(), &'static str> {
    Err("MetalFX exists only on macOS")
}

/// Why the temporal scaler can't run here (`Err`), or the render scales
/// it supports.
#[cfg(not(target_os = "macos"))]
#[doc(hidden)]
pub fn temporal_support(_: &wgpu::Device) -> Result<(f32, f32), &'static str> {
    Err("MetalFX exists only on macOS")
}

/// Why frame interpolation can't run here (`Err`), or `Ok`.
#[cfg(not(target_os = "macos"))]
#[doc(hidden)]
pub fn interpolation_support(_: &wgpu::Device) -> Result<(), &'static str> {
    Err("MetalFX frame interpolation exists only on macOS")
}

/// What the scaler reads and writes this frame.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[doc(hidden)]
pub struct FrameInput<'a> {
    /// The tone mapped frame at the render size.
    pub input: &'a wgpu::Texture,
    /// The window's size: the output's.
    pub window: (u32, u32),
    /// The format of the frame's output (the window's, or HDR output's
    /// frame image).
    pub output_format: wgpu::TextureFormat,
    /// The temporal scaler (it reads this frame's [`MotionInput`]) or the
    /// spatial one.
    pub temporal: bool,
}

/// What the motion pass reads, for the temporal scaler and frame
/// interpolation: the frame's depth and moved models' motion, and the
/// cameras the motion of the rest comes from.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[doc(hidden)]
pub struct MotionInput<'a> {
    /// The scene depth the frame was drawn with (multisampled, reversed:
    /// 1 near, 0 far).
    pub depth: &'a wgpu::TextureView,
    /// Moved models' own motion (backward, in UV), resolved.
    pub velocity: &'a wgpu::TextureView,
    /// The jittered camera the frame was drawn with, the same without the
    /// jitter, and last frame's (unjittered).
    pub jittered: glam::Mat4,
    pub current: glam::Mat4,
    pub previous: glam::Mat4,
    /// The frame's jitter in render pixels (+x right, +y down).
    pub jitter: [f32; 2],
    /// Drop the history (first frame, a camera cut, a teleport, a resize).
    pub reset: bool,
    /// How much see-through surfaces changed each pixel, 0 to 1 (the
    /// renderer's reactive mask, one 8-bit channel at the render size),
    /// where the renderer makes one.
    pub reactive: Option<&'a wgpu::Texture>,
}

/// The camera a frame was drawn with, as frame interpolation reads it.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[doc(hidden)]
pub struct CameraInput {
    pub near: f32,
    pub far: f32,
    /// The vertical field of view, in degrees.
    pub fov_y_degrees: f32,
    /// Width over height.
    pub aspect: f32,
}

/// One generated frame's inputs: the 3D pictures of the last and this
/// frame and this frame's UI (all at the window's size), where the result
/// goes, the camera, the time between the two frames, and whether to drop
/// the interpolator's history.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[doc(hidden)]
pub struct InterpolateInput<'a> {
    pub previous: &'a wgpu::Texture,
    pub current: &'a wgpu::Texture,
    pub ui: &'a wgpu::Texture,
    pub output: &'a wgpu::Texture,
    pub camera: CameraInput,
    pub delta_time: f32,
    pub reset: bool,
}

/// The pass copying the scaler's output into the frame's output, pixel for
/// pixel (`textureLoad`, so no filtering and no format restrictions).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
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
";

/// The motion and depth the temporal scaler (and frame interpolation)
/// read, one value per render pixel: where the pixel was in the last frame,
/// as `earlier - now` in UV (+y down; MetalFX's `motionVectorScale` is the
/// render size, which makes that pixels), and the depth of its first
/// sample. The camera's motion is worked out from the depth (homogeneous,
/// so the sky's infinitely far pixels move with the camera's turn only),
/// the moved models' own is added, as TAA does (`taa.wgsl`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MOTION_SHADER: &str = r"
struct Motion {
    // Jittered clip space back to the world (the depth was drawn jittered).
    inv_view_proj: mat4x4<f32>,
    // The camera now and last frame, without jitter.
    view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
    // width, height, then their inverses
    size: vec4<f32>,
};

@group(0) @binding(0) var depth: texture_depth_multisampled_2d;
@group(0) @binding(1) var velocity: texture_2d<f32>;
@group(0) @binding(2) var<uniform> m: Motion;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

struct Out {
    @location(0) motion: vec2<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_motion(@builtin(position) at: vec4<f32>) -> Out {
    let pixel = vec2<i32>(at.xy);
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
    var out: Out;
    out.motion = motion + textureLoad(velocity, pixel, 0).xy;
    out.depth = d;
    return out;
}
";

/// The motion pass's uniform (`Motion` in [`MOTION_SHADER`]).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct MotionUniform {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    previous_view_proj: [[f32; 4]; 4],
    size: [f32; 4],
}

impl MotionUniform {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn of(t: &MotionInput<'_>, size: (u32, u32)) -> Self {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        Self {
            inv_view_proj: t.jittered.inverse().to_cols_array_2d(),
            view_proj: t.current.to_cols_array_2d(),
            previous_view_proj: t.previous.to_cols_array_2d(),
            size: [w, h, 1.0 / w, 1.0 / h],
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec3, Vec4Swizzles};

    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source).expect("the shader parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the shader validates");
    }

    #[test]
    fn the_copy_and_motion_shaders_parse_and_validate() {
        validate(super::COPY_SHADER);
        validate(super::MOTION_SHADER);
    }

    /// The motion shader's math on the CPU: a point that moved right on
    /// screen since the last frame points back left, in UV.
    #[test]
    fn motion_points_to_where_the_pixel_was_last_frame() {
        let proj = crate::three::reverse_z_perspective(1.0, 1.0, 0.1, 100.0);
        // Cameras looking down -z from z = 5: the view is the inverse move.
        let before = proj * Mat4::from_translation(-Vec3::new(0.0, 0.0, 5.0));
        // The camera moved left, so the point at the origin moved right.
        let now = proj * Mat4::from_translation(-Vec3::new(-0.5, 0.0, 5.0));
        let world = Vec3::ZERO.extend(1.0);
        let (a, b) = (now * world, before * world);
        let (a, b) = (a.xy() / a.w, b.xy() / b.w);
        let motion = ((b.x - a.x) * 0.5, (a.y - b.y) * 0.5);
        assert!(a.x > 0.0, "the point is right of the centre now");
        assert!(
            motion.0 < 0.0 && motion.1.abs() < 1e-6,
            "it was further left: {motion:?}"
        );
    }
}
