//! The checks wgpu-core makes of a pipeline's shaders when it builds the
//! pipeline from WGSL, and skips for passthrough bytecode: each stage's
//! bindings against the layout (`Resource::check_binding_use`, the
//! visibility, the texture and sampler pairs), and its inputs, outputs
//! and workgroup size (`Interface::check_stage`, run here on a layout
//! derived from the stage, so it checks those alone). A pipeline that
//! fails them takes wgpu's own path, which reports the error as before.

use std::sync::Arc;

use wgpu::naga;
use wgpu::wgc::validation::{BindingLayoutSource, Interface, InterfaceVar, ShaderStageForValidation, StageIo};

/// One stage's module, as wgpu-core validated it, and its entry point.
#[doc(hidden)]
pub struct Stage<'a> {
    pub module: &'a naga::Module,
    pub info: &'a naga::valid::ModuleInfo,
    pub interface: &'a Interface,
    pub entry: &'a str,
}

/// A layout's bind groups' entries, sorted by binding.
#[doc(hidden)]
pub type Groups = [Option<Arc<[wgpu::BindGroupLayoutEntry]>>];

/// Whether wgpu would build `desc` from these stages.
#[doc(hidden)]
pub fn render(
    desc: &wgpu::RenderPipelineDescriptor<'_>,
    vertex: &Stage<'_>,
    fragment: Option<&Stage<'_>>,
    groups: &Groups,
    limits: &wgpu::Limits,
) -> bool {
    let mut io = StageIo::default();
    for buffer in desc.vertex.buffers.iter().flatten() {
        for attribute in buffer.attributes {
            io.varyings.insert(
                attribute.shader_location,
                InterfaceVar::vertex_attribute(attribute.format),
            );
        }
    }
    let topology = desc.primitive.topology;
    let stage = ShaderStageForValidation::Vertex {
        topology,
        compare_function: desc.depth_stencil.as_ref().and_then(|d| d.depth_compare),
    };
    let Some(io) = interface(vertex, stage, io, Some(topology), limits) else {
        return false;
    };
    if !bindings(vertex, naga::ShaderStage::Vertex, groups) {
        return false;
    }
    let (Some(state), Some(fragment)) = (&desc.fragment, fragment) else {
        return desc.fragment.is_none();
    };
    let dual_source_blending = state
        .targets
        .first()
        .and_then(|t| t.as_ref()?.blend)
        .is_some_and(|blend| {
            [blend.color, blend.alpha]
                .iter()
                .any(|c| c.src_factor.ref_second_blend_source() || c.dst_factor.ref_second_blend_source())
        });
    let stage = ShaderStageForValidation::Fragment {
        dual_source_blending,
        has_depth_attachment: desc.depth_stencil.as_ref().is_some_and(|d| d.format.has_depth_aspect()),
    };
    let Some(outputs) = interface(fragment, stage, io, Some(topology), limits) else {
        return false;
    };
    if !bindings(fragment, naga::ShaderStage::Fragment, groups) {
        return false;
    }
    outputs
        .varyings
        .iter()
        .all(|(location, output)| match state.targets.get(*location as usize) {
            Some(Some(target)) => wgpu::wgc::validation::check_texture_format(target.format, &output.ty).is_ok(),
            _ => true,
        })
}

/// Whether wgpu would build a compute pipeline of `stage`.
#[doc(hidden)]
pub fn compute(stage: &Stage<'_>, groups: &Groups, limits: &wgpu::Limits) -> bool {
    interface(
        stage,
        ShaderStageForValidation::Compute,
        StageIo::default(),
        None,
        limits,
    )
    .is_some()
        && bindings(stage, naga::ShaderStage::Compute, groups)
}

/// `check_stage` on a layout derived from the stage: everything but the
/// bindings, which [`bindings`] checks against the real layout.
fn interface(
    stage: &Stage<'_>,
    kind: ShaderStageForValidation,
    io: StageIo,
    topology: Option<wgpu::PrimitiveTopology>,
    limits: &wgpu::Limits,
) -> Option<StageIo> {
    let mut derived = BindingLayoutSource::new_derived(limits);
    let mut sizes = Default::default();
    stage
        .interface
        .check_stage(&mut derived, &mut sizes, stage.entry, kind, io, topology)
        .ok()
}

/// wgpu-core's checks of the resources a stage uses against the layout.
fn bindings(stage: &Stage<'_>, kind: naga::ShaderStage, groups: &Groups) -> bool {
    let module = stage.module;
    let Some(index) = module
        .entry_points
        .iter()
        .position(|e| e.stage == kind && e.name == stage.entry)
    else {
        return false;
    };
    let info = stage.info.get_entry_point(index);
    let visible = match kind {
        naga::ShaderStage::Vertex => wgpu::ShaderStages::VERTEX,
        naga::ShaderStage::Fragment => wgpu::ShaderStages::FRAGMENT,
        _ => wgpu::ShaderStages::COMPUTE,
    };
    let entry = |bind: &naga::ResourceBinding| {
        groups
            .get(bind.group as usize)?
            .as_ref()?
            .iter()
            .find(|e| e.binding == bind.binding)
    };
    for (handle, var) in module.global_variables.iter() {
        let Some(bind) = &var.binding else {
            continue;
        };
        if info[handle].is_empty() {
            continue;
        }
        let Some(entry) = entry(bind) else {
            return false;
        };
        if !entry.visibility.contains(visible) || !binding_fits(module, var, entry) {
            return false;
        }
    }
    info.sampling_set.iter().all(|key| {
        let (Some(texture), Some(sampler)) = (
            module.global_variables[key.image].binding.as_ref().and_then(entry),
            module.global_variables[key.sampler].binding.as_ref().and_then(entry),
        ) else {
            return false;
        };
        let filtering = matches!(
            sampler.ty,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
        );
        let sample_type = match texture.ty {
            wgpu::BindingType::Texture { sample_type, .. } => sample_type,
            _ => wgpu::TextureSampleType::Float { filterable: true },
        };
        !(filtering
            && matches!(
                sample_type,
                wgpu::TextureSampleType::Float { filterable: false }
                    | wgpu::TextureSampleType::Sint
                    | wgpu::TextureSampleType::Uint
            ))
    })
}

/// wgpu-core's `Resource::check_binding_use`: whether the shader's
/// variable `var` may be bound by `entry`.
fn binding_fits(module: &naga::Module, var: &naga::GlobalVariable, entry: &wgpu::BindGroupLayoutEntry) -> bool {
    let inner = match module.types[var.ty].inner {
        naga::TypeInner::BindingArray { base, .. } => &module.types[base].inner,
        ref ty => ty,
    };
    match *inner {
        naga::TypeInner::Sampler { comparison } => {
            matches!(entry.ty, wgpu::BindingType::Sampler(ty) if (ty == wgpu::SamplerBindingType::Comparison) == comparison)
        }
        naga::TypeInner::AccelerationStructure { vertex_return } => matches!(
            entry.ty,
            wgpu::BindingType::AccelerationStructure { vertex_return: v } if v == vertex_return
        ),
        naga::TypeInner::Image { dim, arrayed, class } => image_fits(dim, arrayed, class, entry),
        ref other => {
            let wgpu::BindingType::Buffer {
                ty, min_binding_size, ..
            } = entry.ty
            else {
                return false;
            };
            let space = match ty {
                wgpu::BufferBindingType::Uniform => naga::AddressSpace::Uniform,
                wgpu::BufferBindingType::Storage { read_only } => {
                    let mut access = naga::StorageAccess::LOAD;
                    access.set(naga::StorageAccess::STORE, !read_only);
                    naga::AddressSpace::Storage { access }
                }
            };
            let size = u64::from(other.size(module.to_ctx()));
            space == var.space && size != 0 && min_binding_size.is_none_or(|min| min.get() >= size)
        }
    }
}

fn image_fits(
    dim: naga::ImageDimension,
    arrayed: bool,
    class: naga::ImageClass,
    entry: &wgpu::BindGroupLayoutEntry,
) -> bool {
    use naga::ImageDimension as D;
    use wgpu::TextureViewDimension as V;
    let view = match entry.ty {
        wgpu::BindingType::Texture { view_dimension, .. }
        | wgpu::BindingType::StorageTexture { view_dimension, .. } => view_dimension,
        wgpu::BindingType::ExternalTexture => V::D2,
        _ => return false,
    };
    let dimension_fits = matches!(
        (dim, arrayed, view),
        (D::D1, false, V::D1)
            | (D::D2, false, V::D2)
            | (D::D3, false, V::D3)
            | (D::Cube, false, V::Cube)
            | (D::D2, true, V::D2Array)
            | (D::Cube, true, V::CubeArray)
    );
    if !dimension_fits {
        return false;
    }
    match entry.ty {
        wgpu::BindingType::Texture {
            sample_type,
            multisampled: multi,
            ..
        } => {
            let expected = match sample_type {
                wgpu::TextureSampleType::Float { .. } => naga::ImageClass::Sampled {
                    kind: naga::ScalarKind::Float,
                    multi,
                },
                wgpu::TextureSampleType::Sint => naga::ImageClass::Sampled {
                    kind: naga::ScalarKind::Sint,
                    multi,
                },
                wgpu::TextureSampleType::Uint => naga::ImageClass::Sampled {
                    kind: naga::ScalarKind::Uint,
                    multi,
                },
                wgpu::TextureSampleType::Depth => naga::ImageClass::Depth { multi },
            };
            class == expected
        }
        wgpu::BindingType::StorageTexture { access, format, .. } => {
            const LOAD_STORE: naga::StorageAccess = naga::StorageAccess::LOAD.union(naga::StorageAccess::STORE);
            let Some(format) = wgpu_naga_bridge::map_storage_format_to_naga(format) else {
                return false;
            };
            let access = match access {
                wgpu::StorageTextureAccess::ReadOnly => naga::StorageAccess::LOAD,
                wgpu::StorageTextureAccess::WriteOnly => naga::StorageAccess::STORE,
                wgpu::StorageTextureAccess::ReadWrite => LOAD_STORE,
                wgpu::StorageTextureAccess::Atomic => naga::StorageAccess::ATOMIC | LOAD_STORE,
            };
            matches!(
                class,
                naga::ImageClass::Storage { format: f, access: a }
                    if f == format && (a == access || a == naga::StorageAccess::STORE && access == LOAD_STORE)
            )
        }
        wgpu::BindingType::ExternalTexture => class == naga::ImageClass::External,
        _ => false,
    }
}
