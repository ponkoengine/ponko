//! Frames for a clip of the game (`ponko::clips`): shrunk on the GPU, and
//! read back a few frames later, so the game never waits for one.
//!
//! The frame is drawn once, into an image that can be read, and copied from
//! there into the window. Only where the window's picture is made in another
//! way (HDR output, generated frames), or when the clip leaves the UI out, it
//! is drawn a second time.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Screenshot;
use super::shader_code::ShaderDevice as _;
use super::traffic::NewBuffer as _;

/// How a frame goes into a clip.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipFrame {
    /// In pixels, no bigger than the frame.
    pub size: [u32; 2],
    /// One of the frame's pixels for each of the clip's, not their mean.
    pub pick: bool,
    /// Without the UI.
    pub world_only: bool,
    /// The frame is drawn even while nobody sees the window.
    pub must: bool,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Full {
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    size: [u32; 2],
    format: wgpu::TextureFormat,
}

struct Slot {
    size: [u32; 2],
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    row: u32,
    done: Arc<AtomicBool>,
}

struct Passes {
    layout: wgpu::BindGroupLayout,
    same: wgpu::RenderPipeline,
    mean: wgpu::RenderPipeline,
    pick: wgpu::RenderPipeline,
    /// The window's format, which `same` writes.
    format: wgpu::TextureFormat,
}

/// The frames on their way.
#[derive(Default)]
pub(super) struct Clips {
    pub wanted: Option<ClipFrame>,
    passes: Option<Passes>,
    full: Option<Full>,
    /// Oldest first.
    coming: VecDeque<Slot>,
    spare: Vec<Slot>,
    /// Recorded in this frame, to be mapped once it is submitted.
    fresh: Option<Slot>,
    recorded: bool,
}

impl Clips {
    /// The image the whole frame is drawn into, of the window's size.
    pub fn full(&mut self, device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::TextureView {
        if self.passes.as_ref().is_none_or(|p| p.format != format) {
            self.passes = Some(Passes::new(device, format));
            self.full = None;
        }
        if let Some(full) = self.full.as_ref().filter(|f| f.size == size && f.format == format) {
            return full.view.clone();
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clip frame"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let passes = self.passes.as_ref().expect("made above");
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("clip frame"),
            layout: &passes.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        self.full = Some(Full {
            view: view.clone(),
            group,
            size,
            format,
        });
        view
    }

    /// Copies the full image into the window's.
    pub fn show(&self, encoder: &mut wgpu::CommandEncoder, window: &wgpu::TextureView) {
        if let Some(passes) = &self.passes {
            self.pass(encoder, window, &passes.same);
        }
    }

    /// Shrinks the full image and has it read back.
    pub fn record(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, frame: ClipFrame) {
        let Some(passes) = &self.passes else { return };
        self.spare.retain(|s| s.size == frame.size);
        let slot = self.spare.pop().unwrap_or_else(|| Slot::new(device, frame.size));
        let pipeline = if frame.pick { &passes.pick } else { &passes.mean };
        let view = slot.texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.pass(encoder, &view, pipeline);
        encoder.copy_texture_to_buffer(
            slot.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(slot.row),
                    rows_per_image: None,
                },
            },
            extent(slot.size),
        );
        self.fresh = Some(slot);
    }

    fn pass(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, pipeline: &wgpu::RenderPipeline) {
        let Some(full) = &self.full else { return };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clip"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &full.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The frame was submitted.
    pub fn submitted(&mut self) {
        if let Some(slot) = self.fresh.take() {
            slot.done.store(false, Ordering::Release);
            let tell = slot.done.clone();
            slot.buffer.map_async(wgpu::MapMode::Read, .., move |_| {
                tell.store(true, Ordering::Release);
            });
            self.coming.push_back(slot);
            self.recorded = true;
        }
    }

    /// Whether the last frame went into the clip.
    pub fn recorded(&mut self) -> bool {
        std::mem::take(&mut self.recorded)
    }

    /// How many are on their way.
    pub fn waiting(&self) -> usize {
        self.coming.len()
    }

    /// The oldest one, if the GPU is done with it.
    pub fn take(&mut self) -> Option<Screenshot> {
        self.coming.front().filter(|s| s.done.load(Ordering::Acquire))?;
        let slot = self.coming.pop_front()?;
        let shot = slot.pixels();
        slot.buffer.unmap();
        self.spare.push(slot);
        shot
    }

    /// Nothing is recorded any more: its images go.
    pub fn rest(&mut self) {
        if self.wanted.is_none() && self.coming.is_empty() {
            self.full = None;
            self.spare.clear();
        }
    }
}

impl Slot {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clip picture"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let row = (size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("clip readback"),
            size: u64::from(row) * u64::from(size[1]),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            size,
            texture,
            buffer,
            row,
            done: Arc::default(),
        }
    }

    fn pixels(&self) -> Option<Screenshot> {
        let [width, height] = self.size;
        let view = self.buffer.get_mapped_range(..).ok()?;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in view.chunks_exact(self.row as usize) {
            rgba.extend_from_slice(&row[..width as usize * 4]);
        }
        Some(Screenshot { width, height, rgba })
    }
}

impl Passes {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("clip layout"),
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
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("clip pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = super::shader_code::ShaderCode::new(device, Some("clip.wgsl"), include_str!("clip.wgsl"));
        let pipeline = |entry: &'static str, format| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("clip"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_full"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            same: pipeline("fs_same", format),
            mean: pipeline("fs_mean", FORMAT),
            pick: pipeline("fs_pick", FORMAT),
            layout,
            format,
        }
    }
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
