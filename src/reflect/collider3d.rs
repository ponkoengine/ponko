//! 3D colliders as JSON, a mesh by the file it was made from.

use std::collections::HashMap;

use ponko_ecs::World;
use serde_json::Value;

use super::parts::{Part, share};
use super::{ByFile, add_by_file, asset_shapes, check, from_json, to_json};

/// Collision meshes made from mesh files by loading scenes, with the
/// description they were made from (`{"file": "rock.glb", "scale": [1, 1,
/// 1], "convex": false}`), so their colliders are saved the same way. A
/// resource of the game's world.
#[derive(Clone, Default)]
pub(crate) struct ColliderFiles {
    pub(crate) by_mesh: HashMap<crate::physics3d_impl::CollisionMesh, Value>,
    pub(crate) by_file: HashMap<String, crate::physics3d_impl::CollisionMesh>,
    /// Those of files that aren't there: cubes.
    pub(crate) stand_ins: std::collections::HashSet<crate::physics3d_impl::CollisionMesh>,
}

::inventory::submit! { Part::Shared(share::<ColliderFiles>) }

/// A collider's mesh description as a lookup key: the same for every way
/// to write it (`scale` and `convex` left out or given as their defaults),
/// so a scene and [`Ctx::load_collision_mesh`](crate::ctx::Ctx::load_collision_mesh)
/// share one mesh.
pub(crate) fn collider_file_key(file: &Value) -> String {
    let (path, scale, convex) = collider_file_parts(file);
    format!("{path:?} {:?} {convex}", scale.to_array())
}

/// A mesh description's file, scale (one when left out) and convex flag
/// (false when left out). The file is `None` when it isn't a string.
pub(crate) fn collider_file_parts(file: &Value) -> (Option<&str>, glam::Vec3, bool) {
    let scale = match &file["scale"] {
        Value::Array(s) if s.len() == 3 => {
            glam::Vec3::from_array(std::array::from_fn(|i| s[i].as_f64().unwrap_or(1.0) as f32))
        }
        _ => glam::Vec3::ONE,
    };
    (file["file"].as_str(), scale, file["convex"].as_bool().unwrap_or(false))
}

/// Where a collider's JSON holds its mesh: `{"Mesh": ...}`, or the
/// `mesh` of `{"ScaledMesh": {"mesh": ..., "scale": [x, y, z]}}`.
fn collider_mesh_pointer(value: &Value) -> Option<&'static str> {
    ["/shape/Mesh", "/shape/ScaledMesh/mesh"]
        .into_iter()
        .find(|at| value.pointer(at).is_some())
}

/// A collider described by a mesh file, as JSON: its mesh's description
/// (also of a scaled mesh, whose `scale` sits beside it).
pub(crate) fn collider_file(value: &Value) -> Option<&Value> {
    value
        .pointer(collider_mesh_pointer(value)?)
        .filter(|m| m.get("file").is_some())
}

/// `None` for a collider of a mesh made in code: it has no file to name,
/// so the collider isn't saved (the rest of the entity is), as with a
/// model. A scaled mesh of a file is saved as that file's description and
/// its own scale: `{"ScaledMesh": {"mesh": {"file": "rock.glb"}, "scale":
/// [2, 2, 2]}}`.
pub(super) fn collider_json(world: &World, c: &crate::d3::Collider) -> Option<Result<Value, String>> {
    let file = |mesh| world.get_resource::<ColliderFiles>()?.by_mesh.get(&mesh);
    let shape = match c.shape {
        crate::d3::Shape::Mesh(mesh) => Some(serde_json::json!({ "Mesh": file(mesh)? })),
        crate::d3::Shape::ScaledMesh { mesh, scale } => Some(serde_json::json!({
            "ScaledMesh": { "mesh": file(mesh)?, "scale": scale.to_array() }
        })),
        _ => None,
    };
    let mut value = match to_json(c) {
        Ok(v) => v,
        Err(err) => return Some(Err(err)),
    };
    if let Some(shape) = shape {
        value["shape"] = shape;
    }
    Some(Ok(value))
}

/// A mesh collider (plain or scaled) names its mesh file; only loaded
/// files give a mesh.
fn collider_mesh_json(world: &World, value: &Value) -> Result<Option<crate::physics3d_impl::CollisionMesh>, String> {
    let Some(mesh) = collider_mesh_pointer(value).and_then(|at| value.pointer(at)) else {
        return Ok(None);
    };
    let Some(file) = collider_file(value) else {
        return Err(format!(
            "a mesh collider names its mesh file, like {{\"Mesh\": {{\"file\": \"rock.glb\"}}}}, not {mesh}"
        ));
    };
    world
        .get_resource::<ColliderFiles>()
        .and_then(|f| f.by_file.get(&collider_file_key(file)))
        .copied()
        .map(Some)
        .ok_or_else(|| format!("collision mesh {file} isn't loaded: load the scene with ctx.load_scene"))
}

/// The JSON with a named mesh replaced by the `null` that serde reads.
fn without_mesh_file(mut value: Value) -> Value {
    if collider_file(&value).is_some()
        && let Some(mesh) = collider_mesh_pointer(&value).and_then(|at| value.pointer_mut(at))
    {
        *mesh = Value::Null;
    }
    value
}

fn collider_from_json(world: &World, value: Value) -> Result<crate::d3::Collider, String> {
    let mesh = collider_mesh_json(world, &value)?;
    let mut collider: crate::d3::Collider = from_json(without_mesh_file(value))?;
    if let Some(mesh) = mesh {
        collider.shape = match collider.shape {
            crate::d3::Shape::ScaledMesh { scale, .. } => crate::d3::Shape::ScaledMesh { mesh, scale },
            _ => crate::d3::Shape::Mesh(mesh),
        };
    }
    Ok(collider)
}

/// Reflects [`Collider3D`](crate::d3::Collider) as `"Collider3D"`; a mesh
/// made from a file (by loading a scene) is saved by that file.
pub(crate) fn reflect_collider(world: &mut World) {
    if world.get_resource::<ColliderFiles>().is_none() {
        world.insert_resource(ColliderFiles::default());
    }
    let mut how = ByFile::<_, crate::d3::Collider>::new(collider_json, collider_from_json);
    how.shape = Some(asset_shapes::collider3d);
    how.check = |v| {
        if collider_mesh_pointer(v).is_some() && collider_file(v).is_none() {
            return Err("a mesh collider names its mesh file, like {\"Mesh\": {\"file\": \"rock.glb\"}}".into());
        }
        check::<crate::d3::Collider>(&without_mesh_file(v.clone()))
    };
    add_by_file(world, "Collider3D", &how);
}
