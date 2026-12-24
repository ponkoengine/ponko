//! Optional layouts for the extra inputs declared by a material shader.

use super::{Renderer3D, ShaderKind, rejected};
use crate::error::{Error, ErrorKind};
use crate::render::gpu3d::material_input_rules::MaterialInputMode;
use crate::three::MaterialDesc;

impl MaterialInputMode {
    #[doc(hidden)]
    pub fn index(self) -> Option<usize> {
        match self {
            Self::Legacy => None,
            Self::Uniforms => Some(0),
            Self::Textures => Some(1),
        }
    }

    /// Its place among the three material layouts (legacy, uniforms,
    /// textures).
    pub(super) fn layout_index(self) -> usize {
        self.index().map_or(0, |i| i + 1)
    }
}

pub(super) struct InputLayouts {
    #[doc(hidden)]
    pub material: wgpu::BindGroupLayout,
    #[doc(hidden)]
    pub main: wgpu::PipelineLayout,
    #[doc(hidden)]
    pub shadow: wgpu::PipelineLayout,
}

pub(super) struct InputLimits {
    #[doc(hidden)]
    pub uniforms: Option<Error>,
    #[doc(hidden)]
    pub textures: Option<Error>,
}

impl InputLimits {
    #[doc(hidden)]
    pub fn new(limits: &wgpu::Limits, used_textures: u32, crowds: bool) -> Self {
        let check = |name, limit, required| {
            (limit < required).then(|| {
                Error::new(
                    ErrorKind::Limit,
                    format!("3D material inputs need {name} >= {required}; device limit is {limit}"),
                )
            })
        };
        // One frame uniform, one legacy material uniform and the two
        // new ones. The GPU crowd's vertex stage has one uniform too.
        let uniforms = check(
            "max_uniform_buffers_per_shader_stage",
            limits.max_uniform_buffers_per_shader_stage,
            4 + u32::from(crowds),
        )
        .or_else(|| check("max_bindings_per_bind_group", limits.max_bindings_per_bind_group, 13))
        .or_else(|| {
            let limit = limits.max_uniform_buffer_binding_size;
            (limit < 256).then(|| {
                Error::new(
                    ErrorKind::Limit,
                    format!("3D material inputs need max_uniform_buffer_binding_size >= 256; device limit is {limit}"),
                )
            })
        });
        Self {
            uniforms,
            textures: check(
                "max_sampled_textures_per_shader_stage",
                limits.max_sampled_textures_per_shader_stage,
                used_textures + 3,
            )
            .or_else(|| check("max_bindings_per_bind_group", limits.max_bindings_per_bind_group, 16)),
        }
    }

    #[doc(hidden)]
    pub fn error(&self, mode: MaterialInputMode) -> Option<&Error> {
        match mode {
            MaterialInputMode::Legacy => None,
            MaterialInputMode::Uniforms => self.uniforms.as_ref(),
            MaterialInputMode::Textures => self.uniforms.as_ref().or(self.textures.as_ref()),
        }
    }
}

impl Renderer3D {
    pub(super) fn material_input_mode(&self, shader: u32) -> MaterialInputMode {
        self.shaders
            .sets
            .get(shader as usize)
            .map_or(MaterialInputMode::Legacy, |set| set.inputs)
    }

    #[doc(hidden)]
    pub fn check_material_inputs(&self, desc: &MaterialDesc) -> Result<(), Error> {
        let mode = desc.shader.map_or(MaterialInputMode::Legacy, |shader| {
            let slot = (shader.id & ponko_base::slots::INDEX_MASK) + 1;
            self.shaders
                .requested_inputs
                .get(&slot)
                .copied()
                .unwrap_or_else(|| self.material_input_mode(slot))
        });
        if let Some(error) = self.input_limits.error(mode) {
            return Err(error.clone());
        }
        if let Some(inputs) = desc.custom_inputs {
            if mode == MaterialInputMode::Legacy {
                return Err(Error::new(
                    ErrorKind::Invalid,
                    "custom material inputs require a shader with the // ponko: material inputs directive",
                ));
            }
            if mode != MaterialInputMode::Textures
                && (inputs.textures.iter().any(Option::is_some) || inputs.array.is_some())
            {
                return Err(Error::new(
                    ErrorKind::Invalid,
                    "extra material images require the // ponko: material inputs + textures directive",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn check_input_reload(
        &self,
        id: u32,
        name: &str,
        new: MaterialInputMode,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let old = self
            .shaders
            .requested_inputs
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.material_input_mode(id));
        if let Some(error) = self.input_limits.error(new) {
            return Err(rejected(
                name,
                ShaderKind::Material,
                "custom material inputs",
                &error.to_string(),
            ));
        }
        if new != old {
            return Err(crate::render::without_location(
                name,
                ShaderKind::Material,
                "custom material inputs",
                "changing the material inputs directive requires a new shader handle".into(),
            ));
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn set_material_globals(&mut self, values: [[f32; 4]; 16]) {
        if bytemuck::bytes_of(&values) != bytemuck::bytes_of(&self.resources.global_values) {
            self.resources.global_values = values;
            self.resources.globals_dirty = true;
        }
    }
}
