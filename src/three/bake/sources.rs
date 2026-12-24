//! What `src/three/bake/sources.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::bake::sources::*;
use std::sync::Arc;

use glam::Mat4;
use ponko_ecs::{Entity, World};

use super::{BakeModel, LightBakeScene, PartMaterial};
use crate::color::Color;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;
use crate::three::{LodGroup, MaterialDesc, MeshData, Model, ModelMaterial, ModelMaterials, Transform3D};

/// # Baked lighting: what a bake reads
impl Graphics {
    /// Keeps (`true`) or drops (`false`) a copy of every mesh's triangles,
    /// every material's description and every texture made from pixels
    /// (shrunk to 128 on a side; block-compressed KTX2 and DDS textures
    /// aren't kept) from now on, for
    /// [`LightBakeScene::add_world`] to bake a world's models from. Off by
    /// default: it costs as much CPU memory as the meshes. Turn it on
    /// before making or loading the level's meshes (files and glTF scenes
    /// included), bake, then turn it off.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.keep_bake_sources(true);
    ///     // ... load or make the level ...
    ///     ctx.gfx.keep_bake_sources(false);
    /// });
    /// ```
    pub fn keep_bake_sources(&mut self, keep: bool) {
        if !keep {
            self.files3d.bake_sources = None;
        } else if self.files3d.bake_sources.is_none() {
            self.files3d.bake_sources = Some(BakeSources::default());
        }
    }
}

impl BakeMeshes for Graphics {
    fn add_world_to(&self, scene: &mut LightBakeScene, world: &mut World) -> Result<WorldBake, Error> {
        let Some(sources) = self.files3d.bake_sources.as_ref() else {
            return Err(Error::new(
                ErrorKind::Invalid,
                "add_world: no mesh data was kept; call ctx.gfx.keep_bake_sources(true) before making or loading the level's meshes",
            ));
        };
        let assets = &self.assets3d;
        let mut out = WorldBake::default();
        let models: Vec<_> = world
            .query::<(
                Entity,
                &Transform3D,
                &Model,
                Option<&ModelMaterial>,
                Option<&ModelMaterials>,
                Option<&Unbaked>,
                Option<&super::super::ModelEmissive>,
            )>()
            .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
            .iter()
            .filter(|(_, _, m, _, _, unbaked, _)| unbaked.is_none() && assets.skin(m.mesh.id).is_none())
            .map(|(e, t, m, own, parts, _, emissive)| {
                let emissive = emissive.map_or(1.0, super::super::ModelEmissive::strength);
                (e, t.matrix(), *m, own.map(|o| o.0), parts.cloned(), emissive)
            })
            .collect();
        for (entity, matrix, model, own, parts, emissive) in models {
            let keys = assets.part_keys(model.mesh.slot());
            match sources.model(
                model.mesh.id,
                matrix,
                (model.color, emissive),
                own,
                parts.as_ref(),
                keys,
            ) {
                Some(m) => {
                    let lightmapped = m.lightmapped;
                    let index = scene.add(m);
                    if lightmapped {
                        out.entries.push((entity, index));
                    }
                }
                None => out.skipped.push(entity),
            }
        }
        let groups: Vec<_> = world
            .query::<(
                Entity,
                &Transform3D,
                &LodGroup,
                Option<&ModelMaterial>,
                Option<&ModelMaterials>,
                Option<&Unbaked>,
                Option<&super::super::ModelEmissive>,
            )>()
            .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
            .iter()
            .filter(|g| g.5.is_none())
            .map(|(e, t, g, own, parts, _, emissive)| {
                let emissive = emissive.map_or(1.0, super::super::ModelEmissive::strength);
                (e, t.matrix(), g.clone(), own.map(|o| o.0), parts.cloned(), emissive)
            })
            .collect();
        for (entity, matrix, group, own, parts, emissive) in groups {
            let Some(level) = group.levels.first() else { continue };
            let mut first = None;
            let mut any_lightmap = false;
            for r in &level.renderers {
                let at = matrix * r.offset.matrix();
                let model = if assets.skin(r.mesh.id).is_some() {
                    None
                } else {
                    let keys = assets.part_keys(r.mesh.slot());
                    sources.model(r.mesh.id, at, (r.color, emissive), own, parts.as_ref(), keys)
                };
                // A renderer whose mesh wasn't kept keeps its place in the
                // entries (renderer k reads entry first + k) with nothing.
                let model = model.unwrap_or_else(|| {
                    out.skipped.push(entity);
                    BakeModel::new(&MeshData::default(), Mat4::IDENTITY).with_lightmapped(false)
                });
                any_lightmap |= model.lightmapped;
                let index = scene.add(model);
                first.get_or_insert(index);
            }
            if let Some(first) = first
                && any_lightmap
            {
                out.entries.push((entity, first));
            }
        }
        for batch in assets.instance_batches.iter().flatten() {
            if batch.parent.is_some() {
                // An instance cell's row: its batch has its instances.
                continue;
            }
            let Some(level) = batch.levels.first() else { continue };
            for instance in &batch.instances {
                let emissive = instance.emissive();
                let mut matrix = Mat4::from_cols_array_2d(&instance.model);
                // The spare slots of its last row carry other things.
                matrix.x_axis.w = 0.0;
                matrix.y_axis.w = 0.0;
                matrix.z_axis.w = 0.0;
                matrix.w_axis.w = 1.0;
                let tint = batch.options.tint;
                if let Some(model) = sources.model(level.mesh.id, matrix, (tint, emissive), None, None, &[]) {
                    scene.add(model.with_lightmapped(false));
                }
            }
        }
        scene.add_lights_from(world);
        Ok(out)
    }
}

impl BakeFiles for crate::ctx::Ctx {
    fn add_gltf_to(&self, bake: &mut LightBakeScene, path: &str, transform: Mat4) -> Result<GltfBake, Error> {
        use crate::three::gltf;
        let scene = crate::d3::GltfScene::load(self, path)?;
        // Read again with the materials, which the scene doesn't keep.
        let bytes = self
            .assets
            .asset_sources
            .find(path)?
            .into_bytes()
            .map_err(|e| e.with_path(path))?;
        let sources = &self.assets.asset_sources;
        let loaded = gltf::load_nodes(
            path,
            &bytes,
            &mut |name| sources.read(name),
            &|_| false,
            gltf::GpuFormats::default(),
            &self.gfx.model_settings(path)?,
        )
        .map_err(|e| Error::decode(path, e))?;
        let nodes = &scene.nodes;
        let mut out = GltfBake {
            find: FindNode(Some(|world, root, path| {
                world.get::<crate::d3::GltfRoot>(root)?.entity(path)
            })),
            ..Default::default()
        };
        let add_node = |this: &mut LightBakeScene, i: usize| -> Option<usize> {
            let node = &nodes[i];
            let mesh = node.mesh.as_ref()?;
            let found = loaded.nodes.get(i)?;
            if loaded.motion.skin(i).is_some() {
                return None;
            }
            let mut model = BakeModel::new(mesh, transform * node.world.matrix());
            model.lightmapped = has_lightmap_uvs(mesh);
            for (range, material) in found.mesh.as_ref().map_or(&[][..], |m| &m.parts[..]) {
                let Some(m) = loaded.materials.get(*material) else {
                    continue;
                };
                let mut desc = MaterialDesc::default();
                desc.color = m.color;
                desc.emissive = m.emissive;
                desc.double_sided = m.double_sided;
                let mut part = PartMaterial::of(&desc, Color::WHITE);
                part.map = m
                    .image
                    .and_then(|i| loaded.images.get(i))
                    .filter(|image| !image.2.is_empty())
                    .and_then(|(w, h, rgba)| super::BakeTexture::from_rgba(*w, *h, rgba).ok())
                    .map(Arc::new);
                model = model.with_part(range.clone(), part);
            }
            let lightmapped = model.lightmapped;
            let index = this.add(model);
            lightmapped.then_some(index)
        };
        let in_group = |i: usize| nodes[i].parent.is_some_and(|p| !nodes[p].properties.lod.is_empty());
        for i in 0..nodes.len() {
            let p = &nodes[i].properties;
            let fixed = matches!(p.body, None | Some(crate::three::gltf_props::NodeBody::Fixed));
            if p.spawn.is_some() || p.prefab.is_some() || p.sensor || !fixed {
                continue;
            }
            if !p.lod.is_empty() {
                // A level of detail group: its first level, as the group's.
                let levels = crate::three::gltf_scene::lod_levels(
                    nodes.iter().map(|n| (n.parent, n.name.as_str(), n.is_drawn_shape())),
                    i,
                );
                if let Some(&first) = levels.first()
                    && let Some(index) = add_node(bake, first)
                {
                    out.nodes.push((nodes[i].path.clone(), index));
                }
                continue;
            }
            if p.hidden || in_group(i) || nodes[i].part_of.is_some() {
                continue;
            }
            if let Some(index) = add_node(bake, i) {
                out.nodes.push((nodes[i].path.clone(), index));
            }
        }
        for node in nodes {
            let Some(light) = &node.light else { continue };
            let at = transform * node.world.matrix() * light.transform.matrix();
            let position = at.transform_point3(glam::Vec3::ZERO);
            match &light.kind {
                crate::three::ModelLightKind::Point(l) => bake.add_point_light(position, l),
                crate::three::ModelLightKind::Spot(l) => {
                    let forward = at.transform_vector3(glam::Vec3::NEG_Z);
                    bake.add_spot_light(position, forward, l);
                }
                // The sun is the scene's Lighting, which the bake was made with.
                crate::three::ModelLightKind::Sun { .. } => {}
                _ => {}
            }
        }
        Ok(out)
    }
}
