//! The 3D methods on [`Ctx`]: making meshes and materials, loading models.

use crate::color::Color;
use crate::error::OrPanic as _;
use ponko_base::slots::INDEX_MASK;
use std::ops::Range;

use glam::Vec3;

use super::OrmMaps;
use super::texture_transforms::{TransformTable, uv_rows};
use super::{
    AnimationClip, Blend, Material, MaterialDesc, Mesh, MeshData, MeshMorph, MeshSkin, Shader, SharedImage, Skeleton,
    TextureMap, gltf, linear,
};
use crate::gfx::Graphics;

/// A level of detail's index ranges, each with its material's index in
/// the file.
type LevelParts = Vec<(Range<u32>, usize)>;

/// A cheaper level of detail of a decoded file, ready to make a mesh of.
pub(super) struct LevelData {
    pub data: MeshData,
    parts: LevelParts,
    pub error: f32,
    pub skin: Option<MeshSkin>,
    pub morph_defaults: Vec<f32>,
}

impl LevelData {
    /// Its parts with the file's materials.
    pub fn parts_with(&self, materials: &[Material]) -> Vec<(Range<u32>, Material)> {
        self.parts
            .iter()
            .filter_map(|(range, m)| Some((range.clone(), *materials.get(*m)?)))
            .collect()
    }
}
use crate::hot_reload::Asset;
use crate::time::{Passed, RealTime};
use crate::{assets, ctx::Ctx};
use ponko_ecs::World;

/// A material as the GPU reads it (one uniform block).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct MaterialUniform {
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
    /// [`super::MapKind`]), which of the two slots are bound (bits 0 and 1),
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
struct MaterialUvUniform {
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

pub(crate) const MULTI_UV_SHADER: &str = "// ponko: the built-in shader with per-map UVs\n";
pub(crate) const LAYERED_MULTI_UV_SHADER: &str = "// ponko: the layered built-in shader with per-map UVs\n";

/// A material's textures, in binding order: base color, normal map, ORM
/// map, emissive map and two for custom shaders. `None`: the default.
pub(crate) type MaterialTextures = [Option<u32>; 6];

/// Everything the GPU needs to make or change a material.
pub(crate) struct GpuMaterialDesc {
    pub uniform: MaterialUniform,
    uv: Option<MaterialUvUniform>,
    pub textures: MaterialTextures,
    /// Texture arrays for custom shaders, by id (`None`: a white one).
    pub arrays: [Option<u32>; 3],
    #[cfg(feature = "window")]
    pub inputs: Option<GpuMaterialInputs>,
    /// Index into the renderer's shaders (0: the built-in one).
    pub shader: u32,
    pub transparent: bool,
    pub refracts: bool,
    pub cutout: bool,
    pub double_sided: bool,
    pub stencil: Option<super::Stencil>,
    /// Whether the two custom texture slots are read as data (no sRGB
    /// decoding): they hold the layer maps of a layered material.
    pub linear_custom: [bool; 2],
    /// Whether it has layers on, to draw with the layered build of the
    /// built-in shader (`shader` stays 0 here: the caller picks that build).
    pub layered: bool,
}

#[cfg(feature = "window")]
pub(crate) struct GpuMaterialInputs {
    pub values: [[f32; 4]; 12],
    pub textures: [Option<u32>; 2],
    pub array: Option<u32>,
}

/// `layer_info.w` of an additive material (`mesh_main.wgsl` reads it).
const ADDITIVE_COVERAGE: u32 = 3;

impl GpuMaterialDesc {
    pub(crate) fn new(desc: &MaterialDesc) -> Self {
        Self::of(desc, &|_| true)
    }

    /// [`new`](Self::new), with the layer maps `live` says are freed left out.
    pub(crate) fn of(desc: &MaterialDesc, live: &dyn Fn(crate::texture::Texture) -> bool) -> Self {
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
        gpu
    }

    /// Whether its own values can make it smooth enough to show what is on
    /// screen in it: `environment_light` (`mesh.wgsl`) shows no screen-space
    /// reflection from roughness 0.6 (a new material's) up. A map can only
    /// lower the roughness.
    #[cfg(feature = "window")]
    pub(crate) fn glossy(&self) -> bool {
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
            transparent: matches!(desc.blend, Blend::Transparent | Blend::Additive),
            cutout: desc.blend == Blend::Cutout,
            double_sided: desc.double_sided,
            stencil: desc.stencil,
            linear_custom: [false; 2],
            layered: false,
        }
    }
}

/// A glTF file's nodes, the mesh made for each node that has one (one
/// for all the nodes of one glTF mesh), and
/// where the file is on disk, when it is a file
/// ([`Graphics::load_node_meshes`]).
pub(crate) type NodeMeshes = (
    std::sync::Arc<gltf::ReadNodes>,
    Vec<Option<Mesh>>,
    Option<std::path::PathBuf>,
);

/// # Loading in 3D
///
/// Meshes, skeletons, clips, lights, cameras and material shaders from files, and what a loaded mesh holds.
/// `load_*` stops the game with the reason, `try_load_*` returns it.
impl Graphics {
    /// Loads a glTF model (`.glb`, or `.gltf` with its files next to it)
    /// from an [added asset source](crate::assets::Assets::add_source) or `assets/` as
    /// one [`Mesh`]: every mesh in the file's scene, where the file puts it, with its materials and their base color, normal,
    /// occlusion-roughness-metalness and emissive maps. Of a group of levels
    /// of detail the file authors (see [`load_mesh_levels`](Self::load_mesh_levels)),
    /// only the first level.
    /// Loading the same file again returns the same mesh. After freeing its
    /// geometry, loading it again reuses its materials and textures, keeping
    /// edits made with [`update_material`](Self::update_material).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Forest", 1280, 720)
    ///     .setup(|ctx| {
    ///         let tree = ctx.gfx.load_mesh("models/tree.glb");
    ///         for i in 0..100 {
    ///             let at = vec3((i % 10) as f32 * 4.0, 0.0, (i / 10) as f32 * -4.0);
    ///             ctx.world.spawn((ponko::d3::Transform::at(at), ponko::render::Model::new(tree)));
    ///         }
    ///     })
    ///     .run();
    /// ```
    ///
    /// # Panics
    ///
    /// With a clear message if the file is missing or can't be read.
    #[track_caller]
    pub fn load_mesh(&mut self, path: &str) -> Mesh {
        self.try_load_mesh(path).or_panic()
    }

    /// [`load_mesh`](Self::load_mesh) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// is missing, [`Io`](crate::error::ErrorKind::Io) if it can't be read,
    /// [`Decode`](crate::error::ErrorKind::Decode) if it isn't a glTF model
    /// this engine can read (including files it names that are missing).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let hat = ctx.gfx.try_load_mesh("models/hat.glb").unwrap_or(ponko::render::Mesh::NONE);
    ///     assert_eq!(hat, ponko::render::Mesh::NONE);
    /// });
    /// ```
    pub fn try_load_mesh(&mut self, path: &str) -> Result<Mesh, crate::error::Error> {
        self.load_mesh_from(path).map(|(mesh, _)| mesh)
    }

    /// Loads a glTF model as [`load_mesh`](Self::load_mesh) does, with its
    /// levels of detail: the full mesh first (the same [`Mesh`] `load_mesh`
    /// returns), then each cheaper level with the same materials, and how
    /// far each level's surface moved. The levels are those the file
    /// authors (a node's `MSFT_lod`, a `ponko:lod` group, or siblings named
    /// `<name>_LOD0`, `<name>_LOD1`, ...; a level without a screen height
    /// gets its error measured), else those `ponko cook` made of each
    /// primitive (its `"lods"` setting in `cook.json`). A model of several
    /// parts leaves out, at each level, the parts no larger than its error,
    /// and gets further levels that leave out ever larger parts, up to half
    /// its size (never its largest part). A file of one part without levels
    /// (one not cooked, as while a game runs its source assets) gives the
    /// full mesh alone, so the same code works before and after cooking.
    /// [`MeshLevels::lod_group`](crate::render::MeshLevels::lod_group)
    /// turns them into a [`LodGroup`](crate::render::LodGroup) with
    /// switch distances worked out from each level's error and the mesh's
    /// size, and that group's
    /// [`instance_levels`](crate::render::LodGroup::instance_levels) into
    /// the levels of an instance batch.
    ///
    /// Loading the same file again returns the same meshes. The levels are
    /// made when this is first called for a file: a file loaded with
    /// `load_mesh` first is read again then. [`unload_mesh`](Self::unload_mesh)
    /// frees them with the full mesh. With
    /// [hot reload](crate::game::Game::hot_reload) on, a file exported again
    /// while the game runs changes every level in place; a level the new
    /// file no longer has draws the cheapest one that is left, and one it
    /// adds comes with the next call.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Town", 1280, 720)
    ///     .setup(|ctx| {
    ///         let house = ctx.gfx.load_mesh_levels("models/house.glb");
    ///         ctx.world.spawn((ponko::d3::Transform::default(), house.lod_group()));
    ///     })
    ///     .run();
    /// ```
    ///
    /// # Panics
    ///
    /// As [`load_mesh`](Self::load_mesh) does.
    #[track_caller]
    pub fn load_mesh_levels(&mut self, path: &str) -> crate::render::MeshLevels {
        self.try_load_mesh_levels(path).or_panic()
    }

    /// [`load_mesh_levels`](Self::load_mesh_levels) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh), and
    /// [`Decode`](crate::error::ErrorKind::Decode) for levels that don't fit
    /// the mesh they belong to.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_mesh_levels("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_mesh_levels(&mut self, path: &str) -> Result<crate::render::MeshLevels, crate::error::Error> {
        if let Some(origin) = self.asset_sources.locate(path)
            && let Some(levels) = self.files3d.loaded_levels.get(&origin)
            && levels.levels.iter().all(|l| self.is_live(l.mesh))
        {
            return Ok(levels.clone());
        }
        let found = self.asset_sources.find(path)?;
        let file = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let (mut loaded, image_keys) = self.decode_gltf(path, &bytes, false)?;
        let size = loaded.data.extent();
        // Each level's corners and parts, before `loaded` goes to make
        // the full mesh.
        let made = Self::take_levels(&mut loaded);
        let full = match self.files3d.loaded.get(&file).copied().filter(|m| self.is_live(*m)) {
            Some(mesh) => mesh,
            None => self.mesh_from_loaded(path, file.clone(), loaded, image_keys),
        };
        let materials = self.files3d.file_materials.get(&file).cloned().unwrap_or_default();
        let mut levels = vec![crate::render::MeshLevel::new(full, 0.0)];
        // Levels made before whose meshes were freed since: free the rest.
        if let Some(old) = self.files3d.loaded_levels.remove(&file) {
            for level in old.levels.into_iter().skip(1) {
                self.free(level.mesh);
            }
        }
        for level in made {
            let parts = level.parts_with(&materials);
            let error = level.error;
            let mesh = self.mesh_from_parts(&level.data, &parts, level.skin, level.morph_defaults);
            self.asset_ledger.own(crate::inventory::AssetClass::Mesh, mesh.id, path);
            levels.push(crate::render::MeshLevel::new(mesh, error));
        }
        let levels = crate::render::MeshLevels::new(size, levels);
        self.files3d.loaded_levels.insert(file, levels.clone());
        Ok(levels)
    }

    /// Takes the cheaper levels of detail out of `loaded`, each with all it
    /// takes to make its mesh.
    pub(super) fn take_levels(loaded: &mut gltf::Loaded) -> Vec<LevelData> {
        std::mem::take(&mut loaded.levels)
            .into_iter()
            .map(|level| {
                let data = loaded.data.subset(&level.indices, None);
                let skin = loaded
                    .skin
                    .as_ref()
                    .map(|s| MeshSkin::new(s.joints.clone(), s.slots.clone(), s.inverse_binds.clone(), &data));
                LevelData {
                    data,
                    parts: level.parts,
                    error: level.error,
                    skin,
                    morph_defaults: loaded.morph_defaults.clone(),
                }
            })
            .collect()
    }

    /// Frees everything loading glTF file `path` made: its mesh, its
    /// materials and its textures, except images another loaded file
    /// shares. For a long-running game that loads many different models:
    /// freeing only the mesh keeps the materials and textures for the next
    /// load of the same file. Whatever still shows them draws with the
    /// default, as [`free`](Self::free) describes. False if `path` was not
    /// loaded (or was unloaded already).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let before = ctx.live_counts();
    ///     let house = ctx.gfx.load_mesh("models/house.glb");
    ///     ctx.gfx.free(house);
    ///     assert_ne!(ctx.live_counts(), before, "its materials and textures stay");
    ///     assert!(ctx.gfx.unload_mesh("models/house.glb"));
    ///     assert_eq!(ctx.live_counts(), before);
    ///     assert!(!ctx.gfx.unload_mesh("models/house.glb"));
    /// });
    /// ```
    pub fn unload_mesh(&mut self, path: &str) -> bool {
        let Some(file) = self.asset_sources.locate(path) else {
            return false;
        };
        self.watcher.forget_named(path, Asset::Model);
        self.watcher.forget_named(path, Asset::ModelImage);
        let mesh = self.files3d.loaded.get(&file).copied();
        if let Some(levels) = self.files3d.loaded_levels.remove(&file) {
            for level in levels.levels.into_iter().skip(1) {
                self.free(level.mesh);
            }
        }
        for spare in self.files3d.spare_levels.remove(&file).unwrap_or_default() {
            self.free(spare);
        }
        let materials = self.files3d.file_materials.remove(&file);
        let textures = self.files3d.file_textures.remove(&file);
        if mesh.is_none() && materials.is_none() && textures.is_none() {
            return false;
        }
        if let Some(mesh) = mesh {
            self.free(mesh);
        }
        for material in materials.unwrap_or_default() {
            self.free(material);
        }
        for texture in textures.unwrap_or_default() {
            let shared = self.files3d.file_textures.values().any(|ts| ts.contains(&texture));
            if !shared {
                self.free(texture);
            }
        }
        self.material_names.forget_file(path);
        true
    }

    /// Loads a named clip.
    ///
    /// # Panics
    ///
    /// If the file cannot be loaded or has no clip called `name`; the message
    /// lists the clips it has. See [`try_load_clip`](Self::try_load_clip).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let walk = ctx.gfx.load_clip("models/character.glb", "walk");
    /// # }
    /// ```
    #[track_caller]
    pub fn load_clip(&mut self, path: &str, name: &str) -> AnimationClip {
        self.try_load_clip(path, name).or_panic()
    }

    /// [`load_clip`](Self::load_clip) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_clips`](Self::try_load_clips), and
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// has no clip called `name` (the message lists the ones it has).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let walk = ctx.gfx.try_load_clip("models/character.glb", "walk");
    /// # }
    /// ```
    pub fn try_load_clip(&mut self, path: &str, name: &str) -> Result<AnimationClip, crate::error::Error> {
        let clips = self.try_load_clips(path)?;
        clips.iter().find(|c| c.name() == name).cloned().ok_or_else(|| {
            let names: Vec<_> = clips.iter().map(AnimationClip::name).collect();
            let message = format!("{path}: no animation {name:?}; available animations: {names:?}");
            crate::error::Error::new(crate::error::ErrorKind::NotFound, message).with_path(path)
        })
    }

    /// Loads all animation clips from a glTF file, cached per file.
    ///
    /// # Panics
    ///
    /// With the loading error if the file cannot be loaded; see
    /// [`try_load_clips`](Self::try_load_clips).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let clips = ctx.gfx.load_clips("models/character.glb");
    /// # }
    /// ```
    #[track_caller]
    pub fn load_clips(&mut self, path: &str) -> Vec<AnimationClip> {
        self.try_load_clips(path).or_panic()
    }

    /// [`load_clips`](Self::load_clips) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh), and
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) for a file
    /// without skins or animations.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_clips("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_clips(&mut self, path: &str) -> Result<Vec<AnimationClip>, crate::error::Error> {
        let (_, origin) = self.load_mesh_from(path)?;
        self.files3d
            .loaded_skeletons
            .contains_key(&origin)
            .then(|| self.files3d.loaded_clips.get(&origin).cloned().unwrap_or_default())
            .ok_or_else(|| {
                crate::error::Error::new(
                    crate::error::ErrorKind::NotFound,
                    format!("{path} has no skins or animations, so no skeleton"),
                )
                .with_path(path)
            })
    }

    /// The [`Skeleton`] of a glTF file with skins (loading its mesh with
    /// [`load_mesh`](Self::load_mesh) if that hasn't happened), at rest:
    /// every node of the file's scene is a joint, named as in the file.
    /// Put it on the entity with the file's [`Model`](crate::render::Model) and
    /// change its `pose` to bend the model.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let fox = ctx.gfx.load_mesh("models/fox.glb");
    /// let skeleton = ctx.gfx.load_skeleton("models/fox.glb");
    /// ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(fox), skeleton));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// With a clear message if the file is missing, can't be read or has
    /// no skins.
    #[track_caller]
    pub fn load_skeleton(&mut self, path: &str) -> Skeleton {
        self.try_load_skeleton(path).or_panic()
    }

    /// [`load_skeleton`](Self::load_skeleton) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh), or
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// has no skins.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_skeleton("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_skeleton(&mut self, path: &str) -> Result<Skeleton, crate::error::Error> {
        let (_, origin) = self.load_mesh_from(path)?;
        self.files3d.loaded_skeletons.get(&origin).cloned().ok_or_else(|| {
            crate::error::Error::new(
                crate::error::ErrorKind::NotFound,
                format!("{path} has no skins or animations, so no skeleton"),
            )
            .with_path(path)
        })
    }

    /// Loads a material shader (WGSL) from an [added asset
    /// source](crate::assets::Assets::add_source) or `assets/`. It can define
    /// `fn vertex(v: Vertex) -> Vertex`, to move vertices (wind, waves), and
    /// `fn surface(s: Surface) -> Surface`, to change how each pixel looks;
    /// the engine lights it, shadows it and does the rest. Hooks are ordinary
    /// functions with exactly those types (parameter names may differ), not
    /// stage entry points. All `@group`/`@binding` declarations are engine-owned;
    /// use the material's custom values/textures or `items` instead. Contract
    /// errors name the expected rule and fix in [`Graphics::shader_status`].
    /// Set `s.unlit = true` in `surface` for albedo plus emissive without
    /// lighting; alpha, face mode, skinning and instancing still work as usual.
    /// With hot reload
    /// on, saving the file in `assets/` updates the game (an error keeps the old one).
    /// Loading the same file again returns the same shader.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let wind = ctx.gfx.load_shader("shaders/wind.wgsl");
    /// let leaves = ctx.gfx.create_material(ponko::render::MaterialDesc::default().with_shader(wind).with_double_sided(true));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file can't be read or doesn't compile (the message says where).
    /// With hot reload on, a file that doesn't compile doesn't panic: it
    /// gets a stand-in and stays watched until a saved fix compiles
    /// ([`ShaderOutcome::Failed`](crate::render::ShaderOutcome::Failed), [`Graphics::shader_status`](crate::gfx::Graphics::shader_status)).
    #[track_caller]
    pub fn load_shader(&mut self, path: &str) -> Shader {
        self.try_load_shader(path).or_panic()
    }

    /// [`load_shader`](Self::load_shader) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// is missing, [`Io`](crate::error::ErrorKind::Io) if it can't be read,
    /// [`Decode`](crate::error::ErrorKind::Decode) if it isn't UTF-8 text and
    /// [`Shader`](crate::error::ErrorKind::Shader) if it doesn't compile (the
    /// message has the compiler's log). With hot reload on, a file that doesn't
    /// compile still returns a stand-in, as `load_shader` does.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_shader("shaders/missing.wgsl").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_shader(&mut self, path: &str) -> Result<Shader, crate::error::Error> {
        let found = match self
            .asset_sources
            .lookup(path, |origin| self.files3d.loaded_shaders.get(origin).copied())?
        {
            crate::assets::Lookup::Cached(_, shader) => return Ok(shader),
            crate::assets::Lookup::Found(found) => found,
        };
        let origin = found.origin.clone();
        let source = found.into_text(path)?;
        let shader = match self.try_create_shader(path, &source) {
            Ok(shader) => shader,
            // With hot reload on, it draws with the built-in look until a
            // saved fix compiles; its status says what's wrong.
            Err(e) if self.keeps_failed_load(&origin) => {
                let e = e.with_path(path);
                Self::report_stand_in(path, &e);
                let id = self.assets3d.shader_ids.next("shader");
                #[cfg(feature = "window")]
                let stand_in = crate::render::material_shader_stand_in(&source);
                #[cfg(not(feature = "window"))]
                let stand_in = "";
                self.compile_shader(path, stand_in, id, false).map_err(|_| e)?;
                let id = self.assets3d.shader_ids.make("shader");
                self.keep_shader_name(super::ShaderKind::Material, id, path);
                self.assets3d.shaders_live.insert(id);
                self.asset_ledger.made(crate::inventory::AssetClass::Shader, id);
                Shader { id }
            }
            Err(e) => return Err(e.with_path(path)),
        };
        self.files3d.loaded_shaders.insert(origin.clone(), shader);
        self.asset_ledger
            .own(crate::inventory::AssetClass::Shader, shader.id, path);
        if let crate::assets::Origin::File(file) = origin {
            self.watcher
                .watch(path, file, crate::hot_reload::Asset::Shader(shader.id));
        }
        Ok(shader)
    }

    /// The lights a glTF file places (`KHR_lights_punctual`), relative to
    /// the model, loading the file like [`load_mesh`](Self::load_mesh) if it
    /// isn't yet: none for a file without lights. Spawn point and spot
    /// lights with [`ModelLight::spawn`](crate::render::ModelLight::spawn)
    /// where the model is; a sun goes on [`Lighting`](crate::render::Lighting).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let at = ponko::d3::Transform::at(vec3(0.0, 0.0, -10.0));
    /// let house = ctx.gfx.load_mesh("models/house.glb");
    /// ctx.world.spawn((at, ponko::render::Model::new(house)));
    /// for light in ctx.gfx.load_lights("models/house.glb") {
    ///     light.spawn(&mut ctx.world, &at);
    /// }
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// As [`load_mesh`](Self::load_mesh) does.
    #[track_caller]
    pub fn load_lights(&mut self, path: &str) -> Vec<crate::render::ModelLight> {
        self.try_load_lights(path).or_panic()
    }

    /// [`load_lights`](Self::load_lights) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_lights("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_lights(&mut self, path: &str) -> Result<Vec<crate::render::ModelLight>, crate::error::Error> {
        let (_, origin) = self.load_mesh_from(path)?;
        Ok(self
            .files3d
            .loaded_placed
            .get(&origin)
            .map(|p| p.0.clone())
            .unwrap_or_default())
    }

    /// The cameras a glTF file places, relative to the model, loading the
    /// file like [`load_mesh`](Self::load_mesh) if it isn't yet: none for a
    /// file without cameras. Look through one with
    /// [`ModelCamera::apply`](crate::render::ModelCamera::apply).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let cameras = ctx.gfx.load_cameras("levels/intro.glb");
    /// if let Some(shot) = cameras.iter().find(|c| c.name == "opening") {
    ///     shot.apply(&mut ctx.scene3d.camera, &ponko::d3::Transform::default());
    /// }
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// As [`load_mesh`](Self::load_mesh) does.
    #[track_caller]
    pub fn load_cameras(&mut self, path: &str) -> Vec<crate::render::ModelCamera> {
        self.try_load_cameras(path).or_panic()
    }

    /// [`load_cameras`](Self::load_cameras) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_cameras("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_cameras(&mut self, path: &str) -> Result<Vec<crate::render::ModelCamera>, crate::error::Error> {
        let (_, origin) = self.load_mesh_from(path)?;
        Ok(self
            .files3d
            .loaded_placed
            .get(&origin)
            .map(|p| p.1.clone())
            .unwrap_or_default())
    }

    /// A glTF file's mesh on the CPU (all its parts in one, placed as in
    /// the file), without making anything on the GPU: to cut
    /// [decals](MeshData::decal) from, build collision shapes, or read its
    /// corners. Loads the file each call; keep the result.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let wall = ctx.gfx.load_mesh_data("models/wall.glb");
    /// let hole = wall.decal(Mat4::from_scale(Vec3::splat(0.1)), 0.002);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file is missing or isn't a glTF file with triangles; use
    /// [`try_load_mesh_data`](Self::try_load_mesh_data) to handle that.
    #[track_caller]
    pub fn load_mesh_data(&self, path: &str) -> MeshData {
        self.try_load_mesh_data(path).or_panic()
    }

    /// [`load_mesh_data`](Self::load_mesh_data) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// is missing, [`Io`](crate::error::ErrorKind::Io) if it can't be read,
    /// [`Decode`](crate::error::ErrorKind::Decode) if it isn't a glTF file with
    /// triangles (including files it names that are missing).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// fn wall(ctx: &Ctx) -> Result<ponko::render::MeshData, Box<dyn std::error::Error>> {
    ///     Ok(ctx.gfx.try_load_mesh_data("models/wall.glb")?)
    /// }
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| assert!(wall(ctx).is_err()));
    /// ```
    pub fn try_load_mesh_data(&self, path: &str) -> Result<MeshData, crate::error::Error> {
        self.read_gltf(path).map(|(loaded, _)| loaded.data)
    }

    /// The parts of the model in `path`: which of the indices of its
    /// [`try_load_mesh_data`](Self::try_load_mesh_data) are of each, and the
    /// name of its material, as [`mesh_parts`](Self::mesh_parts) lists them.
    /// For finding the part a click hits.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh_data`](Self::try_load_mesh_data).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let parts = ctx.gfx.try_load_mesh_parts("models/house.glb").unwrap();
    ///     let (indices, _) = parts.iter().find(|(_, name)| name == "roof").unwrap();
    ///     let house = ctx.gfx.try_load_mesh_data("models/house.glb").unwrap();
    ///     let corner = house.positions[house.indices[indices.start as usize] as usize];
    ///     assert!(corner.y > 1.0, "the roof is up there");
    /// });
    /// ```
    pub fn try_load_mesh_parts(&self, path: &str) -> Result<Vec<(std::ops::Range<u32>, String)>, crate::error::Error> {
        let (loaded, _) = self.read_gltf(path)?;
        let name = |i: usize| loaded.materials.get(i).map(|m| m.name.clone()).unwrap_or_default();
        Ok(loaded
            .parts
            .into_iter()
            .map(|(indices, i)| (indices, name(i)))
            .collect())
    }

    /// [`try_load_mesh_data`](Self::try_load_mesh_data) of a skinned model
    /// with its corners and normals where `skeleton`'s pose puts them, in
    /// the entity's own space: to find what a click hits on a figure as it
    /// stands, or to draw around it. The result has no joints. `skeleton`
    /// is one made from the same file; a model without a skin is returned
    /// as it is.
    ///
    /// Reads the file each time; keep the result for as long as the pose is
    /// the same.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh_data`](Self::try_load_mesh_data).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// fn figure(ctx: &mut Ctx) -> Result<ponko::render::MeshData, Error> {
    ///     let skeleton = ctx.gfx.try_load_skeleton("models/fox.glb")?;
    ///     ctx.gfx.try_load_posed_mesh_data("models/fox.glb", &skeleton)
    /// }
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| assert!(figure(ctx).is_err()));
    /// ```
    pub fn try_load_posed_mesh_data(&self, path: &str, skeleton: &Skeleton) -> Result<MeshData, crate::error::Error> {
        let (loaded, _) = self.read_gltf(path)?;
        let mut data = loaded.data;
        if let Some(skin) = &loaded.skin {
            pose(&mut data, skin, skeleton);
        }
        Ok(data)
    }

    /// The shape of a model for physics, a figure as it stands at rest: its
    /// corners as they are stored may be in any space. With where the file
    /// was found and the files its buffers came from.
    #[cfg(feature = "physics3d")]
    pub(crate) fn read_solid_data(
        &self,
        path: &str,
    ) -> Result<(MeshData, assets::Origin, Vec<String>), crate::error::Error> {
        let (loaded, origin) = self.read_gltf(path)?;
        let mut data = loaded.data;
        if let Some(skin) = &loaded.skin {
            pose(&mut data, skin, &Skeleton::from_shared(skin.joints.clone()));
        }
        Ok((data, origin, loaded.files))
    }

    /// What is said of the model `path`.
    pub(crate) fn model_settings(
        &self,
        path: &str,
    ) -> Result<std::sync::Arc<crate::import::ModelSettings>, crate::error::Error> {
        self.imports.model(&self.asset_sources, &self.watcher, path)
    }

    /// Reads and checks a glTF file, making nothing of it on the GPU.
    fn read_gltf(&self, path: &str) -> Result<(gltf::Loaded, assets::Origin), crate::error::Error> {
        let found = self.asset_sources.find(path)?;
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let settings = self.model_settings(path)?;
        let sources = &self.asset_sources;
        let loaded = sources
            .image_limits()
            .scope(&origin, || {
                let mut read = |name: &str| sources.read(name);
                let gpu = gltf::GpuFormats::default();
                gltf::load_for(path, &bytes, &mut read, &|_| true, gpu, &settings)
            })
            .map_err(|e| crate::error::Error::decode(path, e))?;
        Ok((loaded, origin))
    }

    /// The index of `mesh`'s morph target called `name`, for
    /// [`MorphWeights`](crate::anim::MorphWeights); `None` if it has no such
    /// target (or was freed).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut quad = ponko::render::MeshData::plane(1.0);
    ///     let up = vec![vec3(0.0, 0.1, 0.0); quad.positions.len()];
    ///     quad.morph_targets.push(ponko::anim::MorphTarget::new("lift", up));
    ///     let material = ctx.gfx.default_material();
    ///     let mesh = ctx.gfx.create_mesh(&quad, material);
    ///     assert_eq!(ctx.gfx.morph_target(mesh, "lift"), Some(0));
    ///     assert_eq!(ctx.gfx.morph_target(mesh, "sag"), None);
    /// });
    /// ```
    #[must_use]
    pub fn morph_target(&self, mesh: Mesh, name: &str) -> Option<usize> {
        self.assets3d.live_bounds(mesh.id)?;
        self.assets3d.morph(mesh.id)?.names.iter().position(|n| n == name)
    }

    /// Every material loaded from glTF files so far that the files call
    /// `name`, with what it was made from: to give materials of imported
    /// models a shader of your own, keep their textures and change the
    /// rest with [`Graphics::update_material`](crate::gfx::Graphics::update_material). Models loaded later aren't in it.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.load_scene("town/Town.json").unwrap();
    /// let brick = ctx.gfx.load_shader("shaders/brick.wgsl");
    /// for (material, desc) in ctx.gfx.loaded_materials("Brick") {
    ///     ctx.gfx.update_material(material, desc.with_shader(brick));
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn loaded_materials(&self, name: &str) -> Vec<(Material, MaterialDesc)> {
        let mut out = Vec::new();
        self.loaded_materials_into(name, &mut out);
        out
    }

    /// What the parts of `mesh` are called: the names their materials have in
    /// the file it was loaded from, for a
    /// [`ModelMaterials`](crate::render::ModelMaterials). Empty for a mesh
    /// made in code, and for a part without a name.
    ///
    /// ```no_run
    /// # fn f(ctx: &mut ponko::Ctx) {
    /// let door = ctx.gfx.load_mesh("door.glb");
    /// assert_eq!(ctx.gfx.mesh_parts(door), ["Wood", "Glass"]);
    /// # }
    /// ```
    #[must_use]
    pub fn mesh_parts(&self, mesh: Mesh) -> &[String] {
        let slot = self.assets3d.mesh_slot(mesh.id);
        let parts = slot.and_then(|slot| self.assets3d.mesh_parts.get(slot)?.as_ref());
        parts.map_or(&[], |p| &p.names)
    }

    /// Replaces `out` with what [`loaded_materials`](Self::loaded_materials)
    /// returns for `name`: the old contents are dropped (empty when no glTF
    /// material has that name) and its capacity is reused, so a loop that
    /// keeps one vector doesn't allocate once it has grown.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut found = Vec::new();
    ///     ctx.gfx.loaded_materials_into("Brick", &mut found);
    ///     assert!(found.is_empty(), "nothing is loaded yet");
    /// });
    /// ```
    pub fn loaded_materials_into(&self, name: &str, out: &mut Vec<(Material, MaterialDesc)>) {
        out.clear();
        if let Some(materials) = self.files3d.loaded_materials.get(name) {
            out.extend_from_slice(materials);
        }
    }

    /// The sphere `mesh`'s geometry fits in, in the mesh's own space: its
    /// center and radius. `None` for a freed mesh or one never made. For
    /// framing a model with a camera, or picking one with a ray.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let ball = ctx.gfx.load_mesh("shape:sphere");
    ///     let (center, radius) = ctx.gfx.mesh_bounds(ball).unwrap();
    ///     assert!(center.length() < 1e-3 && (radius - 0.5).abs() < 1e-3);
    /// });
    /// ```
    #[must_use]
    pub fn mesh_bounds(&self, mesh: Mesh) -> Option<(Vec3, f32)> {
        self.assets3d.live_bounds(mesh.id)
    }
}

/// What stands in for data without triangles: one without a size, so that the
/// mesh has a place in the storage and bounds, and nothing of it is drawn.
fn no_triangles(data: &MeshData) -> Option<MeshData> {
    data.indices.is_empty().then(|| MeshData {
        positions: vec![Vec3::ZERO; 3],
        indices: vec![0, 1, 2],
        ..MeshData::default()
    })
}

/// # Making 3D assets in code
///
/// Meshes, materials and shaders the game builds, and changing them later.
impl Graphics {
    /// Puts triangles on the GPU as a [`Mesh`] of one material. Draw it by
    /// spawning entities with a [`Model`](crate::render::Model) of it.
    /// Data without triangles is a mesh that shows nothing, such as a road
    /// that is being drawn and has no length yet.
    ///
    /// ```
    /// use ponko::{prelude::*, render::MeshData};
    ///
    /// Game::new("Meshes", 1, 1).run_headless_with(0, |ctx| {
    ///     let material = ctx.gfx.default_material();
    ///     let block = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ///     assert!(ctx.is_live(block));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If the data doesn't fit together (see [`MeshData::check`]), or the
    /// material comes from another game.
    #[track_caller]
    pub fn create_mesh(&mut self, data: &MeshData, material: Material) -> Mesh {
        self.try_create_mesh(data, material).or_panic()
    }

    /// A thing of one color to put in the world: `data` in a plain, matt
    /// material of `color`, as the [`Model`](crate::render::Model) to spawn.
    /// One that lets light through (an alpha below 1) is see-through.
    ///
    /// ```
    /// use ponko::{prelude::*, render::MeshData};
    ///
    /// Game::new("Grey boxes", 1, 1).run_headless_with(0, |ctx| {
    ///     let crate_box = ctx.gfx.shape(MeshData::cube(1.0), Color::hex(0xF29A4A));
    ///     let hero = ctx.gfx.shape(MeshData::capsule(1.8, 0.35), Color::hex(0x5AA9E6));
    ///     ctx.world.spawn((ponko::d3::Transform::at(vec3(2.0, 0.5, 0.0)), crate_box));
    ///     ctx.world.spawn((ponko::d3::Transform::at(vec3(0.0, 0.9, 0.0)), hero));
    /// });
    /// ```
    ///
    /// Asked again for the same triangles and color it gives the same mesh,
    /// and for the same color the same material, so a level of a hundred
    /// boxes costs one of each. To change one of them later
    /// ([`update_mesh`](Self::update_mesh),
    /// [`update_material`](Self::update_material)), make it with
    /// [`create_mesh`](Self::create_mesh) instead.
    ///
    /// # Panics
    ///
    /// If the data doesn't fit together (see [`MeshData::check`]).
    #[track_caller]
    pub fn shape(&mut self, data: MeshData, color: Color) -> crate::render::Model {
        let paint = [color.r, color.g, color.b, color.a].map(f32::to_bits);
        let key = data.shape_key(paint);
        if let Some(mesh) = self.files3d.shapes.get(&key).copied().filter(|m| self.is_live(*m)) {
            return crate::render::Model::new(mesh);
        }
        let material = self.plain_material(color);
        let mesh = self.create_mesh(&data, material);
        self.files3d.shapes.insert(key, mesh);
        crate::render::Model::new(mesh)
    }

    /// The one matt material of `color`, made when first asked for.
    pub(super) fn plain_material(&mut self, color: Color) -> Material {
        let paint = [color.r, color.g, color.b, color.a].map(f32::to_bits);
        let made = self.files3d.shape_materials.get(&paint).copied();
        if let Some(material) = made.filter(|m| self.is_live(*m)) {
            return material;
        }
        let mut desc = MaterialDesc::color(color).with_roughness(0.8);
        if color.a < 1.0 {
            desc = desc.with_blend(crate::render::Blend::Transparent);
        }
        let material = self.create_material(desc);
        self.files3d.shape_materials.insert(paint, material);
        material
    }

    /// [`create_mesh`](Self::create_mesh) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if the data
    /// doesn't fit together, [`BadHandle`](crate::error::ErrorKind::BadHandle)
    /// if the material comes from another game.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let stone = ctx.gfx.create_material(ponko::render::MaterialDesc::default());
    ///     let mut broken = ponko::render::MeshData::cube(1.0);
    ///     broken.indices.pop();
    ///     assert_eq!(ctx.gfx.try_create_mesh(&broken, stone).unwrap_err().kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_mesh(&mut self, data: &MeshData, material: Material) -> Result<Mesh, crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        let nothing = no_triangles(data);
        let data = nothing.as_ref().unwrap_or(data);
        data.problem()
            .map_err(|e| Error::new(ErrorKind::Invalid, format!("create_mesh: {e}")))?;
        if !self.assets3d.materials_live.was_made(material.id) {
            return Err(Error::new(
                ErrorKind::BadHandle,
                "create_mesh: that material wasn't made by this game; create it with create_material in this game",
            ));
        }
        Ok(self.mesh_from_parts(data, &[(0..data.indices.len() as u32, material)], None, Vec::new()))
    }

    /// Replaces `mesh`'s triangles with `data`, keeping the handle: every
    /// [`Model`](crate::render::Model), [`LodGroup`](crate::render::LodGroup),
    /// [`ShadowMesh`](crate::render::ShadowMesh), instance batch and batch
    /// level that shows it draws the new geometry from the next frame, with
    /// its shadows, bounds and culling following. For geometry redrawn as
    /// the player works (a road or wall being dragged out, a selection
    /// outline, a preview of something about to be built, ground being
    /// dug), without making a mesh, pointing every user at it and freeing
    /// the old one each frame.
    ///
    /// The new geometry goes where the old was in the shared mesh storage
    /// when it fits (the rest is freed), and moves when it doesn't (the old
    /// place is freed), so updating every frame neither grows the storage
    /// nor uses new handles. It is drawn with the mesh's material. Data
    /// without triangles makes it show nothing until the next update.
    ///
    /// Instance batches showing the mesh (in any of their levels) are built
    /// again around its new bounds and uploaded whole, as
    /// [`update_instance_batch`](Self::update_instance_batch) would, at a cost
    /// that grows with their instances: keep a mesh updated every frame out
    /// of large batches.
    ///
    /// ```
    /// use ponko::{prelude::*, render::MeshData};
    ///
    /// Game::new("Preview", 1, 1).run_headless_with(0, |ctx| {
    ///     let material = ctx.gfx.default_material();
    ///     let preview = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(preview)));
    ///     // Later, as the player drags: same handle, new shape.
    ///     ctx.gfx.update_mesh(preview, &MeshData::sphere(2.0, 16));
    ///     assert!(ctx.is_live(preview));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// For the cases [`try_update_mesh`](Self::try_update_mesh) returns as errors.
    #[track_caller]
    pub fn update_mesh(&mut self, mesh: Mesh, data: &MeshData) {
        self.try_update_mesh(mesh, data).or_panic();
    }

    /// [`update_mesh`](Self::update_mesh) with errors as values. On an error
    /// the mesh keeps its geometry.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if the data
    /// doesn't fit together (see [`MeshData::check`]) or has joints or morph
    /// targets; [`BadHandle`](crate::error::ErrorKind::BadHandle) for a
    /// freed mesh (or an evicted resident one) or one from another game;
    /// [`Unsupported`](crate::error::ErrorKind::Unsupported) for a skinned
    /// or morphing mesh, a mesh of several materials (some loaded files),
    /// or a [resident](Self::resident_mesh) mesh, which loads from its file
    /// again after eviction: make a new mesh for those.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let material = ctx.gfx.default_material();
    ///     let mesh = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(1.0), material);
    ///     let mut broken = ponko::render::MeshData::plane(1.0);
    ///     broken.indices.pop();
    ///     assert_eq!(ctx.gfx.try_update_mesh(mesh, &broken).unwrap_err().kind(), ErrorKind::Invalid);
    ///     ctx.gfx.free(mesh);
    ///     let plane = ponko::render::MeshData::plane(1.0);
    ///     assert_eq!(ctx.gfx.try_update_mesh(mesh, &plane).unwrap_err().kind(), ErrorKind::BadHandle);
    /// });
    /// ```
    pub fn try_update_mesh(&mut self, mesh: Mesh, data: &MeshData) -> Result<(), crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        let nothing = no_triangles(data);
        let data = nothing.as_ref().unwrap_or(data);
        data.problem()
            .map_err(|e| Error::new(ErrorKind::Invalid, format!("update_mesh: {e}")))?;
        if !data.joints.is_empty() || !data.morph_targets.is_empty() {
            return Err(Error::new(
                ErrorKind::Invalid,
                "update_mesh: the data has joints or morph targets; make skinned and morphing meshes anew",
            ));
        }
        let Some(slot) = self
            .assets3d
            .mesh_slot(mesh.id)
            .filter(|_| self.assets3d.live_bounds(mesh.id).is_some())
        else {
            return Err(Error::new(
                ErrorKind::BadHandle,
                "update_mesh: that mesh was freed or isn't from this game",
            ));
        };
        let unsupported = |why: &str| {
            Err(Error::new(
                ErrorKind::Unsupported,
                format!("update_mesh: {why}; make a new mesh"),
            ))
        };
        if self.assets3d.skin(mesh.id).is_some() || self.assets3d.morph(mesh.id).is_some() {
            return unsupported("the mesh is skinned or has morph targets");
        }
        let Some(material) = self.assets3d.mesh_materials.get(slot).copied().flatten() else {
            return unsupported("the mesh has several materials");
        };
        if self.is_resident_mesh(mesh.id) {
            return unsupported("a resident mesh loads from its file again after eviction");
        }
        let parts = [(0..data.indices.len() as u32, material)];
        self.assets3d.set_bounds(slot, data);
        self.assets3d.mesh_bytes[slot] = super::mesh_gpu_bytes(data);
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.mesh_made(mesh.id, data, &parts);
        }
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.update_mesh(mesh.slot(), data, &parts);
        }
        self.rebound_instance_batches(mesh);
        Ok(())
    }

    /// Puts a material on the GPU: a color (and texture), how rough and how
    /// metallic, and light it gives off.
    ///
    /// ```
    /// use ponko::{prelude::*, render::MaterialDesc};
    ///
    /// Game::new("Materials", 1, 1).run_headless_with(0, |ctx| {
    ///     let red_paint = MaterialDesc::color(Color::RED).with_roughness(0.9);
    ///     let paint = ctx.gfx.create_material(red_paint);
    ///     assert!(ctx.is_live(paint));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If roughness or metallic is outside 0..=1.
    #[track_caller]
    pub fn create_material(&mut self, desc: MaterialDesc) -> Material {
        self.try_create_material(desc).or_panic()
    }

    /// [`create_material`](Self::create_material) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if roughness or
    /// metallic is outside 0..=1,
    /// [`BadHandle`](crate::error::ErrorKind::BadHandle) if its shader or
    /// texture arrays weren't made by this game, and
    /// [`Limit`](crate::error::ErrorKind::Limit) if the shader's custom
    /// inputs exceed a device binding limit.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_material(ponko::render::MaterialDesc::default().with_roughness(2.0)).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_material(&mut self, desc: MaterialDesc) -> Result<Material, crate::error::Error> {
        self.check_material(&desc)?;
        let id = self.assets3d.material_ids.make("material");
        self.assets3d.materials_live.insert(id);
        self.asset_ledger.made(crate::inventory::AssetClass::Material, id);
        let mut gpu = self.gpu_material(&desc);
        self.prepare_material_shader(&mut gpu);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.create_material(id, &gpu);
        }
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.material_set(id, &desc);
        }
        self.assets3d.material_descs.insert(id, desc);
        Ok(Material { id })
    }

    /// What `material` is made of now, to change a part of it. `None` for a
    /// freed one.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    /// let stone = ctx.load_material("materials/stone.json")?.0;
    /// if let Some(desc) = ctx.gfx.material_desc(stone) {
    ///     let wet = ctx.gfx.create_material(desc.with_roughness(0.1));
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn material_desc(&self, material: Material) -> Option<MaterialDesc> {
        self.assets3d.material_descs.get(&material.id).copied()
    }

    /// Changes a material: every model drawn with it changes too. Handy for
    /// animating a custom shader's values, or a glow.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, lamp: ponko::render::Material) {
    /// let on = ponko::render::MaterialDesc::default().with_emissive(Color::hex(0xFFD080));
    /// ctx.gfx.update_material(lamp, on);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// As [`Graphics::create_material`](crate::gfx::Graphics::create_material), or if the material comes from another
    /// game. Updating a freed material does nothing: it stays freed.
    #[track_caller]
    pub fn update_material(&mut self, material: Material, desc: MaterialDesc) {
        assert!(
            self.assets3d.materials_live.was_made(material.id),
            "ponko: update_material: that material wasn't made by this game; update a material this game created"
        );
        self.try_update_material(material, desc).or_panic();
    }

    /// [`update_material`](Self::update_material) with errors as values:
    /// the material keeps what it had when `desc` is refused.
    ///
    /// # Errors
    ///
    /// As [`try_create_material`](Self::try_create_material), and
    /// [`BadHandle`](crate::error::ErrorKind::BadHandle) if the material
    /// wasn't made by this game.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::render::{MaterialDesc, MaterialLayers};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let m = ctx.gfx.create_material(MaterialDesc::default());
    ///     let coat = MaterialDesc::default().with_layers(MaterialLayers::NONE.with_clearcoat(2.0, 0.1));
    ///     assert_eq!(ctx.gfx.try_update_material(m, coat).unwrap_err().kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_update_material(&mut self, material: Material, desc: MaterialDesc) -> Result<(), crate::error::Error> {
        if !self.assets3d.materials_live.was_made(material.id) {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::BadHandle,
                "update_material: that material wasn't made by this game; update a material this game created",
            ));
        }
        self.check_material(&desc)?;
        if !self.assets3d.materials_live.contains(material.id) {
            return Ok(());
        }
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.material_set(material.id, &desc);
        }
        self.assets3d.material_descs.insert(material.id, desc);
        let mut gpu = self.gpu_material(&desc);
        self.prepare_material_shader(&mut gpu);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.update_material(material.id, &gpu, &self.assets3d.instance_batches);
        }
        Ok(())
    }

    /// A plain white material, made once and shared: every call returns the
    /// same handle.
    ///
    /// ```
    /// use ponko::{prelude::*, render::MeshData};
    ///
    /// Game::new("Balls", 1, 1).run_headless_with(0, |ctx| {
    ///     let white = ctx.gfx.default_material();
    ///     let ball = ctx.gfx.create_mesh(&MeshData::sphere(0.5, 32), white);
    ///     assert_eq!(ctx.gfx.default_material(), white);
    ///     assert!(ctx.is_live(ball));
    /// });
    /// ```
    pub fn default_material(&mut self) -> Material {
        if let Some(m) = self.assets3d.default_material {
            return m;
        }
        let m = self.create_material(MaterialDesc::default());
        self.assets3d.default_material = Some(m);
        m
    }

    /// Makes a material shader from WGSL source; `name` is for error
    /// messages. See [`Graphics::load_shader`](crate::gfx::Graphics::load_shader) for what it can define.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let stripes = ctx.gfx.create_shader("stripes", "
    ///     fn surface(s: Surface) -> Surface {
    ///         var out = s;
    ///         out.albedo *= step(0.5, fract(s.uv.x * 8.0));
    ///         return out;
    ///     }");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If it doesn't compile (the message says where).
    #[track_caller]
    pub fn create_shader(&mut self, name: &str, source: &str) -> Shader {
        self.try_create_shader(name, source).or_panic()
    }

    /// [`create_shader`](Self::create_shader) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Shader`](crate::error::ErrorKind::Shader) if it doesn't
    /// compile, with the compiler's log in the message.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_shader("broken", "fn surface(s: Surface) -> Surface { return 1; }").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Shader);
    /// });
    /// ```
    pub fn try_create_shader(&mut self, name: &str, source: &str) -> Result<Shader, crate::error::Error> {
        let id = self.assets3d.shader_ids.next("shader");
        let compiled = self.compile_shader(name, source, id, false);
        self.record_shader(name, super::ShaderKind::Material, false, compiled)?;
        let id = self.assets3d.shader_ids.make("shader");
        self.keep_shader_name(super::ShaderKind::Material, id, name);
        self.assets3d.shaders_live.insert(id);
        self.asset_ledger.made(crate::inventory::AssetClass::Shader, id);
        Ok(Shader { id })
    }

    /// Replaces the sixteen shared shader vectors for the next 3D frame.
    ///
    /// Shaders with the `// ponko: material inputs` or
    /// `// ponko: material inputs + textures` directive read them as
    /// `custom_globals[0]` through `[15]`. They start at zero. If called
    /// several times before drawing, the last values are used.
    pub fn set_material_globals(&mut self, values: [glam::Vec4; 16]) {
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.set_material_globals(values.map(|value| value.to_array()));
        }
    }

    /// Puts triangles on the GPU as a [`Mesh`] with no material of its own:
    /// [`create_mesh`](Self::create_mesh) with the
    /// [default material](Self::default_material). For meshes whose look
    /// comes from each model, with a [`ModelMaterial`](crate::render::ModelMaterial):
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let ball = ctx.gfx.create_plain_mesh(&ponko::render::MeshData::sphere(0.5, 32));
    /// let gold = ctx.gfx.create_material(ponko::render::MaterialDesc::color(Color::hex(0xFFC83D)).with_metallic(1.0));
    /// ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(ball)));                        // plain white
    /// ctx.world.spawn((ponko::d3::Transform::at(Vec3::X), ponko::render::Model::new(ball), ponko::render::ModelMaterial(gold))); // gold
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the data doesn't fit together (see [`MeshData::check`]).
    #[track_caller]
    pub fn create_plain_mesh(&mut self, data: &MeshData) -> Mesh {
        self.try_create_plain_mesh(data).or_panic()
    }

    /// [`create_plain_mesh`](Self::create_plain_mesh) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) if the data
    /// doesn't fit together.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let cube = ctx.gfx.try_create_plain_mesh(&ponko::render::MeshData::cube(1.0)).unwrap();
    ///     assert!(ctx.gfx.is_live(cube));
    ///     let mut broken = ponko::render::MeshData::cube(1.0);
    ///     broken.indices.pop();
    ///     assert_eq!(ctx.gfx.try_create_plain_mesh(&broken).unwrap_err().kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_plain_mesh(&mut self, data: &MeshData) -> Result<Mesh, crate::error::Error> {
        // Checked first, so bad data doesn't make the default material.
        data.problem().map_err(|e| {
            crate::error::Error::new(crate::error::ErrorKind::Invalid, format!("create_plain_mesh: {e}"))
        })?;
        let material = self.default_material();
        self.try_create_mesh(data, material)
    }

    /// Makes a mesh that bends with `skeleton`: each corner of `data` has
    /// up to four [`joints`](MeshData::joints) (indices into the
    /// skeleton's joints) and how much each moves it. `data` is modelled
    /// with the skeleton at rest. Draw it with a [`Model`](crate::render::Model)
    /// and a [`Skeleton`] (this one, or any made from the same joints, or
    /// with joints of the same names) on the entity.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let skeleton = ponko::anim::Skeleton::new(vec![
    ///         ponko::anim::SkeletonJoint::new("base", None),
    ///         ponko::anim::SkeletonJoint::new("top", 0).with_rest(ponko::d3::Transform::at(vec3(0.0, 1.0, 0.0))),
    ///     ]);
    ///     let mut post = ponko::render::MeshData::cube(0.2);
    ///     // Corners above the middle follow the top joint.
    ///     post.joints = post.positions.iter().map(|p| [if p.y > 0.0 { 1 } else { 0 }, 0, 0, 0]).collect();
    ///     post.weights = vec![[1.0, 0.0, 0.0, 0.0]; post.positions.len()];
    ///     let material = ctx.gfx.default_material();
    ///     let mesh = ctx.gfx.create_skinned_mesh(&post, material, &skeleton);
    ///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(mesh), skeleton));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If the data doesn't fit together (see [`MeshData::check`]), has no
    /// joints, names a joint the skeleton doesn't have, or the material
    /// comes from another game.
    pub fn create_skinned_mesh(&mut self, data: &MeshData, material: Material, skeleton: &Skeleton) -> Mesh {
        if let Err(e) = data.problem() {
            panic!("ponko: create_skinned_mesh: {e}");
        }
        assert!(
            !data.joints.is_empty(),
            "ponko: create_skinned_mesh: the mesh data has no joints (use create_mesh)"
        );
        let n = skeleton.joints().len();
        if let Some(bad) = data.joints.iter().flatten().find(|&&j| usize::from(j) >= n) {
            panic!("ponko: create_skinned_mesh: joint {bad} is past the skeleton's {n} joints");
        }
        assert!(
            self.assets3d.materials_live.was_made(material.id),
            "ponko: create_skinned_mesh: that material wasn't made by this game; create it with create_material in this game"
        );
        let rest = Skeleton::from_shared(skeleton.shared_joints().clone());
        let inverse_binds = (0..n).map(|j| rest.joint_matrix(j).inverse()).collect();
        let mut data = data.clone();
        for w in &mut data.weights {
            *w = super::skin::normalized(*w);
        }
        let skin = MeshSkin::new(
            skeleton.shared_joints().clone(),
            (0..n as u16).collect(),
            inverse_binds,
            &data,
        );
        self.mesh_from_parts(
            &data,
            &[(0..data.indices.len() as u32, material)],
            Some(skin),
            Vec::new(),
        )
    }

    /// Whether models showing `mesh` cast shadows: on for every mesh at
    /// first. Turn it off for small things that crowd the ground, such as
    /// grass and pebbles: their shadows are too small to see but drawing
    /// them into the shadow map costs as much as drawing them.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let material = ctx.gfx.default_material();
    ///     let tuft = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(0.2), material);
    ///     ctx.gfx.set_mesh_shadows(tuft, false);
    ///     assert!(!ctx.gfx.mesh_shadows(tuft));
    /// });
    /// ```
    pub fn set_mesh_shadows(&mut self, mesh: Mesh, casts: bool) {
        let Some(id) = self.assets3d.live_bounds(mesh.id).and(self.assets3d.mesh_slot(mesh.id)) else {
            return;
        };
        let shadowless = &mut self.assets3d.shadowless;
        if shadowless.len() <= id {
            if casts {
                return;
            }
            shadowless.resize(id + 1, false);
        }
        shadowless[id] = !casts;
    }

    /// Whether models showing `mesh` cast shadows (see
    /// [`set_mesh_shadows`](Self::set_mesh_shadows)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let material = ctx.gfx.default_material();
    ///     let house = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(4.0), material);
    ///     assert!(ctx.gfx.mesh_shadows(house));
    /// });
    /// ```
    #[must_use]
    pub fn mesh_shadows(&self, mesh: Mesh) -> bool {
        // A stale handle reads the default, not the setting of the mesh
        // made after it in its slot.
        self.assets3d.mesh_slot(mesh.id).is_none() || self.assets3d.casts_shadows(mesh.id)
    }

    /// Makes TAA, temporal ambient occlusion and screen-space reflections
    /// forget the frames before this one: call it when the camera cuts to
    /// somewhere else (a teleport, a new scene), so the old view does not
    /// blend into the new one. Call this after teleporting objects too:
    /// on this frame no model has motion (the old position is not its past).
    /// Auto exposure ([`Post::auto_exposure`](crate::d3::Post::auto_exposure))
    /// starts over at the exposure the new view needs, instead of adapting
    /// to it.
    ///
    /// The engine resets by itself on a window resize or render scale
    /// change, when temporal antialiasing or another screen effect is
    /// turned on or off, after MSAA changes, shader reloads, presentation
    /// interruptions or surface recreation, and when the camera jumps far
    /// or turns sharply in one frame. A reset asked for on a frame that draws nothing applies
    /// to the next frame that does.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
    ///     ctx.scene3d.post.anti_aliasing = ponko::render::AntiAliasing::Taa;
    ///     ctx.scene3d.camera.position = vec3(500.0, 2.0, 0.0);
    ///     ctx.gfx.reset_temporal_history();
    /// });
    /// ```
    pub fn reset_temporal_history(&mut self) {
        self.frame3d.motion.reset = true;
    }

    /// Gives `entity`'s model no motion on the next drawn frame, as
    /// [`reset_temporal_history`](Self::reset_temporal_history) does for
    /// every model, but leaving the rest of the picture's history alone.
    /// Call it after teleporting one object, or when its animation snaps to
    /// another pose (a cut between clips with no blend), so TAA and
    /// temporal AO don't smear it along a path it never took. The frame
    /// after, its motion is measured from where it was drawn on this one.
    /// For a level-of-detail group, pass the group's entity; for a model
    /// posed through [`SkinOf`](crate::anim::SkinOf), the model's.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
    ///     let hero = ctx.world.spawn((ponko::d3::Transform::default(),));
    ///     ctx.world.get_mut::<ponko::d3::Transform>(hero).unwrap().position = vec3(100.0, 0.0, 0.0);
    ///     ctx.gfx.reset_motion(hero);
    /// });
    /// ```
    pub fn reset_motion(&mut self, entity: ponko_ecs::Entity) {
        let motion = &mut self.frame3d.motion;
        // Kept until a frame draws. Past this many (a crowd, or frames that
        // draw nothing), the whole history is reset instead.
        if motion.forget.len() >= super::motion::MAX_FORGET {
            motion.forget.clear();
            motion.reset = true;
        } else if !motion.reset {
            motion.forget.push(entity.to_bits());
        }
    }

    /// Writes sampled skeleton morph channels to the models of `world`,
    /// including SkinOf attachments. Automatic animators call this each
    /// frame; call it after manual sampling. Unanimated weights retain their
    /// current values.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("morph", 1, 1).run_headless_with(0, |ctx| ctx.gfx.write_animated_morphs(&mut ctx.world));
    /// ```
    pub fn write_animated_morphs(&mut self, world: &mut World) {
        let mut entities = std::mem::take(&mut self.assets3d.morph_entities);
        entities.clear();
        // Only models whose mesh has morph targets: this runs every frame,
        // and a large world has hundreds of thousands of models.
        let morphs = &self.assets3d.morphs;
        if morphs.iter().all(Option::is_none) {
            self.assets3d.morph_bases.clear();
            self.assets3d.morph_entities = entities;
            return;
        }
        // A morph is written only for a model posed by a skeleton (its own,
        // or the one it is a `SkinOf`): only those are visited, not every
        // model of the world.
        let mut push = |(e, m): (ponko_ecs::Entity, &super::Model)| {
            if morphs.get(m.mesh.slot() as usize).is_some_and(Option::is_some) {
                entities.push(e);
            }
        };
        world
            .query::<(ponko_ecs::Entity, &super::Model)>()
            .filter::<ponko_ecs::With<super::SkinOf>>()
            .for_each(&mut push);
        world
            .query::<(ponko_ecs::Entity, &super::Model)>()
            .filter::<(ponko_ecs::With<Skeleton>, ponko_ecs::Without<super::SkinOf>)>()
            .for_each(&mut push);
        for e in entities.iter().copied() {
            let Some(mesh) = world.get::<super::Model>(e).map(|m| m.mesh) else {
                continue;
            };
            let Some(morph) = self.assets3d.morphs.get(mesh.slot() as usize).and_then(|m| m.clone()) else {
                continue;
            };
            let owner = world.get::<super::SkinOf>(e).map_or(e, |s| s.0);
            if world.get::<Skeleton>(owner).is_none_or(|s| s.pose.morphs().is_empty()) {
                continue;
            }
            let mut weights = world
                .get_mut::<super::MorphWeights>(e)
                .map(|w| std::mem::take(&mut *w))
                .unwrap_or_else(|| super::MorphWeights(morph.defaults.clone()));
            let base = self
                .assets3d
                .morph_bases
                .entry(e)
                .or_insert_with(|| (mesh.id, weights.clone(), weights.clone()));
            if base.0 != mesh.id {
                base.0 = mesh.id;
                base.1.clone_from(&weights);
            }
            for i in 0..weights.0.len().max(base.2.0.len()) {
                if weights.get(i) != base.2.get(i) {
                    base.1.set(i, weights.get(i));
                }
            }
            world
                .get::<Skeleton>(owner)
                .unwrap()
                .pose
                .morphs()
                .write_base(&morph.names, &base.1, &mut weights);
            base.2.clone_from(&weights);
            if world.get::<super::MorphWeights>(e).is_some() {
                *world.get_mut::<super::MorphWeights>(e).unwrap() = weights;
            } else {
                world.insert(e, weights);
            }
        }
        self.assets3d.morph_bases.retain(|e, _| world.is_alive(*e));
        self.assets3d.morph_entities = entities;
    }
}

/// # 3D budgets and diagnostics
///
/// Building pipelines ahead of time, and what the meshes of a frame cost.
impl Graphics {
    /// What each mesh cost to draw in the last frame: the models and
    /// triangles the camera drew with it, and the same for the shadow maps,
    /// most triangles first. For finding what makes a frame slow; it
    /// allocates, so call it now and then, not every frame. Empty headless.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// fn heaviest(ctx: &mut Ctx) {
    ///     for c in ctx.gfx.mesh_costs().iter().take(5) {
    ///         let name = c.name.as_deref().unwrap_or("(made in code)");
    ///         println!("{name}: {} models, {} + {} shadow triangles", c.models, c.triangles, c.shadow_triangles);
    ///     }
    /// }
    /// # Game::new("t", 1, 1).system(heaviest).run_headless(1);
    /// ```
    pub fn mesh_costs(&self) -> Vec<super::MeshCost> {
        let mut out = Vec::new();
        self.mesh_costs_into(&mut out);
        out
    }

    /// Replaces `out` with [`mesh_costs`](Self::mesh_costs): largest triangle
    /// total first, the mesh id breaking ties. The old contents are dropped,
    /// and the vector and the records' name strings are reused, so only new
    /// records or longer names allocate. `out` is empty headless or before any
    /// draw.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut costs = Vec::new();
    /// let mut heaviest = move |ctx: &mut Ctx| {
    ///     ctx.gfx.mesh_costs_into(&mut costs);
    ///     for c in costs.iter().take(5) {
    ///         println!("{} triangles", c.triangles + c.shadow_triangles);
    ///     }
    /// };
    /// Game::new("t", 1, 1).system(move |ctx: &mut Ctx| heaviest(ctx)).run_headless(1);
    /// ```
    pub fn mesh_costs_into(&self, out: &mut Vec<super::MeshCost>) {
        let Some(renderer) = self.renderer.as_ref() else {
            out.clear();
            return;
        };
        let mut len = 0;
        renderer.visit_mesh_costs(|slot, models, triangles, shadow_models, shadow_triangles| {
            let mesh = self.assets3d.mesh_in_slot(slot);
            let at = out[..len].iter().position(|c| c.mesh == mesh).unwrap_or_else(|| {
                let at = len;
                // Keep a loaded mesh's name with its handle when cost sorting
                // changes the order relative to renderer runs.
                if let Some(found) = out[at..].iter().position(|c| c.mesh == mesh) {
                    out.swap(at, at + found);
                }
                if at == out.len() {
                    out.push(super::MeshCost {
                        mesh,
                        name: None,
                        models: 0,
                        triangles: 0,
                        shadow_models: 0,
                        shadow_triangles: 0,
                    });
                }
                let cost = &mut out[at];
                cost.mesh = mesh;
                cost.models = 0;
                cost.triangles = 0;
                cost.shadow_models = 0;
                cost.shadow_triangles = 0;
                if let Some((origin, _)) = self.files3d.loaded.iter().find(|(_, m)| **m == mesh) {
                    origin.display_into(cost.name.get_or_insert_with(String::new));
                } else {
                    cost.name = None;
                }
                len += 1;
                at
            });
            let cost = &mut out[at];
            cost.models += models;
            cost.triangles += triangles;
            cost.shadow_models += shadow_models;
            cost.shadow_triangles += shadow_triangles;
        });
        out.truncate(len);
        out.sort_unstable_by_key(|c| (std::cmp::Reverse(c.triangles + c.shadow_triangles), c.mesh.id));
    }

    /// How many 3D models were drawn last frame: those the camera could
    /// see, and those out of its view whose shadow can fall into it. Each
    /// model counts once. A model in a shadow cascade whose map is kept
    /// this frame ([`crate::render::Lighting::shadow_refresh`]) counts too.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// println!("{} models on screen", ctx.gfx.models_drawn());
    /// # }
    /// ```
    #[must_use]
    pub fn models_drawn(&self) -> usize {
        self.frame3d.models
    }

    /// Builds, now, the render pipelines the renderer would otherwise build
    /// the first time a frame draws them: the variants of every material
    /// shader for crossfading [`LodGroup`](crate::render::LodGroup) levels and for
    /// buffer-driven instances, and the passes of screen effects a game may
    /// turn on later ([`AutoExposure`](crate::render::AutoExposure)). Each takes several milliseconds, a visible
    /// hitch if it happens mid-game (the first time a crossfade shows). Call
    /// it at the end of loading; shaders made afterwards then build theirs
    /// when they're made. Startup takes longer, so games that use neither
    /// can skip it. [`RenderStats::pipelines_built`](crate::render::RenderStats)
    /// counts the ones still built while drawing. Does nothing in headless runs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// // ... load meshes, materials and shaders ...
    /// ctx.gfx.warm_render_pipelines();
    /// # }
    /// ```
    pub fn warm_render_pipelines(&mut self) {
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.warm_pipelines();
        }
    }

    /// [`Graphics::warm_render_pipelines`] a piece at a time, for a loading
    /// screen: builds pipelines (on several threads where the platform has
    /// them) for about `budget`, then returns how far it is. Call it once a
    /// frame until [`PipelineWarmup::done`](crate::render::PipelineWarmup::done),
    /// drawing the bar from [`PipelineWarmup::fraction`](crate::render::PipelineWarmup::fraction).
    /// A build in progress finishes, so a call can run past `budget` by one
    /// build. Done at once in headless runs. Material shaders being composed
    /// again for a new shadow filter or light shaft mode (see
    /// [`ShadowFilter`](crate::render::ShadowFilter)) count too: it isn't
    /// done until their new pipelines are drawn with.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let warm = ctx.gfx.warm_render_pipelines_for(std::time::Duration::from_millis(30));
    /// if !warm.done() {
    ///     // draw the loading bar at warm.fraction() and come back next frame
    /// }
    /// # }
    /// ```
    pub fn warm_render_pipelines_for(&mut self, budget: std::time::Duration) -> crate::render::PipelineWarmup {
        match self.renderer.as_mut() {
            Some(renderer) if !self.headless => {
                let (built, total) = renderer.warm_pipelines_until(Some(crate::perf::Instant::now() + budget));
                crate::render::PipelineWarmup { built, total }
            }
            _ => crate::render::PipelineWarmup::default(),
        }
    }

    /// How far the material shaders' rebuild for a new
    /// [`ShadowFilter`](crate::render::ShadowFilter) or light shaft mode
    /// is, while one runs: after the first frame such a change composes
    /// every material shader again and builds the new pipelines off the
    /// frame, the old ones drawing meanwhile (the new look shows once all
    /// are built). `None` when no rebuild is waiting or running, and in
    /// headless runs. A settings screen can show that a change is still
    /// being applied, with [`PipelineWarmup::fraction`](crate::render::PipelineWarmup::fraction)
    /// as its progress. Only reads: it builds nothing.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if let Some(rebuild) = ctx.gfx.shader_rebuild_progress() {
    ///     let _percent = (rebuild.fraction() * 100.0).round();
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn shader_rebuild_progress(&self) -> Option<crate::render::PipelineWarmup> {
        match self.renderer.as_ref() {
            Some(renderer) if !self.headless => renderer
                .shader_rebuild_progress()
                .map(|(built, total)| crate::render::PipelineWarmup { built, total }),
            _ => None,
        }
    }

    /// The render pipelines this run's frames drew beyond each material
    /// shader's plain ones: the ones a frame builds when it first draws
    /// them, whether it did or warming built them earlier.
    /// Save its [`to_text`](crate::render::PipelineManifest::to_text) after
    /// playing (or ship it with the game) and pass it to
    /// [`Graphics::warm_render_pipelines_from`] at the next launch, to warm
    /// only those. Empty in headless runs.
    #[must_use]
    pub fn pipeline_manifest(&self) -> crate::render::PipelineManifest {
        match self.renderer.as_ref() {
            Some(renderer) if !self.headless => crate::render::PipelineManifest::new(renderer.pipeline_variants()),
            _ => crate::render::PipelineManifest::default(),
        }
    }

    /// Like [`Graphics::warm_render_pipelines_for`], but builds only the
    /// pipelines `manifest` lists (from [`Graphics::pipeline_manifest`]),
    /// for the shaders made so far: call it after making them. Shaders
    /// whose code changed since are skipped. From then on new shaders are
    /// built in full, as after [`Graphics::warm_render_pipelines`].
    pub fn warm_render_pipelines_from(
        &mut self,
        manifest: &crate::render::PipelineManifest,
        budget: std::time::Duration,
    ) -> crate::render::PipelineWarmup {
        match self.renderer.as_mut() {
            Some(renderer) if !self.headless => {
                let deadline = Some(crate::perf::Instant::now() + budget);
                let (built, total) = renderer.warm_pipelines_listed(manifest.entries(), deadline);
                crate::render::PipelineWarmup { built, total }
            }
            _ => crate::render::PipelineWarmup::default(),
        }
    }

    /// Opens the driver's pipeline cache kept in folder `dir` (made if
    /// missing), so the material shaders made afterwards build their
    /// pipelines with it; call it before making them, and
    /// [`Graphics::save_pipeline_cache`] once they are built (after
    /// warming, and on quitting). The next launch then compiles only what
    /// is new. The file is named by the GPU and driver, so another GPU or
    /// a driver update starts a fresh one.
    ///
    /// On Vulkan it is the driver's pipeline cache. On Direct3D 12 (with
    /// DXC) it is the engine's cache of compiled shaders, which wgpu would
    /// otherwise compile again on every launch; call it before the first
    /// 3D drawing so the 3D renderer's own pipelines use it too. On Metal,
    /// OpenGL and in browsers it returns
    /// [`PipelineDiskCache::Unsupported`](crate::render::PipelineDiskCache::Unsupported)
    /// and writes nothing (Metal drivers keep a shader cache of their own
    /// between launches).
    pub fn open_pipeline_cache(&mut self, dir: impl AsRef<std::path::Path>) -> crate::render::PipelineDiskCache {
        match self.renderer.as_mut() {
            Some(renderer) if !self.headless => renderer.open_pipeline_cache(dir.as_ref()),
            _ => crate::render::PipelineDiskCache::Unsupported,
        }
    }

    /// Writes the pipeline cache opened by [`Graphics::open_pipeline_cache`]
    /// to its file; returns the bytes written (0 without a cache).
    ///
    /// # Errors
    /// When the folder or file can't be written.
    pub fn save_pipeline_cache(&self) -> Result<usize, crate::error::Error> {
        match self.renderer.as_ref() {
            Some(renderer) if !self.headless => Ok(renderer.save_pipeline_cache()?),
            _ => Ok(0),
        }
    }
}

// What the engine itself calls.
impl Graphics {
    /// The material of image `path` alone (white, with what is see-through
    /// in it cut out, otherwise the default material), made once and kept: what a scene's `"ModelMaterial": {
    /// "texture": path }` draws with, and what the editor puts on a model
    /// an image is dropped on.
    pub(crate) fn texture_material(&mut self, path: &str) -> Result<Material, crate::error::Error> {
        if let Some(material) = self.material_names.textured(path)
            && self.assets3d.materials_live.contains(material.id)
            && !self.stand_ins.textures.contains_key(path)
        {
            return Ok(material);
        }
        let texture = self.try_load_texture(path)?;
        self.material_with(path, texture)
    }

    /// The material named after image `path` that shows `texture`.
    pub(crate) fn material_with(
        &mut self,
        path: &str,
        texture: crate::texture::Texture,
    ) -> Result<Material, crate::error::Error> {
        let material = MaterialDesc::default()
            .with_texture(texture)
            .with_blend(super::Blend::Cutout);
        let material = self.try_create_material(material)?;
        self.material_names.add_texture(path, material);
        Ok(material)
    }

    /// What the GPU makes of `desc`: freed shaders, textures and arrays
    /// are left out, so it looks as it would without them.
    pub(crate) fn gpu_material(&self, desc: &MaterialDesc) -> GpuMaterialDesc {
        let freed = |id: u32| self.textures_live.was_made(id) && !self.textures_live.contains(id);
        let mut gpu = GpuMaterialDesc::of(desc, &|t| !freed(t.id));
        if desc.shader.is_some_and(|s| !self.assets3d.shaders_live.contains(s.id)) {
            gpu.shader = 0;
        }
        let cached = if gpu.uv.is_some() {
            self.assets3d.multi_uv_shaders[usize::from(gpu.layered)]
        } else if gpu.layered {
            self.assets3d.layered_shader
        } else {
            None
        };
        if let Some(slot) = cached {
            gpu.shader = slot;
        }
        #[cfg(feature = "window")]
        if let Some(inputs) = &mut gpu.inputs {
            for texture in &mut inputs.textures {
                if texture.is_some_and(freed) {
                    *texture = None;
                }
            }
            if inputs.array.is_some_and(|id| !self.assets3d.arrays_live.contains(id)) {
                inputs.array = None;
            }
        }
        for (slot, texture) in gpu.textures.iter_mut().enumerate() {
            if texture.is_some_and(freed) {
                *texture = None;
                // Slots 1 to 3 (normal, ORM, emissive) have flags.
                if (1..=3).contains(&slot) {
                    gpu.uniform.maps[slot - 1] = 0;
                }
            }
        }
        for array in &mut gpu.arrays {
            *array = array
                .filter(|&id| self.assets3d.arrays_live.contains(id))
                .map(|id| id & INDEX_MASK);
        }
        gpu
    }

    /// Adds the live 3D handles to `counts` (see [`Ctx::live_counts`]).
    pub(crate) fn count_live_3d(&self, counts: &mut crate::handle::LiveCounts) {
        let a = &self.assets3d;
        counts.render_targets = a
            .render_targets
            .iter()
            .filter(|t| self.textures_live.contains(t.id))
            .count();
        counts.meshes = a.bounds.iter().filter(|&&(_, r)| r >= 0.0).count();
        counts.materials = a.materials_live.len();
        counts.shaders = a.shaders_live.len();
        counts.computes = a.computes_live.len();
        counts.effects = a.effects_live.len();
        counts.gpu_buffers = a.gpu_buffers.iter().filter(|&&len| len > 0).count();
        counts.instance_batches = a
            .instance_batches
            .iter()
            .flatten()
            .filter(|b| b.parent.is_none())
            .count();
        counts.instance_cells = a.instance_cells.live();
        counts.crowds = a.crowds.iter().flatten().count();
        counts.texture_arrays = a.arrays_live.len();
        counts.sky_shaders = a.sky_shaders_live.len();
    }

    /// Frees material `id` (see [`Ctx::free`]): mesh parts made with it
    /// draw with the default material's look from now on.
    pub(crate) fn free_material_id(&mut self, id: u32) {
        if !self.assets3d.materials_live.remove(id) {
            return;
        }
        self.assets3d.material_ids.release(id);
        self.asset_ledger.freed(crate::inventory::AssetClass::Material, id);
        self.assets3d.material_descs.remove(&id);
        self.assets3d.animated_materials.remove(&id);
        self.assets3d.material_factors.remove(&id);
        if self.assets3d.default_material == Some(Material { id }) {
            self.assets3d.default_material = None;
        }
        self.forget_file_material(id);
        self.material_names.remove(id);
        for materials in self.files3d.loaded_materials.values_mut() {
            materials.retain(|(m, _)| m.id != id);
        }
        self.files3d.loaded_materials.retain(|_, m| !m.is_empty());
        // A file whose material was freed makes only that one again when
        // reloaded (`file_materials`).
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_material(id);
        }
    }

    /// Frees material shader `id` (see [`Ctx::free`]): its materials draw
    /// with the built-in shader from now on.
    pub(crate) fn free_shader_id(&mut self, id: u32) {
        if !self.assets3d.shaders_live.remove(id) {
            return;
        }
        self.assets3d.shader_ids.release(id);
        self.forget_shader_name(super::ShaderKind::Material, id);
        self.asset_ledger.freed(crate::inventory::AssetClass::Shader, id);
        self.files3d.loaded_shaders.retain(|_, s| s.id != id);
        if self.files3d.terrain_shader == Some(Shader { id }) {
            self.files3d.terrain_shader = None;
        }
        self.watcher
            .forget(|a| matches!(a, crate::hot_reload::Asset::Shader(s) if *s == id));
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_shader((id & INDEX_MASK) + 1);
        }
    }

    fn check_material(&self, desc: &MaterialDesc) -> Result<(), crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        if !((0.0..=1.0).contains(&desc.roughness) && (0.0..=1.0).contains(&desc.metallic)) {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "material roughness and metallic go from 0 to 1 (got {} and {})",
                    desc.roughness, desc.metallic
                ),
            ));
        }
        if !(desc.texture_transform.is_finite()
            && desc.texture_transform_overrides.is_finite()
            && desc.alpha_cutoff.is_finite()
            && desc.alpha_cutoff >= 0.0)
        {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "a material's texture transform must be finite and its alpha cutoff finite and not negative                      (got {:?} and {})",
                    desc.texture_transform, desc.alpha_cutoff
                ),
            ));
        }
        if desc.custom_inputs.is_some() && desc.shader.is_none() {
            return Err(Error::new(
                ErrorKind::Invalid,
                "custom material inputs require a custom shader",
            ));
        }
        // Freed handles are allowed: they draw as the default.
        if let Some(shader) = desc.shader
            && !self.assets3d.shaders_live.was_made(shader.id)
        {
            return Err(Error::new(
                ErrorKind::BadHandle,
                "that shader wasn't made by this game; create or load it in this game",
            ));
        }
        for array in desc
            .custom_arrays
            .into_iter()
            .flatten()
            .chain(desc.custom_inputs.and_then(|i| i.array))
        {
            if !self.assets3d.knows_array(array) {
                return Err(Error::new(
                    ErrorKind::BadHandle,
                    "that texture array wasn't made by this game; create or load it in this game",
                ));
            }
        }
        if let Some(renderer) = self.renderer.as_ref()
            && !self.headless
        {
            renderer.check_material_inputs(desc)?;
        }
        Self::check_layers(desc)
    }

    /// Checks a material's layers: values in range, the built-in shader,
    /// at most two layer images.
    fn check_layers(desc: &MaterialDesc) -> Result<(), crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        let layers = &desc.layers;
        if let Some(problem) = layers.problem() {
            return Err(Error::new(ErrorKind::Invalid, format!("material layers: {problem}")));
        }
        if !layers.is_on() {
            return Ok(());
        }
        if desc.shader.is_some() {
            return Err(Error::new(
                ErrorKind::Invalid,
                "material layers are drawn by the built-in shader; take the layers off, or leave `shader` None",
            ));
        }
        let (_, images) = super::LayerSlots::of(layers, |_| true);
        if images > 2 {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "a material reads at most two layer images, and these layer maps need {images} \
                     (a sheen or specular color image used for another map counts twice); pack them into fewer"
                ),
            ));
        }
        Ok(())
    }

    /// Makes a specialized built-in shader when a material first needs it.
    fn prepare_material_shader(&mut self, gpu: &mut GpuMaterialDesc) {
        let (cached, name, source) = match (gpu.layered, gpu.uv.is_some()) {
            (false, false) => return,
            (true, false) => (
                &mut self.assets3d.layered_shader,
                "built-in shader with material layers",
                super::LAYERED_SHADER,
            ),
            (false, true) => (
                &mut self.assets3d.multi_uv_shaders[0],
                "built-in shader with per-map UVs",
                MULTI_UV_SHADER,
            ),
            (true, true) => (
                &mut self.assets3d.multi_uv_shaders[1],
                "layered built-in shader with per-map UVs",
                LAYERED_MULTI_UV_SHADER,
            ),
        };
        if let Some(slot) = *cached {
            gpu.shader = slot;
            return;
        }
        // A handle of its own, which no game holds: never freed or reloaded.
        let id = self.assets3d.shader_ids.make("shader");
        let slot = (id & INDEX_MASK) + 1;
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
            && let Err(e) = renderer.create_shader(slot, name, source)
        {
            super::gltf_ext::warn(&format!("{name} couldn't be compiled: {e}"));
            gpu.uv = None;
            return;
        }
        *cached = Some(slot);
        gpu.shader = slot;
    }

    /// Recompiles a shader whose file changed (hot reload). On an error the
    /// last good version stays in use.
    pub(crate) fn reload_shader(&mut self, id: u32, name: &str, source: &str) -> Result<(), String> {
        if !self.assets3d.shaders_live.contains(id) {
            return Ok(());
        }
        let compiled = self.compile_shader(name, source, id, true);
        Ok(self.record_shader(name, super::ShaderKind::Material, true, compiled)?)
    }

    /// Checks material shader `source` and builds its pipelines, as shader
    /// `replace` or as the next one.
    fn compile_shader(
        &mut self,
        name: &str,
        source: &str,
        id: u32,
        replace: bool,
    ) -> Result<(), Box<super::ShaderDiagnostic>> {
        #[cfg(feature = "window")]
        crate::render::diagnose(
            name,
            super::ShaderKind::Material,
            crate::render::FULL_MATERIAL_VARIANT,
            &crate::render::compose_shader(source),
        )?;
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            let slot = (id & INDEX_MASK) + 1;
            if replace {
                renderer.replace_shader(slot, name, source)?;
            } else {
                renderer.create_shader(slot, name, source)?;
            }
        }
        let _ = (name, source, id, replace);
        Ok(())
    }

    /// Loads (or returns the cached) mesh `path`, and says where it was
    /// found: the key of its skeleton, clips and materials.
    pub(crate) fn load_mesh_from(&mut self, path: &str) -> Result<(Mesh, assets::Origin), crate::error::Error> {
        let found = match self
            .asset_sources
            .lookup(path, |origin| self.files3d.loaded.get(origin).copied())?
        {
            assets::Lookup::Cached(origin, mesh) => return Ok((mesh, origin)),
            assets::Lookup::Found(found) => found,
        };
        let file = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let (loaded, image_keys) = self.decode_gltf(path, &bytes, false)?;
        Ok((self.mesh_from_loaded(path, file.clone(), loaded, image_keys), file))
    }

    /// Decodes the glTF file `path` from `bytes` on the game thread, without
    /// the pixels of images another model already shares, and works out
    /// each image's key (see [`image_keys`](Self::image_keys)). `refresh`:
    /// the file is read again as it changed, and so are images that did
    /// (see [`shared_image`](Self::shared_image)).
    pub(crate) fn decode_gltf(
        &self,
        path: &str,
        bytes: &[u8],
        refresh: bool,
    ) -> Result<(gltf::Loaded, Vec<Option<SharedImage>>), crate::error::Error> {
        let sources = &self.asset_sources;
        // Each image file's key: where it is found, so the same name in two
        // sources is two images. Worked out once per file.
        let keys = std::cell::RefCell::new(std::collections::HashMap::<String, Option<SharedImage>>::new());
        let key_of = |source: &str| {
            keys.borrow_mut()
                .entry(source.to_string())
                .or_insert_with(|| SharedImage::of(sources, source))
                .clone()
        };
        let gpu = self.model_formats();
        let settings = self.model_settings(path)?;
        // The model's pictures follow the image limits of the source it came from.
        let in_source = |f: &mut dyn FnMut() -> Result<gltf::Loaded, String>| match sources.locate(path) {
            Some(origin) => sources.image_limits().scope(&origin, f),
            None => f(),
        };
        let loaded = in_source(&mut || {
            gltf::load_for(
                path,
                bytes,
                &mut |name| sources.read(name),
                &|source| key_of(source).is_some_and(|key| self.shared_image(&key, refresh).is_some()),
                gpu,
                &settings,
            )
        })
        .map_err(|e| crate::error::Error::decode(path, e))?;
        let image_keys = loaded
            .image_sources
            .iter()
            .map(|source| source.as_deref().and_then(key_of))
            .collect();
        Ok((loaded, image_keys))
    }

    /// Reads glTF file `path` node by node (`gltf::load_nodes`) and makes a
    /// mesh of each node that has triangles, in the node's own space, with
    /// the file's materials (shared with [`load_mesh`](Self::load_mesh)).
    /// Each call makes new meshes; the caller frees them, unless `reuse`
    /// holds meshes made for the same file before (another spawn's), all
    /// live and one for each node that has triangles: then those are
    /// returned again, and the file's images aren't decoded; if `read` (what
    /// an earlier call returned for the file) holds the file as it still is,
    /// the file isn't parsed either. `refresh` (the file changed) never
    /// reuses, reads its images again and updates its materials in place.
    /// Returns the nodes as read, to keep for the next call, and where the
    /// file is on disk, when it is a file.
    pub(crate) fn load_node_meshes(
        &mut self,
        path: &str,
        refresh: bool,
        reuse: Option<&[Option<Mesh>]>,
        read: Option<&std::sync::Arc<gltf::ReadNodes>>,
    ) -> Result<NodeMeshes, crate::error::Error> {
        let found = self.asset_sources.find(path)?;
        let file = found.origin.clone();
        let on_disk = match &file {
            assets::Origin::File(at) => Some(at.clone()),
            assets::Origin::Source { .. } => None,
        };
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let settings = self.model_settings(path)?;
        let reuse = reuse.filter(|meshes| !refresh && meshes.iter().flatten().all(|&m| self.is_live(m)));
        let sources = &self.asset_sources;
        // Every mesh is there and the file is as it was read: nothing to parse.
        let fits = |meshes: &[Option<Mesh>], nodes: &[gltf::LoadedNode]| {
            meshes.len() == nodes.len() && meshes.iter().zip(nodes).all(|(m, n)| m.is_some() == n.mesh.is_some())
        };
        if let (Some(meshes), Some(read)) = (reuse, read)
            && fits(meshes, &read.nodes)
            && read.unchanged(&bytes, &mut |name| sources.read(name), &settings)
        {
            return Ok((std::sync::Arc::clone(read), meshes.to_vec(), on_disk));
        }
        let gpu = self.model_formats();
        self.files3d.gltf_scene_parses += 1;
        let loaded = sources
            .image_limits()
            .scope(&file, || {
                gltf::load_nodes(
                    path,
                    &bytes,
                    &mut |name| sources.read(name),
                    &|source| {
                        reuse.is_some()
                            || SharedImage::of(sources, source)
                                .is_some_and(|key| self.shared_image(&key, refresh).is_some())
                    },
                    gpu,
                    &settings,
                )
            })
            .map_err(|e| crate::error::Error::decode(path, e))?;
        if let Some(meshes) = reuse
            && fits(meshes, &loaded.nodes)
        {
            let read = gltf::ReadNodes::keep(loaded, &bytes, settings);
            return Ok((std::sync::Arc::new(read), meshes.to_vec(), on_disk));
        }
        if reuse.is_some() {
            // The file no longer matches the meshes (changed on disk, with
            // hot reload off): read it whole.
            return self.load_node_meshes(path, refresh, None, None);
        }
        let image_keys = loaded
            .image_sources
            .iter()
            .map(|source| source.as_deref().and_then(|s| SharedImage::of(sources, s)))
            .collect();
        let images = (&loaded.images[..], &loaded.blocks[..]);
        let materials = self.file_materials(path, &file, &loaded.materials, images, image_keys, refresh);
        // Nodes of one glTF mesh share one uploaded mesh.
        let mut meshes: Vec<Option<Mesh>> = Vec::with_capacity(loaded.nodes.len());
        for (i, node) in loaded.nodes.iter().enumerate() {
            let mesh = match node.same_mesh_as {
                Some(first) => meshes[first],
                None => node.mesh.as_ref().map(|m| {
                    let parts: Vec<(Range<u32>, Material)> = m
                        .parts
                        .iter()
                        .map(|(range, i)| (range.clone(), materials[*i]))
                        .collect();
                    let skin = loaded.motion.skin(i).map(|s| {
                        let joints = std::sync::Arc::clone(&s.joints);
                        MeshSkin::new(joints, s.slots.clone(), s.inverse_binds.clone(), &m.data)
                    });
                    let mesh = self.mesh_from_parts(&m.data, &parts, skin, m.morph_defaults.clone());
                    self.asset_ledger.own(crate::inventory::AssetClass::Mesh, mesh.id, path);
                    mesh
                }),
            };
            meshes.push(mesh);
        }
        let read = gltf::ReadNodes::keep(loaded, &bytes, settings);
        Ok((std::sync::Arc::new(read), meshes, on_disk))
    }

    /// The block formats a model's KTX2 images stay in (see
    /// [`gltf::GpuFormats`]): the GPU's.
    pub(crate) fn model_formats(&self) -> gltf::GpuFormats {
        #[cfg(feature = "compressed-textures")]
        return self.compressed_formats();
        #[cfg(not(feature = "compressed-textures"))]
        gltf::GpuFormats {}
    }

    /// A texture of a model's image: its blocks uploaded as they are, else
    /// its RGBA8.
    /// Both drop the largest mip levels the texture mip limit asks for.
    fn model_texture(&mut self, image: &gltf::Image, blocks: Option<&gltf::Blocks>) -> crate::texture::Texture {
        #[cfg(feature = "compressed-textures")]
        if let Some(blocks) = blocks {
            let texture = match self.compressed_levels_to_drop(blocks) {
                0 => self.make_compressed_texture(blocks),
                drop => self.make_compressed_texture(&blocks.starting_at_level(drop)),
            };
            self.textures_live.insert(texture.id);
            return texture;
        }
        #[cfg(not(feature = "compressed-textures"))]
        if let Some(never) = blocks {
            match *never {}
        }
        match crate::mip_limit::levels_to_drop(image.0, image.1, self.texture_mip_limit) {
            0 => self.create_texture(image.0, image.1, &image.2),
            drop => {
                let (w, h, rgba) = crate::mip_limit::reduce(image.0, image.1, &image.2, drop);
                self.create_texture(w, h, &rgba)
            }
        }
    }

    /// How many of its largest stored levels a block-compressed texture
    /// drops under the texture mip limit: no more than it has below them,
    /// and only down to a level of whole blocks.
    #[cfg(feature = "compressed-textures")]
    pub(crate) fn compressed_levels_to_drop(&self, image: &crate::compressed::CompressedImage) -> usize {
        let wanted = crate::mip_limit::levels_to_drop(image.width, image.height, self.texture_mip_limit) as usize;
        (1..=wanted.min(image.levels.len().saturating_sub(1)))
            .rev()
            .find(|&level| {
                let (w, h) = image.level_size(level);
                crate::compressed::block_aligned(w, h)
            })
            .unwrap_or(0)
    }

    /// Frees the materials and textures glTF file `path` made, as
    /// [`unload_mesh`](Self::unload_mesh) does, unless
    /// [`load_mesh`](Self::load_mesh) holds a mesh of the same file (which
    /// draws with them): the last scene spawned from the file is gone.
    /// The custom shader material `m` of glTF file `path` names in its
    /// extras, loaded; `None` (with a warning) if it doesn't load.
    pub(super) fn extras_shader(&mut self, path: &str, m: &gltf::LoadedMaterial) -> Option<Shader> {
        let name = m.shader.as_deref()?;
        match self.try_load_shader(name) {
            Ok(shader) => Some(shader),
            Err(e) => {
                super::gltf_ext::warn(&format!(
                    "{path}: material \"{}\": its shader didn't load, it is drawn with the built-in one: {e}",
                    m.name
                ));
                None
            }
        }
    }

    pub(crate) fn release_file_materials(&mut self, path: &str) {
        let held = self
            .asset_sources
            .locate(path)
            .is_some_and(|file| self.files3d.loaded.contains_key(&file));
        if !held {
            self.unload_mesh(path);
        }
    }

    /// The texture models share for image `key`, if it was made and still
    /// shows the image. While a model is read again (`refresh`), one whose
    /// file changed since doesn't, until a model read again made it anew;
    /// outside hot reload ([`Files3D::image_changes`]) none does.
    pub(super) fn shared_image(&self, key: &SharedImage, refresh: bool) -> Option<crate::texture::Texture> {
        let texture = self.files3d.shared_images.get(key).copied()?;
        let current = !refresh
            || self
                .files3d
                .image_changes
                .as_ref()
                .is_some_and(|c| c.remade.contains(key) || !key.files().any(|f| c.files.contains(f)));
        current.then_some(texture)
    }

    /// The shared-image key of each image of a decoded glTF file (a file
    /// decoded on a worker, which can't look at the asset sources).
    pub(crate) fn image_keys(&self, loaded: &gltf::Loaded) -> Vec<Option<SharedImage>> {
        loaded
            .image_sources
            .iter()
            .map(|source| {
                source
                    .as_deref()
                    .and_then(|source| SharedImage::of(&self.asset_sources, source))
            })
            .collect()
    }

    /// Makes the mesh, materials and textures of a decoded glTF file
    /// `path` found at `file`, and caches it (the game-thread half of
    /// `load_mesh_from`; streaming decodes on a worker first). `image_keys`
    /// has the shared-image key of each of the file's images.
    pub(crate) fn mesh_from_loaded(
        &mut self,
        path: &str,
        file: assets::Origin,
        loaded: gltf::Loaded,
        image_keys: Vec<Option<SharedImage>>,
    ) -> Mesh {
        let images = (&loaded.images[..], &loaded.blocks[..]);
        let materials = self.file_materials(path, &file, &loaded.materials, images, image_keys, false);
        let parts: Vec<(Range<u32>, Material)> = loaded
            .parts
            .iter()
            .map(|(range, m)| (range.clone(), materials[*m]))
            .collect();
        let clips = self.file_clips(
            &materials,
            &loaded.material_factors,
            loaded.clips,
            loaded.clip_materials,
        );
        self.files3d.loaded_clips.insert(file.clone(), clips);
        self.files3d
            .loaded_placed
            .insert(file.clone(), (loaded.lights, loaded.cameras));
        let skin = loaded.skin.map(|skin| {
            let skeleton = Skeleton::from_shared(skin.joints);
            let mesh_skin = MeshSkin::new(
                skeleton.shared_joints().clone(),
                skin.slots,
                skin.inverse_binds,
                &loaded.data,
            );
            self.files3d.loaded_skeletons.insert(file.clone(), skeleton);
            mesh_skin
        });
        let mesh = self.mesh_from_parts(&loaded.data, &parts, skin, loaded.morph_defaults);
        self.watch_model(path, &file, Asset::Model, &loaded.files, &loaded.image_sources);
        self.files3d.loaded.insert(file, mesh);
        self.asset_ledger.own(crate::inventory::AssetClass::Mesh, mesh.id, path);
        self.mesh_names.set(mesh.id, path, mesh);
        let named = materials
            .iter()
            .zip(&loaded.materials)
            .map(|(m, l)| (*m, l.name.clone()));
        self.material_names.add(path, named);
        mesh
    }

    /// The clips of a decoded glTF file whose materials are `materials`:
    /// those that animate the file's materials (`KHR_animation_pointer`)
    /// name them now.
    pub(super) fn file_clips(
        &mut self,
        materials: &[Material],
        factors: &[(usize, super::animated_material::MaterialFactors)],
        clips: Vec<AnimationClip>,
        clip_materials: Vec<Vec<(usize, super::MaterialProperty, super::AnimationTrack)>>,
    ) -> Vec<AnimationClip> {
        for (m, factors) in factors {
            if let Some(material) = materials.get(*m) {
                self.assets3d.material_factors.insert(material.id, *factors);
            }
        }
        clips
            .into_iter()
            .zip(clip_materials.into_iter().chain(std::iter::repeat_with(Vec::new)))
            .map(|(clip, animated)| {
                if animated.is_empty() {
                    return clip;
                }
                let mut tracks = clip.property_tracks().to_vec();
                tracks.extend(animated.into_iter().filter_map(|(m, property, track)| {
                    let material = *materials.get(m)?;
                    Some(super::PropertyAnimation::new(
                        super::AnimatedProperty::Material(material, property),
                        track,
                    ))
                }));
                // The loader keyed each value once, so this doesn't fail.
                clip.clone().try_with_property_tracks(tracks).unwrap_or(clip)
            })
            .collect()
    }

    /// The materials of glTF file `file` (loaded as `path`): the ones made
    /// when it was first loaded, which survive freeing its mesh and keep
    /// edits made with `update_material`. Only those the game freed since
    /// are made again, from the file's textures that are still live, so a
    /// file loaded, partly freed and loaded again never leaves unreachable
    /// materials or textures behind.
    ///
    /// `refresh` (a file that changed on disk) makes its textures again from
    /// `images` (those of files that didn't change stay, see
    /// [`shared_image`](Self::shared_image)) and updates its live materials
    /// in place, by their names in the file, so what shows them shows the
    /// new file; textures no other file uses are freed. An image
    /// with blocks (a KTX2 image the GPU samples) uploads as it is.
    pub(super) fn file_materials(
        &mut self,
        path: &str,
        file: &assets::Origin,
        loaded_materials: &[gltf::LoadedMaterial],
        (images, blocks): (&[gltf::Image], &[Option<gltf::Blocks>]),
        image_keys: Vec<Option<SharedImage>>,
        refresh: bool,
    ) -> Vec<Material> {
        let live = |gfx: &Self, m: &Material| gfx.assets3d.materials_live.contains(m.id);
        let kept = self.files3d.file_materials.get(file).cloned().unwrap_or_default();
        if !refresh && kept.len() == loaded_materials.len() && kept.iter().all(|m| live(self, m)) {
            return kept;
        }
        // Which old material each of the file's is, by place.
        let same: Vec<Option<Material>> = if refresh {
            let names: Vec<String> = kept.iter().map(|m| self.files3d.file_material_name(*m)).collect();
            let new: Vec<&str> = loaded_materials.iter().map(|m| m.name.as_str()).collect();
            super::model_reload::pair_names(&names, &new)
                .into_iter()
                .map(|old| old.map(|i| kept[i]))
                .collect()
        } else {
            (0..loaded_materials.len()).map(|i| kept.get(i).copied()).collect()
        };
        let old_textures = self.files3d.file_textures.get(file).cloned().unwrap_or_default();
        let textures: Vec<crate::texture::Texture> = images
            .iter()
            .zip(image_keys)
            .enumerate()
            .map(|(i, (image, key))| {
                let blocks = blocks.get(i).and_then(Option::as_ref);
                if let Some(&t) = old_textures
                    .get(i)
                    .filter(|t| !refresh && self.textures_live.contains(t.id))
                {
                    return t;
                }
                match key {
                    Some(key) => match self.shared_image(&key, refresh) {
                        Some(t) => t,
                        None => {
                            let t = self.model_texture(image, blocks);
                            if let Some(changes) = &mut self.files3d.image_changes {
                                changes.remade.insert(key.clone());
                            }
                            self.files3d.shared_images.insert(key, t);
                            t
                        }
                    },
                    None => self.model_texture(image, blocks),
                }
            })
            .collect();
        for t in &textures {
            self.asset_ledger.own(crate::inventory::AssetClass::Texture, t.id, path);
        }
        self.files3d.file_textures.insert(file.clone(), textures.clone());
        if refresh {
            for t in old_textures {
                let used = textures.contains(&t) || self.files3d.file_textures.values().any(|ts| ts.contains(&t));
                if !used && self.textures_live.contains(t.id) {
                    self.free(t);
                }
            }
        }
        let materials: Vec<Material> = loaded_materials
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let old = same[i].filter(|old| live(self, old));
                if let Some(old) = old
                    && !refresh
                {
                    return old;
                }
                let texture = |i: Option<usize>| i.map(|i| textures[i]);
                // What the game set that a file can't say (its own shader and
                // its inputs, where the file names none) stays.
                let before = old
                    .and_then(|old| self.assets3d.material_descs.get(&old.id).copied())
                    .unwrap_or_default();
                let desc = MaterialDesc {
                    color: m.color,
                    texture: texture(m.image),
                    roughness: m.roughness.clamp(0.0, 1.0),
                    metallic: m.metallic.clamp(0.0, 1.0),
                    emissive: m.emissive,
                    normal_map: texture(m.normal_map),
                    normal_strength: m.normal_strength,
                    orm_map: texture(m.orm_map),
                    emissive_map: texture(m.emissive_map),
                    blend: m.blend,
                    double_sided: m.double_sided,
                    custom: m.custom.unwrap_or(before.custom),
                    shader: if m.custom.is_some() || m.shader.is_some() {
                        self.extras_shader(path, m)
                    } else {
                        before.shader
                    },
                    unlit: m.unlit,
                    layers: m.layers.with_maps(m.layer_maps.map(texture)),
                    texture_transform: m.texture_transform,
                    texture_transform_overrides: m.texture_transform_overrides,
                    orm_maps: m.orm_maps,
                    alpha_cutoff: m.alpha_cutoff.max(0.0),
                    ..before
                };
                if let Some(old) = old {
                    self.update_material(old, desc);
                    self.files3d.rename_file_material(old, &m.name, desc);
                    return old;
                }
                let material = self.create_material(desc);
                self.asset_ledger
                    .own(crate::inventory::AssetClass::Material, material.id, path);
                if !m.name.is_empty() {
                    self.files3d
                        .loaded_materials
                        .entry(m.name.clone())
                        .or_default()
                        .push((material, desc));
                }
                material
            })
            .collect();
        self.files3d.file_materials.insert(file.clone(), materials.clone());
        materials
    }

    /// A mesh whose index ranges each have their own material.
    /// With `skin`, it bends with a skeleton. Its morph targets, if any,
    /// show `morph_defaults` on models without [`MorphWeights`](crate::anim::MorphWeights).
    pub(super) fn mesh_from_parts(
        &mut self,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skin: Option<MeshSkin>,
        morph_defaults: Vec<f32>,
    ) -> Mesh {
        // A freed mesh's id first, so streaming meshes in and out doesn't
        // grow the tables (and the per-frame sort, which spans every id).
        // A resident mesh coming back after eviction takes its old id, so
        // handles the game kept stay good.
        // A freed slot comes back under a new id (its generation counted
        // up), so handles to the freed mesh stay dead.
        let id = match self.assets3d.reuse_mesh_id.take() {
            Some(id) => {
                self.assets3d.mesh_ids.remake(id);
                id
            }
            None => self.assets3d.mesh_ids.make(self.assets3d.bounds.len(), "mesh"),
        };
        let slot = id & super::SLOT_MASK;
        self.assets3d.gpu_mesh_bounds.remove(&slot);
        self.assets3d.set_bounds(slot as usize, data);
        self.asset_ledger.made(crate::inventory::AssetClass::Mesh, id);
        let mesh = Mesh { id };
        let posed = self.fill_mesh(mesh, data, parts, skin, morph_defaults);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.create_mesh(mesh.slot(), data, parts, posed);
        }
        mesh
    }

    /// Puts other geometry in live `mesh`, whatever it was: other parts and
    /// materials, a skin, morph targets. Everything that shows the mesh
    /// follows, as after [`update_mesh`](Self::update_mesh).
    pub(super) fn replace_mesh(
        &mut self,
        mesh: Mesh,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skin: Option<MeshSkin>,
        morph_defaults: Vec<f32>,
    ) {
        let Some(slot) = self.assets3d.live_bounds(mesh.id).and(self.assets3d.mesh_slot(mesh.id)) else {
            return;
        };
        self.assets3d.set_bounds(slot, data);
        let posed = self.fill_mesh(mesh, data, parts, skin, morph_defaults);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            if posed {
                renderer.create_mesh(mesh.slot(), data, parts, true);
            } else {
                renderer.update_mesh(mesh.slot(), data, parts);
            }
        }
        self.rebound_instance_batches(mesh);
    }

    /// Records what `mesh`'s slot holds, all but its bounds. Whether it is
    /// posed (skinned, or with morph targets).
    fn fill_mesh(
        &mut self,
        mesh: Mesh,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
        skin: Option<MeshSkin>,
        morph_defaults: Vec<f32>,
    ) -> bool {
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.mesh_made(mesh.id, data, parts);
        }
        let slot = mesh.slot() as usize;
        if self.assets3d.mesh_bytes.len() <= slot {
            self.assets3d.mesh_bytes.resize(slot + 1, 0);
        }
        self.assets3d.mesh_bytes[slot] = super::mesh_gpu_bytes(data);
        if self.assets3d.mesh_materials.len() <= slot {
            self.assets3d.mesh_materials.resize(slot + 1, None);
        }
        self.assets3d.mesh_materials[slot] = match parts {
            [(range, material)] if range.start == 0 && range.end as usize == data.indices.len() => Some(*material),
            _ => None,
        };
        let names = parts.iter().map(|(_, m)| self.files3d.file_material_name(*m)).collect();
        self.assets3d.name_parts(slot, names);
        let posed = skin.is_some() || !data.morph_targets.is_empty();
        if let Some(skin) = skin {
            if self.assets3d.skins.len() <= slot {
                self.assets3d.skins.resize(slot + 1, None);
            }
            self.assets3d.skins[slot] = Some(std::sync::Arc::new(skin));
        } else if let Some(old) = self.assets3d.skins.get_mut(slot) {
            *old = None;
        }
        if let Some(morph) = MeshMorph::new(data, morph_defaults) {
            if self.assets3d.morphs.len() <= slot {
                self.assets3d.morphs.resize_with(slot + 1, || None);
            }
            self.assets3d.morphs[slot] = Some(std::sync::Arc::new(morph));
        } else if let Some(old) = self.assets3d.morphs.get_mut(slot) {
            *old = None;
        }
        posed
    }

    /// Frees mesh `id`: the engine side of [`Graphics::free`] with a mesh.
    pub(crate) fn free_mesh_id(&mut self, id: u32) {
        let mesh = Mesh { id };
        // A stale handle (its slot given to a newer mesh) frees nothing.
        let Some(slot) = self.assets3d.mesh_slot(id) else {
            return;
        };
        let radius = self.assets3d.bounds[slot].1;
        // Already freed: maybe an evicted resident mesh's kept id, which
        // freeing its handle releases.
        if radius < 0.0 {
            self.release_resident_mesh_id(mesh.id, false);
            return;
        }
        self.release_resident_mesh_id(mesh.id, true);
        self.asset_ledger.freed(crate::inventory::AssetClass::Mesh, mesh.id);
        if let Some(sources) = self.files3d.bake_sources.as_mut() {
            sources.mesh_freed(mesh.id);
        }
        self.assets3d.bounds[slot] = (Vec3::ZERO, -1.0);
        if let Some(bytes) = self.assets3d.mesh_bytes.get_mut(slot) {
            *bytes = 0;
        }
        if let Some(material) = self.assets3d.mesh_materials.get_mut(slot) {
            *material = None;
        }
        if let Some(parts) = self.assets3d.mesh_parts.get_mut(slot) {
            *parts = None;
        }
        self.assets3d.gpu_mesh_bounds.remove(&mesh.slot());
        self.assets3d.mesh_ids.release(mesh.id);
        if let Some(shadowless) = self.assets3d.shadowless.get_mut(slot) {
            *shadowless = false;
        }
        if let Some(skin) = self.assets3d.skins.get_mut(slot) {
            *skin = None;
        }
        if let Some(morph) = self.assets3d.morphs.get_mut(slot) {
            *morph = None;
        }
        let freed: Vec<_> = self
            .files3d
            .loaded
            .iter()
            .filter(|(_, m)| **m == mesh)
            .map(|(f, _)| f.clone())
            .collect();
        for file in freed {
            self.files3d.loaded_skeletons.remove(&file);
            self.files3d.loaded_clips.remove(&file);
            self.files3d.loaded_placed.remove(&file);
            self.files3d.lost_clips.remove(&file);
        }
        if let Some(path) = self.mesh_names.name(mesh.id) {
            self.watcher.forget_named(&path, Asset::Model);
        }
        self.files3d.loaded.retain(|_, m| *m != mesh);
        self.mesh_names.remove(mesh.id);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_mesh(mesh.slot());
        }
    }
}

/// Puts the corners and normals of a skinned model where `skeleton`'s pose
/// has them, in the entity's own space.
fn pose(data: &mut MeshData, skin: &gltf::LoadedSkin, skeleton: &Skeleton) {
    let there = skeleton.joints().len();
    let slot = |(joint, bind): (&u16, &glam::Mat4)| match usize::from(*joint) {
        joint if joint < there => skeleton.joint_matrix(joint) * *bind,
        _ => glam::Mat4::IDENTITY, // no such joint: as modelled
    };
    let slots: Vec<glam::Mat4> = skin.slots.iter().zip(&skin.inverse_binds).map(slot).collect();
    for (i, (joints, weights)) in data.joints.iter().zip(&data.weights).enumerate() {
        let by = super::skin::blend(&slots, *joints, super::skin::normalized(*weights));
        if let Some(at) = data.positions.get_mut(i) {
            *at = by.transform_point3(*at);
        }
        if let Some(normal) = data.normals.get_mut(i) {
            *normal = by.transform_vector3(*normal).normalize_or(*normal);
        }
    }
    data.joints.clear();
    data.weights.clear();
}

impl Ctx {
    /// The cameras that reflection probes look around with this frame.
    fn capture_cameras(&mut self) -> Vec<super::TargetCamera> {
        let mut capture_cameras = Vec::new();
        self.gfx.frame3d.probe_bakes.clear();
        self.gfx.frame3d.probe_uploads.clear();
        self.gfx.frame3d.probe_refresh.clear();
        self.gfx.assets3d.probes.take_requests();
        self.gfx
            .frame3d
            .probe_uploads
            .extend(self.gfx.assets3d.probes.in_flight_uploads.iter().cloned());
        let face_camera = |base: super::Camera3D, center: Vec3, face: usize| {
            let (direction, up) = match face {
                0 => (Vec3::X, Vec3::Y),
                1 => (-Vec3::X, Vec3::Y),
                2 => (Vec3::Y, -Vec3::Z),
                3 => (-Vec3::Y, Vec3::Z),
                4 => (Vec3::Z, Vec3::Y),
                _ => (-Vec3::Z, Vec3::Y),
            };
            let mut camera = base;
            camera.position = center;
            camera.rotation = glam::Quat::from_mat3(&glam::Mat3::from_cols(direction.cross(up), up, -direction));
            camera.fov_y = std::f32::consts::FRAC_PI_2;
            camera.near = 0.05;
            camera
        };
        for &(slot, center) in &self.gfx.assets3d.probes.in_flight {
            let faces = self.gfx.assets3d.probes.captures[slot as usize - 1];
            self.gfx.frame3d.probe_bakes.push((slot, faces.map(|t| t.id)));
            for (face, target) in faces.into_iter().enumerate() {
                // Probes keep the scene, not what passes through it.
                capture_cameras.push(
                    super::TargetCamera::new(
                        face_camera(self.scene3d.camera, center, face),
                        super::RenderTarget::from_texture(target),
                    )
                    .with_particles(false),
                );
            }
        }
        // Automatic refreshes: at most one face a frame.
        let lighting = super::probe::lighting_key(&self.scene3d.lighting, &self.scene3d.sky);
        let mut steps = std::mem::take(&mut self.gfx.frame3d.probe_refresh);
        self.gfx
            .schedule_probe_refresh(&mut self.world, self.time.frame_dt(), &lighting, &mut steps);
        for step in &steps {
            if let &super::probe::RefreshStep::Capture { slot, face, .. } = step {
                let state = &self.gfx.assets3d.probes.refresh.slots[slot as usize - 1];
                let target = self.gfx.assets3d.probes.captures[slot as usize - 1][face as usize];
                capture_cameras.push(
                    super::TargetCamera::new(
                        face_camera(self.scene3d.camera, state.center, face as usize),
                        super::RenderTarget::from_texture(target),
                    )
                    .with_particles(false),
                );
            }
        }
        self.gfx.frame3d.probe_refresh = steps;
        capture_cameras
    }

    /// Lists every camera, light and probe this frame's characters can be
    /// seen by, so that only those are posed.
    fn list_viewers(&mut self, viewers: &mut super::pose::Viewers, captures: &[super::TargetCamera]) {
        viewers.clear();
        let scene = &self.scene3d;
        let lighting = &scene.lighting;
        let shadows = lighting.shadows;
        let window = std::iter::once(&scene.camera).chain(scene.views.iter().map(|v| &v.camera));
        for camera in window {
            viewers.add_camera(camera);
            if shadows && lighting.shadow_distance > 0.0 {
                viewers.add_shadows(camera, lighting);
            }
        }
        if let Some(held) = &scene.view_model {
            viewers.add_camera(&held.camera(&scene.camera));
        }
        for target in scene.passes.target_cameras.iter().chain(captures) {
            viewers.add_camera(&target.eye());
        }
        if lighting.gi.active() && self.gfx.assets3d.gi_supported {
            viewers.add_box(lighting.gi.reach(scene.camera.position));
        }
        if shadows {
            viewers.add_lamps(&self.world);
        }
    }

    /// [`collect_views_of`](Self::collect_views_of) with this frame's
    /// reflection probes.
    #[cfg(any(test, feature = "bench-internals"))]
    pub(crate) fn collect_views(&mut self, skins: &super::SkinFrame, fallback: Option<Material>) {
        let captures = self.capture_cameras();
        self.collect_views_of(skins, fallback, &captures);
    }

    /// What each target camera into a real render target sees, and each of
    /// `capture_cameras`.
    pub(crate) fn collect_views_of(
        &mut self,
        skins: &super::SkinFrame,
        fallback: Option<Material>,
        capture_cameras: &[super::TargetCamera],
    ) {
        self.gfx.frame3d.probes.fill(Default::default());
        for (t, p) in self
            .world
            .query::<(&super::Transform3D, &super::ReflectionProbe3D)>()
            .iter()
        {
            if (1..=4).contains(&p.content) && p.weight(t.position, t.position) > 0.0 {
                self.gfx.frame3d.probes[p.content as usize - 1] = super::probe::ProbeUniform {
                    center: t.position.extend(p.content as f32).to_array(),
                    size: (p.size * 0.5).extend(p.blend_distance.max(0.0)).to_array(),
                    params: [p.intensity, f32::from(p.box_projection), 0.0, 0.0],
                };
            }
        }
        // Icons drawn are done: their materials go.
        let done = |i: &mut super::PendingIcon| i.drawn;
        for icon in self.gfx.icons.extract_if(.., done).collect::<Vec<_>>() {
            self.gfx.free(icon.material);
        }
        // Tone mapped as the main view is now.
        for i in 0..self.gfx.icons.len() {
            let (material, exposure) = (self.gfx.icons[i].material, self.gfx.icons[i].exposure);
            let desc = super::icon::icon_material(exposure, self.scene3d.post.tonemap);
            self.gfx.update_material(material, desc);
        }
        let targets = &self.gfx.assets3d.render_targets;
        let live = |c: &super::TargetCamera| targets.iter().any(|t| t.id == c.target.texture.id);
        // An icon whose target was freed before its frame is dropped.
        let dropped: Vec<_> = self.gfx.icons.extract_if(.., |i| !live(&i.camera)).collect();
        let cameras = self
            .scene3d
            .passes
            .target_cameras
            .iter()
            .chain(capture_cameras.iter())
            .filter(|c| live(c));
        let count = cameras.clone().count();
        // Each target camera, then each icon, gets the frame its target had
        // when it last drew (see `Frame3D::reuse_views`).
        let frame3d = &mut self.gfx.frame3d;
        frame3d.reuse_views(
            cameras
                .clone()
                .map(|c| c.target.texture.id)
                .chain(self.gfx.icons.iter().map(|i| i.camera.target.texture.id)),
            |id| targets.iter().any(|t| t.id == id),
        );
        let views = &mut frame3d.views;
        let lighting = super::Lighting {
            shadows: false,
            gi: super::GlobalIllumination {
                enabled: false,
                ..self.scene3d.lighting.gi
            },
            ..self.scene3d.lighting
        };
        let fill = FillView {
            assets: &self.gfx.assets3d,
            skins,
            lighting: &lighting,
            lod: self.scene3d.lod,
            dt: self.time.frame_dt(),
            fallback,
            relative: self.gfx.camera_relative,
        };
        let (cameras_views, icon_views) = views.split_at_mut(count);
        for (view, camera) in cameras_views.iter_mut().zip(cameras.clone()) {
            fill.view(view, camera, &mut self.world, false);
        }
        // Icons: each from its own world, with no skinned models.
        let no_skins = super::SkinFrame::default();
        let fill = FillView {
            skins: &no_skins,
            ..fill
        };
        for (view, icon) in icon_views.iter_mut().zip(&mut self.gfx.icons) {
            fill.view(view, &icon.camera, &mut icon.world, true);
            icon.sent = true;
        }
        // Collect-only cameras are kept up to date but not drawn: their
        // views wait with the others not drawing this frame.
        let mut moved = 0;
        for (i, camera) in cameras.enumerate() {
            if camera.collect_only {
                let view = frame3d.views.remove(i - moved);
                frame3d.spare_views.push(view);
                moved += 1;
            }
        }
        for icon in dropped {
            self.gfx.free(icon.material);
        }
    }

    /// Advances visual particle pools after frame systems.
    pub(crate) fn update_particles(&mut self) {
        let passed = self.time.passed();
        let scene = &mut self.scene3d;
        scene.weather.advance(scene.precipitation.as_ref(), passed.game);
        let any = self.advance_particles3d(passed) || self.world.query::<&super::Line3D>().count() > 0;
        if any && self.gfx.renderer.is_some() {
            self.gfx.default_material(); // also initializes a particle-only 3D renderer
        }
    }

    /// Plays every 3D emitter and trail for the time that passed; whether
    /// there is one.
    pub(crate) fn advance_particles3d(&mut self, passed: Passed) -> bool {
        let mut emitters = self
            .world
            .query::<(&mut super::ParticleEmitter3D, &super::Transform3D, Option<&RealTime>)>();
        let mut any = emitters.count() > 0;
        emitters.par_for_each(|(emitter, transform, real)| emitter.update(passed.of(real), transform));
        let mut trails = self
            .world
            .query::<(&mut super::Trail3D, &super::Transform3D, Option<&RealTime>)>();
        any |= trails.count() > 0;
        trails.for_each(|(trail, transform, real)| trail.update(passed.of(real), transform.position));
        any
    }

    /// One frame of 3D particle simulation without a GPU, for `ponko_bench`:
    /// advances every emitter by `dt` as `update_particles` does (on all
    /// cores) and returns the particles alive. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_particle3d_frame(&mut self, dt: f32) -> usize {
        self.world
            .query::<(&mut super::ParticleEmitter3D, &super::Transform3D)>()
            .par_for_each(|(emitter, transform)| emitter.update(dt, transform));
        let mut live = 0;
        self.world
            .query::<&super::ParticleEmitter3D>()
            .for_each(|emitter| live += emitter.live_count());
        live
    }

    /// Advances every animator not in manual mode by the game's clock. The
    /// game runs it after the frame systems, so draw systems (and the
    /// renderer) see this frame's pose.
    pub(crate) fn update_animators(&mut self) {
        #[cfg(debug_assertions)]
        self.world
            .query::<(ponko_ecs::Entity, &super::Animator, &super::CharacterAnimator)>()
            .for_each(|(e, ..)| {
                // Said, not a panic: a level file or the editor can put a
                // CharacterAnimator on an entity the game animates itself.
                static TOLD: std::sync::Once = std::sync::Once::new();
                TOLD.call_once(|| eprintln!(
                    "ponko: {e:?} has an Animator and a CharacterAnimator, and both pose its skeleton: remove the Animator to play clips by name, or the CharacterAnimator to use the graph"
                ));
            });
        self.advance_animators(self.time.passed());
        super::gltf_motion::frame(self);
        self.gfx.write_animated_morphs(&mut self.world);
    }

    /// Plays every [`Animator`](super::Animator) that isn't manual and every
    /// [`CharacterAnimator`](super::CharacterAnimator) for the time that
    /// passed and poses their skeletons.
    pub(crate) fn advance_animators(&mut self, passed: Passed) {
        self.load_characters();
        #[cfg(feature = "physics3d")]
        let mut finished: Vec<ponko_ecs::Entity> = Vec::new();
        #[cfg(feature = "physics3d")]
        {
            // Ragdolls pose their skeletons (after this frame's interpolation);
            // their animators wait, except while blending back.
            crate::physics3d_impl::pose_ragdolls(&mut self.world, &mut self.physics3d.ragdolls);
            self.world
                .query::<(
                    ponko_ecs::Entity,
                    &mut super::Animator,
                    &mut Skeleton,
                    &mut crate::d3::Ragdoll,
                    Option<&RealTime>,
                )>()
                .for_each(|(e, animator, skeleton, ragdoll, real)| {
                    let dt = passed.of(real);
                    if ragdoll.is_blending() {
                        if !animator.manual {
                            animator.update(dt, skeleton);
                        }
                        if crate::physics3d_impl::blend_back(ragdoll, skeleton, dt) {
                            finished.push(e);
                        }
                    }
                });
            self.world
                .query::<(
                    ponko_ecs::Entity,
                    Option<&mut super::CharacterAnimator>,
                    &mut Skeleton,
                    &mut crate::d3::Ragdoll,
                    Option<&RealTime>,
                )>()
                .filter::<ponko_ecs::Without<super::Animator>>()
                .for_each(|(e, animator, skeleton, ragdoll, real)| {
                    let dt = passed.of(real);
                    if ragdoll.is_blending() {
                        if let Some(animator) = animator {
                            animator.update(dt, skeleton);
                        }
                        if crate::physics3d_impl::blend_back(ragdoll, skeleton, dt) {
                            finished.push(e);
                        }
                    }
                });
            for e in finished.drain(..) {
                self.world.remove::<crate::d3::Ragdoll>(e);
            }
        }
        #[allow(unused_mut)]
        let mut animated = self.world.query::<(
            &mut super::Animator,
            &mut Skeleton,
            Option<&mut super::Transform3D>,
            Option<&RealTime>,
        )>();
        #[cfg(feature = "physics3d")]
        let mut animated = animated.filter::<ponko_ecs::Without<crate::d3::Ragdoll>>();
        // Clocks, events and root motion; the poses come when they are read.
        animated.par_for_each(|(animator, skeleton, transform, real)| {
            if animator.manual {
                return;
            }
            animator.update(passed.of(real), skeleton);
            if let (true, Some(t)) = (animator.apply_root_motion, transform) {
                animator.root_motion().apply(t);
            }
        });
        #[allow(unused_mut)]
        let mut characters = self.world.query::<(
            &mut super::CharacterAnimator,
            &mut Skeleton,
            Option<&mut super::Transform3D>,
            Option<&RealTime>,
        )>();
        #[cfg(feature = "physics3d")]
        let mut characters = characters.filter::<ponko_ecs::Without<crate::d3::Ragdoll>>();
        characters.par_for_each(|(animator, skeleton, transform, real)| {
            animator.update(passed.of(real), skeleton);
            if let (true, Some(t)) = (animator.moves(), transform) {
                animator.root_motion().apply(t);
            }
        });
    }

    /// The screen effects, target effects and compute passes (of both
    /// stages) this frame runs (with their
    /// materials, `fallback` for none): freed ones, and passes into a freed
    /// target or buffer, are left out.
    pub(crate) fn collect_passes(&mut self, fallback: Option<Material>) {
        self.unlink_freed_gpu_buffers();
        self.gfx.frame3d.effects.clear();
        let effects_live = &self.gfx.assets3d.effects_live;
        self.gfx
            .frame3d
            .effects
            .extend(self.scene3d.passes.effects.iter().filter_map(|e| {
                // A freed effect is skipped.
                if !effects_live.contains(e.effect.id) {
                    return None;
                }
                let material = e.material.or(fallback)?;
                Some((e.effect.id, material.id))
            }));
        let targets = &self.gfx.assets3d.render_targets;
        self.gfx.frame3d.target_effects.clear();
        self.gfx
            .frame3d
            .target_effects
            .extend(self.scene3d.passes.target_effects.iter().filter_map(|e| {
                // A freed effect, or one into a freed target, is skipped.
                if !effects_live.contains(e.effect.id) {
                    return None;
                }
                let material = e.material.or(fallback)?;
                targets.iter().any(|t| t.id == e.target.texture.id).then_some((
                    e.effect.id,
                    e.target.texture.id,
                    material.id,
                ))
            }));
        let mut computes = std::mem::take(&mut self.gfx.frame3d.computes);
        self.list_computes(&mut computes, false, fallback);
        self.gfx.frame3d.computes = computes;
        let mut scene_computes = std::mem::take(&mut self.gfx.frame3d.scene_computes);
        self.list_computes(&mut scene_computes, true, fallback);
        self.gfx.frame3d.scene_computes = scene_computes;
    }

    /// This frame's entries of [`RenderPasses::compute`] (or, with `scene`,
    /// [`RenderPasses::scene_compute`]) into `list`: (compute, target texture
    /// or GPU buffer slot with the top bit set, material). Freed passes, and
    /// passes into a freed target or buffer, are left out.
    fn list_computes(&self, list: &mut Vec<(u32, u32, u32)>, scene: bool, fallback: Option<Material>) {
        list.clear();
        let passes = if scene {
            &self.scene3d.passes.scene_compute
        } else {
            &self.scene3d.passes.compute
        };
        let assets = &self.gfx.assets3d;
        list.extend(passes.iter().filter_map(|c| {
            // A freed pass is skipped.
            if !assets.computes_live.contains(c.compute.id) {
                return None;
            }
            let material = c.material.or(fallback)?;
            if let Some(b) = c.buffer {
                // A freed buffer's passes do nothing.
                assets
                    .gpu_buffer_slot(b.id)
                    .filter(|&slot| assets.gpu_buffers[slot] > 0)?;
                Some((c.compute.id, b.slot() | (1 << 31), material.id))
            } else {
                assets
                    .render_targets
                    .iter()
                    .any(|t| t.id == c.target.texture.id)
                    .then_some((c.compute.id, c.target.texture.id, material.id))
            }
        }));
    }

    /// Whether rain or snow falls this frame (`SceneSettings::precipitation`
    /// at a drawn intensity above 0).
    fn precipitation_shows(&self) -> bool {
        self.scene3d.precipitation.is_some() && self.scene3d.weather.intensity > 0.0
    }

    pub(crate) fn prepare_3d(&mut self) {
        // Instances moved since the last frame: their cells follow (in a
        // headless run too), and the renderer writes them where they are.
        // Path batches first: on the CPU path their instances are placed
        // and moved with the others.
        self.gfx.flush_instance_paths();
        self.gfx.flush_instance_moves();
        if self.gfx.renderer.is_none() {
            return;
        }
        if self.precipitation_shows() {
            self.gfx.default_material(); // also makes the 3D renderer of a scene of nothing else
        }
        let empty = self.gfx.assets3d.bounds.is_empty()
            && self.scene3d.passes.compute.is_empty()
            && self.scene3d.passes.scene_compute.is_empty()
            && self.scene3d.passes.effects.is_empty()
            && self.scene3d.passes.target_effects.is_empty()
            && self.scene3d.passes.target_cameras.is_empty()
            && self.gfx.frame3d.particles.runs.is_empty()
            && self.gfx.frame3d.particles.strips.runs.is_empty()
            && self.world.query::<&super::ParticleEmitter3D>().count() == 0
            && self.world.query::<&super::Trail3D>().count() == 0
            && self.world.query::<&super::Line3D>().count() == 0
            && self.gfx.frame3d.particles.texts.vertices.is_empty()
            && self.world.query::<&super::Text3D>().count() == 0
            && self.gfx.frame3d.debug_lines.is_empty()
            && !self.precipitation_shows();
        // Nothing to draw, and nothing from the frame before to take back:
        // the renderer draws what it was last prepared with, so a scene that
        // just emptied is prepared once more, empty, whatever it held (the
        // passes, target cameras, views and instances of that frame).
        if empty && !self.gfx.frame3d.prepared_content {
            return;
        }
        self.gfx.apply_animated_materials(&mut self.world);
        let time = (self.time.game_time(), self.time.game_dt());
        self.gfx.assets3d.decals_supported = self.gfx.supports_decals();
        self.gfx.assets3d.gi_supported = self.gfx.renderer.as_ref().is_some_and(|r| r.supports_gi());
        if self.gfx.assets3d.baked_upload.is_some() {
            self.gfx.upload_baked_lighting();
        }
        let fallback = if self.scene3d.passes.effects.iter().any(|e| e.material.is_none())
            || self.scene3d.passes.target_effects.iter().any(|e| e.material.is_none())
            || self.scene3d.passes.compute.iter().any(|c| c.material.is_none())
            || self.scene3d.passes.scene_compute.iter().any(|c| c.material.is_none())
            || (self.scene3d.passes.target_cameras.iter())
                .flat_map(|c| &c.effects)
                .any(|e| e.material.is_none())
        {
            Some(self.gfx.default_material())
        } else {
            None
        };
        self.collect_passes(fallback);
        self.gfx.validate_instance_batches();
        self.gfx.validate_crowds();
        let start = web_time::Instant::now();
        static COLLECT: crate::perf::ProfileScope = crate::perf::ProfileScope::new("render/collect");
        let collect = COLLECT.begin();
        // Frame generation reads the moved models' motion too (to place them
        // half way between two frames).
        let motion = self.scene3d.post.anti_aliasing == super::AntiAliasing::Taa
            || (self.scene3d.post.ao_temporal && self.scene3d.post.ambient_occlusion.enabled)
            || self.gfx.frame_generation();
        // Held items in front of the camera as it is now, after every system.
        let view_model = self.scene3d.view_model;
        super::held_item::place_held_items(&mut self.world, &self.scene3d.camera, view_model.as_ref());
        let mut skins = std::mem::take(&mut self.gfx.frame3d.skins);
        // The last frame's poses are kept only while something reads motion.
        skins.motion = motion;
        let captures = self.capture_cameras();
        self.list_viewers(&mut skins.viewers, &captures);
        {
            crate::profile_scope!("render/collect/skins");
            crate::three::joints::pose_skeletons(&mut self.world, &mut skins, &self.gfx.assets3d);
            skins.collect(&mut self.world, &self.gfx.assets3d);
        }
        {
            crate::profile_scope!("render/collect/target_views");
            self.collect_views_of(&skins, fallback, &captures);
        }
        let Some(renderer) = self.gfx.renderer.as_mut() else {
            return;
        };
        self.gfx.frame3d.size_limit = renderer.max_texture_size();
        self.gfx.frame3d.environment.clone_from(&self.scene3d.environment);
        self.gfx.frame3d.lod = self.scene3d.lod;
        self.gfx.frame3d.lod_dt = Some(self.time.frame_dt());
        self.gfx.frame3d.motion.enabled = motion;
        if !self.scene3d.camera.occlusion_culling {
            self.gfx.frame3d.occlusion = None;
        } else {
            renderer.replace_occlusion(&mut self.gfx.frame3d.occlusion);
        }
        // Several cameras: the sun's cascades cover every view.
        let views_on = !self.scene3d.views.is_empty() || !self.scene3d.camera.rect.is_full();
        self.gfx.frame3d.shadow_views.clear();
        if self.scene3d.lighting.shadows {
            let cameras = self.scene3d.views.iter().map(|v| v.camera);
            self.gfx.frame3d.shadow_views.extend(cameras);
        }
        {
            crate::profile_scope!("render/collect/main");
            self.gfx.frame3d.camera_relative = self.gfx.camera_relative;
            self.gfx.frame3d.collect(
                &mut self.world,
                &self.gfx.assets3d,
                &skins,
                &super::view_model::without_view_model(&self.scene3d.camera, view_model.as_ref()),
                &self.scene3d.lighting,
            );
        }
        let origin = self.gfx.world_origin.position();
        let falling = self.scene3d.precipitation.as_ref();
        let weather = &self.scene3d.weather;
        let rain_from = |camera: &super::Camera3D| precipitation_seen_by(falling, weather, camera, origin);
        self.gfx.frame3d.precipitation = precipitation_seen_by(falling, weather, &self.scene3d.camera, origin);
        self.gfx.frame3d.weather = weather.shader_values();
        self.gfx.frame3d.weather_map = super::MapWindow::around(falling, self.scene3d.camera.position);
        // Each target camera's own, from where it looks (not into a probe's
        // capture or an icon's world of its own).
        for view in &mut self.gfx.frame3d.views {
            let drawn = view.particles && !view.isolated;
            let eye = view.eye.filter(|_| drawn);
            view.frame.precipitation = eye.as_ref().and_then(rain_from);
            view.frame.weather_map = super::MapWindow::around(falling, view.camera);
        }
        super::view_model::collect_view_model(
            &mut self.world,
            &self.gfx.assets3d,
            &mut self.gfx.frame3d,
            &self.scene3d,
            &skins,
        );
        if views_on {
            collect_window_views(
                &mut self.world,
                &self.gfx.assets3d,
                &mut self.gfx.frame3d,
                &self.scene3d,
                &skins,
            );
        } else {
            self.gfx.frame3d.window_views.clear();
        }
        let weather = self.gfx.frame3d.weather;
        // Each window view's rain and snow round its own camera.
        for (frame, view) in self.gfx.frame3d.window_views.iter_mut().zip(&self.scene3d.views) {
            frame.weather = weather;
            frame.precipitation = precipitation_seen_by(
                self.scene3d.precipitation.as_ref(),
                &self.scene3d.weather,
                &view.camera,
                origin,
            );
            frame.weather_map = super::MapWindow::around(self.scene3d.precipitation.as_ref(), view.camera.position);
        }
        // Hidden from the window's camera, the lines are still drawn by
        // target cameras that show them.
        self.gfx.frame3d.debug_lines.hidden = !self.scene3d.camera.draws_debug(false);
        self.gfx.frame3d.skins = skins;
        // Every camera's 3D text, facing it, now that the views are known.
        self.collect_text3d();
        let Some(renderer) = self.gfx.renderer.as_mut() else {
            return;
        };
        // The atmosphere, and the sky kit (which reddens and sets the sun as it
        // does), light the scene through the air.
        let sky = &self.scene3d.sky;
        let light = if (sky.atmosphere || sky.kit.is_some()) && sky.shader.is_none() {
            match self.gfx.frame3d.sky_light {
                Some((lighting, sky, light)) if lighting == self.scene3d.lighting && sky == self.scene3d.sky => light,
                _ => {
                    let light = super::SkyLight::new(&self.scene3d.lighting, &self.scene3d.sky);
                    self.gfx.frame3d.sky_light = Some((self.scene3d.lighting, self.scene3d.sky, light));
                    light
                }
            }
        } else {
            super::SkyLight::authored(&self.scene3d.lighting, &self.scene3d.sky)
        };
        let collect_ms = start.elapsed().as_secs_f32() * 1000.0;
        COLLECT.end(collect);
        let scene = super::Scene3D {
            frame: &self.gfx.frame3d,
            lighting: &self.scene3d.lighting,
            sky: &self.scene3d.sky,
            light,
            camera: self.scene3d.camera.position,
            post: &self.scene3d.post,
            time,
            occlusion: self.scene3d.camera.occlusion_culling,
        };
        let prepared = if views_on {
            let clear = self.gfx.clear_color;
            let views = self
                .scene3d
                .views
                .iter()
                .zip(&self.gfx.frame3d.window_views)
                .map(|(view, frame)| {
                    let scene = super::Scene3D {
                        frame,
                        camera: view.camera.position,
                        post: view.post.as_ref().unwrap_or(&self.scene3d.post),
                        occlusion: false,
                        ..scene
                    };
                    (scene, view.camera.rect, view.clear.unwrap_or(clear))
                });
            let prepared = renderer.prepare_3d_views((&scene, self.scene3d.camera.rect, clear), views, collect_ms);
            for frame in &mut self.gfx.frame3d.window_views {
                frame.motion.reset = false;
            }
            prepared
        } else {
            renderer.drop_3d_views();
            renderer.prepare_3d(&scene, self.gfx.clear_color, collect_ms)
        };
        if prepared {
            self.gfx.frame3d.prepared_content = !empty;
        }
        self.gfx.frame3d.motion.reset = false;
    }
}

/// The rain or snow drawn round `camera`, if any falls.
fn precipitation_seen_by(
    falling: Option<&super::Precipitation>,
    weather: &super::Weather,
    camera: &super::Camera3D,
    origin: glam::DVec3,
) -> Option<super::PrecipitationDraw> {
    falling.and_then(|p| super::PrecipitationDraw::new(p, weather, camera, origin))
}

/// Collects what each window view (`SceneSettings::views`) draws, each
/// into a frame of its own: its camera's models (on its layers), lights
/// and particles. The shadow maps, poses, probes and screen effects are
/// the main frame's.
pub(crate) fn collect_window_views(
    world: &mut ponko_ecs::World,
    assets: &super::Assets3D,
    main: &mut super::Frame3D,
    settings: &super::SceneSettings,
    skins: &super::SkinFrame,
) {
    let mut frames = std::mem::take(&mut main.window_views);
    frames.resize_with(settings.views.len(), Default::default);
    let lighting = super::Lighting {
        shadows: false,
        gi: super::GlobalIllumination {
            enabled: false,
            ..settings.lighting.gi
        },
        ..settings.lighting
    };
    for (frame, view) in frames.iter_mut().zip(&settings.views) {
        let post = view.post.as_ref().unwrap_or(&settings.post);
        frame.size_limit = main.size_limit;
        frame.lod = settings.lod;
        frame.lod_dt = main.lod_dt;
        frame.motion.enabled =
            post.anti_aliasing == super::AntiAliasing::Taa || (post.ao_temporal && post.ambient_occlusion.enabled);
        frame.occlusion = None;
        // The main frame's local light shadows (planned for every camera).
        frame.lights.share_shadows(&main.lights);
        let camera = super::view_model::without_view_model(&view.camera, settings.view_model.as_ref());
        // Camera-relative rendering measures each view from a render
        // origin near its own camera, as the main view is.
        frame.camera_relative = main.camera_relative;
        frame.collect(world, assets, skins, &camera, &lighting);
        frame.lights.share_with_view(&main.lights);
        frame.light_views = main.light_views;
        // The main frame's shadow maps, which cover this view too.
        frame.cascades = main.cascades;
        frame.sun_view_proj = main.sun_view_proj;
        frame.cascade_texel = main.cascade_texel;
        frame.shadow_size = main.shadow_size;
        frame.probes = main.probes;
        frame.environment.clone_from(&main.environment);
        frame.effects.clone_from(&main.effects);
        let lines = &mut frame.debug_lines;
        lines.clear();
        if view.camera.draws_debug(false) {
            lines.extend_lines(&main.debug_lines);
        }
    }
    main.window_views = frames;
}

/// What every target camera's view is collected with (`Ctx::collect_views`).
/// How many frames a target camera's view keeps the world's removal logs
/// while it is not drawn (see `Frame3D::hold_changes`): a camera on a
/// cadence (a reflection drawn every second frame) then carries on from
/// what changed when it draws again, rather than compare every model.
const TARGET_VIEW_HOLD: u32 = 16;

#[derive(Clone, Copy)]
struct FillView<'a> {
    assets: &'a super::Assets3D,
    skins: &'a super::SkinFrame,
    lighting: &'a super::Lighting,
    lod: super::LodSettings,
    dt: f32,
    fallback: Option<Material>,
    /// Camera-relative rendering is on (`Graphics::set_camera_relative`):
    /// each view of the game's world is measured from a render origin
    /// near its own camera (an icon's world is its own, and isn't).
    relative: bool,
}

impl FillView<'_> {
    /// Collects `camera`'s view of `world` into `view`.
    fn view(
        &self,
        view: &mut super::collect::ViewFrame,
        camera: &super::TargetCamera,
        world: &mut World,
        isolated: bool,
    ) {
        let size = (camera.target.width(), camera.target.height());
        let eye = camera.eye();
        view.frame.lod = self.lod;
        view.frame.lod_dt = Some(self.dt);
        view.frame.cull_box = camera.cull_box;
        view.frame.cull_rect = camera.cull_rect;
        let swaps = &mut view.frame.mesh_swaps;
        swaps.clear();
        swaps.extend(
            (camera.mesh_swaps.iter()).map(|(from, to)| (from.id, to.map_or(super::collect::SWAPPED_OUT, |m| m.id))),
        );
        swaps.sort_unstable_by_key(|s| s.0);
        swaps.dedup_by_key(|s| s.0);
        view.frame.layer_reach = camera.layer_reach.map(|(layers, distance)| (layers.0, distance));
        // Not drawn this frame: only what it keeps between frames follows
        // the world (see `Frame3D::models_only`).
        view.frame.models_only = camera.collect_only && !isolated;
        // A view of the game's world follows its changes as the main view
        // does (the game loop keeps the removal logs it has not read, also
        // across the few frames a camera on a cadence skips); an icon's
        // world is its own, and compares every model.
        view.frame.follow_changes(!isolated);
        view.frame.hold_changes(if isolated { 0 } else { TARGET_VIEW_HOLD });
        view.frame.camera_relative = self.relative && !isolated;
        view.frame.collect(world, self.assets, self.skins, &eye, self.lighting);
        view.target = camera.target.texture.id;
        view.size = size;
        view.camera = eye.position;
        view.particles = eye.particles;
        view.debug = eye.draws_debug(true);
        view.eye = Some(eye);
        view.cull_box = camera.cull_box;
        view.clear = camera.clear;
        view.isolated = isolated;
        let effects_live = &self.assets.effects_live;
        view.effects.clear();
        view.effects.extend(camera.effects.iter().filter_map(|e| {
            // A freed effect is skipped, as in the main view's list.
            if !effects_live.contains(e.effect.id) {
                return None;
            }
            let material = e.material.or(self.fallback)?;
            Some((e.effect.id, material.id))
        }));
        view.view_proj = match camera.clip_plane {
            Some(plane) => super::target::oblique(eye.view_proj(), eye.view(), plane),
            None => eye.view_proj(),
        };
        // The same measured from the render origin: built from the
        // camera's position less it (exact), with the clip plane moved
        // by it, not restated from `view_proj`.
        let origin = view.frame.render_origin;
        view.relative_view_proj = if origin == Vec3::ZERO {
            view.view_proj
        } else {
            let near = super::collect::camera_from(&eye, origin);
            match camera.clip_plane {
                Some(plane) => {
                    super::target::oblique(near.view_proj(), near.view(), super::target::plane_from(plane, origin))
                }
                None => near.view_proj(),
            }
        };
    }
}

#[cfg(test)]
mod clip_tests {
    use super::*;

    fn cached_clips() -> (Ctx, String) {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::ONE);
        // A real existing path, with its contents bypassed by the asset cache.
        let path = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        let file = assets::Origin::File(assets::resolve(&path).unwrap());
        let skeleton = Skeleton::new(vec![]);
        let clips = vec![
            AnimationClip::new("idle", &skeleton, vec![]),
            AnimationClip::new("walk", &skeleton, vec![]),
        ];
        ctx.gfx.files3d.loaded.insert(file.clone(), Mesh { id: 0 });
        ctx.gfx.files3d.loaded_skeletons.insert(file.clone(), skeleton);
        ctx.gfx.files3d.loaded_clips.insert(file, clips);
        (ctx, path)
    }

    #[test]
    fn cached_clips_load_by_name_and_missing_names_list_choices() {
        let (mut ctx, path) = cached_clips();
        let clips = ctx.gfx.load_clips(&path);
        assert_eq!(clips.len(), 2);
        assert_eq!(ctx.gfx.load_clip(&path, "walk").name(), "walk");
        assert!(std::sync::Arc::ptr_eq(
            clips[0].source_joints(),
            ctx.gfx.load_clip(&path, "idle").source_joints()
        ));
        let error = ctx.gfx.try_load_clip(&path, "run").unwrap_err();
        assert_eq!(error.kind(), crate::error::ErrorKind::NotFound);
        let message = error.message();
        assert!(message.contains("idle") && message.contains("walk") && message.contains("run"));
    }

    #[test]
    fn clips_cached_from_a_source_are_found_by_the_source_and_not_the_folder() {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::ONE);
        ctx.assets
            .add_source(crate::assets::MemorySource::new("pack").with("hero.glb", b"unread".to_vec()));
        let origin = assets::Origin::Source {
            source: "pack".into(),
            name: "hero.glb".into(),
        };
        let skeleton = Skeleton::new(vec![]);
        let clips = vec![AnimationClip::new("idle", &skeleton, vec![])];
        ctx.gfx.files3d.loaded.insert(origin.clone(), Mesh { id: 0 });
        ctx.gfx.files3d.loaded_skeletons.insert(origin.clone(), skeleton);
        ctx.gfx.files3d.loaded_clips.insert(origin, clips);
        // The source's bytes are never read: the cache is asked first.
        assert_eq!(ctx.gfx.load_clip("hero.glb", "idle").name(), "idle");
        assert_eq!(ctx.gfx.load_clips("hero.glb").len(), 1);
        let error = ctx.gfx.try_load_clip("hero.glb", "run").unwrap_err();
        assert!(
            error.message().contains("idle") && error.message().contains("run"),
            "{error}"
        );
    }

    #[test]
    #[should_panic(expected = "available animations: [\"idle\", \"walk\"]")]
    fn missing_named_clip_panics_with_available_names() {
        let (mut ctx, path) = cached_clips();
        ctx.gfx.load_clip(&path, "run");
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

#[cfg(test)]
mod update_mesh_tests {
    use crate::prelude::*;
    use crate::render::MeshData;

    #[test]
    fn a_mesh_of_several_materials_keeps_its_geometry() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (a, b) = (ctx.gfx.default_material(), ctx.gfx.create_material(Default::default()));
            let cube = MeshData::cube(1.0);
            let two = ctx
                .gfx
                .mesh_from_parts(&cube, &[(0..18, a), (18..36, b)], None, Vec::new());
            let err = ctx.gfx.try_update_mesh(two, &MeshData::cube(2.0)).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Unsupported, "{err}");
            // One part over every triangle counts as one material.
            let one = ctx.gfx.mesh_from_parts(&cube, &[(0..36, b)], None, Vec::new());
            assert!(ctx.gfx.try_update_mesh(one, &MeshData::plane(1.0)).is_ok());
            assert_eq!(ctx.gfx.assets3d.mesh_materials[one.slot() as usize], Some(b));
            assert_eq!(
                ctx.gfx.assets3d.live_bounds(one.id),
                Some(MeshData::plane(1.0).bounds())
            );
            ctx.gfx.free(one);
            assert_eq!(ctx.gfx.assets3d.mesh_materials[one.slot() as usize], None);
        });
    }
}
