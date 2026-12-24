//! The light shafts' own pass (`LightShaftMode::Half` and `Quarter`, see
//! `shafts.wgsl`): after the depth prepass, one ray per block of pixels is
//! marched through the sun's shadow map, and the material shaders read the
//! result (`ponko_light_shaft_read` in `mesh_main.wgsl`) instead of marching the
//! shafts in every surface and every see-through layer.
//!
//! [`ShaftPass`] is the pipeline, made the first frame a mode that needs
//! it is on (and again for another block size or sample count);
//! [`ShaftTargets`] is the image, one per view, made with the view's
//! targets while the pass is on. With the shafts off or marched in the
//! materials neither exists, and every scene bind group binds a 1x1
//! stand-in, which the materials take for "march here".

use super::shaders::compose_shaft_pass;
use crate::render::shader_code::ShaderDevice as _;

/// The image's format: seven sums and the ray's length, as halves.
pub(super) const SHAFT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;

/// The pass's pipeline, for one block size and one depth sample count.
pub(super) struct ShaftPass {
    #[doc(hidden)]
    pub scale: u32,
    #[doc(hidden)]
    pub samples: u32,
    depth_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl ShaftPass {
    /// The pass for blocks of `scale` x `scale` pixels over a depth of
    /// `samples` per pixel, reading the frame bind group of `frame_layout`.
    #[doc(hidden)]
    pub fn new(device: &wgpu::Device, frame_layout: &wgpu::BindGroupLayout, scale: u32, samples: u32) -> Self {
        let depth_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d light shafts depth"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: samples > 1,
                },
                count: None,
            }],
        });
        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d light shafts"),
            bind_group_layouts: &[Some(frame_layout), Some(&depth_layout)],
            immediate_size: 0,
        });
        let module = crate::render::shader_code::ShaderCode::new(
            device,
            Some("3d light shafts"),
            compose_shaft_pass(scale, samples),
        );
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("3d light shafts"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_shafts"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_shafts"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SHAFT_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            scale,
            samples,
            depth_layout,
            pipeline,
        }
    }

    /// The image for a frame of `size` pixels whose depth `depth` holds.
    #[doc(hidden)]
    pub fn targets(&self, device: &wgpu::Device, size: (u32, u32), depth: &wgpu::TextureView) -> ShaftTargets {
        let blocks = image_size(size, self.scale);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d light shafts"),
            size: wgpu::Extent3d {
                width: blocks.0,
                height: blocks.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHAFT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let depth = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d light shafts depth"),
            layout: &self.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        });
        ShaftTargets {
            scale: self.scale,
            view,
            depth,
        }
    }

    /// Records the pass into `targets`, with the frame bind group `frame`.
    #[doc(hidden)]
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &ShaftTargets,
        frame: &wgpu::BindGroup,
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("3d light shafts"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    // Every texel is written.
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timestamps,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, &targets.depth, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// One view's image of the pass, made with its targets.
#[doc(hidden)]
pub struct ShaftTargets {
    /// The side of the block of pixels each texel stands for.
    #[doc(hidden)]
    pub scale: u32,
    #[doc(hidden)]
    pub view: wgpu::TextureView,
    /// The view's depth, as the pass reads it.
    depth: wgpu::BindGroup,
}

/// The image's size for a frame of `size` pixels: a texel per block of
/// `scale` x `scale`, the last ones partly outside the frame. Never 1 wide,
/// which the materials take for the stand-in.
#[doc(hidden)]
pub fn image_size(size: (u32, u32), scale: u32) -> (u32, u32) {
    (size.0.div_ceil(scale).max(2), size.1.div_ceil(scale).max(1))
}

/// The stand-in bound where a frame has no image: 1x1, which the materials
/// take for "march the shafts here".
#[doc(hidden)]
pub fn stand_in(device: &wgpu::Device) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("3d no light shafts"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHAFT_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_has_a_texel_per_block_and_is_never_taken_for_the_stand_in() {
        assert_eq!(image_size((1920, 1080), 2), (960, 540));
        assert_eq!(image_size((1921, 1081), 2), (961, 541));
        assert_eq!(image_size((1920, 1080), 4), (480, 270));
        assert_eq!(image_size((3, 3), 4).0, 2, "a 1-wide image reads as the stand-in");
    }
}
