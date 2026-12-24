//! Rain and snow round each camera (`SceneSettings::precipitation`): one
//! instanced draw per view of `PrecipitationDraw::instances` quads (the
//! drops round the camera, then the distant layer), last among the view's
//! see-through draws, placed, lit and fogged by `precipitation.wgsl` from
//! the view's frame bind group (group 0) and a small uniform of its own
//! (group 1). The main view and the window views (drawn one after another,
//! each submitted before the next is prepared) share one uniform; each
//! target camera, drawn in the main view's submission, has its own, kept
//! by render target. Nothing is made until a frame has precipitation;
//! then the pipeline, the uniforms and a 1 x 1 stand-in for the cover
//! grid, and the grid's image when a game gives one (made again only when
//! the grid's heights are another `Arc` or another size).

use crate::render::shader_code::ShaderDevice as _;
use crate::render::traffic::{Counted, NewBuffer, Upload};
use crate::three::{PrecipitationCover, PrecipitationDraw, PrecipitationLayer};

/// One layer of [`Uniform`] (`PrecipLayer`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Layer {
    volume: [f32; 4],
    center: [f32; 4],
    offsets: [[f32; 4]; 4],
    shape: [f32; 4],
    fade: [f32; 4],
}

/// The uniform `precipitation.wgsl` reads (`Precip`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    view_proj: [[f32; 4]; 4],
    velocity: [f32; 4],
    color: [f32; 4],
    params: [f32; 4],
    cover: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    layers: [Layer; 2],
}

/// One view's uniform and what binds it: the main view's (also each
/// window view's in turn) or a target camera's.
struct Slot {
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// The cover image the group binds ([`PrecipitationPass::cover`]'s
    /// generation).
    bound: u32,
    /// Instances this frame draws (0: none).
    instances: u32,
}

impl Slot {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, cover: &Cover) -> Self {
        let uniform = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("precipitation"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = bind(device, layout, &uniform, &cover.view);
        Self {
            uniform,
            group,
            bound: cover.generation,
            instances: 0,
        }
    }
}

/// The cover grid's image every slot binds.
struct Cover {
    view: wgpu::TextureView,
    /// The grid it holds (its heights' address, only compared, and its
    /// size), if any.
    key: Option<(std::sync::Arc<[f32]>, u32)>,
    /// Counts the images made, so a slot knows when to bind again.
    generation: u32,
}

/// The pipeline and what it binds.
#[doc(hidden)]
pub struct PrecipitationPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    cover: Cover,
    main: Slot,
    /// Target cameras' slots by render target: `targets[..target_count]`
    /// draw this frame, the rest keep their buffers for when a camera is back.
    targets: Vec<(u32, Slot)>,
    target_count: usize,
}

const SHADER: &str = include_str!("precipitation.wgsl");

/// The shader: the mesh prelude (the frame's bindings and its lighting and
/// fog functions), then the pass.
#[doc(hidden)]
pub fn source(prelude: &str) -> String {
    format!("{prelude}\n{SHADER}")
}

impl PrecipitationPass {
    /// The pass over a scene of `samples` per pixel and `depth` format,
    /// reading the frame bind group of `frame_layout`; `prelude` is the
    /// mesh prelude.
    #[doc(hidden)]
    pub fn new(
        device: &wgpu::Device,
        frame_layout: &wgpu::BindGroupLayout,
        prelude: &str,
        samples: u32,
        depth: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("precipitation"),
            bind_group_layouts: &[Some(frame_layout), Some(&layout)],
            immediate_size: 0,
        });
        let module = crate::render::shader_code::ShaderCode::new(device, Some("precipitation"), source(prelude));
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        let cover = Cover {
            view: stand_in(device),
            key: None,
            generation: 0,
        };
        let main = Slot::new(device, &layout, &cover);
        Self {
            pipeline,
            layout,
            cover,
            main,
            targets: Vec::new(),
            target_count: 0,
        }
    }

    /// Takes the main view's (or the window view being drawn's) `draw`
    /// (`None`: nothing), seen through `view_proj` (the view's matrix as the
    /// frame uniform has it) from a camera `eye` away from where that
    /// matrix measures from, in a frame `height` pixels tall.
    #[doc(hidden)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        draw: Option<&PrecipitationDraw>,
        view_proj: glam::Mat4,
        eye: glam::Vec3,
        height: u32,
    ) {
        // Tests count what preparing the pass allocates in a real frame.
        #[cfg(any(test, feature = "test-support"))]
        let _precipitation_code = crate::three::test_alloc::marked();
        self.update_cover(device, queue, draw);
        let (layout, cover) = (&self.layout, &self.cover);
        fill(
            device,
            queue,
            (layout, cover),
            &mut self.main,
            draw,
            (view_proj, eye, height),
        );
    }

    /// Starts this frame's target cameras.
    pub(super) fn begin_targets(&mut self) {
        self.target_count = 0;
    }

    /// Takes what the target camera into render target `target` draws, as
    /// [`prepare`](Self::prepare) does for the main view. Target cameras'
    /// slots are kept by target, so each keeps its own uniform.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_target(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: u32,
        draw: Option<&PrecipitationDraw>,
        view_proj: glam::Mat4,
        eye: glam::Vec3,
        height: u32,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        let _precipitation_code = crate::three::test_alloc::marked();
        if draw.is_none() && !self.targets.iter().any(|(t, _)| *t == target) {
            return; // nothing to draw, and nothing to take back
        }
        self.update_cover(device, queue, draw);
        let mut i = match self.targets.iter().position(|(t, _)| *t == target) {
            Some(i) => i,
            None => {
                self.targets
                    .push((target, Slot::new(device, &self.layout, &self.cover)));
                self.targets.len() - 1
            }
        };
        // This frame's come first: `targets[..target_count]` are drawn.
        if i >= self.target_count {
            self.targets.swap(i, self.target_count);
            i = self.target_count;
            self.target_count += 1;
        }
        let (layout, cover) = (&self.layout, &self.cover);
        fill(
            device,
            queue,
            (layout, cover),
            &mut self.targets[i].1,
            draw,
            (view_proj, eye, height),
        );
    }

    /// Ends this frame's target cameras: those not drawing now stop.
    pub(super) fn end_targets(&mut self) {
        for (_, slot) in &mut self.targets[self.target_count..] {
            slot.instances = 0;
        }
    }

    /// Makes the cover grid's image again when `draw` has another grid
    /// than the one it holds (each slot binds it again when it next draws).
    fn update_cover(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, draw: Option<&PrecipitationDraw>) {
        let Some(d) = draw else { return };
        let key = d.cover.as_ref().map(|(c, ..)| (c.heights.clone(), c.columns));
        // The same image as long as the heights are the very same (kept
        // here, so that no other grid can come to lie where they did).
        let same = match (&key, &self.cover.key) {
            (Some((a, columns)), Some((b, had))) => std::sync::Arc::ptr_eq(a, b) && columns == had,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.cover.view = match &d.cover {
                Some((c, ..)) => upload_cover(device, queue, c).create_view(&Default::default()),
                None => stand_in(device),
            };
            self.cover.key = key;
            self.cover.generation = self.cover.generation.wrapping_add(1);
        }
    }

    /// Whether the main view (or the window view being drawn) draws any.
    #[doc(hidden)]
    pub fn has_draws(&self) -> bool {
        self.main.instances > 0
    }

    /// Draws the main view's (or the window view being drawn's) particles
    /// into `pass`, whose group 0 holds the frame bind group. Sets the
    /// pipeline and group 1.
    #[doc(hidden)]
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_slot(&self.main, pass);
    }

    /// Draws the particles of the target camera into render target
    /// `target`, if it has any, into `pass`, whose group 0 holds that
    /// camera's frame bind group.
    pub(super) fn draw_target(&self, pass: &mut wgpu::RenderPass<'_>, target: u32) {
        let slot = self.targets[..self.target_count]
            .iter()
            .find(|(t, _)| *t == target)
            .map(|(_, s)| s)
            .filter(|s| s.instances > 0);
        if let Some(slot) = slot {
            self.draw_slot(slot, pass);
        }
    }

    /// Whether the target camera into `target` draws any this frame.
    pub(super) fn target_has_draws(&self, target: u32) -> bool {
        self.targets[..self.target_count]
            .iter()
            .any(|(t, s)| *t == target && s.instances > 0)
    }

    fn draw_slot(&self, slot: &Slot, pass: &mut wgpu::RenderPass<'_>) {
        if slot.instances == 0 {
            return;
        }
        // wgpu's recording of the draw is the library's, not the pass's.
        #[cfg(any(test, feature = "test-support"))]
        let _wgpu = crate::three::test_alloc::unmarked();
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &slot.group, &[]);
        pass.draw(0..6, 0..slot.instances);
    }
}

/// Writes `draw` (`None`: nothing) into `slot`'s uniform, seen through
/// `view_proj` from `eye` in a frame `height` pixels tall (see
/// [`PrecipitationPass::prepare`]), binding the cover image again if it
/// changed.
fn fill(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (layout, cover): (&wgpu::BindGroupLayout, &Cover),
    slot: &mut Slot,
    draw: Option<&PrecipitationDraw>,
    (view_proj, eye, height): (glam::Mat4, glam::Vec3, u32),
) {
    let Some(d) = draw else {
        slot.instances = 0;
        return;
    };
    slot.instances = d.instances();
    if slot.bound != cover.generation {
        slot.group = bind(device, layout, &slot.uniform, &cover.view);
        slot.bound = cover.generation;
    }
    // The view from the camera itself: its matrix times the move from
    // where it measures from to the camera, in f64, so no large product
    // is left for the GPU.
    let from_camera = (view_proj.as_dmat4() * glam::DMat4::from_translation(eye.as_dvec3())).as_mat4();
    let (columns, rows) = match &d.cover {
        Some((c, ..)) => (c.columns, c.rows()),
        None => (0, 0),
    };
    let (corner, base, cell) = match &d.cover {
        Some((c, corner, base)) => (*corner, *base, 1.0 / c.cell),
        None => (glam::Vec2::ZERO, 0.0, 0.0),
    };
    let o = |v: glam::Vec3, w: f32| [v.x, v.y, v.z, w];
    let layer = |l: &PrecipitationLayer| Layer {
        volume: o(l.center_in_box, l.side),
        center: o(l.center, l.drawn),
        offsets: std::array::from_fn(|i| o(l.offsets[i], crate::three::precipitation::SPEEDS[i])),
        shape: [l.size.x, l.size.y, l.size.z, l.opacity],
        // z: 1 for snow (round flakes), 0 for rain (streaks); w: 1 to thin
        // out towards the box's sides only.
        fade: [
            l.near.x,
            l.near.y,
            if d.snow { 1.0 } else { 0.0 },
            if l.edge_horizontal { 1.0 } else { 0.0 },
        ],
    };
    let uniform = Uniform {
        view_proj: from_camera.to_cols_array_2d(),
        velocity: o(d.velocity, d.near_instances() as f32),
        color: d.color,
        params: [
            d.top.min(1.0e9),
            d.clock,
            d.pixel_span / height.max(1) as f32,
            if d.cover.is_some() { 1.0 } else { 0.0 },
        ],
        cover: [corner.x, corner.y, cell, base],
        right: o(d.right, columns as f32),
        up: o(d.up, rows as f32),
        layers: [layer(&d.layers[0]), layer(&d.layers[1])],
    };
    queue
        .uploading(Upload::Uniforms)
        .write_buffer(&slot.uniform, 0, bytemuck::bytes_of(&uniform));
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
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
                resource: wgpu::BindingResource::TextureView(view),
            },
        ],
    })
}

/// The 1 x 1 stand-in bound without a cover grid.
fn stand_in(device: &wgpu::Device) -> wgpu::TextureView {
    cover_texture(device, 1, 1).create_view(&Default::default())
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
