//! The outlines ([`Post::outline`](crate::d3::Post::outline), see
//! `outline.wgsl`): one full-screen pass over the opaque frame, before the
//! see-through surfaces, which reads the scene's depth and, for what has no
//! outlines, the alpha of the scene copy. The pipeline is made the first
//! frame they are on, and again for another sample count.

use super::shaders::{MESH_PRELUDE, for_samples};
use super::{HDR_FORMAT, Renderer3D, Targets, passes};
use crate::render::shader_code::ShaderDevice as _;

/// The pass's pipeline for `samples` per pixel.
#[doc(hidden)]
pub struct OutlinePass {
    samples: u32,
    pipeline: wgpu::RenderPipeline,
}

/// The whole shader, for a depth of `samples` per pixel. Every sample's
/// lines are worked out (four are enough), so they are as smooth as the
/// edges they follow.
#[doc(hidden)]
pub fn outline_source(samples: u32, float_depth: bool) -> String {
    let mut source = String::with_capacity(MESH_PRELUDE.len() + 8192);
    source.push_str(MESH_PRELUDE);
    source.push_str(&format!("\nconst OUTLINE_SAMPLES: i32 = {};\n", samples.clamp(1, 4)));
    source.push_str(include_str!("../outline.wgsl"));
    for_samples(&source, samples, float_depth).into_owned()
}

impl OutlinePass {
    fn new(
        device: &wgpu::Device,
        (frame, scene): (&wgpu::BindGroupLayout, &wgpu::BindGroupLayout),
        samples: u32,
        float_depth: bool,
    ) -> Self {
        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d outlines"),
            bind_group_layouts: &[Some(frame), None, Some(scene)],
            immediate_size: 0,
        });
        let module = crate::render::shader_code::ShaderCode::new(
            device,
            Some("3d outlines"),
            outline_source(samples, float_depth),
        );
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("3d outlines"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_outline"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_outline"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        Self { samples, pipeline }
    }
}

impl Renderer3D {
    /// Makes the pass where this frame has outlines and it isn't there yet.
    pub(super) fn prepare_outlines(&mut self, device: &wgpu::Device, post: &crate::d3::Post) {
        self.outlines = post.outline.is_some_and(|o| o.is_on());
        if !self.outlines || self.outline_pass.as_ref().is_some_and(|p| p.samples == self.samples) {
            return;
        }
        let start = crate::perf::Instant::now();
        self.outline_pass = Some(OutlinePass::new(
            device,
            (&self.frame_sources.layout, &self.scene_layout),
            self.samples,
            self.float_depth,
        ));
        self.shaders.cache.counters.built(start.elapsed());
    }

    /// Whether this frame draws outlines.
    pub(super) fn outlines_on(&self) -> bool {
        self.outlines && self.outline_pass.is_some()
    }

    /// Records the pass over the opaque frame, which the scene copy holds
    /// too. The transparent pass goes on from what it leaves.
    pub(super) fn record_outlines(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let Some(outline) = &self.outline_pass else { return };
        passes::mark("outlines");
        let (view, resolve_target) = self.frame_color(targets);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("3d outlines"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timestamps,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&outline.pipeline);
        pass.set_bind_group(0, &self.frame_bind_group, &[]);
        pass.set_bind_group(2, targets.refraction().map_or(&targets.scene, |r| &r.scene), &[]);
        pass.draw(0..3, 0..1);
    }
}
