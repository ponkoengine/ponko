//! Texture compute passes on GPUs without compute shaders (WebGL2).
//!
//! A texture compute pass is a per-texel function, `fn compute(c: Cell) ->
//! vec4<f32>`, that reads its target as it was before the pass and writes
//! one value per texel. Where the GPU has no compute shaders, the engine
//! runs the same function as a fragment shader: a full-screen triangle
//! over a scratch texture the size of the target, one fragment per texel
//! (`compute_fragment_main.wgsl`), then a second full-screen triangle that
//! draws the scratch texture back into the target's first level
//! (`compute_copy.wgsl`). The pass reads the target and writes the scratch
//! texture, so a pass that reads what it writes sees the old values (a
//! ping-pong between the two), exactly as the compute path does with its
//! storage-texture scratch and a copy.
//!
//! The game's code is the same on both paths. What it may not use to run
//! as a fragment shader (barriers, workgroup or storage memory, atomics,
//! texture stores, derivatives, `discard`, ...) is listed in
//! `shader_diagnostics::NOT_PORTABLE`; on this path such a shader is
//! rejected with an error naming the construct, and on GPUs with compute
//! shaders it runs and the engine warns that it won't run on WebGL2.
//!
//! The cost, on this path only: one more full-screen draw per pass (the
//! copy back), and the scratch texture per target the compute path keeps
//! too. Render targets are all [`HDR_FORMAT`], which every device the 3D
//! renderer runs on renders to (it draws its own frame in it).

use super::HDR_FORMAT;
use crate::render::shader_code::ShaderDevice as _;

/// The pipeline of a compute pass: a compute shader where the GPU has
/// them, else the same code as a fragment shader.
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub enum PassPipeline {
    /// `cs_compute` (texture and buffer passes).
    Compute(wgpu::ComputePipeline),
    /// `ponko_fs_compute_texels` over a scratch target (texture passes only).
    Fragment(wgpu::RenderPipeline),
}

/// What running texture compute passes as fragment passes takes, made
/// once per renderer where the GPU has no compute shaders.
pub(super) struct FragmentCompute {
    /// Group 0 of a pass: the frame's bindings without the light shadow
    /// atlas (`targets::TEXEL_PASSES_LEAVE_OUT`), so the pass's own target
    /// fits in WebGL2's 16 sampled textures per stage.
    #[doc(hidden)]
    pub frame_layout: wgpu::BindGroupLayout,
    /// The main view's frame bindings in `frame_layout`, made again with
    /// the frame bind group (`Renderer3D::rebind_frames`).
    pub(super) frame_group: wgpu::BindGroup,
    /// Group 3 of a pass: the target as it was (`state_in`). Also the
    /// copy pipeline's only group (the scratch texture).
    pub(super) state_layout: wgpu::BindGroupLayout,
    /// A pass's pipeline layout: the frame, the material, the scene and
    /// the target.
    #[doc(hidden)]
    pub pipeline_layout: wgpu::PipelineLayout,
    /// Draws the scratch texture back into the target.
    #[doc(hidden)]
    pub copy: wgpu::RenderPipeline,
}

impl FragmentCompute {
    /// `frame` are the frame layout's entries, `frame_group` makes the
    /// main view's frame bindings in the layout made of them.
    #[doc(hidden)]
    pub fn new(
        device: &wgpu::Device,
        frame: &[wgpu::BindGroupLayoutEntry],
        material: &wgpu::BindGroupLayout,
        scene: &wgpu::BindGroupLayout,
        frame_group: impl FnOnce(&wgpu::BindGroupLayout) -> wgpu::BindGroup,
    ) -> Self {
        let frame: Vec<_> = frame
            .iter()
            .filter(|e| e.binding != super::targets::TEXEL_PASSES_LEAVE_OUT)
            .copied()
            .collect();
        let frame_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d frame for compute as fragments"),
            entries: &frame,
        });
        let frame_group = frame_group(&frame_layout);
        let state_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d compute as fragments"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d compute as fragments"),
            bind_group_layouts: &[Some(&frame_layout), Some(material), Some(scene), Some(&state_layout)],
            immediate_size: 0,
        });
        let copy_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d compute copy back"),
            bind_group_layouts: &[Some(&state_layout)],
            immediate_size: 0,
        });
        let module = crate::render::shader_code::ShaderCode::new(
            device,
            Some("3d compute copy back"),
            include_str!("../compute_copy.wgsl"),
        );
        let copy = super::shaders::effect_pipeline(
            device,
            &copy_layout,
            "3d compute copy back",
            &module,
            "vs_copy",
            "fs_copy",
        );
        Self {
            frame_layout,
            frame_group,
            state_layout,
            pipeline_layout,
            copy,
        }
    }
}

/// Builds a texture compute pass's fragment pipeline from its composed
/// `source` (`compose_compute_fragment`, through `for_samples`).
pub(super) fn build_fragment_compute(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    name: &str,
    source: &str,
) -> wgpu::RenderPipeline {
    let module = crate::render::shader_code::ShaderCode::new(device, Some(name), source.to_owned());
    super::shaders::effect_pipeline(
        device,
        layout,
        name,
        &module,
        "ponko_vs_compute_texels",
        "ponko_fs_compute_texels",
    )
}

/// Whether a texture compute pass can run as a fragment pass on a target
/// of `format`: the formats WebGL2 renders to that the engine makes
/// render targets in. An error naming the format otherwise.
pub(super) fn fragment_target_format(format: wgpu::TextureFormat) -> Result<(), String> {
    use wgpu::TextureFormat as F;
    // Color-renderable on WebGL2: the 8-bit normalized formats always,
    // the float ones with EXT_color_buffer_float, which the 3D renderer
    // needs for its own frame (HDR_FORMAT).
    match format {
        F::Rgba8Unorm | F::Rgba8UnormSrgb | F::Rgba16Float | F::R16Float | F::Rg16Float | F::R32Float => Ok(()),
        _ if format == HDR_FORMAT => Ok(()),
        other => Err(format!(
            "a texture compute pass on a GPU without compute shaders (WebGL2) runs as a fragment pass, which can't draw into a render target of format {other:?}; WebGL2 renders to rgba8unorm, rgba16float, rg16float, r16float and r32float"
        )),
    }
}

/// A render target's scratch texture and bind groups on the fragment
/// path: the pass draws into `scratch_view` reading the target (the
/// state's `group`), then the copy draws `copy_group` (the scratch
/// texture) into `target_view` (the target's first level).
pub(super) struct FragmentTargets {
    pub(super) scratch_view: wgpu::TextureView,
    #[doc(hidden)]
    pub target_view: wgpu::TextureView,
    pub(super) copy_group: wgpu::BindGroup,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_targets_format_runs_as_a_fragment_pass() {
        assert_eq!(fragment_target_format(HDR_FORMAT), Ok(()));
    }

    #[test]
    fn a_format_webgl2_cant_render_to_is_named() {
        let err = fragment_target_format(wgpu::TextureFormat::Rgb9e5Ufloat).unwrap_err();
        assert!(err.contains("Rgb9e5Ufloat"), "{err}");
        assert!(err.contains("WebGL2"), "{err}");
    }
}
