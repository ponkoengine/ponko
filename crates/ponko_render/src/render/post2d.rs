//! Full-screen looks of 2D games on the GPU (`crate::post2d`): the world is
//! drawn into an image of the window's size, the game's effects take turns
//! between two such images, and a last pass (`post2d.wgsl`) writes the window.
//! Made the first time a game loads an effect or turns a look on; a game
//! without never comes here.

use crate::render::shader_code::{ShaderCode, ShaderDevice as _};
use bytemuck::{Pod, Zeroable};
use glam::{Mat2, Mat4, Vec2, Vec3};

use super::gpu_textures::TextureTable;
use super::timer::GpuTimer;
use super::traffic::{Counted, NewBuffer, Upload};
use super::views::{ViewOutput, ViewPipelines};
use crate::post2d::{Post2D, VARIANT};
use crate::render::{ShaderDiagnostic, ShaderKind};

/// The world's image: room above white, for bloom, and no banding.
#[doc(hidden)]
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// `EffectMaterial` in `post2d_prelude.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    params: [[f32; 4]; 4],
    part: [f32; 4],
    pixels: [f32; 4],
    axes: [f32; 4],
    origin: [f32; 4],
    back: [f32; 4],
    look: [f32; 4],
    tube: [f32; 4],
    lens: [f32; 4],
}

/// Where each pass's settings start in the buffer: the most any device asks.
const STEP: u64 = 256;
const _: () = assert!(size_of::<Uniform>() as u64 <= STEP);

/// The smaller pictures bloom is made of, at most.
const LEVELS: usize = 6;
/// How much of each smaller picture is mixed into the next larger one.
const SPREAD: f64 = 0.6;

/// One camera's part of the window: `[x, y, width, height]` in pixels, and
/// from the world to it.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub struct Part {
    #[doc(hidden)]
    pub rect: [u32; 4],
    #[doc(hidden)]
    pub view_proj: Mat4,
}

/// A camera's part as the passes draw it.
struct Shown {
    rect: [u32; 4],
    /// It lies inside an earlier one.
    within: bool,
}

/// A picture passes read, with the settings buffer.
struct Picture {
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    size: [u32; 2],
}

/// The pictures of one window size.
struct Pictures {
    size: [u32; 2],
    /// The world's, and the other one effects take turns with.
    turns: [Picture; 2],
    /// Bloom's, each half the size of the one before; none without bloom.
    levels: Vec<Picture>,
    /// The 3D scene behind the sprites, in the window's format.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    under: Option<ViewOutput>,
}

/// The images a pass reads besides the picture, and their bind group.
type Images = (wgpu::BindGroup, [wgpu::Texture; 2]);

/// The engine's own passes.
struct Passes {
    /// The window's format, which `last` draws into.
    format: wgpu::TextureFormat,
    bright: wgpu::RenderPipeline,
    smaller: wgpu::RenderPipeline,
    larger: wgpu::RenderPipeline,
    last: wgpu::RenderPipeline,
    /// Plain sprites into the world's image.
    sprites: wgpu::RenderPipeline,
    /// Fills a camera's part, and copies a 3D scene, into the world's image.
    views: ViewPipelines,
}

#[doc(hidden)]
pub struct Post {
    inputs: wgpu::BindGroupLayout,
    images: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    clamp: wgpu::Sampler,
    repeat: wgpu::Sampler,
    white: wgpu::Texture,
    passes: Option<Passes>,
    /// The game's effects by id: pipelines into [`FORMAT`].
    effects: Vec<Option<wgpu::RenderPipeline>>,
    settings: wgpu::Buffer,
    /// How many passes' settings fit.
    room: usize,
    pictures: Option<Pictures>,
    /// White twice, for passes that read only the picture.
    no_images: wgpu::BindGroup,
    last_images: Option<Images>,
    effect_images: Vec<Option<Images>>,
    // This frame:
    parts: Vec<Shown>,
    /// The effects that run, by id.
    run: Vec<u32>,
    bloom: bool,
    /// The UI is drawn into the world's image too.
    pub(super) with_ui: bool,
}

fn texture(device: &wgpu::Device, size: [u32; 2], label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn settings_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("2d effects"),
        size: room as u64 * STEP,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn images_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: [&wgpu::TextureView; 2],
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("2d effect images"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(views[1]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// A full-screen pipeline: `entry` of `module` into `format`.
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("2d effect"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_full"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl Post {
    #[doc(hidden)]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let image = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let inputs = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("2d effect picture"),
            entries: &[
                entry(
                    0,
                    fragment,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
                    },
                ),
                entry(1, fragment, image),
                entry(2, fragment, sampler),
            ],
        });
        let images = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("2d effect images"),
            entries: &[
                entry(0, fragment, image),
                entry(1, fragment, image),
                entry(2, fragment, sampler),
            ],
        });
        let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("2d effect"),
            bind_group_layouts: &[Some(&inputs), Some(&images)],
            immediate_size: 0,
        });
        let sampler = |address| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("2d effect"),
                address_mode_u: address,
                address_mode_v: address,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let (clamp, repeat) = (
            sampler(wgpu::AddressMode::ClampToEdge),
            sampler(wgpu::AddressMode::Repeat),
        );
        let white = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("2d effect white"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            white.size(),
        );
        let white_view = white.create_view(&Default::default());
        let no_images = images_group(device, &images, [&white_view; 2], &repeat);
        let room = 8;
        Self {
            inputs,
            images,
            layout,
            clamp,
            repeat,
            white,
            passes: None,
            effects: Vec::new(),
            settings: settings_buffer(device, room),
            room,
            pictures: None,
            no_images,
            last_images: None,
            effect_images: Vec::new(),
            parts: Vec::new(),
            run: Vec::new(),
            bloom: false,
            with_ui: false,
        }
    }

    /// Compiles effect `id` from its composed WGSL (already checked by
    /// `render::diagnose`), new or in place of the old one. On an error the
    /// old one stays.
    #[doc(hidden)]
    pub fn set_effect(
        &mut self,
        device: &wgpu::Device,
        id: u32,
        name: &str,
        composed: &str,
    ) -> Result<(), Box<ShaderDiagnostic>> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = ShaderCode::new(device, Some(name), composed.to_owned());
        let made = pipeline(device, &self.layout, &module, "fs_effect", FORMAT, None);
        if let Some(error) = super::sprite_pipelines::end_scope(scope) {
            return Err(crate::render::without_location(
                name,
                ShaderKind::Effect2D,
                VARIANT,
                format!("the GPU rejected its pipeline: {error}"),
            ));
        }
        let index = id as usize;
        if self.effects.len() <= index {
            self.effects.resize_with(index + 1, || None);
        }
        self.effects[index] = Some(made);
        Ok(())
    }

    /// Effect `id` was freed.
    #[doc(hidden)]
    pub fn free_effect(&mut self, id: u32) {
        if let Some(effect) = self.effects.get_mut(id as usize) {
            *effect = None;
        }
    }

    /// Makes what the frame's looks need: pipelines for a window of `format`
    /// and `size`, the pictures, each pass's settings and bind groups.
    /// `sprites`: a plain sprite pipeline into [`FORMAT`].
    #[allow(clippy::too_many_arguments)]
    #[doc(hidden)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (post, seconds): (&Post2D, f32),
        parts: impl Iterator<Item = Part>,
        (format, size, scale): (wgpu::TextureFormat, [u32; 2], f32),
        textures: &dyn TextureTable,
        sprites: impl FnOnce() -> wgpu::RenderPipeline,
    ) {
        if self.passes.as_ref().is_none_or(|p| p.format != format) {
            self.passes = Some(self.make_passes(device, format, sprites));
        }
        self.bloom = post.bloom > 0.0;
        self.with_ui = post.include_ui;
        self.run.clear();
        let live = |id: u32| self.effects.get(id as usize).is_some_and(Option::is_some);
        self.run
            .extend(post.effects.iter().map(|e| e.effect.id).filter(|&id| live(id)));

        // A part inside an earlier one (a minimap) is in its picture: the
        // effects run there with its own camera, over what the larger one
        // drew, and bloom and the last pass take the larger one alone.
        self.parts.clear();
        let mut views: [Mat4; 8] = [Mat4::IDENTITY; 8];
        for part in parts {
            let Some(rect) = super::views::clip_rect(part.rect, size) else {
                continue;
            };
            let [x, y, w, h] = rect;
            let inside = |o: [u32; 4]| x >= o[0] && y >= o[1] && x + w <= o[0] + o[2] && y + h <= o[1] + o[3];
            if self.parts.len() < views.len() && !self.parts.iter().any(|o| o.rect == rect) {
                views[self.parts.len()] = part.view_proj;
                let within = self.parts.iter().any(|o| inside(o.rect));
                self.parts.push(Shown { rect, within });
            }
        }
        let count = self.parts.len();
        let needed = count * (1 + self.run.len());
        if needed > self.room {
            self.room = needed.next_power_of_two();
            self.settings = settings_buffer(device, self.room);
            self.pictures = None;
        }
        if self.pictures.as_ref().is_none_or(|p| p.size != size) {
            self.pictures = Some(self.make_pictures(device, size));
            self.last_images = None;
        }
        if self.bloom && self.pictures.as_ref().is_some_and(|p| p.levels.is_empty()) {
            let mut levels = Vec::with_capacity(LEVELS);
            let mut at = size;
            while levels.len() < LEVELS && at[0].min(at[1]) >= 8 {
                at = at.map(|side| side.div_ceil(2));
                levels.push(self.picture(device, at, "2d bloom"));
            }
            if let Some(pictures) = &mut self.pictures {
                pictures.levels = levels;
            }
            self.last_images = None;
        }
        // Too small a window to blur.
        self.bloom &= self.pictures.as_ref().is_some_and(|p| !p.levels.is_empty());

        let lut = post.lut.and_then(|t| textures.texture(t.id)).map(|t| t.texture.clone());
        let steps = lut.as_ref().map_or(0.0, |t| t.height() as f32);
        let crt = post.crt.unwrap_or(crate::post2d::Crt {
            lines: 0.0,
            ..Default::default()
        });
        let writes = queue.uploading(Upload::Uniforms);
        let whole = Vec2::new(size[0] as f32, size[1] as f32);
        for (i, (&Shown { rect: [x, y, w, h], .. }, view_proj)) in self.parts.iter().zip(views).enumerate() {
            let back = view_proj.inverse();
            let world = |x: f32, y: f32| back.project_point3(Vec3::new(x, y, 0.0)).truncate();
            let origin = world(-1.0, 1.0);
            let axes = Mat2::from_cols(world(1.0, 1.0) - origin, world(-1.0, -1.0) - origin);
            let to_uv = axes.inverse();
            let pixels = Vec2::new(w as f32, h as f32);
            let two = |a: Vec2, b: Vec2| [a.x, a.y, b.x, b.y];
            let mut uniform = Uniform {
                params: [[0.0; 4]; 4],
                part: two(Vec2::new(x as f32, y as f32) / whole, pixels / whole),
                pixels: two(pixels, 1.0 / pixels),
                axes: two(axes.x_axis, axes.y_axis),
                origin: two(origin, Vec2::new(seconds, scale)),
                back: two(to_uv.x_axis, to_uv.y_axis),
                look: [
                    if self.bloom { post.bloom.max(0.0) } else { 0.0 },
                    post.vignette.clamp(0.0, 1.0),
                    post.saturation.max(0.0),
                    steps,
                ],
                tube: [
                    post.bloom_threshold.max(0.0),
                    crt.lines.max(0.0),
                    crt.scanlines.clamp(0.0, 1.0),
                    crt.curve.max(0.0),
                ],
                lens: [crt.fringe, 0.0, 0.0, 0.0],
            };
            let write = |slot: usize, uniform: &Uniform| {
                writes.write_buffer(&self.settings, slot as u64 * STEP, bytemuck::bytes_of(uniform));
            };
            write(i, &uniform);
            let running = post.effects.iter().filter(|e| live(e.effect.id));
            for (e, effect) in running.enumerate() {
                uniform.params = effect.params.map(|p| p.to_array());
                write((1 + e) * count + i, &uniform);
            }
        }

        // The images each pass reads, bound again when one was replaced.
        let running = self.run.len();
        self.effect_images
            .resize_with(running.max(self.effect_images.len()), || None);
        for (slot, effect) in post.effects.iter().filter(|e| live(e.effect.id)).enumerate() {
            let shown = effect.textures.map(|t| {
                t.and_then(|t| textures.texture(t.id))
                    .map_or_else(|| self.white.clone(), |t| t.texture.clone())
            });
            if self.effect_images[slot].as_ref().is_none_or(|(_, made)| *made != shown) {
                let views = [0, 1].map(|i| super::gpu_textures::first_level(&shown[i]));
                let group = images_group(device, &self.images, [&views[0], &views[1]], &self.repeat);
                self.effect_images[slot] = Some((group, shown));
            }
        }
        let table = lut.unwrap_or_else(|| self.white.clone());
        if let Some(pictures) = &self.pictures
            && self.last_images.as_ref().is_none_or(|(_, made)| made[1] != table)
        {
            let white = self.white.create_view(&Default::default());
            let glow = pictures.levels.first().map_or(&white, |l| &l.view);
            let table_view = super::gpu_textures::first_level(&table);
            let group = images_group(device, &self.images, [glow, &table_view], &self.clamp);
            self.last_images = Some((group, [self.white.clone(), table]));
        }
    }

    fn make_passes(
        &self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sprites: impl FnOnce() -> wgpu::RenderPipeline,
    ) -> Passes {
        let source = [include_str!("post2d_prelude.wgsl"), include_str!("post2d.wgsl")].concat();
        let module = ShaderCode::new(device, Some("2d looks"), source);
        let mix = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::OneMinusConstant,
            operation: wgpu::BlendOperation::Add,
        };
        let mix = wgpu::BlendState { color: mix, alpha: mix };
        let make = |entry, format, blend| pipeline(device, &self.layout, &module, entry, format, blend);
        Passes {
            format,
            bright: make("fs_bright", FORMAT, None),
            smaller: make("fs_smaller", FORMAT, None),
            larger: make("fs_larger", FORMAT, Some(mix)),
            last: make("fs_last", format, None),
            sprites: sprites(),
            views: ViewPipelines::new(device, FORMAT),
        }
    }

    fn picture(&self, device: &wgpu::Device, size: [u32; 2], label: &str) -> Picture {
        let view = texture(device, size, label).create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.inputs,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.settings,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.clamp),
                },
            ],
        });
        Picture { view, group, size }
    }

    fn make_pictures(&self, device: &wgpu::Device, size: [u32; 2]) -> Pictures {
        Pictures {
            size,
            turns: [
                self.picture(device, size, "2d world"),
                self.picture(device, size, "2d world after an effect"),
            ],
            levels: Vec::new(),
            under: None,
        }
    }

    /// The image the world is drawn into, and what draws plain sprites and
    /// cameras' backgrounds into it. `None` until [`prepare`](Self::prepare)d.
    #[doc(hidden)]
    pub fn world(&self) -> Option<(&wgpu::TextureView, &wgpu::RenderPipeline, &ViewPipelines)> {
        let passes = self.passes.as_ref()?;
        Some((&self.pictures.as_ref()?.turns[0].view, &passes.sprites, &passes.views))
    }

    /// Makes the image a 3D scene behind the sprites is drawn into, in the
    /// format of `views`.
    #[cfg(feature = "3d")]
    pub(super) fn make_under(&mut self, device: &wgpu::Device, views: &ViewPipelines) {
        if let Some(pictures) = &mut self.pictures {
            let [w, h] = pictures.size;
            views.output(device, &mut pictures.under, (w, h));
        }
    }

    /// The image [`make_under`](Self::make_under) made.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn under(&self) -> Option<&wgpu::TextureView> {
        Some(&self.pictures.as_ref()?.under.as_ref()?.view)
    }

    /// Copies the 3D scene into the world's image.
    #[cfg(feature = "3d")]
    pub(super) fn copy_under(&self, encoder: &mut wgpu::CommandEncoder) {
        let (Some(pictures), Some(passes)) = (&self.pictures, &self.passes) else {
            return;
        };
        let Some(under) = &pictures.under else { return };
        let [w, h] = pictures.size;
        let mut pass = begin(
            encoder,
            &pictures.turns[0].view,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            None,
        );
        passes.views.copy(&mut pass, under, [0, 0, w, h]);
    }

    /// The game's effects and the ready-made looks over the world's image,
    /// into `target`; what no camera shows is `clear`.
    #[doc(hidden)]
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clear: crate::color::Color,
        timer: Option<&GpuTimer>,
    ) {
        let (Some(pictures), Some(passes), Some((last_images, _))) = (&self.pictures, &self.passes, &self.last_images)
        else {
            return;
        };
        let count = self.parts.len();
        let nothing = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        // Draws `from` with `pipeline` in each camera's part of the pass's
        // picture, `size` big: an effect, whose settings are not the first,
        // in those inside another too.
        let parts = |pass: &mut wgpu::RenderPass<'_>,
                     pipeline: &wgpu::RenderPipeline,
                     (from, images): (&Picture, &wgpu::BindGroup),
                     size: [u32; 2],
                     first: usize| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, images, &[]);
            let scale = [0, 1].map(|i| size[i] as f32 / pictures.size[i] as f32);
            for (i, part) in self.parts.iter().enumerate() {
                if part.within && first == 0 {
                    continue;
                }
                let [x, y, w, h] = part.rect;
                let [x, w] = [x, w].map(|v| v as f32 * scale[0]);
                let [y, h] = [y, h].map(|v| v as f32 * scale[1]);
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
                pass.set_bind_group(0, &from.group, &[(first + i) as u32 * STEP as u32]);
                pass.draw(0..3, 0..1);
            }
        };
        let mut shown = 0;
        for (slot, &id) in self.run.iter().enumerate() {
            let (Some(Some(pipeline)), Some(Some((images, _)))) =
                (self.effects.get(id as usize), self.effect_images.get(slot))
            else {
                continue;
            };
            let to = &pictures.turns[1 - shown];
            let mut pass = begin(encoder, &to.view, nothing, timer.and_then(|t| t.pass("2d effects")));
            parts(
                &mut pass,
                pipeline,
                (&pictures.turns[shown], images),
                to.size,
                (1 + slot) * count,
            );
            shown = 1 - shown;
        }
        let picture = &pictures.turns[shown];
        if self.bloom {
            for (i, to) in pictures.levels.iter().enumerate() {
                let (pipeline, from) = match i.checked_sub(1) {
                    None => (&passes.bright, picture),
                    Some(larger) => (&passes.smaller, &pictures.levels[larger]),
                };
                let mut pass = begin(encoder, &to.view, nothing, timer.and_then(|t| t.pass("2d bloom")));
                parts(&mut pass, pipeline, (from, &self.no_images), to.size, 0);
            }
            for pair in pictures.levels.windows(2).rev() {
                let [to, from] = pair else { continue };
                let timed = timer.and_then(|t| t.pass("2d bloom"));
                let mut pass = begin(encoder, &to.view, wgpu::LoadOp::Load, timed);
                pass.set_blend_constant(wgpu::Color {
                    r: SPREAD,
                    g: SPREAD,
                    b: SPREAD,
                    a: SPREAD,
                });
                parts(&mut pass, &passes.larger, (from, &self.no_images), to.size, 0);
            }
        }
        let [r, g, b, a] = clear.to_linear();
        let clear = wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a });
        let mut pass = begin(encoder, target, clear, timer.and_then(|t| t.pass("2d looks")));
        parts(&mut pass, &passes.last, (picture, last_images), pictures.size, 0);
    }
}

fn begin<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("2d effects"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}
