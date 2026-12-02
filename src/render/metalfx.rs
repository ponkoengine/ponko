//! Apple's MetalFX upscalers (`Upscaler::MetalFxSpatial`): the 3D frame,
//! tone mapped at the render size, scaled to the window's size by the
//! system's scaler instead of the engine's own stretch.
//!
//! MetalFX works on Metal objects, so it records into a command buffer of
//! its own (wgpu doesn't allow raw commands in an encoder that records wgpu
//! ones), submitted between the 3D passes and the UI that goes on top. Its
//! output is a texture the engine makes for it; one small pass copies that
//! into the frame's output, where the UI is then drawn at full resolution.
//!
//! Only macOS has it: everywhere else [`PlatformUpscale`] never runs, and
//! the frame is stretched as with `Upscaler::Bilinear`.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::{PlatformUpscale, spatial_support};

/// Stand-in where MetalFX doesn't exist: nothing is ever made or recorded.
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub(crate) struct PlatformUpscale;

#[cfg(not(target_os = "macos"))]
impl PlatformUpscale {
    /// Never on: the frame is stretched as with `Upscaler::Bilinear`.
    pub(crate) fn prepare(&mut self, _: &wgpu::Device, _: Option<FrameInput<'_>>) -> bool {
        false
    }

    /// Nothing to record.
    pub(crate) fn record(&self, _: &wgpu::Device, _: &wgpu::TextureView, _: &mut Vec<wgpu::CommandBuffer>) {}

    /// Nothing held.
    pub(crate) fn tally_memory(&self, _: &mut crate::render::memory::MemoryTally) {}
}

/// Why the spatial scaler can't run here (`Err`), or `Ok`.
#[cfg(not(target_os = "macos"))]
pub(crate) fn spatial_support(_: &wgpu::Device) -> Result<(), &'static str> {
    Err("MetalFX exists only on macOS")
}

/// What the scaler reads and writes this frame.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct FrameInput<'a> {
    /// The tone mapped frame at the render size.
    pub input: &'a wgpu::Texture,
    /// The window's size: the output's.
    pub window: (u32, u32),
    /// The format of the frame's output (the window's, or HDR output's
    /// frame image).
    pub output_format: wgpu::TextureFormat,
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_copy_shader_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(super::COPY_SHADER).expect("the copy shader parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the copy shader validates");
    }
}
