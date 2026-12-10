//! Path batches on the GPU-driven path (see `three/paths.rs`): their paths
//! and their instances' motions are uploaded once, in buffers of the
//! batch's own; each frame a compute dispatch (`paths.wgsl`), first in the
//! culling pass, places every instance from the batch's clock, writing its
//! record where it is in its pool (the matrix, the bounding sphere and the
//! last frame's transform) and each cell's box. Culling, shadows and the
//! motion pass then read the records as they read any batch's. A frame
//! uploads the clock (64 bytes a batch) and the motions that changed.
use super::*;
use crate::three::paths::{PathFrame, PathState};

/// Bytes of a batch's parameters (`Params` in `paths.wgsl`).
const PARAMS: u64 = 64;

/// The pipeline that places path batches' instances, made with the first.
pub(in crate::render::gpu3d) struct PathPass {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl PathPass {
    fn new(device: &wgpu::Device) -> Self {
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("instance paths"),
            entries: &[
                storage(0, false),
                storage(1, true),
                storage(2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(PARAMS),
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("instance paths"),
            source: wgpu::ShaderSource::Wgsl(include_str!("paths.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("instance paths"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }
}

/// A GPU-driven path batch's buffers and this frame's state.
pub(in crate::render::gpu3d) struct GpuPaths {
    /// The pool its records are in.
    pool: usize,
    /// The baked paths and the instances' motions (see `paths.wgsl`).
    paths: wgpu::Buffer,
    motion: wgpu::Buffer,
    params: wgpu::Buffer,
    /// The parameters as last written (the clock's two times change).
    words: [u32; 16],
    /// Its bind group, and the generation of its pool's records buffer it
    /// was made with (a pool that grows replaces it).
    bind: Option<(wgpu::BindGroup, u32)>,
    /// Workgroups: one a cell, `row` to a row.
    cells: u32,
    row: u32,
    /// Whether its instances move this frame: then it draws its motion
    /// vectors (see `draw_batch_level`).
    pub(in crate::render::gpu3d) moving: bool,
    /// Whether the compute pass places its instances this frame: while
    /// they move, and once after its records were written from the
    /// engine's (which places them only at its own reads). A batch that
    /// stands still keeps last frame's records, motion vectors aside: it
    /// draws none then.
    place: bool,
    /// Its records were just written: the next frame places them too.
    fresh: bool,
}

impl GpuPaths {
    /// Uploads `batch`'s paths and motions (`state`), its records being at
    /// byte `at` of pool `pool`'s records buffer.
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        culling: &mut Culling,
        batch: &Batch,
        state: &PathState,
        (pool, at): (usize, u64),
    ) -> Self {
        culling.paths.get_or_insert_with(|| PathPass::new(device));
        let paths = Self::buffer(device, "instance path points", bytemuck::cast_slice(&state.baked.words));
        let motion = Self::buffer(device, "instance path motions", bytemuck::cast_slice(&state.motion));
        let params = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("instance path parameters"),
            size: PARAMS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let custom = batch.custom.is_some();
        let cells = batch.cells.len() as u32;
        let row = cells.clamp(1, culling.max_groups);
        let (center, radius) = batch.bounds;
        let time = state.since_epoch().to_bits();
        let words = [
            (at / 16) as u32,
            batch.instances.len() as u32,
            cells,
            (record_bytes_of(custom, true) / 16) as u32,
            u32::from(custom),
            row,
            state.baked.count as u32,
            0,
            time,
            time,
            radius.to_bits(),
            0,
            center.x.to_bits(),
            center.y.to_bits(),
            center.z.to_bits(),
            0,
        ];
        queue
            .uploading(Upload::Uniforms)
            .write_buffer(&params, 0, bytemuck::cast_slice(&words));
        Self {
            pool,
            paths,
            motion,
            params,
            words,
            bind: None,
            cells,
            row,
            moving: false,
            place: true,
            fresh: true,
        }
    }

    fn buffer(device: &wgpu::Device, label: &'static str, contents: &[u8]) -> wgpu::Buffer {
        // A storage binding is never empty.
        let padded = [0u8; 16];
        let contents = if contents.is_empty() { &padded[..] } else { contents };
        device
            .uploading(Upload::StaticBatches)
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            })
    }

    /// This frame of the batch (see `Graphics::flush_instance_paths`): the
    /// clock, and the motions and paths that changed.
    pub(super) fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        state: &PathState,
        frame: &PathFrame<'_>,
    ) {
        let (time, past) = (frame.time.to_bits(), frame.past.to_bits());
        if self.words[8] != time || self.words[9] != past || self.words[6] != state.baked.count as u32 {
            self.words[6] = state.baked.count as u32;
            self.words[8] = time;
            self.words[9] = past;
            queue
                .uploading(Upload::Uniforms)
                .write_buffer(&self.params, 0, bytemuck::cast_slice(&self.words));
        }
        if frame.paths {
            let words: &[u8] = bytemuck::cast_slice(&state.baked.words);
            if words.len() as u64 > self.paths.size() {
                self.paths = Self::buffer(device, "instance path points", words);
                self.bind = None;
            } else if !words.is_empty() {
                queue
                    .uploading(Upload::StaticBatches)
                    .write_buffer(&self.paths, 0, words);
            }
        }
        if frame.all {
            queue
                .uploading(Upload::StaticBatches)
                .write_buffer(&self.motion, 0, bytemuck::cast_slice(&state.motion));
        } else {
            // Changed motions a few apart are written together.
            let changed = frame.changed;
            let mut i = 0;
            while i < changed.len() {
                let start = changed[i];
                let mut end = start + 1;
                i += 1;
                while i < changed.len() && changed[i] <= end + INSTANCE_BRIDGE as u32 {
                    end = changed[i] + 1;
                    i += 1;
                }
                queue.uploading(Upload::StaticBatches).write_buffer(
                    &self.motion,
                    u64::from(start) * 32,
                    bytemuck::cast_slice(&state.motion[start as usize..end as usize]),
                );
            }
        }
        self.moving = frame.moving;
        self.place = frame.moving || self.fresh;
        self.fresh = false;
    }

    /// Its records were written from the engine's: placed this frame and
    /// the next.
    pub(super) fn refresh(&mut self) {
        self.place = true;
        self.fresh = true;
    }

    /// Makes its bind group again where its pool's records buffer was
    /// replaced (or its paths' buffer grew).
    fn bind(&mut self, device: &wgpu::Device, culling: &Culling) {
        let (Some(pass), Some(pool)) = (&culling.paths, culling.pools.get(self.pool)) else {
            return;
        };
        let records = &pool.records;
        if self.bind.as_ref().is_some_and(|(_, g)| *g == records.generation) {
            return;
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("instance paths"),
            layout: &pass.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: records.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.paths.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.motion.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.params.as_entire_binding(),
                },
            ],
        });
        self.bind = Some((bind, records.generation));
    }

    /// Places the batch's instances: one workgroup a cell.
    pub(super) fn dispatch(&self, pass: &mut wgpu::ComputePass<'_>, paths: &PathPass) {
        let Some((bind, _)) = &self.bind else {
            return;
        };
        if !self.place {
            return;
        }
        pass.set_pipeline(&paths.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups(self.row, self.cells.div_ceil(self.row), 1);
    }

    pub(super) fn tally_memory(&self, t: &mut crate::render::memory::MemoryTally) {
        use crate::render::memory::MemoryClass as C;
        t.buffer(C::InstanceBatches, "instance path points", &self.paths);
        t.buffer(C::InstanceBatches, "instance path motions", &self.motion);
        t.buffer(C::InstanceBatches, "instance path parameters", &self.params);
    }
}

impl Renderer3D {
    /// Whether batch row `id` is a path batch the compute pass places.
    pub fn instance_paths_on_gpu(&self, id: u32) -> bool {
        self.static_batches
            .get(id as usize)
            .and_then(Option::as_ref)
            .is_some_and(|b| b.paths.is_some())
    }

    /// Path batch row `id`'s frame (see `Graphics::flush_instance_paths`),
    /// `batch` being the engine's: its clock and what changed are
    /// uploaded, its cells' boxes follow its paths, and while it moves the
    /// shadow views it reaches are drawn again.
    pub fn advance_instance_paths(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u32,
        batch: &Batch,
        frame: &PathFrame<'_>,
    ) {
        let Some(made) = self.static_batches.get_mut(id as usize).and_then(Option::as_mut) else {
            return;
        };
        let (Some(paths), Some(state)) = (made.paths.as_mut(), batch.paths.as_deref()) else {
            return;
        };
        if made.cells.len() != batch.cells.len() {
            return;
        }
        paths.frame(device, queue, state, frame);
        let casting = made.casts();
        let before = (made.min, made.max);
        if frame.cells {
            // Where its instances can be: the boxes of the paths they follow.
            made.cells.clone_from(&batch.cells);
            (made.min, made.max) = (batch.min, batch.max);
            self.batching.hot_rows.push(id);
        }
        let after = (made.min, made.max);
        if frame.moving && casting {
            self.note_shadow_boxes(Some(before), (before != after).then_some(after));
        }
    }

    /// Whether a path batch's instances move this frame: they draw their
    /// own motion vectors.
    pub(in crate::render::gpu3d) fn instance_paths_moving(&self) -> bool {
        self.static_batches
            .iter()
            .flatten()
            .any(|b| b.paths.as_ref().is_some_and(|p| p.moving))
    }

    /// Brings the path batches' bind groups up to date with their pools'
    /// buffers, once the frame's batches are placed.
    pub(super) fn bind_instance_paths(&mut self, device: &wgpu::Device) {
        let Some(culling) = &self.static_culling else {
            return;
        };
        for batch in self.static_batches.iter_mut().flatten() {
            if let Some(paths) = batch.paths.as_mut() {
                paths.bind(device, culling);
            }
        }
    }
}
