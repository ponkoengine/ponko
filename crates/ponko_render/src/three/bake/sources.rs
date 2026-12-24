//! Where a bake's models come from without listing them by hand: the
//! models, levels of detail and instance batches of a world (with the mesh
//! data `Graphics::keep_bake_sources` keeps), or the nodes of a glTF
//! scene.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glam::Mat4;
use ponko_ecs::{Entity, World};

use super::{BakeModel, BakedLighting, LightBakeScene, PartMaterial};
use crate::color::Color;
use crate::error::Error;
use crate::render::Material;
use crate::three::{MaterialDesc, MeshData, ModelMaterials};

/// Leaves a model out of [`LightBakeScene::add_world`]: something that
/// moves (a door, a vehicle, a character), which shouldn't block or bounce
/// the baked light nor get a lightmap. It is lit by the probe volume.
///
/// ```
/// # use ponko::prelude::*;
/// let mut world = World::new();
/// world.spawn((ponko::d3::Transform::default(), ponko::render::Unbaked));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ponko_ecs::Component)]
#[component(no_reflect)]
pub struct Unbaked;

/// A kept mesh and its parts' materials.
type KeptMesh = (Arc<MeshData>, Vec<(Range<u32>, Material)>);

/// The mesh data, materials and textures a world bake reads, kept while
/// `Graphics::keep_bake_sources` is on.
#[derive(Default)]
#[doc(hidden)]
pub struct BakeSources {
    /// Each mesh's data and parts (index ranges and materials), by id.
    meshes: HashMap<u32, KeptMesh>,
    /// Each material's description, by id.
    #[doc(hidden)]
    pub materials: HashMap<u32, MaterialDesc>,
    /// Each texture made from pixels, shrunk for the bake, by id.
    textures: HashMap<u32, Arc<super::BakeTexture>>,
}

impl BakeSources {
    #[doc(hidden)]
    pub fn mesh_made(&mut self, id: u32, data: &MeshData, parts: &[(Range<u32>, Material)]) {
        self.meshes.insert(id, (Arc::new(data.clone()), parts.to_vec()));
    }

    #[doc(hidden)]
    pub fn mesh_freed(&mut self, id: u32) {
        self.meshes.remove(&id);
    }

    #[doc(hidden)]
    pub fn texture_made(&mut self, id: u32, width: u32, height: u32, rgba: &[u8]) {
        if let Ok(map) = super::BakeTexture::from_rgba(width, height, rgba) {
            self.textures.insert(id, Arc::new(map));
        }
    }

    #[doc(hidden)]
    pub fn material_set(&mut self, id: u32, desc: &MaterialDesc) {
        self.materials.insert(id, *desc);
    }

    /// The model drawing mesh `id` with `matrix`, its parts' materials
    /// as `own` and `parts` override them (as the renderer resolves them),
    /// tinted with `tint`. `None` for a mesh it didn't keep.
    #[doc(hidden)]
    pub fn model(
        &self,
        id: u32,
        matrix: Mat4,
        (tint, emissive): (Color, f32),
        own: Option<Material>,
        parts: Option<&ModelMaterials>,
        part_keys: &[u32],
    ) -> Option<BakeModel> {
        let (data, mesh_parts) = self.meshes.get(&id)?;
        let mut model = BakeModel::new(data, matrix);
        model.lightmapped = has_lightmap_uvs(data);
        for (k, (range, material)) in mesh_parts.iter().enumerate() {
            let listed = parts.and_then(|p| p.of_part(k, part_keys));
            let material = listed.or(own).unwrap_or(*material);
            let desc = self.materials.get(&material.id).copied().unwrap_or_default();
            let mut part = PartMaterial::of(&desc, tint);
            // The copy's own emissive strength (`ModelEmissive`, a batch's
            // per instance), as the renderer multiplies it in.
            part.emissive *= emissive;
            part.map = desc.texture.and_then(|t| self.textures.get(&t.id)).cloned();
            model = model.with_part(range.clone(), part);
        }
        Some(model)
    }
}

/// Whether `mesh` has lightmap coordinates: a second UV set that isn't
/// all one point (files without one get zeros).
#[doc(hidden)]
pub fn has_lightmap_uvs(mesh: &MeshData) -> bool {
    mesh.uvs1.len() == mesh.positions.len() && mesh.uvs1.iter().any(|&uv| uv != mesh.uvs1[0])
}

/// What [`LightBakeScene::add_world`] added: which entity is which model of
/// the bake.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldBake {
    #[doc(hidden)]
    pub entries: Vec<(Entity, usize)>,
    #[doc(hidden)]
    pub skipped: Vec<Entity>,
}

impl WorldBake {
    /// Each entity added, with its index in the bake: a model's, or a level
    /// of detail group's first renderer's (its first level's renderers
    /// follow it).
    #[must_use]
    pub fn entries(&self) -> &[(Entity, usize)] {
        &self.entries
    }

    /// Models whose mesh wasn't kept (made before
    /// `Graphics::keep_bake_sources` was on): left out of the bake.
    #[must_use]
    pub fn skipped(&self) -> &[Entity] {
        &self.skipped
    }

    /// Puts the [`Lightmapped`](super::Lightmapped) component of `baked` (a
    /// bake of the scene this was added to) on every entity that has a
    /// lightmap in it; returns how many.
    pub fn insert_lightmaps(&self, baked: &BakedLighting, world: &mut World) -> usize {
        let mut n = 0;
        for &(entity, index) in &self.entries {
            if let Some(lightmap) = baked.lightmap(index)
                && world.is_alive(entity)
            {
                world.insert(entity, lightmap);
                n += 1;
            }
        }
        n
    }
}

/// What [`LightBakeScene::add_gltf`] added: which node of the file is which
/// model of the bake.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GltfBake {
    #[doc(hidden)]
    pub nodes: Vec<(String, usize)>,
    #[doc(hidden)]
    pub find: FindNode,
}

#[doc(hidden)]
pub type NodeFinder = fn(&World, Entity, &str) -> Option<Entity>;

/// How the engine finds a node of a spawned scene: by the scene's root and
/// the node's path.
#[derive(Clone, Copy, Default)]
#[doc(hidden)]
pub struct FindNode(#[doc(hidden)] pub Option<NodeFinder>);

impl std::fmt::Debug for FindNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FindNode")
    }
}

impl PartialEq for FindNode {
    fn eq(&self, _: &Self) -> bool {
        true // the engine has one
    }
}

impl GltfBake {
    /// Each node added (by its path, see [`GltfNode::path`](crate::d3::GltfNode::path)),
    /// with its index in the bake. A level of detail group's entry is its
    /// first level's mesh.
    #[must_use]
    pub fn nodes(&self) -> &[(String, usize)] {
        &self.nodes
    }

    /// Puts the [`Lightmapped`](super::Lightmapped) component of `baked` on
    /// the entities of the scene spawned at `root` (with
    /// `Ctx::spawn_prefab` or
    /// [`GltfRoot::spawn`](crate::d3::GltfRoot::spawn), where it was baked)
    /// that have a lightmap in it; returns how many.
    pub fn insert_lightmaps(&self, baked: &BakedLighting, world: &mut World, root: Entity) -> usize {
        let Some(find) = self.find.0 else {
            return 0; // nothing was added
        };
        let mut n = 0;
        for (path, index) in &self.nodes {
            if let (Some(lightmap), Some(entity)) = (baked.lightmap(*index), find(world, root, path))
                && world.is_alive(entity)
            {
                world.insert(entity, lightmap);
                n += 1;
            }
        }
        n
    }
}

/// Where [`LightBakeScene::add_world`] finds the meshes of a world's models:
/// the engine's `Graphics`.
#[doc(hidden)]
pub trait BakeMeshes {
    /// Adds what `world` draws and lights to `scene`.
    fn add_world_to(&self, scene: &mut LightBakeScene, world: &mut World) -> Result<WorldBake, Error>;
}

/// Where [`LightBakeScene::add_gltf`] reads its files: the engine's `Ctx`.
#[doc(hidden)]
pub trait BakeFiles {
    /// Adds the glTF file at `path` to `scene`.
    fn add_gltf_to(&self, scene: &mut LightBakeScene, path: &str, transform: Mat4) -> Result<GltfBake, Error>;
}

impl LightBakeScene {
    /// Adds what `world` draws and lights, as it stands: every
    /// [`Model`](crate::render::Model) (with its
    /// [`ModelMaterial`](crate::render::ModelMaterial),
    /// [`ModelMaterials`](crate::render::ModelMaterials) and color), the
    /// first level of every [`LodGroup`](crate::render::LodGroup), every
    /// instance of the instance batches, and every point and spot light
    /// ([`add_lights_from`](Self::add_lights_from)). Meshes with lightmap
    /// coordinates get lightmaps; the others, and the instance batches,
    /// only block and bounce light (the probes light them). Skinned models
    /// and those with [`Unbaked`] are left out.
    ///
    /// The triangles and materials come from what `gfx` kept with
    /// `Graphics::keep_bake_sources`. After the bake, put the lightmaps on
    /// the entities with [`WorldBake::insert_lightmaps`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.keep_bake_sources(true);
    ///     let mut floor = ponko::render::MeshData::plane(4.0);
    ///     floor.generate_lightmap_uvs(2.0);
    ///     let stone = ctx.gfx.create_material(ponko::render::MaterialDesc::default());
    ///     let floor = ctx.gfx.create_mesh(&floor, stone);
    ///     ctx.world.spawn((ponko::d3::Transform::default(), ponko::render::Model::new(floor)));
    ///     let mut scene = ponko::render::LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
    ///     let added = scene.add_world(&mut ctx.world, &ctx.gfx).unwrap();
    ///     let settings = ponko::render::LightBakeSettings::default().with_samples(8).with_page_size(64);
    ///     let baked = ponko::render::bake_lighting(&scene, &settings).unwrap();
    ///     assert_eq!(added.insert_lightmaps(&baked, &mut ctx.world), 1);
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] when `gfx` keeps no mesh data
    /// (`Graphics::keep_bake_sources` is off).
    pub fn add_world(&mut self, world: &mut World, gfx: &impl BakeMeshes) -> Result<WorldBake, Error> {
        gfx.add_world_to(self, world)
    }

    /// Adds the glTF file at `path` placed by `transform` (the scene's
    /// root transform, as spawned): every node with a mesh that stays put
    /// (not a spawn point, prefab, hidden node, moving body or sensor; of a
    /// level of detail group, its first level), with its materials, and the
    /// file's point and spot lights. Meshes with a second UV set
    /// (`TEXCOORD_1`) get lightmaps; the others only block and bounce
    /// light. After the bake, put the lightmaps on the spawned scene with
    /// [`GltfBake::insert_lightmaps`].
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) -> Result<(), Error> {
    /// let mut scene = ponko::render::LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
    /// let added = scene.add_gltf(ctx, "levels/yard.glb", Mat4::IDENTITY)?;
    /// let baked = ponko::render::bake_lighting(&scene, &ponko::render::LightBakeSettings::default())?;
    /// let root = ctx.spawn_prefab("levels/yard.glb", vec3(0.0, 0.0, 0.0))?;
    /// added.insert_lightmaps(&baked, &mut ctx.world, root);
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`GltfScene::load`](crate::d3::GltfScene::load).
    pub fn add_gltf(&mut self, ctx: &impl BakeFiles, path: &str, transform: Mat4) -> Result<GltfBake, Error> {
        ctx.add_gltf_to(self, path, transform)
    }
}
