//! What `Graphics` remembers about the 3D files it loaded: which mesh,
//! material, clip or shader came from which file, so that a second load
//! shares it and hot reload finds it again.
//!
//! The renderer reads none of this; what it draws from is
//! [`Assets3D`](super::Assets3D).

use std::collections::HashMap;
use std::sync::Arc;

use super::{
    AnimationClip, Compute, Effect, Material, MaterialDesc, Mesh, MeshLevels, ModelCamera, ModelLight, Shader,
    Skeleton, SkyShader,
};
use crate::assets::Origin;
use crate::texture::Texture;

/// The 3D things made from files, by where they were found, and the few
/// the engine makes once and shares.
#[derive(Default)]
pub(crate) struct Files3D {
    /// The meshes and materials [`Graphics::shape`](crate::gfx::Graphics::shape)
    /// made, by their triangles and color, and by color.
    pub shapes: HashMap<u64, Mesh>,
    pub shape_materials: HashMap<[u32; 4], Material>,
    /// The materials that came from material files.
    pub material_files: super::material_file::MaterialFiles,
    /// How many times a glTF file was parsed for a scene
    /// (`Graphics::load_node_meshes`): spawns of an unchanged file don't.
    pub gltf_scene_parses: u64,
    /// Shared animation clips of skinned glTF files, by where they were found (file or asset source).
    pub loaded_clips: HashMap<Origin, Vec<AnimationClip>>,
    /// The joints of skinned glTF files, by where they were found (file or asset source).
    pub loaded_skeletons: HashMap<Origin, Skeleton>,
    /// The levels of detail of glTF files loaded with
    /// `Graphics::load_mesh_levels`, by where they were found; the first
    /// level is the file's mesh in `loaded`.
    pub loaded_levels: HashMap<Origin, MeshLevels>,
    /// Levels of detail a file had before it was exported again without
    /// them, while the game runs: they draw its cheapest level until the
    /// file has them again.
    pub spare_levels: HashMap<Origin, Vec<Mesh>>,
    /// Clips a file had before it was exported again without them: they
    /// play on, and follow the file when it has them again.
    pub lost_clips: HashMap<Origin, Vec<AnimationClip>>,
    /// The clips of the files characters play by name, each set once.
    pub characters: Vec<Arc<super::character::Library>>,
    /// The texts of their animation graphs, as they could last be read.
    pub graphs: HashMap<String, String>,
    /// Those whose graph follows how they move, while they are told.
    pub followers: Vec<ponko_ecs::Entity>,
    /// While hot reload applies changed models: which image files changed.
    pub(crate) image_changes: Option<super::model_reload::ImageChanges>,
    /// The lights and cameras glTF files place, by where they were found.
    pub loaded_placed: HashMap<Origin, (Vec<ModelLight>, Vec<ModelCamera>)>,
    /// The ground made from terrain files (see `terrain_file::follow_files`).
    pub(crate) terrain_files: super::terrain_file::FileGrounds,
    /// The grass that grows, its shader and the trail through it.
    pub(crate) grass: super::grass::GrassState,
    /// The pieces of scatter files (see `scatter::follow_files`).
    pub(crate) scatters: super::scatter::Scatters,
    /// What each water body made, for `water::update_water` to free when
    /// the body is gone.
    pub(crate) water_parts: Vec<crate::water::WaterParts>,
    /// The shaders bodies of water draw with.
    pub(crate) water_shaders: crate::water::WaterShaders,
    /// Meshes' and materials' data kept for world bakes
    /// (`Graphics::keep_bake_sources`); `None` while off.
    pub(crate) bake_sources: Option<super::bake::BakeSources>,
    pub loaded_computes: HashMap<Origin, Compute>,
    /// Sky shaders loaded from files, by where they were found.
    pub loaded_sky_shaders: HashMap<Origin, SkyShader>,
    /// Effects loaded from files, by where they were found (file or asset source).
    pub loaded_effects: HashMap<Origin, Effect>,
    /// The built-in terrain shader, once a terrain material needs it.
    pub terrain_shader: Option<Shader>,
    /// Shaders loaded from files, by where they were found (file or asset source).
    pub loaded_shaders: HashMap<Origin, Shader>,
    /// The tone mapping effect of item icons (`Graphics::render_icon`), once
    /// one is drawn.
    pub icon_effect: Option<Effect>,
    /// Meshes loaded from files, by where they were found (file or asset source).
    pub loaded: HashMap<Origin, Mesh>,
    /// Material handles survive geometry eviction; reloading must preserve
    /// user shader edits and must not allocate another material/texture set.
    pub file_materials: HashMap<Origin, Vec<Material>>,
    /// The textures each glTF file's materials use, by image index in the
    /// file (shared images included): kept with `file_materials`, freed by
    /// `Graphics::unload_mesh`.
    pub file_textures: HashMap<Origin, Vec<Texture>>,
    /// Images that glTF files take from files of their own, by where those
    /// files were found (see `gltf::Loaded::image_sources`): many models
    /// share them, and the same name in two asset sources is two images.
    pub shared_images: HashMap<SharedImage, Texture>,
    /// Materials loaded from glTF files, by their name in the file, with
    /// what they were made from (`Graphics::loaded_materials`).
    pub loaded_materials: HashMap<String, Vec<(Material, MaterialDesc)>>,
    /// The materials clips animate (`AnimatedProperty::Material`), by id.
    pub animated_materials: HashMap<u32, super::animated_material::AnimatedMaterial>,
    /// What glTF files say of the materials their clips animate, beyond
    /// the description (emissive strength apart from its color), by id.
    pub material_factors: HashMap<u32, super::animated_material::MaterialFactors>,
    /// The animated materials' new descriptions this frame (reused).
    pub animated_writes: Vec<(Material, MaterialDesc)>,
}

impl Files3D {
    /// The name in its file of a material loaded from one (empty: none).
    pub(super) fn file_material_name(&self, material: Material) -> String {
        self.loaded_materials
            .iter()
            .find(|(_, list)| list.iter().any(|(m, _)| *m == material))
            .map_or_else(String::new, |(name, _)| name.clone())
    }

    /// The file `material` came from now calls it `name` and describes it
    /// as `desc`.
    pub(super) fn rename_file_material(&mut self, material: Material, name: &str, desc: MaterialDesc) {
        for list in self.loaded_materials.values_mut() {
            list.retain(|(m, _)| *m != material);
        }
        self.loaded_materials.retain(|_, list| !list.is_empty());
        if !name.is_empty() {
            let list = self.loaded_materials.entry(name.to_string()).or_default();
            list.push((material, desc));
        }
    }
}

/// Where a glTF image shared between models came from: the cache key of
/// `Files3D::shared_images`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SharedImage {
    /// An image file of its own.
    Image(Origin),
    /// An ORM image made from a metallic-roughness and an occlusion image
    /// (either can be missing).
    Orm(Option<Origin>, Option<Origin>),
}

impl SharedImage {
    /// The files it was made from.
    pub(crate) fn files(&self) -> impl Iterator<Item = &Origin> {
        let (a, b) = match self {
            Self::Image(file) => (Some(file), None),
            Self::Orm(m, o) => (m.as_ref(), o.as_ref()),
        };
        a.into_iter().chain(b)
    }

    /// The key of a glTF image source (`gltf::Loaded::image_sources`): an
    /// asset name, or `orm:<name>|<name>` with an empty name for a missing
    /// image. Each name is keyed by the source that has it, so a model from
    /// one source shares images only with models whose images came from
    /// the same place. `None` if a name is in no source.
    pub(crate) fn of(sources: &crate::assets::SharedSources, image_source: &str) -> Option<Self> {
        let locate = |name: &str| sources.locate(name);
        match image_source.strip_prefix("orm:").and_then(|rest| rest.split_once('|')) {
            Some((m, o)) => {
                let part = |name: &str| {
                    if name.is_empty() {
                        Some(None)
                    } else {
                        locate(name).map(Some)
                    }
                };
                Some(Self::Orm(part(m)?, part(o)?))
            }
            None => locate(image_source).map(Self::Image),
        }
    }
}
