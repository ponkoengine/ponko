//! The materials of models as JSON, by the file and the name in it.

use std::collections::HashMap;
use std::sync::Arc;

use ponko_ecs::World;
use serde::Serialize;
use serde_json::Value;

use super::parts::{Part, share};
use super::{from_json, to_json};

/// The components that name materials.
pub(crate) const MATERIALS: [&str; 2] = ["ModelMaterial", "ModelMaterials"];

/// The materials of meshes loaded from files (`Graphics::load_mesh`), so a
/// [`ModelMaterial`](crate::render::ModelMaterial) is saved as the file and the
/// material's name in it. One table shared by the world (a resource) and
/// the graphics service, like [`Names`].
#[derive(Default, Clone)]
pub(crate) struct MaterialNames(Arc<std::sync::Mutex<MaterialTable>>);

::inventory::submit! { Part::Shared(share::<MaterialNames>) }

#[derive(Default)]
struct MaterialTable {
    /// A material's file and its number in that file's list.
    by_id: HashMap<u32, (String, usize)>,
    /// Each file's materials, in the file's order, with their names
    /// (empty: unnamed).
    by_file: HashMap<String, Vec<(crate::render::Material, String)>>,
    /// Materials made of one image (`{ "texture": "bricks.png" }`), by
    /// the image's name, and the name of each.
    by_texture: HashMap<String, crate::render::Material>,
    texture_of: HashMap<u32, String>,
    /// Those of material files, by their paths.
    by_path: HashMap<String, crate::render::Material>,
    path_of: HashMap<u32, String>,
}

impl MaterialNames {
    fn table(&self) -> std::sync::MutexGuard<'_, MaterialTable> {
        // A panic while holding the lock leaves the maps as they were.
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Records the materials of mesh file `file`.
    pub(crate) fn add(&self, file: &str, materials: impl Iterator<Item = (crate::render::Material, String)>) {
        let list: Vec<_> = materials.collect();
        let mut table = self.table();
        for (i, (material, _)) in list.iter().enumerate() {
            // A material shared by two files keeps its first name.
            table.by_id.entry(material.id).or_insert_with(|| (file.to_string(), i));
        }
        table.by_file.insert(file.to_string(), list);
    }

    /// Every material of the mesh files loaded so far: file, number in the
    /// file, name (empty: unnamed), by file then number.
    pub(crate) fn list(&self) -> Vec<(String, usize, String)> {
        let table = self.table();
        let mut out: Vec<(String, usize, String)> = table
            .by_file
            .iter()
            .flat_map(|(file, list)| {
                list.iter()
                    .enumerate()
                    .map(move |(i, (_, name))| (file.clone(), i, name.clone()))
            })
            .collect();
        out.sort();
        out
    }

    /// Forgets mesh file `file` (it was unloaded), so a scene naming its
    /// materials says it isn't loaded.
    pub(crate) fn forget_file(&self, file: &str) {
        let mut table = self.table();
        if let Some(list) = table.by_file.remove(file) {
            for (material, _) in list {
                table.by_id.remove(&material.id);
            }
        }
    }

    /// Forgets freed material `id`.
    pub(crate) fn remove(&self, id: u32) {
        let mut table = self.table();
        table.by_id.remove(&id);
        for list in table.by_file.values_mut() {
            list.retain(|(m, _)| m.id != id);
        }
        if let Some(texture) = table.texture_of.remove(&id) {
            table.by_texture.remove(&texture);
        }
        if let Some(path) = table.path_of.remove(&id) {
            table.by_path.remove(&path);
        }
    }

    /// Records `material`, made of material file `path`.
    pub(crate) fn add_file(&self, path: &str, material: crate::render::Material) {
        let mut table = self.table();
        table.by_path.insert(path.to_string(), material);
        table.path_of.insert(material.id, path.to_string());
    }

    /// Records `material`, made of image `texture` alone, so a
    /// [`ModelMaterial`](crate::render::ModelMaterial) of it is saved as
    /// `{ "texture": .. }`.
    pub(crate) fn add_texture(&self, texture: &str, material: crate::render::Material) {
        let mut table = self.table();
        table.by_texture.insert(texture.to_string(), material);
        table.texture_of.insert(material.id, texture.to_string());
    }

    /// The material made of image `texture` alone, if one was made.
    pub(crate) fn textured(&self, texture: &str) -> Option<crate::render::Material> {
        self.table().by_texture.get(texture).copied()
    }

    /// How `material` is written in a scene file, if it came from a file:
    /// by its name when the file has that name once, else by its number;
    /// a material file's by that file, and a material of one image by the
    /// image.
    fn named(&self, material: crate::render::Material) -> Option<MaterialJson> {
        let table = self.table();
        if let Some(file) = table.path_of.get(&material.id) {
            return Some(MaterialJson {
                file: Some(file.clone()),
                ..MaterialJson::default()
            });
        }
        if let Some(texture) = table.texture_of.get(&material.id) {
            return Some(MaterialJson {
                texture: Some(texture.clone()),
                ..MaterialJson::default()
            });
        }
        let (file, _) = table.by_id.get(&material.id)?;
        let list = table.by_file.get(file)?;
        let at = list.iter().position(|(m, _)| *m == material)?;
        let name = &list[at].1;
        let unique = !name.is_empty() && list.iter().filter(|(_, n)| n == name).count() == 1;
        Some(MaterialJson {
            mesh: Some(file.clone()),
            material: Some(if unique {
                MaterialRef::Name(name.clone())
            } else {
                MaterialRef::Index(at)
            }),
            ..MaterialJson::default()
        })
    }

    /// The material a scene file names, or an error saying what's missing.
    fn find(&self, json: &MaterialJson) -> Result<crate::render::Material, String> {
        let table = self.table();
        let (file, material) = match json {
            MaterialJson {
                file: Some(file),
                texture: None,
                mesh: None,
                material: None,
            } => {
                return table
                    .by_path
                    .get(file)
                    .copied()
                    .ok_or_else(|| format!("material \"{file}\" isn't loaded: ctx.load_material(\"{file}\") first"));
            }
            MaterialJson {
                texture: Some(texture),
                mesh: None,
                material: None,
                file: None,
            } => {
                return table.by_texture.get(texture).copied().ok_or_else(|| {
                    format!("no material of image \"{texture}\" was made: load the scene or prefab naming it, which makes it")
                });
            }
            MaterialJson {
                mesh: Some(file),
                material: Some(material),
                texture: None,
                file: None,
            } => (file, material),
            _ => {
                return Err(
                    "a material is a material file (\"file\" alone), an image (\"texture\" alone) or one of a model \
                            (\"mesh\" and \"material\")"
                        .into(),
                );
            }
        };
        let list = table
            .by_file
            .get(file)
            .ok_or_else(|| format!("mesh \"{file}\" isn't loaded: ctx.gfx.load_mesh(\"{file}\") first"))?;
        let found = match material {
            MaterialRef::Name(name) => list.iter().find(|(_, n)| n == name),
            MaterialRef::Index(i) => list.get(*i),
        };
        found.map(|(m, _)| *m).ok_or_else(|| {
            let names: Vec<_> = list.iter().map(|(_, n)| format!("\"{n}\"")).collect();
            let wanted = match material {
                MaterialRef::Name(name) => format!("\"{name}\""),
                MaterialRef::Index(i) => i.to_string(),
            };
            format!(
                "mesh \"{file}\" has no material {wanted}: it has {} ({})",
                list.len(),
                names.join(", ")
            )
        })
    }
}

/// A material: of a material file (`{ "file": "materials/stone.json" }`),
/// of one image (`{ "texture": "bricks.png" }`), or one of a model
/// (`{ "mesh": "rocks.glb", "material": "Wet" }`, or its number in the file
/// instead of the name).
#[derive(Serialize, serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct MaterialJson {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mesh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) material: Option<MaterialRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) texture: Option<String>,
}

#[derive(Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum MaterialRef {
    Name(String),
    Index(usize),
}

/// `None` for a material made in code: it has no file to name, so the
/// override isn't saved (the rest of the entity is).
pub(super) fn model_material_json(world: &World, m: &crate::render::ModelMaterial) -> Option<Result<Value, String>> {
    let json = world.get_resource::<MaterialNames>()?.named(m.0)?;
    Some(to_json(&json))
}

pub(super) fn model_material_from_json(world: &World, value: Value) -> Result<crate::render::ModelMaterial, String> {
    let json: MaterialJson = from_json(value)?;
    let names = world.get_resource::<MaterialNames>();
    let material = names.map_or_else(|| MaterialNames::default().find(&json), |n| n.find(&json))?;
    Ok(crate::render::ModelMaterial(material))
}

/// [`ModelMaterials`](crate::render::ModelMaterials) as JSON: `{ "parts": [{ "part":
/// "Glass", "file": "materials/frosted.json" }] }`.
#[derive(Serialize, serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelMaterialsJson {
    pub(super) parts: Vec<PartMaterialJson>,
}

/// A part of the model, and the keys of its [`MaterialJson`].
#[derive(Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PartMaterialJson {
    pub(super) part: MaterialRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mesh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) material: Option<MaterialRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) texture: Option<String>,
}

/// `None` when one of its materials was made in code: a list saved in part
/// would draw something else when loaded.
pub(super) fn model_materials_json(world: &World, m: &crate::render::ModelMaterials) -> Option<Result<Value, String>> {
    use crate::render::ModelPart;
    let names = world.get_resource::<MaterialNames>()?;
    let parts = m
        .parts()
        .map(|(part, material)| {
            let named = names.named(material)?;
            Some(PartMaterialJson {
                part: match part {
                    ModelPart::Number(number) => MaterialRef::Index(number),
                    ModelPart::Name(name) => MaterialRef::Name(name),
                },
                file: named.file,
                mesh: named.mesh,
                material: named.material,
                texture: named.texture,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(to_json(&ModelMaterialsJson { parts }))
}

pub(super) fn model_materials_from_json(world: &World, value: Value) -> Result<crate::render::ModelMaterials, String> {
    use crate::render::ModelPart;
    let json: ModelMaterialsJson = from_json(value)?;
    let none = MaterialNames::default();
    let names = world.get_resource::<MaterialNames>().unwrap_or(&none);
    let parts = json
        .parts
        .into_iter()
        .map(|p| {
            let part = match p.part {
                MaterialRef::Name(name) => ModelPart::Name(name),
                MaterialRef::Index(number) => ModelPart::Number(number),
            };
            let named = MaterialJson {
                file: p.file,
                mesh: p.mesh,
                material: p.material,
                texture: p.texture,
            };
            Ok((part, names.find(&named)?))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(crate::render::ModelMaterials::new(&parts))
}
