//! A world origin shift for static batches (see `Graphics::shift_origin`):
//! GPU-driven batches' records are moved where they are by one compute
//! dispatch per pool, so no instance record is uploaded again; the
//! renderer's own copies of boxes, spheres and distances move on the CPU.
//! CPU-path batches (small ones, and every batch where there is no
//! compute) are written again in place from the engine's moved copy.
use super::*;

/// The pipeline that moves records (`shift.wgsl`), made the first time the
/// origin moves.
pub(super) struct ShiftPass {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl ShiftPass {
    fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("static batch shift"),
            entries: &(0..2)
                .map(|i| wgpu::BindGroupLayoutEntry {
                    binding: i,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: i == 1 },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("static batch shift"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shift.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("static batch shift"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }
}

/// One GPU-driven block to move: its pool, its first vec4 there, its
/// instances and cells.
#[derive(Clone, Copy)]
struct Block {
    pool: usize,
    first: u32,
    instances: u32,
    cells: u32,
}

impl Culling {
    /// Moves `blocks`' records, spheres and cell boxes by `-delta` on the
    /// GPU: one dispatch per pool that has any.
    fn shift_blocks(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, delta: Vec3, blocks: &mut [Block]) {
        if blocks.is_empty() {
            return;
        }
        let pass = self.shift.get_or_insert_with(|| ShiftPass::new(device));
        blocks.sort_unstable_by_key(|b| b.pool);
        // Kept alive until the dispatch is submitted.
        let mut tables = Vec::new();
        let mut binds = Vec::new();
        for of_pool in blocks.chunk_by(|a, b| a.pool == b.pool) {
            let mut words = Vec::with_capacity(4 + of_pool.len() * 3);
            words.extend([
                delta.x.to_bits(),
                delta.y.to_bits(),
                delta.z.to_bits(),
                of_pool.len() as u32,
            ]);
            for b in of_pool {
                words.extend([b.first, b.instances, b.cells]);
            }
            let table = device
                .uploading(Upload::Other)
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("static batch shift jobs"),
                    contents: bytemuck::cast_slice(&words),
                    usage: wgpu::BufferUsages::STORAGE,
                });
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("static batch shift"),
                layout: &pass.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.pools[of_pool[0].pool].records.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: table.as_entire_binding(),
                    },
                ],
            });
            tables.push(table);
            binds.push((bind, of_pool.len() as u32));
        }
        let max_groups = self.max_groups;
        // After every write made so far (a cell written this frame moves
        // too), and before every later one.
        traffic::submit_copy(device, queue, Some("static batch shift"), |encoder| {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("static batch shift"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pass.pipeline);
            for (bind, jobs) in &binds {
                cpass.set_bind_group(0, bind, &[]);
                let x = (*jobs).min(max_groups);
                cpass.dispatch_workgroups(x, jobs.div_ceil(x), 1);
            }
        });
        drop(tables);
    }
}

impl StaticBatch {
    /// Moves the renderer's copies of where the batch is by `-delta`: its
    /// box, its cells' boxes, its instances' distances and shared spheres
    /// (`spheres`: the engine's batch's, moved already). Every CPU-path
    /// list is built again.
    fn shift_origin(&mut self, delta: Vec3, spheres: &std::sync::Arc<Vec<[f32; 4]>>) {
        for cell in &mut self.cells {
            cell.min -= delta;
            cell.max -= delta;
        }
        self.min -= delta;
        self.max -= delta;
        let [dx, dy, dz] = delta.to_array().map(glam::Vec4::splat);
        for quad in &mut self.distances {
            quad.x -= dx;
            quad.y -= dy;
            quad.z -= dz;
        }
        if self.spheres.is_some() {
            self.spheres = Some(spheres.clone());
        }
        for seen in &mut self.seen {
            seen.0 = None;
        }
    }
}

impl Renderer3D {
    /// Moves every static batch row by `-delta`, `batches` being the
    /// engine's rows, moved already: GPU-driven rows in place on the GPU
    /// (no instance record uploaded), the others written again in place.
    pub(in crate::render::gpu3d) fn shift_instance_batches(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        delta: Vec3,
        batches: &[Option<Batch>],
    ) {
        let mut blocks = Vec::new();
        let mut rewrite = Vec::new();
        for (id, made) in self.static_batches.iter_mut().enumerate() {
            let (Some(made), Some(Some(batch))) = (made.as_mut(), batches.get(id)) else {
                continue;
            };
            match &made.pooled {
                Some(pooled) if made.count as usize == batch.instances.len() => {
                    blocks.push(Block {
                        pool: pooled.pool,
                        first: (pooled.records.0 / 16) as u32,
                        instances: made.count,
                        cells: made.cells.len() as u32,
                    });
                    made.shift_origin(delta, &batch.spheres);
                    self.batching.hot_rows.push(id as u32);
                }
                _ => rewrite.push(id),
            }
        }
        if let Some(culling) = &mut self.static_culling {
            culling.shift_blocks(device, queue, delta, &mut blocks);
        }
        for id in rewrite {
            if let Some(Some(batch)) = batches.get(id) {
                self.set_instance_batch(device, queue, id as u32, Some(batch));
            }
        }
    }
}
