//! The reactive mask the temporal upscaler (`taa.wgsl`) reads: how much each
//! pixel changed under see-through surfaces (particles, glass, water,
//! anything drawn in the transparent pass), from 0 (opaque: trust the
//! history) to 1 (ignore it).
//!
//! See-through surfaces write no depth and no motion, so the
//! upscaler reprojects what is behind them, and anything that moves on its
//! own in front (smoke, sparks, a window passing the camera) smears into a
//! trail. Where the mask is high the upscaler takes more of this frame.
//!
//! The mask is made, not drawn: the transparent pass starts from a copy of
//! the opaque frame (the scene copy, which refraction reads anyway), so one
//! full-screen step after it compares the finished lit frame with that
//! copy. Both are squashed into 0..1 first (`c / (1 + max(c))`), so a
//! bright sky behind faint smoke counts no more than a dark wall behind
//! it; the largest channel difference is then mapped through a ramp: under
//! 0.02 (noise, and the faint tint of thin glass) nothing, 0.15 and over 1.
//! The upscaler still keeps the history of a marked pixel that agrees with
//! this frame, so a still pane or the middle of a cloud doesn't flicker.
//! It costs the scene copy, one read of two
//! render-sized images and one 8-bit write, only while the upscaler runs
//! and something see-through is drawn.

use crate::render::shader_code::ShaderDevice as _;
/// The mask's format: one 8-bit channel.
#[doc(hidden)]
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Below this squashed difference a pixel isn't reactive at all.
const LOW: f32 = 0.02;
/// At this squashed difference and above, a pixel is fully reactive.
const HIGH: f32 = 0.15;

/// The comparison, one pixel per fragment.
fn shader() -> String {
    format!(
        "
@group(0) @binding(0) var opaque: texture_2d<f32>;
@group(0) @binding(1) var lit: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}}

fn squash(c: vec3<f32>) -> vec3<f32> {{
    let v = max(c, vec3<f32>(0.0));
    return v / (1.0 + max(v.r, max(v.g, v.b)));
}}

@fragment
fn fs_reactive(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {{
    let p = vec2<i32>(at.xy);
    let d = abs(squash(textureLoad(lit, p, 0).rgb) - squash(textureLoad(opaque, p, 0).rgb));
    let change = max(d.r, max(d.g, d.b));
    let r = smoothstep({LOW:?}, {HIGH:?}, change);
    return vec4<f32>(r, 0.0, 0.0, 1.0);
}}
"
    )
}

/// The mask's pipeline, made once.
pub(super) struct ReactivePass {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl ReactivePass {
    #[doc(hidden)]
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d reactive mask"),
            entries: &[entry(0), entry(1)],
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d reactive mask"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = crate::render::shader_code::ShaderCode::new(device, Some("3d reactive mask"), shader());
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("3d reactive mask"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_reactive"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { layout, pipeline }
    }

    /// A render-sized mask (`size`) for this pass.
    #[doc(hidden)]
    pub fn mask(&self, device: &wgpu::Device, size: (u32, u32)) -> ReactiveMask {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d reactive mask"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        ReactiveMask {
            view: texture.create_view(&Default::default()),
            texture,
            layout: self.layout.clone(),
            pipeline: self.pipeline.clone(),
            group: None,
        }
    }
}

/// One frame size's mask, and the group reading the two images it is made
/// from (made again when either texture changes).
pub(super) struct ReactiveMask {
    #[doc(hidden)]
    pub texture: wgpu::Texture,
    #[doc(hidden)]
    pub view: wgpu::TextureView,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    /// The group, with the opaque copy and lit textures it reads.
    group: Option<(wgpu::BindGroup, wgpu::Texture, wgpu::Texture)>,
}

impl ReactiveMask {
    /// Reads the mask from `opaque` (the scene copy: the frame before the
    /// transparent pass; only its first level is read) and `lit` (the frame
    /// after it), from this frame on.
    #[doc(hidden)]
    pub fn prepare(&mut self, device: &wgpu::Device, opaque: &wgpu::Texture, lit: &wgpu::Texture) {
        if self.group.as_ref().is_none_or(|(_, o, l)| o != opaque || l != lit) {
            let first_level = |t: &wgpu::Texture| {
                t.create_view(&wgpu::TextureViewDescriptor {
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("3d reactive mask"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&first_level(opaque)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&first_level(lit)),
                    },
                ],
            });
            self.group = Some((group, opaque.clone(), lit.clone()));
        }
    }

    /// Records the mask (nothing before `prepare`).
    #[doc(hidden)]
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let Some((group, _, _)) = &self.group else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("3d reactive mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mask_shader_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(&super::shader()).expect("the mask shader parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the mask shader validates");
    }

    /// The mask's ramp on the CPU: the shader's own numbers.
    fn mask(opaque: [f32; 3], lit: [f32; 3]) -> f32 {
        let squash = |c: [f32; 3]| {
            let v = c.map(|x| x.max(0.0));
            let m = 1.0 + v[0].max(v[1]).max(v[2]);
            v.map(|x| x / m)
        };
        let (a, b) = (squash(opaque), squash(lit));
        let change = (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
        let t = ((change - super::LOW) / (super::HIGH - super::LOW)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    #[test]
    fn opaque_pixels_are_not_marked_and_covered_ones_are() {
        assert_eq!(mask([0.4, 0.5, 0.6], [0.4, 0.5, 0.6]), 0.0, "nothing drawn over it");
        assert_eq!(
            mask([0.4, 0.5, 0.6], [0.41, 0.5, 0.6]),
            0.0,
            "faint tint: below the ramp"
        );
        let smoke = mask([0.1, 0.1, 0.1], [0.8, 0.8, 0.8]);
        assert!(
            smoke > 0.9 && smoke <= 1.0,
            "a bright particle over a dark wall: {smoke}"
        );
        // A bright sky behind the same particle counts for less, not more.
        let sky = mask([6.0, 7.0, 8.0], [6.5, 7.5, 8.5]);
        assert!(
            sky < 0.05,
            "squashed, a small change in a bright sky stays small: {sky}"
        );
    }
}
