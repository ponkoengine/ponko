//! A world origin shift for crowds (see `Graphics::shift_origin`): on the
//! GPU path both record buffers (the frame's and the last frame's) are
//! moved where they are by a compute dispatch (`shift.wgsl`), so no record
//! is sent again and the characters' clocks, which the GPU moves on, carry
//! on; the CPU path moves its copy. Nothing counts as an update: a crowd
//! standing still writes no motion across the shift.
use super::*;

/// The pipeline that moves records, made the first time the origin moves
/// with a crowd on the GPU path.
pub(in crate::render::gpu3d) struct ShiftPass {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl ShiftPass {
    fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("crowd shift"),
            entries: &(0..2)
                .map(|i| wgpu::BindGroupLayoutEntry {
                    binding: i,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: i == 0 },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("crowd shift"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shift.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("crowd shift"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }
}

impl CpuPath {
    fn shift_origin(&mut self, delta: Vec3) {
        for r in &mut self.records {
            let t = &mut r.instance.model[3];
            t[0] -= delta.x;
            t[1] -= delta.y;
            t[2] -= delta.z;
        }
    }
}

impl Renderer3D {
    /// Moves every crowd's characters by `-delta` (see the module's docs).
    pub(in crate::render::gpu3d) fn shift_crowds(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, delta: Vec3) {
        let crowds = &mut self.crowds;
        let max_groups = crowds.shared.as_ref().map_or(1, |s| s.max_groups.max(1));
        let mut binds = Vec::new();
        let mut tables = Vec::new();
        for crowd in crowds.crowds.iter_mut().flatten() {
            crowd.min -= delta;
            crowd.max -= delta;
            match &mut crowd.path {
                Path::Cpu(p) => p.shift_origin(delta),
                Path::Gpu(g) => {
                    if crowd.count == 0 {
                        continue;
                    }
                    let pass = crowds.shift.get_or_insert_with(|| ShiftPass::new(device));
                    let words = [delta.x.to_bits(), delta.y.to_bits(), delta.z.to_bits(), crowd.count];
                    let table = device
                        .uploading(Upload::Other)
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("crowd shift"),
                            contents: bytemuck::cast_slice(&words),
                            usage: wgpu::BufferUsages::STORAGE,
                        });
                    for records in &g.records {
                        binds.push((
                            device.create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("crowd shift"),
                                layout: &pass.layout,
                                entries: &[
                                    wgpu::BindGroupEntry {
                                        binding: 0,
                                        resource: table.as_entire_binding(),
                                    },
                                    wgpu::BindGroupEntry {
                                        binding: 1,
                                        resource: records.as_entire_binding(),
                                    },
                                ],
                            }),
                            crowd.count.div_ceil(64),
                        ));
                    }
                    tables.push(table);
                }
            }
        }
        let Some(pass) = crowds.shift.as_ref().filter(|_| !binds.is_empty()) else {
            return;
        };
        // After every write made so far (an update this frame moves too),
        // and before every later one.
        traffic::submit_copy(device, queue, Some("crowd shift"), |encoder| {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("crowd shift"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pass.pipeline);
            for (bind, groups) in &binds {
                cpass.set_bind_group(0, bind, &[]);
                let x = (*groups).min(max_groups);
                cpass.dispatch_workgroups(x, groups.div_ceil(x), 1);
            }
        });
        drop(tables);
    }
}
