//! Global illumination's GPU side (see `three/gi.rs` for the probes).
//!
//! - The **atlas** the material shaders read the probes from (binding 10
//!   of the frame, see `gi.wgsl`): each probe slot's light tile (8x8) in
//!   the top part and its distance tile (16x16) below, 64 to a row.
//! - The **views**: six 16x16 views per probe updated this frame, side by
//!   side (one row per probe), drawn with the material shaders (see
//!   `Renderer3D::record_gi`), lit by a **shadow map** of their own.
//! - The **update** compute pass (`gi_update.wgsl`): turns each probe's
//!   views into its tiles in a scratch image, which is then copied into
//!   the atlas. Beside each light tile (in the right half of the light
//!   tiles' rows, which they leave free) goes its **settled** tile: the
//!   light extrapolated to where the bounces settle, which the camera's
//!   view reads; the probes' own views read the light tile. The update
//!   also marks probes inside thin walls, which give no light.
//! - The **change readback**: each slot's history (how much its light
//!   changed the last time it looked) is copied out after the update and
//!   read back a frame or two later, for the probe planner, which gives
//!   probes whose light is still changing their turns sooner (see
//!   `three/gi.rs`, `GI_CHANGE_BOOST`).

use super::lights::LightTextures;
use crate::render::shader_code::ShaderDevice as _;
use crate::render::traffic::{NewBuffer, Upload};
use crate::three::MAX_GI_PROBES_PER_FRAME;
use crate::three::gi::{GI_SHADOW_SIZE, GiFrame};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Each probe view's width and height, in pixels (`GI_VIEW` in
/// `gi_update.wgsl`).
pub(super) const VIEW_SIZE: u32 = 16;
/// The most probes the views have room for.
const MAX_UPDATES: u32 = MAX_GI_PROBES_PER_FRAME;
/// Probe tiles per row of the atlas.
const COLUMNS: u32 = 64;
/// A probe slot's light and distance tiles' widths.
const LIGHT_TILE: u32 = 8;
const DEPTH_TILE: u32 = 16;
const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes of history per probe slot (a `vec4<f32>` in `gi_update.wgsl`).
const HISTORY_BYTES: u64 = 16;
/// The change readback's states.
const FREE: u8 = 0;
const COPIED: u8 = 1;
const MAPPING: u8 = 2;
const READY: u8 = 3;

/// The history read back for the probe planner: copied out after an
/// update (when the last copy has been read), mapped after the submit,
/// read when the map is done.
struct ChangeReadback {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// The slots it holds.
    slots: usize,
}

/// One probe to update, as `gi_update.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct ProbeUpdate {
    probe: [f32; 4],
    tile: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Updates {
    list: [ProbeUpdate; MAX_UPDATES as usize],
    params: [f32; 4],
    /// Probes along each axis, and the spacing.
    grid: [f32; 4],
    /// The night's light, and how much color the rest of the sky's keeps.
    soften: [f32; 4],
    /// How bright the sky's light is, and how bright its maps already are.
    strength: [f32; 4],
}

/// A sun shadow map the probes' views are lit with.
#[doc(hidden)]
pub struct GiShadow {
    /// The map as a one-layer array (for the frame), and as the pass's target.
    pub array: wgpu::TextureView,
    pub target: wgpu::TextureView,
    /// Each view's frame bind group with this map (made by the renderer,
    /// from its frame sources).
    pub face_groups: Vec<wgpu::BindGroup>,
    /// Which drawing it holds (`GiSun::drawing`).
    drawing: Option<u32>,
}

#[doc(hidden)]
pub struct Gi {
    layout: wgpu::BindGroupLayout,
    /// The update's group 0: only the sky's light (the frame's bindings 3
    /// and 4). Binding the whole frame there (its shadow maps) in a compute
    /// pass costs a millisecond on some GPUs.
    sky_layout: wgpu::BindGroupLayout,
    sky_group: Option<wgpu::BindGroup>,
    pipeline: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
    /// What `uniform` holds: only what changed is uploaded.
    uniform_mirror: crate::render::traffic::Mirror,
    atlas: wgpu::Texture,
    pub atlas_view: wgpu::TextureView,
    /// Each slot's history, for its settled tile (see `gi_update.wgsl`).
    history: wgpu::Buffer,
    /// Probe slots the atlas has room for, and its rows of tiles.
    slots: usize,
    rows: u32,
    /// The probes' views (multisampled), what they resolve into, and
    /// their depth.
    pub views: wgpu::TextureView,
    pub resolve: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    /// `depth`'s depth alone, as the update reads it.
    depth_read: wgpu::TextureView,
    scratch: wgpu::Texture,
    group: wgpu::BindGroup,
    /// Each view's frame (camera and light).
    pub face_buffers: Vec<wgpu::Buffer>,
    /// What each of `face_buffers` holds.
    pub face_mirrors: Vec<crate::render::traffic::Mirror>,
    /// The lights near the probes.
    pub lights: LightTextures,
    /// The views' sun shadow maps, one for each grid's probes.
    pub shadows: [GiShadow; 2],
    /// Which of them this frame's probes use, and whether it's drawn again.
    turn: usize,
    pub draw_shadow: bool,
    /// This frame's updates: (slot, tile column, tile row).
    updates: Vec<(u32, u32, u32)>,
    readback: ChangeReadback,
}

impl Gi {
    /// `samples`: the views' multisampling; `uniform_size`: a view's frame
    /// uniform's size.
    /// `scene_depth`: the scene depth's format, which the material
    /// pipelines drawing the views draw into.
    pub fn new(device: &wgpu::Device, samples: u32, scene_depth: wgpu::TextureFormat, uniform_size: u64) -> Self {
        let texture = |entry: wgpu::BindingType, binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: entry,
            count: None,
        };
        let float = |multisampled| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        };
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d gi update layout"),
            entries: &[
                texture(
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    0,
                ),
                texture(float(false), 1),
                texture(
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                    2,
                ),
                texture(float(false), 3),
                texture(
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: ATLAS_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    4,
                ),
                texture(
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    5,
                ),
            ],
        });
        let sky_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3d gi sky layout"),
            entries: &[
                texture(
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    3,
                ),
                texture(wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), 4),
            ],
        });
        let module = crate::render::shader_code::ShaderCode::new(
            device,
            Some("3d gi update"),
            super::gpu3d::depth_samples(&super::gpu3d::gi_update_source(), samples).into_owned(),
        );
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d gi update"),
            bind_group_layouts: &[Some(&sky_layout), None, None, Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("3d gi update"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("cs_update"),
            // The shader writes every workgroup value before reading it (see
            // `gi_update.wgsl`), so it doesn't need wgpu to zero them first.
            // Direct3D 12's FXC took 18 to 30 s to compile that zeroing (one
            // thread storing the 1,536 texels of the views) in a debug build,
            // and over 8 minutes with a release build's optimizations; without
            // it, 1 and 4 s.
            compilation_options: wgpu::PipelineCompilationOptions {
                zero_initialize_workgroup_memory: false,
                ..Default::default()
            },
            cache: None,
        });
        let uniform = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("3d gi updates"),
            size: size_of::<Updates>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | crate::render::traffic::MIRRORED,
            mapped_at_creation: false,
        });
        let image = |label, size: (u32, u32), samples, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let views_size = (6 * VIEW_SIZE, MAX_UPDATES * VIEW_SIZE);
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let sampled = wgpu::TextureUsages::TEXTURE_BINDING;
        let views =
            (samples > 1).then(|| image("3d gi views", views_size, samples, super::gpu3d::HDR_FORMAT, attachment));
        let resolve = image(
            "3d gi views resolved",
            views_size,
            1,
            super::gpu3d::HDR_FORMAT,
            attachment | sampled,
        );
        let depth = image(
            "3d gi views depth",
            views_size,
            samples,
            scene_depth,
            attachment | sampled,
        );
        let scratch = image(
            "3d gi scratch",
            (2 * LIGHT_TILE + DEPTH_TILE, MAX_UPDATES * DEPTH_TILE),
            1,
            ATLAS_FORMAT,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let shadows = [(); 2].map(|()| {
            let map = image(
                "3d gi shadow map",
                (GI_SHADOW_SIZE, GI_SHADOW_SIZE),
                1,
                DEPTH_FORMAT,
                attachment | sampled,
            );
            GiShadow {
                array: map.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                }),
                target: map.create_view(&Default::default()),
                face_groups: Vec::new(),
                drawing: None,
            }
        });
        let face_buffers = (0..MAX_UPDATES * 6)
            .map(|_| {
                device.new_buffer(&wgpu::BufferDescriptor {
                    label: Some("3d gi view frame"),
                    size: uniform_size,
                    usage: wgpu::BufferUsages::UNIFORM
                        | wgpu::BufferUsages::COPY_DST
                        | crate::render::traffic::MIRRORED,
                    mapped_at_creation: false,
                })
            })
            .collect();
        let (atlas, atlas_view) = Self::atlas(device, 1);
        let history = Self::history(device, 1);
        let readback = ChangeReadback::new(device, 1);
        let resolve = resolve.create_view(&Default::default());
        // One sample per pixel: the views draw into the resolved image itself.
        let views = views.map_or_else(|| resolve.clone(), |v| v.create_view(&Default::default()));
        let depth_read = depth.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let depth = depth.create_view(&Default::default());
        let group = Self::group(
            device,
            &layout,
            &uniform,
            &resolve,
            &depth_read,
            &atlas_view,
            &scratch,
            &history,
        );
        Self {
            layout,
            sky_layout,
            sky_group: None,
            pipeline,
            uniform,
            uniform_mirror: Default::default(),
            atlas,
            atlas_view,
            history,
            slots: 0,
            rows: 1,
            views,
            resolve,
            depth,
            depth_read,
            scratch,
            group,
            face_mirrors: (0..MAX_UPDATES * 6).map(|_| Default::default()).collect(),
            face_buffers,
            lights: LightTextures::new(device),
            shadows,
            turn: 0,
            draw_shadow: false,
            updates: Vec::new(),
            readback,
        }
    }

    /// An atlas with `rows` rows of probe tiles, zero (no probe) in each.
    fn atlas(device: &wgpu::Device, rows: u32) -> (wgpu::Texture, wgpu::TextureView) {
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d gi probes"),
            size: wgpu::Extent3d {
                width: COLUMNS * DEPTH_TILE,
                height: rows * (LIGHT_TILE + DEPTH_TILE),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ATLAS_FORMAT,
            // Tests read the probes' codes back (`probe_codes`).
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | if cfg!(any(test, feature = "test-support")) {
                    wgpu::TextureUsages::COPY_SRC
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
        });
        let view = atlas.create_view(&Default::default());
        (atlas, view)
    }

    /// The history of `slots` probe slots, zero (none yet) in each.
    fn history(device: &wgpu::Device, slots: usize) -> wgpu::Buffer {
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("3d gi history"),
            size: HISTORY_BYTES * slots.max(1) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        resolve: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        atlas: &wgpu::TextureView,
        scratch: &wgpu::Texture,
        history: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let scratch = scratch.create_view(&Default::default());
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d gi update"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                view(1, resolve),
                view(2, depth),
                view(3, atlas),
                view(4, &scratch),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: history.as_entire_binding(),
                },
            ],
        })
    }

    /// Binds the sky's light (the frame's sky texture and sampler) for the
    /// update.
    pub fn set_sky(&mut self, device: &wgpu::Device, sky: &wgpu::TextureView, sampler: &wgpu::Sampler) {
        self.sky_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d gi sky"),
            layout: &self.sky_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(sky),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        }));
    }

    /// The sun shadow map this frame's probes are lit with.
    pub fn shadow(&self) -> &GiShadow {
        &self.shadows[self.turn]
    }

    /// Whether the views' frame bind groups are still to be made.
    pub fn unbound(&self) -> bool {
        self.shadows.iter().any(|s| s.face_groups.is_empty())
    }

    /// Rows of tiles the atlas has.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// Makes the atlas fit `frame`'s grid (true when it's a new one: the
    /// frame bind groups must take it), and writes this frame's updates.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &GiFrame,
        sky: super::environment::SoftSky,
    ) -> bool {
        let [soften, strength] = sky.settings();
        let slots = frame.grid.total() + frame.outer.total();
        let remade = slots != self.slots;
        if remade {
            self.slots = slots;
            self.rows = (slots as u32).div_ceil(COLUMNS).max(1);
            (self.atlas, self.atlas_view) = Self::atlas(device, self.rows);
            self.history = Self::history(device, slots);
            self.readback = ChangeReadback::new(device, slots);
            self.group = Self::group(
                device,
                &self.layout,
                &self.uniform,
                &self.resolve,
                &self.depth_read,
                &self.atlas_view,
                &self.scratch,
                &self.history,
            );
        }
        self.turn = usize::from(frame.outer_turn);
        let (shadow, drawing) = (&mut self.shadows[self.turn], Some(frame.sun().drawing));
        self.draw_shadow = shadow.drawing != drawing;
        shadow.drawing = drawing;
        self.read_changes(frame.changes());
        self.updates.clear();
        let (grid, first) = if frame.outer_turn {
            (&frame.outer, frame.grid.total())
        } else {
            (&frame.grid, 0)
        };
        let mut updates = Updates {
            list: [ProbeUpdate::default(); MAX_UPDATES as usize],
            params: [frame.near, frame.far, self.rows as f32, first as f32],
            grid: grid.counts.as_vec3().extend(grid.spacing).to_array(),
            soften,
            strength,
        };
        for (u, out) in frame.updates.iter().zip(&mut updates.list) {
            let (column, row) = (u.slot % COLUMNS, u.slot / COLUMNS);
            self.updates.push((u.slot, column, row));
            *out = ProbeUpdate {
                probe: u.position.extend(u.code).to_array(),
                tile: [column as f32, row as f32, u.keep, u.slot as f32],
            };
        }
        self.uniform_mirror
            .upload(queue, Upload::Uniforms, &self.uniform, 0, bytemuck::bytes_of(&updates));
        remade
    }

    /// How many probes are updated this frame.
    /// Whether [`update`](Self::update) records anything.
    pub fn updates_probes(&self) -> bool {
        self.sky_group.is_some() && !self.updates.is_empty()
    }

    pub fn update_count(&self) -> usize {
        self.updates.len()
    }

    /// The update pass, after the views are drawn: each probe's tiles into
    /// the scratch image, then into the atlas.
    pub fn update(&self, encoder: &mut wgpu::CommandEncoder, timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        let Some(sky) = &self.sky_group else {
            return;
        };
        if self.updates.is_empty() {
            return;
        }
        super::gpu3d::mark_step("update");
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("3d gi update"),
                timestamp_writes: timestamps,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, sky, &[]);
            pass.set_bind_group(3, &self.group, &[]);
            pass.dispatch_workgroups(5, 1, self.updates.len() as u32);
        }
        let tile = |x, y| wgpu::TexelCopyTextureInfo {
            texture: &self.atlas,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        let scratch = |x, y| wgpu::TexelCopyTextureInfo {
            texture: &self.scratch,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        let size = |s| wgpu::Extent3d {
            width: s,
            height: s,
            depth_or_array_layers: 1,
        };
        if self.readback.state.load(Ordering::Acquire) == FREE {
            let bytes = HISTORY_BYTES * self.readback.slots as u64;
            encoder.copy_buffer_to_buffer(&self.history, 0, &self.readback.buffer, 0, bytes);
            self.readback.state.store(COPIED, Ordering::Release);
        }
        for (k, &(_, column, row)) in self.updates.iter().enumerate() {
            let y = k as u32 * DEPTH_TILE;
            encoder.copy_texture_to_texture(
                scratch(0, y),
                tile(column * LIGHT_TILE, row * LIGHT_TILE),
                size(LIGHT_TILE),
            );
            encoder.copy_texture_to_texture(
                scratch(LIGHT_TILE, y),
                tile(column * DEPTH_TILE, self.rows * LIGHT_TILE + row * DEPTH_TILE),
                size(DEPTH_TILE),
            );
            encoder.copy_texture_to_texture(
                scratch(LIGHT_TILE + DEPTH_TILE, y),
                tile((COLUMNS + column) * LIGHT_TILE, row * LIGHT_TILE),
                size(LIGHT_TILE),
            );
        }
    }
}

impl ChangeReadback {
    fn new(device: &wgpu::Device, slots: usize) -> Self {
        Self {
            buffer: device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("3d gi change readback"),
                size: HISTORY_BYTES * slots.max(1) as u64,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            state: Arc::new(AtomicU8::new(FREE)),
            slots,
        }
    }
}

impl Gi {
    /// Starts reading back the history copied out this frame. Call after
    /// submitting.
    pub fn submitted(&self) {
        let r = &self.readback;
        if r.state.load(Ordering::Acquire) != COPIED {
            return;
        }
        r.state.store(MAPPING, Ordering::Release);
        let state = r.state.clone();
        r.buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            state.store(if result.is_ok() { READY } else { FREE }, Ordering::Release);
        });
    }

    /// Hands a finished readback to the planner: each slot's last change
    /// over its light (its expected light, which a rising light stays
    /// under: see `gi_update.wgsl`).
    fn read_changes(&self, changes: &crate::three::gi::GiChanges) {
        let r = &self.readback;
        if r.state.load(Ordering::Acquire) != READY {
            return;
        }
        if let Ok(view) = r.buffer.get_mapped_range(..) {
            let history: &[[f32; 4]] = bytemuck::cast_slice(&view);
            if r.slots == self.slots
                && let Ok(mut out) = changes.lock()
            {
                out.clear();
                out.extend(history.iter().take(r.slots).map(|h| {
                    let light = h[2].max(h[0].abs());
                    [if light > 1e-4 { h[0].abs() / light } else { 0.0 }, h[3]]
                }));
            }
        }
        r.buffer.unmap();
        r.state.store(FREE, Ordering::Release);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Gi {
    /// Each slot's code: which probe it holds (`GiGrid::code`) and its lift, negated
    /// where the update found the probe buried in a wall (see
    /// `gi_update.wgsl`), 0 where none yet. Waits for the GPU.
    pub fn probe_codes(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<f32> {
        let texels = crate::render::render_test_support::read_texture(device, queue, &self.atlas);
        let width = (COLUMNS * DEPTH_TILE) as usize;
        let half = |at: usize| {
            let h = u16::from_le_bytes([texels[at], texels[at + 1]]);
            let (sign, exp, frac) = (h >> 15, i32::from((h >> 10) & 31), f32::from(h & 1023));
            let v = match exp {
                0 => frac * 2f32.powi(-24),
                31 => f32::INFINITY,
                _ => (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
            };
            if sign == 1 { -v } else { v }
        };
        (0..self.slots)
            .map(|slot| {
                let (column, row) = (slot % COLUMNS as usize, slot / COLUMNS as usize);
                let (x, y) = (column * LIGHT_TILE as usize + 1, row * LIGHT_TILE as usize + 1);
                half(((y * width + x) * 4 + 3) * 2)
            })
            .collect()
    }

    /// See `Renderer3D::check_mirrors`.
    pub fn check_mirrors(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.uniform_mirror
            .check(device, queue, &self.uniform, 0, "probe updates");
        for (mirror, buffer) in self.face_mirrors.iter().zip(&self.face_buffers) {
            mirror.check(device, queue, buffer, 0, "probe face frame uniform");
        }
    }
}

impl Gi {
    /// Counts the probe atlas, its capture views and everything the
    /// updates draw with as probes (see `memory.rs`).
    pub fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        t.buffer(C::Probes, "probe uniforms", &self.uniform);
        t.texture(C::Probes, "probe atlas", &self.atlas);
        t.buffer(C::Probes, "probe history", &self.history);
        t.buffer(C::Probes, "probe change readback", &self.readback.buffer);
        if self.views != self.resolve {
            t.view(C::Probes, "probe capture", &self.views);
        }
        for (label, view) in [
            ("probe capture resolve", &self.resolve),
            ("probe capture depth", &self.depth),
            ("probe capture shadow map", &self.shadows[0].target),
            ("coarse probe capture shadow map", &self.shadows[1].target),
        ] {
            t.view(C::Probes, label, view);
        }
        t.texture(C::Probes, "probe scratch", &self.scratch);
        for buffer in &self.face_buffers {
            t.buffer(C::Probes, "probe face uniforms", buffer);
        }
        self.lights.tally_memory(t, C::Probes);
    }
}
