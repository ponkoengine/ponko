//! Sprite masks on the GPU (`crate::sprite_mask`): the frame's masks in one
//! buffer, and the sprite shaders that read them. No pass of its own: a
//! masked sprite's pixels ask the masks' pictures whether they show.

use std::collections::HashMap;

use super::gpu::GpuTexture;
use super::gpu_textures::TextureTable;
use super::traffic::{Counted, Upload};
use crate::render::shader_code::{ShaderCode, ShaderDevice as _};
use crate::sprite_mask::{Chain, MOST, MaskShape};

/// `PonkoMasks` in `sprite_masked.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    list: [MaskShape; MOST],
    count: [f32; 4],
}

/// Where each chain starts in the buffer: the most any device asks, twice.
const STEP: usize = 512;
const _: () = assert!(size_of::<Uniform>() <= STEP);

pub(super) struct Masks {
    layout: wgpu::PipelineLayout,
    group_layout: wgpu::BindGroupLayout,
    /// The built-in look, and the same for pictures already multiplied.
    builtin: [ShaderCode; 2],
    /// An empty material (group 2) for the built-in look.
    plain: wgpu::BindGroup,
    /// Smooth, and nearest.
    samplers: [wgpu::Sampler; 2],
    buffer: wgpu::Buffer,
    /// How many chains fit into it.
    room: usize,
    bytes: Vec<u8>,
    /// A bind group for each set of pictures, and the textures it shows.
    groups: HashMap<[u32; MOST], ([wgpu::Texture; MOST], wgpu::BindGroup)>,
    /// The pictures of each of this frame's chains.
    pictures: Vec<[u32; MOST]>,
}

/// The composed sprite shader `composed`, with masks.
pub(super) fn with_masks(device: &wgpu::Device, name: &str, composed: &str) -> ShaderCode {
    let source = [composed, include_str!("sprite_masked.wgsl")].concat();
    ShaderCode::new(device, Some(name), source)
}

impl Masks {
    pub fn new(
        device: &wgpu::Device,
        [camera, texture]: &[wgpu::BindGroupLayout; 2],
        material: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        white: &wgpu::Texture,
    ) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let sampled = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let list = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
        };
        let mut entries = vec![entry(0, list)];
        entries.extend((1..5).map(|i| entry(i, picture)));
        entries.extend((5..9).map(|i| entry(i, sampled)));
        let group_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite masks layout"),
            entries: &entries,
        });
        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("masked sprite pipeline layout"),
            bind_group_layouts: &[Some(camera), Some(texture), Some(material), Some(&group_layout)],
            immediate_size: 0,
        });
        let look = |hook: &str| {
            let composed = crate::sprite_material::compose_sprite_shader(hook);
            with_masks(device, "masked sprites", &composed)
        };
        let builtin = [
            look("fn fragment(p: SpritePixel) -> vec4<f32> { return p.color; }"),
            look(
                "fn fragment(p: SpritePixel) -> vec4<f32> { return p.texture * vec4<f32>(p.tint.rgb * p.tint.a, p.tint.a); }",
            ),
        ];
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("empty sprite material"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let view = white.create_view(&wgpu::TextureViewDescriptor::default());
        let plain = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("empty sprite material"),
            layout: material,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        let samplers = [wgpu::FilterMode::Linear, wgpu::FilterMode::Nearest].map(|filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("sprite mask sampler"),
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        });
        Self {
            layout,
            group_layout,
            builtin,
            plain,
            samplers,
            buffer: Self::buffer(device, 16),
            room: 16,
            bytes: Vec::new(),
            groups: HashMap::new(),
            pictures: Vec::new(),
        }
    }

    fn buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite masks"),
            size: (room * STEP) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn layout(&self) -> &wgpu::PipelineLayout {
        &self.layout
    }

    pub fn builtin(&self, premultiplied: bool) -> &ShaderCode {
        &self.builtin[usize::from(premultiplied)]
    }

    pub fn plain(&self) -> &wgpu::BindGroup {
        &self.plain
    }

    /// Uploads this frame's `chains`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: &dyn TextureTable,
        white: &wgpu::Texture,
        chains: &[Chain],
    ) {
        if chains.len() > self.room {
            self.room = chains.len().next_power_of_two();
            self.buffer = Self::buffer(device, self.room);
            self.groups.clear();
        }
        // Pictures come and go: what was made for old ones isn't kept.
        if self.groups.len() >= 64 {
            self.groups.clear();
        }
        self.bytes.clear();
        self.bytes.resize(chains.len() * STEP, 0);
        self.pictures.clear();
        for (i, chain) in chains.iter().enumerate() {
            let uniform = Uniform {
                list: chain.shapes,
                count: [chain.len as f32, 0.0, 0.0, 0.0],
            };
            self.bytes[i * STEP..][..size_of::<Uniform>()].copy_from_slice(bytemuck::bytes_of(&uniform));
            let mut ids = chain.textures;
            ids[chain.len..].fill(u32::MAX);
            self.pictures.push(ids);
            self.bind(device, textures, white, ids);
        }
        queue
            .uploading(Upload::Uniforms)
            .write_buffer(&self.buffer, 0, &self.bytes);
    }

    /// Makes the bind group for the pictures `ids` if there is none, or one
    /// of them was replaced.
    fn bind(&mut self, device: &wgpu::Device, textures: &dyn TextureTable, white: &wgpu::Texture, ids: [u32; MOST]) {
        let live = ids.map(|id| textures.texture(id));
        let now = |t: Option<&GpuTexture>| t.map_or(white, |t| &t.texture).clone();
        if let Some((made, _)) = self.groups.get(&ids)
            && live
                .iter()
                .zip(made)
                .all(|(t, made)| t.map_or(white, |t| &t.texture) == made)
        {
            return;
        }
        let shown = live.map(now);
        let views = shown.clone().map(|t| {
            t.create_view(&wgpu::TextureViewDescriptor {
                mip_level_count: Some(1),
                ..Default::default()
            })
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.buffer,
                offset: 0,
                size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
            }),
        }];
        entries.extend(views.iter().enumerate().map(|(i, view)| wgpu::BindGroupEntry {
            binding: 1 + i as u32,
            resource: wgpu::BindingResource::TextureView(view),
        }));
        entries.extend(live.iter().enumerate().map(|(i, t)| {
            let nearest = t.is_some_and(|t| t.nearest);
            wgpu::BindGroupEntry {
                binding: 5 + i as u32,
                resource: wgpu::BindingResource::Sampler(&self.samplers[usize::from(nearest)]),
            }
        }));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite masks"),
            layout: &self.group_layout,
            entries: &entries,
        });
        self.groups.insert(ids, (shown, group));
    }

    /// The bind group of chain `index` (1-based) and its place in the buffer.
    pub fn get(&self, index: u32) -> Option<(&wgpu::BindGroup, u32)> {
        let i = (index as usize).checked_sub(1)?;
        let (_, group) = self.groups.get(self.pictures.get(i)?)?;
        Some((group, (i * STEP) as u32))
    }
}
