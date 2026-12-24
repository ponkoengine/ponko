//! Opt-in input layout and WGSL declarations shared by the engine and shader cooker.

/// Delimits the start of the game's text for the shader contract and diagnostics.
pub(crate) const MATERIAL_USER_MARKER: &str = "\n// ---- the game's shader ----\n";

/// The optional layout explicitly declared by a material shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub enum MaterialInputMode {
    #[default]
    Legacy,
    Uniforms,
    Textures,
}

impl MaterialInputMode {
    /// Read the directive on the shader's first nonempty line.
    #[doc(hidden)]
    pub fn of(source: &str) -> Self {
        let line = source.lines().map(str::trim).find(|line| !line.is_empty());
        [Self::Uniforms, Self::Textures]
            .into_iter()
            .find(|mode| Some(mode.directive()) == line)
            .unwrap_or_default()
    }

    pub(crate) fn directive(self) -> &'static str {
        match self {
            Self::Legacy => "",
            Self::Uniforms => "// ponko: material inputs",
            Self::Textures => "// ponko: material inputs + textures",
        }
    }

    /// The uniforms above the game's code in an opt-in material shader.
    #[doc(hidden)]
    pub fn uniforms(self) -> &'static str {
        match self {
            Self::Legacy => "",
            Self::Uniforms | Self::Textures => concat!(
                "@group(1) @binding(11) var<uniform> custom_extra: array<vec4<f32>, 12>;\n",
                "@group(1) @binding(12) var<uniform> custom_globals: array<vec4<f32>, 16>;\n",
            ),
        }
    }

    /// The additional image bindings in a material shader.
    #[doc(hidden)]
    pub fn textures(self) -> &'static str {
        match self {
            Self::Legacy | Self::Uniforms => "",
            Self::Textures => concat!(
                "@group(1) @binding(13) var custom_texture2: texture_2d<f32>;\n",
                "@group(1) @binding(14) var custom_texture3: texture_2d<f32>;\n",
                "@group(1) @binding(15) var custom_array3: texture_2d_array<f32>;\n",
            ),
        }
    }
}
