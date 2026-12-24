//! Models as JSON, their meshes by the names of their files.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::Serialize;
use serde_json::Value;

use super::lod::{LodGroupJson, lod_group_from_json, lod_group_json};
use super::material::{
    MATERIALS, MaterialJson, MaterialNames, ModelMaterialsJson, model_material_from_json, model_material_json,
    model_materials_from_json, model_materials_json,
};
use super::names::Names;
use super::parts::{Part, share};
use super::{ByFile, add_by_file, asset_shapes, from_json, names_within, to_json};

/// The asset names of meshes loaded from files (`Graphics::load_mesh`), so
/// models are saved as `"mesh": "tree.glb"`. A resource of the game's world.
pub(crate) type MeshNames = Names<crate::render::Mesh>;

::inventory::submit! { Part::Shared(share::<MeshNames>) }

/// A [`Model`](crate::render::Model) as JSON: the mesh by its file name.
#[derive(Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ModelJson {
    pub(super) mesh: Option<String>,
    pub(super) color: crate::color::Color,
}

impl Default for ModelJson {
    fn default() -> Self {
        Self {
            mesh: None,
            color: crate::color::Color::WHITE,
        }
    }
}

/// `None` for a mesh made in code: it has no file to name, so the model
/// isn't saved (the rest of the entity is).
fn model_json(world: &World, m: &crate::render::Model) -> Option<Result<Value, String>> {
    let name = world.get_resource::<MeshNames>()?.name(m.mesh.id)?;
    let json = ModelJson {
        mesh: Some(name),
        color: m.color,
    };
    Some(to_json(&json))
}

fn model_from_json(world: &World, value: Value) -> Result<crate::render::Model, String> {
    let json: ModelJson = from_json(value)?;
    let name = json
        .mesh
        .ok_or("a model needs \"mesh\": a glTF file in assets/, like \"tree.glb\"")?;
    let mesh = world
        .get_resource::<MeshNames>()
        .and_then(|t| t.get(&name))
        .ok_or_else(|| format!("mesh \"{name}\" isn't loaded: ctx.gfx.load_mesh(\"{name}\") first"))?;
    Ok(crate::render::Model {
        mesh,
        color: json.color,
    })
}

#[derive(Describe, Serialize, serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct ShadowMeshJson {
    /// The model whose shadow it throws; none throws none.
    #[field(asset = "model")]
    pub(super) mesh: Option<String>,
}

fn shadow_mesh_json(world: &World, s: &crate::render::ShadowMesh) -> Option<Result<Value, String>> {
    let mesh = match s.0 {
        Some(mesh) => Some(world.get_resource::<MeshNames>()?.name(mesh.id)?),
        None => None,
    };
    Some(to_json(&ShadowMeshJson { mesh }))
}

fn shadow_mesh_from_json(world: &World, value: Value) -> Result<crate::render::ShadowMesh, String> {
    let json: ShadowMeshJson = from_json(value)?;
    let Some(name) = json.mesh else {
        return Ok(crate::render::ShadowMesh(None));
    };
    let mesh = world
        .get_resource::<MeshNames>()
        .and_then(|t| t.get(&name))
        .ok_or_else(|| format!("mesh \"{name}\" isn't loaded: ctx.gfx.load_mesh(\"{name}\") first"))?;
    Ok(crate::render::ShadowMesh(Some(mesh)))
}

/// Reflects [`Model`](crate::render::Model) as `"Model"`,
/// [`ShadowMesh`](crate::render::ShadowMesh) as `"ShadowMesh"` and
/// [`LodGroup`](crate::render::LodGroup) as `"LodGroup"`, their meshes saved by file
/// name (see [`MeshNames`]), and [`ModelMaterial`](crate::render::ModelMaterial) and
/// [`ModelMaterials`](crate::render::ModelMaterials), their materials saved by file
/// and name (see [`MaterialNames`]).
pub(crate) fn reflect_model(world: &mut World) {
    if world.get_resource::<MeshNames>().is_none() {
        world.insert_resource(MeshNames::default());
    }
    if world.get_resource::<MaterialNames>().is_none() {
        world.insert_resource(MaterialNames::default());
    }
    add_by_file(
        world,
        "Model",
        &ByFile::<_, ModelJson>::new(model_json, model_from_json),
    );
    add_by_file(
        world,
        "ShadowMesh",
        &ByFile::<_, ShadowMeshJson>::new(shadow_mesh_json, shadow_mesh_from_json),
    );
    let mut material = ByFile::<_, MaterialJson>::new(model_material_json, model_material_from_json);
    material.shape = Some(asset_shapes::model_material);
    add_by_file(world, "ModelMaterial", &material);
    let mut materials = ByFile::<_, ModelMaterialsJson>::new(model_materials_json, model_materials_from_json);
    materials.shape = Some(asset_shapes::model_materials);
    add_by_file(world, "ModelMaterials", &materials);
    add_by_file(
        world,
        "LodGroup",
        &ByFile::<_, LodGroupJson>::new(lod_group_json, lod_group_from_json),
    );
}

/// Every `"mesh"` named inside a `"LodGroup"` or a material anywhere in
/// `json`, for loading them first.
pub(crate) fn mesh_names_within(json: &Value, out: &mut Vec<String>) {
    names_within(json, &["LodGroup"], "mesh", out);
    names_within(json, &MATERIALS, "mesh", out);
}
