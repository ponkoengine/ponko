//! Rain and snow round the camera (`SceneSettings::precipitation`): one
//! instanced draw of `PrecipitationDraw::instances` quads, last among the
//! main view's see-through draws, placed, lit and fogged by
//! `precipitation.wgsl` from the frame bind group (group 0) and a small
//! uniform of its own (group 1). Nothing is made until a frame has
//! precipitation; then the pipeline, the uniform and a 1 x 1 stand-in for
//! the cover grid, and the grid's image when a game gives one (made again
//! only when the grid's heights are another `Arc` or another size).

use crate::render::traffic::{Counted, NewBuffer, Upload};
use crate::three::{PrecipitationCover, PrecipitationDraw};

/// The uniform `precipitation.wgsl` reads (`Precip`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    view_proj: [[f32; 4]; 4],
    volume: [f32; 4],
    offsets: [[f32; 4]; 4],
    velocity: [f32; 4],
    color: [f32; 4],
    shape: [f32; 4],
    params: [f32; 4],
    cover: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
}

/// The pipeline and what it binds.
pub(super) struct PrecipitationPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// The grid the group binds (its heights' address, only compared, and
    /// its size), if any.
    cover: Option<(usize, u32, u32)>,
    /// Instances this frame draws (0: none).
    instances: u32,
}

const SHADER: &str = include_str!("precipitation.wgsl");

/// The shader: the mesh prelude (the frame's bindings and its lighting and
/// fog functions), then the pass.
pub(super) fn source(prelude: &str) -> String {
    format!("{prelude}\n{SHADER}")
}

impl PrecipitationPass {
    /// The pass over a scene of `samples` per pixel and `depth` format,
    /// reading the frame bind group of `frame_layout`; `prelude` is the
    /// mesh prelude.
    pub(super) fn new(
        device: &wgpu::Device,
        frame_layout: &wgpu::BindGroupLayout,
        prelude: &str,
        samples: u32,
        depth: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("precipitation"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("precipitation"),
            bind_group_layouts: &[Some(frame_layout), Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("precipitation"),
            source: wgpu::ShaderSource::Wgsl(source(prelude).into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("precipitation"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_precipitation"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth,
                depth_write_enabled: Some(false),
                // Reverse-Z: in front of the scene or on it.
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_precipitation"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: super::gpu3d::HDR_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("precipitation"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stand_in = cover_texture(device, 1, 1);
        let group = bind(device, &layout, &uniform, &stand_in);
        Self {
            pipeline,
            layout,
            uniform,
            group,
            cover: None,
            instances: 0,
        }
    }

    /// Takes this frame's `draw` (`None`: nothing), seen through
    /// `view_proj` (the main view's matrix as the frame uniform has it)
    /// from a camera `eye` away from where that matrix measures from, in a
    /// frame `height` pixels tall.
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        draw: Option<&PrecipitationDraw>,
        view_proj: glam::Mat4,
        eye: glam::Vec3,
        height: u32,
    ) {
        // Tests count what preparing the pass allocates in a real frame.
        #[cfg(test)]
        let _precipitation_code = crate::three::lights::tests::marked();
        let Some(d) = draw else {
            self.instances = 0;
            return;
        };
        self.instances = d.instances();
        // The view from the camera itself: its matrix times the move from
        // where it measures from to the camera, in f64, so no large
        // product is left for the GPU.
        let from_camera = (view_proj.as_dmat4() * glam::DMat4::from_translation(eye.as_dvec3())).as_mat4();
        let (columns, rows) = match &d.cover {
            Some((c, ..)) => (c.columns, c.rows()),
            None => (0, 0),
        };
        let key = d
            .cover
            .as_ref()
            .map(|(c, ..)| (c.heights.as_ptr() as usize, columns, rows));
        if key != self.cover {
            let texture = match &d.cover {
                Some((c, ..)) => upload_cover(device, queue, c),
                None => cover_texture(device, 1, 1),
            };
            self.group = bind(device, &self.layout, &self.uniform, &texture);
            self.cover = key;
        }
        let (corner, base, cell) = match &d.cover {
            Some((c, corner, base)) => (*corner, *base, 1.0 / c.cell),
            None => (glam::Vec2::ZERO, 0.0, 0.0),
        };
        let o = |v: glam::Vec3, w: f32| [v.x, v.y, v.z, w];
        let uniform = Uniform {
            view_proj: from_camera.to_cols_array_2d(),
            volume: o(d.camera_in_box, d.side),
            offsets: std::array::from_fn(|i| o(d.offsets[i], crate::three::precipitation::SPEEDS[i])),
            velocity: o(d.velocity, d.drawn),
            color: d.color,
            shape: [d.size.x, d.size.y, d.size.z, if d.snow { 1.0 } else { 0.0 }],
            params: [
                d.top.min(1.0e9),
                d.clock,
                d.pixel_span / height.max(1) as f32,
                if d.cover.is_some() { 1.0 } else { 0.0 },
            ],
            cover: [corner.x, corner.y, cell, base],
            right: o(d.right, columns as f32),
            up: o(d.up, rows as f32),
        };
        queue
            .uploading(Upload::Uniforms)
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    /// Whether this frame draws any.
    pub(super) fn has_draws(&self) -> bool {
        self.instances > 0
    }

    /// Draws this frame's particles into `pass`, whose group 0 holds the
    /// frame bind group. Sets the pipeline and group 1.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.instances == 0 {
            return;
        }
        // wgpu's recording of the draw is the library's, not the pass's.
        #[cfg(test)]
        let _wgpu = crate::three::lights::tests::unmarked();
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.group, &[]);
        pass.draw(0..6, 0..self.instances);
    }

    /// Instances drawn this frame (for tests and stats).
    #[cfg(test)]
    pub(super) fn instances(&self) -> u32 {
        self.instances
    }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    cover: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = cover.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("precipitation"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

fn cover_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("precipitation cover"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// The grid's heights as an image (clamped to the device's largest
/// texture; a height that isn't a number covers nothing).
fn upload_cover(device: &wgpu::Device, queue: &wgpu::Queue, c: &PrecipitationCover) -> wgpu::Texture {
    let max = device.limits().max_texture_dimension_2d;
    let (columns, rows) = (c.columns.min(max), c.rows().min(max));
    let texture = cover_texture(device, columns, rows);
    let heights: &[f32] = &c.heights;
    if columns == c.columns && heights.iter().all(|h| !h.is_nan()) {
        queue.uploading(Upload::Textures).write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(heights),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(columns * 4),
                rows_per_image: Some(rows),
            },
            wgpu::Extent3d {
                width: columns,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
    } else {
        // Uploaded once per grid: copying it here is not a frame's cost.
        let mut texels = Vec::with_capacity((columns * rows) as usize);
        for row in 0..rows as usize {
            let start = row * c.columns as usize;
            texels.extend(
                heights[start..start + columns as usize]
                    .iter()
                    .map(|&h| if h.is_nan() { f32::NEG_INFINITY } else { h }),
            );
        }
        queue.uploading(Upload::Textures).write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(&texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(columns * 4),
                rows_per_image: Some(rows),
            },
            wgpu::Extent3d {
                width: columns,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}
