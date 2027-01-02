//! A material as the GPU has it: its uniform, its textures and what picks its
//! pipeline.

use ponko_base::slots::INDEX_MASK;

use super::texture_transforms::{TransformTable, uv_rows};
use super::{Blend, InFront, MaterialDesc, OrmMaps, TextureMap, linear};

/// A material as the GPU reads it (one uniform block).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct MaterialUniform {
    /// Linear RGBA.
    pub color: [f32; 4],
    /// Linear RGB, then whether it is unlit (1/0).
    pub emissive: [f32; 4],
    /// roughness, metallic, normal map strength, alpha cutoff.
    pub params: [f32; 4],
    /// Which maps it has (1/0): normal, ORM, emissive; then whether the
    /// model's tint is masked by the vertex colour's alpha (1/0).
    pub maps: [u32; 4],
    /// For custom shaders.
    pub custom: [[f32; 4]; 4],
    /// Layers (read only by the layered build of the built-in shader):
    /// which are on ([`super::layer_bits`]), each map's slot (two bits per
    /// [`super::MapKind`]), which of the two slots are bound (bits 0 and 1)
    /// and how much shows where it is hidden (bits 8 to 15, of 255; read
    /// with or without layers, see [`InFront::Faint`]), the material's own
    /// light in steps (bits 16 to 30, see [`super::Toon`]) and whether it has
    /// no outlines (bit 31),
    /// and alpha coverage for the transparent transmission pass.
    pub layer_info: [u32; 4],
    /// Clear coat (amount, roughness, normal map strength), how often the
    /// images repeat in a metre (read with or without layers; 0: they lie by
    /// the mesh's coordinates; negative: measured from the model), sheen
    /// (linear RGB, roughness), specular (linear RGB color, strength),
    /// optics (index of refraction, anisotropy, its rotation's cosine and
    /// sine), iridescence (amount, index of refraction, thinnest and
    /// thickest in nanometers), then transmission (factor, thickness,
    /// attenuation distance or zero for infinite, dispersion), linear
    /// attenuation tint and diffuse factor, diffuse tint and scatter
    /// anisotropy, and scatter tint and amount.
    pub layers: [[f32; 4]; 9],
    /// The texture coordinates' transform ([`super::TextureTransform`]):
    /// its matrix's first two rows, (a, b, offset, unused) each.
    pub uv_transform: [[f32; 4]; 2],
}

/// Appended only for the multi-mapping built-in shader. The original
/// matrix is entry zero, so ordinary uniforms keep their original layout.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct MaterialUvUniform {
    additional: [[[f32; 4]; 2]; 3],
    /// Two words of two-bit transform indices, then a bit per map for UV1.
    indices: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MultiUvMaterialUniform {
    base: MaterialUniform,
    uv: MaterialUvUniform,
}

/// The built-in shader that sways in the wind ([`MaterialDesc::sway`]).
#[doc(hidden)]
pub const SWAYING_SHADER: &str = "// ponko: the built-in shader, swaying in the wind\n\
    fn vertex(v: Vertex) -> Vertex { return ponko_sway(v, material.layers[1].w); }\n";

#[doc(hidden)]
pub const MULTI_UV_SHADER: &str = "// ponko: the built-in shader with per-map UVs\n";

#[doc(hidden)]
pub const LAYERED_MULTI_UV_SHADER: &str = "// ponko: the layered built-in shader with per-map UVs\n";

/// A material's textures, in binding order: base color, normal map, ORM
/// map, emissive map and two for custom shaders. `None`: the default.
#[doc(hidden)]
pub type MaterialTextures = [Option<u32>; 6];

/// Everything the GPU needs to make or change a material.
#[doc(hidden)]
pub struct GpuMaterialDesc {
    pub uniform: MaterialUniform,
    pub uv: Option<MaterialUvUniform>,
    pub textures: MaterialTextures,
    /// Texture arrays for custom shaders, by id (`None`: a white one).
    pub arrays: [Option<u32>; 3],
    #[cfg(feature = "window")]
    pub inputs: Option<GpuMaterialInputs>,
    /// Index into the renderer's shaders (0: the built-in one).
    pub shader: u32,
    pub transparent: bool,
    pub refracts: bool,
    pub in_front: InFront,
    pub cutout: bool,
    pub double_sided: bool,
    pub stencil: Option<super::Stencil>,
    /// Whether the two custom texture slots are read as data (no sRGB
    /// decoding): they hold the layer maps of a layered material.
    pub linear_custom: [bool; 2],
    /// Whether it has layers on, to draw with the layered build of the
    /// built-in shader (`shader` stays 0 here: the caller picks that build).
    pub layered: bool,
    /// Whether the wind moves it: drawn with [`SWAYING_SHADER`] (the caller
    /// picks it, as for `layered`).
    pub sways: bool,
}

#[cfg(feature = "window")]
#[doc(hidden)]
pub struct GpuMaterialInputs {
    pub values: [[f32; 4]; 12],
    pub textures: [Option<u32>; 2],
    pub array: Option<u32>,
}

/// `layer_info.w` of an additive material (`mesh_main.wgsl` reads it).
const ADDITIVE_COVERAGE: u32 = 3;

impl GpuMaterialDesc {
    #[doc(hidden)]
    pub fn new(desc: &MaterialDesc) -> Self {
        Self::of(desc, &|_| true)
    }

    /// [`new`](Self::new), with the layer maps `live` says are freed left out.
    #[doc(hidden)]
    pub fn of(desc: &MaterialDesc, live: &dyn Fn(crate::texture::Texture) -> bool) -> Self {
        let mut gpu = Self::base(desc);
        gpu.uniform.emissive[3] = if desc.unlit { 1.0 } else { 0.0 };
        // The transparent entry reads the coverage for an additive material
        // whatever else the material has (layers, a custom shader).
        if desc.blend == Blend::Additive {
            gpu.uniform.layer_info[3] = ADDITIVE_COVERAGE;
        }
        let bits = desc.layers.bits();
        // Layers are the built-in shader's (`check_material` turns down a
        // custom shader with them).
        if bits != 0 && desc.shader.is_none() {
            let layers = &desc.layers;
            let (slots, _) = super::LayerSlots::of(layers, live);
            for (i, image) in slots.images.iter().enumerate() {
                gpu.textures[4 + i] = image.map(|(id, _)| id);
                gpu.linear_custom[i] = image.is_some_and(|(_, srgb)| !srgb);
            }
            let bound = u32::from(slots.images[0].is_some()) | u32::from(slots.images[1].is_some()) << 1;
            let transmission = layers.transmission;
            gpu.refracts = transmission.factor > 0.0 && !desc.unlit;
            let coverage = match desc.blend {
                Blend::Opaque => 0,
                Blend::Transparent => 1,
                Blend::Cutout => 2,
                Blend::Additive => ADDITIVE_COVERAGE,
            };
            gpu.uniform.layer_info = [bits, slots.packed, bound, coverage];
            if gpu.refracts {
                gpu.transparent = true;
                gpu.cutout = false;
                // A volume has an entry boundary only in the screen-space
                // approximation. A thin sheet can still be double sided.
                gpu.double_sided = desc.double_sided && transmission.thickness == 0.0;
            }
            let [ar, ag, ab, _] = linear(transmission.attenuation_color);
            let [dr, dg, db, _] = linear(transmission.diffuse_color);
            let [cr, cg, cb, _] = linear(transmission.scatter_color);
            let distance = if transmission.attenuation_distance.is_finite() {
                transmission.attenuation_distance
            } else {
                0.0
            };
            let [sr, sg, sb, _] = linear(layers.sheen_color);
            let [pr, pg, pb, _] = linear(layers.specular_color);
            let (sin, cos) = layers.anisotropy_rotation.sin_cos();
            let [thin, thick] = layers.iridescence_thickness;
            gpu.uniform.layers = [
                [
                    layers.clearcoat,
                    layers.clearcoat_roughness,
                    layers.clearcoat_normal_strength,
                    0.0,
                ],
                [sr, sg, sb, layers.sheen_roughness],
                [pr, pg, pb, layers.specular],
                [layers.ior, layers.anisotropy, cos, sin],
                [layers.iridescence, layers.iridescence_ior, thin, thick],
                [
                    transmission.factor,
                    transmission.thickness,
                    distance,
                    transmission.dispersion,
                ],
                [
                    ar.clamp(0.0, 1.0),
                    ag.clamp(0.0, 1.0),
                    ab.clamp(0.0, 1.0),
                    transmission.diffuse,
                ],
                [dr, dg, db, transmission.scatter_anisotropy],
                [cr, cg, cb, transmission.scatter],
            ];
            gpu.layered = true;
        }
        // `mesh_main.wgsl`'s `ponko_covered_color`.
        if let InFront::Faint(share) = desc.in_front {
            gpu.uniform.layer_info[2] |= ((share.clamp(0.0, 1.0) * 255.0).round() as u32) << 8;
        }
        // `mesh.wgsl`'s `ponko_toon` and `mesh_main.wgsl`'s `opaque_color`.
        gpu.uniform.layer_info[2] |= super::Toon::of_material(desc.toon) | u32::from(!desc.outlined) << 31;
        // `mesh_main.wgsl`'s `opaque_color`: its back faces are drawn only
        // in global illumination's probe views.
        gpu.uniform.layer_info[2] |= u32::from(!gpu.double_sided) << 2;
        gpu.set_uvs(desc, live);
        // `mesh.wgsl`'s `fog`: what the fog always leaves of the surface.
        gpu.uniform.uv_transform[0][3] = 1.0 - desc.fog_limit.clamp(0.0, 1.0);
        // `mesh_main.wgsl`'s `ponko_tiled`: repeats in a metre, negative when
        // measured from the model.
        if desc.tile_size.is_finite() && desc.tile_size > 0.0 {
            let per_metre = 1.0 / desc.tile_size;
            gpu.uniform.layers[0][3] = if desc.tile_follows_model { -per_metre } else { per_metre };
        }
        // `mesh_main.wgsl`'s `ponko_weathered`: how much weather shows.
        gpu.uniform.uv_transform[1][3] = if desc.weathering.is_finite() {
            desc.weathering.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // `mesh.wgsl`'s `ponko_sway` and `mesh_main.wgsl`'s `surface_at`, in
        // what the layers have no use for.
        let share = |v: f32, most: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        if bits == 0 {
            gpu.uniform.layers[1][3] = share(desc.sway, 4.0);
            gpu.uniform.layers[2][3] = share(desc.light_through, 1.0);
            gpu.sways = desc.sway > 0.0 && desc.shader.is_none() && gpu.uv.is_none();
        }
        gpu
    }

    /// Whether its own values can make it smooth enough to show what is on
    /// screen in it: `environment_light` (`mesh.wgsl`) shows no screen-space
    /// reflection from roughness 0.6 (a new material's) up. A map can only
    /// lower the roughness.
    #[cfg(feature = "window")]
    #[doc(hidden)]
    pub fn glossy(&self) -> bool {
        let unlit = self.uniform.emissive[3] > 0.0;
        !unlit && (self.uniform.params[0] < 0.6 || self.textures[2].is_some())
    }

    fn set_uvs(&mut self, desc: &MaterialDesc, live: &dyn Fn(crate::texture::Texture) -> bool) {
        use TextureMap as M;
        if desc.texture_transform_overrides.is_empty() {
            self.uniform.uv_transform = uv_rows(desc.texture_transform);
            return;
        }
        let core = [
            desc.texture,
            desc.emissive_map,
            desc.normal_map,
            desc.orm_map,
            desc.orm_map,
        ];
        let mut table = TransformTable::default();
        let mut indices = [0; 4];
        for (map, texture) in M::ALL
            .into_iter()
            .zip(core.into_iter().chain(desc.layers.maps().map(|(texture, _)| texture)))
        {
            let i = map as usize;
            let present = match map {
                M::MetallicRoughness => desc.orm_maps != OrmMaps::Occlusion,
                M::Occlusion => desc.orm_maps != OrmMaps::MetallicRoughness,
                _ if i >= M::CORE_COUNT => (self.uniform.layer_info[1] >> (2 * (i - M::CORE_COUNT))) & 3 != 0,
                _ => true,
            };
            if !present || !texture.is_some_and(live) {
                continue;
            }
            let entry = table.insert(desc.texture_transform_for(map));
            indices[i / 16] |= (entry.unwrap_or(0) as u32) << (2 * (i % 16));
            indices[2] |= u32::from(desc.texture_transform_overrides.uses_uv1(map)) << i;
        }
        // If one ORM channel is synthetic, share the present channel's UV.
        let copy_orm = match desc.orm_maps {
            OrmMaps::MetallicRoughness => Some((M::MetallicRoughness as u32, M::Occlusion as u32)),
            OrmMaps::Occlusion => Some((M::Occlusion as u32, M::MetallicRoughness as u32)),
            OrmMaps::Both => None,
        };
        if let Some((source, target)) = copy_orm {
            indices[0] |= ((indices[0] >> (2 * source)) & 3) << (2 * target);
            indices[2] |= ((indices[2] >> source) & 1) << target;
        }
        table.insert(desc.texture_transform);
        self.uniform.uv_transform = table.rows(0);
        if desc.shader.is_none() && (indices[0] != 0 || indices[1] != 0 || indices[2] != 0) {
            self.uv = Some(MaterialUvUniform {
                additional: [table.rows(1), table.rows(2), table.rows(3)],
                indices,
            });
        }
    }

    pub(crate) fn with_uniform_bytes<T>(&self, use_bytes: impl FnOnce(&[u8]) -> T) -> T {
        if let Some(uv) = self.uv {
            use_bytes(bytemuck::bytes_of(&MultiUvMaterialUniform { base: self.uniform, uv }))
        } else {
            use_bytes(bytemuck::bytes_of(&self.uniform))
        }
    }

    fn base(desc: &MaterialDesc) -> Self {
        let [r, g, b, _] = linear(desc.emissive);
        let id = |t: Option<crate::texture::Texture>| t.map(|t| t.id);
        Self {
            uniform: MaterialUniform {
                color: linear(desc.color),
                emissive: [r, g, b, 0.0],
                params: [
                    desc.roughness.max(0.03),
                    desc.metallic,
                    desc.normal_strength,
                    desc.alpha_cutoff,
                ],
                maps: [
                    u32::from(desc.normal_map.is_some()),
                    u32::from(desc.orm_map.is_some()),
                    u32::from(desc.emissive_map.is_some()),
                    u32::from(desc.masked_tint),
                ],
                custom: desc.custom.map(|v| v.to_array()),
                ..MaterialUniform::default()
            },
            uv: None,
            textures: [
                id(desc.texture),
                id(desc.normal_map),
                id(desc.orm_map),
                id(desc.emissive_map),
                id(desc.custom_textures[0]),
                id(desc.custom_textures[1]),
            ],
            arrays: desc.custom_arrays.map(|a| a.map(|a| a.id)),
            #[cfg(feature = "window")]
            inputs: desc.custom_inputs.map(|inputs| GpuMaterialInputs {
                values: inputs.values.map(|v| v.to_array()),
                textures: inputs.textures.map(id),
                array: inputs.array.map(|array| array.id),
            }),
            shader: desc.shader.map_or(0, |s| (s.id & INDEX_MASK) + 1),
            refracts: false,
            transparent: desc.in_front != InFront::No || matches!(desc.blend, Blend::Transparent | Blend::Additive),
            in_front: desc.in_front,
            cutout: desc.in_front == InFront::No && desc.blend == Blend::Cutout,
            double_sided: desc.double_sided,
            stencil: desc.stencil,
            linear_custom: [false; 2],
            layered: false,
            sways: false,
        }
    }
}

#[cfg(test)]
mod texture_uv_tests {
    use super::*;
    use crate::texture::Texture;
    use glam::Vec2;

    #[test]
    fn gpu_uniform_extends_only_for_independent_mappings() {
        let image = Some(Texture::new(1, 1, 1));
        let shared = MaterialDesc::default()
            .with_texture(image)
            .with_emissive_map(image)
            .with_normal_map(image)
            .with_orm_map(image);
        let gpu = GpuMaterialDesc::new(&shared);
        assert_eq!(gpu.with_uniform_bytes(|bytes| bytes.len()), 320);

        let mut separate = shared;
        for (i, map) in TextureMap::ALL.into_iter().skip(1).take(4).enumerate() {
            separate = separate.with_map_texture_transform(
                map,
                super::super::TextureTransform::IDENTITY.with_offset(Vec2::new((i + 1) as f32, 0.0)),
            );
        }
        let gpu = GpuMaterialDesc::new(&separate);
        assert_eq!(gpu.with_uniform_bytes(|bytes| bytes.len()), 432);
        let uv = gpu.uv.unwrap();
        let entry = |map: TextureMap| (uv.indices[0] >> (2 * map as u32)) & 3;
        assert_eq!(entry(TextureMap::MetallicRoughness), 3);
        assert_eq!(entry(TextureMap::Occlusion), 0);
        assert_eq!(gpu.uniform.uv_transform[0], [1.0, 0.0, 0.0, 0.0]);
    }
}
