//! LOD groups as JSON, their meshes by the names of their files.

use ponko_ecs::World;
use serde::Serialize;
use serde_json::Value;

use super::model::MeshNames;
use super::{from_json, to_json};

/// A mesh's file name, or an error naming what to load first.
pub(super) fn mesh_by_name(world: &World, name: &str) -> Result<crate::render::Mesh, String> {
    world
        .get_resource::<MeshNames>()
        .and_then(|t| t.get(name))
        .ok_or_else(|| format!("mesh \"{name}\" isn't loaded: ctx.gfx.load_mesh(\"{name}\") first"))
}

/// A [`LodRenderer`](crate::render::LodRenderer) as JSON: the mesh by its file name.
#[derive(Serialize, serde::Deserialize)]
#[serde(rename = "LodRenderer", default, deny_unknown_fields)]
pub(super) struct LodRendererJson {
    pub(super) mesh: Option<String>,
    pub(super) offset: crate::d3::Transform,
    pub(super) color: crate::color::Color,
}

impl Default for LodRendererJson {
    fn default() -> Self {
        Self {
            mesh: None,
            offset: crate::d3::Transform::default(),
            color: crate::color::Color::WHITE,
        }
    }
}

#[derive(Serialize, serde::Deserialize, Default)]
#[serde(rename = "LodShadow", deny_unknown_fields)]
pub(super) enum LodShadowJson {
    #[default]
    Same,
    Casters(Vec<LodRendererJson>),
}

#[derive(Serialize, serde::Deserialize, Default)]
#[serde(rename = "LodLevel", default, deny_unknown_fields)]
pub(super) struct LodLevelJson {
    pub(super) screen_height: f32,
    pub(super) fade_width: f32,
    pub(super) renderers: Vec<LodRendererJson>,
    pub(super) shadow: LodShadowJson,
}

/// A [`LodGroup`](crate::render::LodGroup) as JSON, its meshes by file name.
#[derive(Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct LodGroupJson {
    pub(super) size: f32,
    pub(super) center: glam::Vec3,
    pub(super) levels: Vec<LodLevelJson>,
}

impl Default for LodGroupJson {
    fn default() -> Self {
        Self {
            size: 1.0,
            center: glam::Vec3::ZERO,
            levels: Vec::new(),
        }
    }
}

/// `None` if a mesh was made in code: it has no file to name, so the group
/// isn't saved (the rest of the entity is).
pub(super) fn lod_group_json(world: &World, g: &crate::render::LodGroup) -> Option<Result<Value, String>> {
    let names = world.get_resource::<MeshNames>()?;
    let renderers = |list: &[crate::render::LodRenderer]| -> Option<Vec<LodRendererJson>> {
        list.iter()
            .map(|r| {
                Some(LodRendererJson {
                    mesh: Some(names.name(r.mesh.id)?),
                    offset: r.offset,
                    color: r.color,
                })
            })
            .collect()
    };
    let mut levels = Vec::with_capacity(g.levels.len());
    for level in &g.levels {
        levels.push(LodLevelJson {
            screen_height: level.screen_height,
            fade_width: level.fade_width,
            renderers: renderers(&level.renderers)?,
            shadow: match &level.shadow {
                crate::render::LodShadow::Same => LodShadowJson::Same,
                crate::render::LodShadow::Casters(list) => LodShadowJson::Casters(renderers(list)?),
            },
        });
    }
    let json = LodGroupJson {
        size: g.size,
        center: g.center,
        levels,
    };
    Some(to_json(&json))
}

pub(super) fn lod_group_from_json(world: &World, value: Value) -> Result<crate::render::LodGroup, String> {
    let json: LodGroupJson = from_json(value)?;
    let renderers = |list: Vec<LodRendererJson>| -> Result<Vec<crate::render::LodRenderer>, String> {
        list.into_iter()
            .map(|r| {
                let name = r
                    .mesh
                    .ok_or("a LOD renderer needs \"mesh\": a glTF file in assets/, like \"tree.glb\"")?;
                Ok(crate::render::LodRenderer::new(mesh_by_name(world, &name)?)
                    .with_offset(r.offset)
                    .with_color(r.color))
            })
            .collect()
    };
    let mut levels = Vec::with_capacity(json.levels.len());
    for level in json.levels {
        levels.push(
            crate::render::LodLevel::new(level.screen_height, renderers(level.renderers)?)
                .with_fade(level.fade_width)
                .with_shadow(match level.shadow {
                    LodShadowJson::Same => crate::render::LodShadow::Same,
                    LodShadowJson::Casters(list) => crate::render::LodShadow::Casters(renderers(list)?),
                }),
        );
    }
    Ok(crate::render::LodGroup::new(json.size, levels).with_center(json.center))
}
