//! The HLSL binding options of a pipeline layout, exactly as wgpu's
//! Direct3D 12 back end makes them for the root signature it builds.
//!
//! wgpu-hal 30 (`dx12::Device::create_pipeline_layout`) gives each layout
//! a root signature and the `naga::back::hlsl::Options` that place every
//! binding in it. Bytecode the engine compiles itself must use the same
//! registers, so [`options`] repeats that function's register assignment
//! step for step (the root signature itself stays wgpu's). The test
//! `dx12_shaders_render_test::the_engines_hlsl_is_wgpus` compares the HLSL
//! made with these options against the HLSL wgpu makes for the same
//! pipelines; it must pass before wgpu is updated.

use std::num::NonZeroU32;
use std::sync::Arc;

use wgpu::naga;
use wgpu::naga::back::hlsl;

/// What a pipeline layout is made of, as wgpu-core hands it to wgpu-hal:
/// each group's entries sorted by binding (wgpu-core's `EntryMap`), and
/// the immediates' size.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct LayoutDesc {
    pub groups: Vec<Option<Arc<[wgpu::BindGroupLayoutEntry]>>>,
    pub immediate_size: u32,
}

/// A bind group layout's entries in wgpu-core's order (by binding).
pub(crate) fn sorted_entries(entries: &[wgpu::BindGroupLayoutEntry]) -> Arc<[wgpu::BindGroupLayoutEntry]> {
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|e| e.binding);
    sorted.into()
}

/// Which descriptor range an entry takes (wgpu-hal `conv::map_binding_type`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Range {
    Cbv,
    Srv,
    Uav,
    Sampler,
}

fn range_of(ty: &wgpu::BindingType) -> Range {
    use wgpu::{BindingType as Bt, BufferBindingType as Buf};
    match *ty {
        Bt::Sampler(_) => Range::Sampler,
        Bt::Buffer { ty: Buf::Uniform, .. } => Range::Cbv,
        Bt::Buffer {
            ty: Buf::Storage { read_only: true },
            ..
        }
        | Bt::Texture { .. }
        | Bt::AccelerationStructure { .. } => Range::Srv,
        Bt::Buffer {
            ty: Buf::Storage { read_only: false },
            ..
        }
        | Bt::StorageTexture { .. } => Range::Uav,
        // Handled before (several ranges each).
        Bt::ExternalTexture => Range::Srv,
    }
}

/// wgpu-hal's naga options for `layout` on a device with `shader_model`
/// and `limits`.
#[doc(hidden)]
pub(crate) fn options(layout: &LayoutDesc, shader_model: hlsl::ShaderModel, limits: &wgpu::Limits) -> hlsl::Options {
    let mut binding_map = hlsl::BindingMap::default();
    let mut sampler_buffer_binding_map = hlsl::SamplerIndexBufferBindingMap::default();
    let mut external_texture_binding_map = hlsl::ExternalTextureBindingMap::default();
    let mut dynamic_storage_buffer_offsets_targets = hlsl::DynamicStorageBufferOffsetsTargets::default();
    let mut bind_cbv = hlsl::BindTarget::default();
    let mut bind_srv = hlsl::BindTarget::default();
    let mut bind_uav = hlsl::BindTarget::default();

    let mut immediates_target = None;
    if layout.immediate_size != 0 {
        immediates_target = Some(bind_cbv);
        bind_cbv.register += 1;
        bind_cbv.space += 1;
    }

    for (index, entries) in layout.groups.iter().enumerate() {
        let Some(entries) = entries else { continue };
        let group = index as u32;
        let at = |binding| naga::ResourceBinding { group, binding };
        let mut dynamic_storage_buffers = 0;

        // The SRV/CBV/UAV descriptor table.
        for entry in entries.iter() {
            let count = entry.count.map_or(1, NonZeroU32::get);
            if let wgpu::BindingType::ExternalTexture = entry.ty {
                let planes = std::array::from_fn(|_| {
                    let register = bind_srv.register;
                    bind_srv.register += count;
                    hlsl::BindTarget { register, ..bind_srv }
                });
                let register = bind_cbv.register;
                bind_cbv.register += count;
                let params = hlsl::BindTarget { register, ..bind_cbv };
                external_texture_binding_map
                    .insert(at(entry.binding), hlsl::ExternalTextureBindTarget { planes, params });
                continue;
            }
            let dynamic = match entry.ty {
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    ..
                } => continue,
                wgpu::BindingType::Buffer {
                    has_dynamic_offset: true,
                    ..
                } => true,
                _ => false,
            };
            let bt = match range_of(&entry.ty) {
                Range::Cbv => &mut bind_cbv,
                Range::Srv => &mut bind_srv,
                Range::Uav => &mut bind_uav,
                Range::Sampler => continue,
            };
            let dynamic_storage_buffer_offsets_index = dynamic.then(|| {
                dynamic_storage_buffers += 1;
                dynamic_storage_buffers - 1
            });
            binding_map.insert(
                at(entry.binding),
                hlsl::BindTarget {
                    binding_array_size: entry.count.map(NonZeroU32::get),
                    dynamic_storage_buffer_offsets_index,
                    ..*bt
                },
            );
            bt.register += count;
        }

        // Samplers: indices into the group's sampler index buffer.
        let mut samplers = 0;
        for entry in entries.iter() {
            if let wgpu::BindingType::Sampler(_) = entry.ty {
                binding_map.insert(
                    at(entry.binding),
                    hlsl::BindTarget {
                        space: 255,
                        register: samplers,
                        binding_array_size: None,
                        dynamic_storage_buffer_offsets_index: None,
                        restrict_indexing: false,
                    },
                );
                samplers += 1;
            }
        }
        if samplers != 0 {
            sampler_buffer_binding_map.insert(hlsl::SamplerIndexBufferKey { group }, bind_srv);
            bind_srv.register += 1;
        }

        // Root descriptors for dynamic uniform buffers.
        for entry in entries.iter() {
            if let wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                ..
            } = entry.ty
            {
                binding_map.insert(
                    at(entry.binding),
                    hlsl::BindTarget {
                        binding_array_size: entry.count.map(NonZeroU32::get),
                        restrict_indexing: true,
                        ..bind_cbv
                    },
                );
                bind_cbv.register += entry.count.map_or(1, NonZeroU32::get);
            }
        }

        // Root constants for the dynamic storage buffers' offsets.
        if dynamic_storage_buffers > 0 {
            dynamic_storage_buffer_offsets_targets.insert(
                group,
                hlsl::OffsetsBindTarget {
                    space: bind_cbv.space,
                    register: bind_cbv.register,
                    size: dynamic_storage_buffers,
                },
            );
            bind_cbv.register += 1;
        }
    }

    let sampler_target = |register| hlsl::BindTarget {
        space: 0,
        register,
        binding_array_size: None,
        dynamic_storage_buffer_offsets_index: None,
        restrict_indexing: false,
    };
    hlsl::Options {
        shader_model,
        binding_map,
        fake_missing_bindings: false,
        // wgpu-core always asks for the first vertex, instance and work
        // group count constants (`PipelineLayoutFlags`): after the groups.
        special_constants_binding: Some(bind_cbv),
        immediates_target,
        dynamic_storage_buffer_offsets_targets,
        zero_initialize_workgroup_memory: true,
        restrict_indexing: true,
        sampler_heap_target: hlsl::SamplerHeapBindTargets {
            standard_samplers: sampler_target(0),
            comparison_samplers: sampler_target(2048),
        },
        sampler_buffer_binding_map,
        external_texture_binding_map,
        force_loop_bounding: true,
        task_dispatch_limits: Some(naga::back::TaskDispatchLimits {
            max_mesh_workgroups_per_dim: limits.max_mesh_workgroups_per_dimension,
            max_mesh_workgroups_total: limits.max_mesh_workgroup_total_count,
        }),
        mesh_shader_primitive_indices_clamp: true,
        ray_query_initialization_tracking: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::all(),
            ty,
            count: None,
        }
    }

    fn uniform(dynamic: bool) -> wgpu::BindingType {
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        }
    }

    fn texture() -> wgpu::BindingType {
        wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        }
    }

    fn storage(read_only: bool, dynamic: bool) -> wgpu::BindingType {
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        }
    }

    fn target(o: &hlsl::Options, group: u32, binding: u32) -> (u8, u32) {
        let t = o.binding_map[&naga::ResourceBinding { group, binding }];
        (t.space, t.register)
    }

    /// The registers follow wgpu-hal's walk: one counter per range type
    /// across all groups, entries by binding, samplers as indices with the
    /// group's index buffer after its views, dynamic uniforms after the
    /// table, then the special constants.
    #[test]
    fn registers_are_given_in_wgpu_hals_order() {
        let groups = vec![
            Some(sorted_entries(&[
                entry(3, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(1, texture()),
                entry(0, uniform(false)),
                entry(2, uniform(true)),
            ])),
            None,
            Some(sorted_entries(&[
                entry(0, storage(true, false)),
                entry(1, storage(false, true)),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
            ])),
        ];
        let o = options(
            &LayoutDesc {
                groups,
                immediate_size: 0,
            },
            hlsl::ShaderModel::V6_0,
            &wgpu::Limits::default(),
        );
        assert_eq!(target(&o, 0, 0), (0, 0), "first CBV");
        assert_eq!(target(&o, 0, 1), (0, 0), "first SRV");
        assert_eq!(target(&o, 0, 3), (255, 0), "first sampler index");
        assert_eq!(
            o.sampler_buffer_binding_map[&hlsl::SamplerIndexBufferKey { group: 0 }].register,
            1,
            "group 0's sampler index buffer follows its texture"
        );
        assert_eq!(target(&o, 0, 2), (0, 1), "dynamic uniform after the table's CBV");
        assert_eq!(target(&o, 2, 0), (0, 2), "SRVs continue across groups");
        assert_eq!(target(&o, 2, 1), (0, 0), "first UAV");
        assert_eq!(
            o.binding_map[&naga::ResourceBinding { group: 2, binding: 1 }].dynamic_storage_buffer_offsets_index,
            Some(0)
        );
        let offsets = &o.dynamic_storage_buffer_offsets_targets[&2];
        assert_eq!((offsets.register, offsets.size), (2, 1), "offsets after the CBVs");
        assert_eq!(target(&o, 2, 2), (255, 0), "group 2's sampler indices restart");
        let special = o.special_constants_binding.expect("special constants");
        assert_eq!((special.space, special.register), (0, 3));
        assert!(o.immediates_target.is_none());
    }

    #[test]
    fn immediates_take_the_first_register_and_move_cbvs_to_space_1() {
        let o = options(
            &LayoutDesc {
                groups: vec![Some(sorted_entries(&[entry(0, uniform(false))]))],
                immediate_size: 16,
            },
            hlsl::ShaderModel::V6_0,
            &wgpu::Limits::default(),
        );
        let imm = o.immediates_target.expect("immediates");
        assert_eq!((imm.space, imm.register), (0, 0));
        assert_eq!(target(&o, 0, 0), (1, 1));
    }
}
