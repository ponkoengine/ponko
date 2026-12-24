//! Levels that name their baked light: `Ctx::bake_level`, the look's
//! `"baked"` and `"baked_on"`, and what says that a bake is out of date.
#![cfg(all(feature = "3d", feature = "physics3d"))]

use ponko::assets::AssetSource;
use ponko::prelude::*;
use ponko::render::{BakedLighting, GraphicsQuality, Lightmapped, Model, Unbaked};
use std::sync::{Arc, Mutex};

/// A floor with lightmap coordinates, a wall, a door that moves, a sign on it.
const LEVEL: &str = r##"{ "format": "ponko-world", "version": 1,
  "resources": { "LevelLook": { "based_on": "look:sunny_day", "baked": "a.lit", "baked_on": "low" } },
  "entities": [
    { "entity": 0, "components": { "EntityName": "Floor", "Transform3D": { "position": [0, 0, 0] },
      "Model": { "mesh": "floor.gltf" } } },
    { "entity": 1, "components": { "EntityName": "Wall",
      "Transform3D": { "position": [0, 1, 0], "scale": [1, 2, 4] }, "Model": { "mesh": "shape:cube" } } },
    { "entity": 2, "components": { "EntityName": "Door", "Transform3D": { "position": [3, 1, 0] },
      "Model": { "mesh": "shape:cube" }, "RigidBody3D": { "kind": "Kinematic" } } },
    { "entity": 3, "components": { "EntityName": "Sign",
      "Attached3D": { "to": 2, "offset": { "position": [0, 1, 0] } }, "Model": { "mesh": "shape:cube" } } } ] }"##;

#[derive(Clone, Default)]
struct Files(Arc<Mutex<std::collections::HashMap<String, Vec<u8>>>>);

impl Files {
    fn put(&self, name: &str, bytes: impl Into<Vec<u8>>) {
        self.0.lock().unwrap().insert(name.into(), bytes.into());
    }
}

impl AssetSource for Files {
    fn id(&self) -> &str {
        "test"
    }
    fn contains(&self, name: &str) -> bool {
        self.0.lock().unwrap().contains_key(name)
    }
    fn read(&self, name: &str) -> Result<Vec<u8>, ponko::error::Error> {
        let files = self.0.lock().unwrap();
        let missing = || std::io::Error::from(std::io::ErrorKind::NotFound).into();
        files.get(name).cloned().ok_or_else(missing)
    }
}

/// A 6 m square with lightmap coordinates.
fn floor() -> (String, Vec<u8>) {
    let corners = [[-3.0, 3.0], [3.0, 3.0], [3.0, -3.0], [-3.0, -3.0f32]];
    let positions = corners.iter().flat_map(|c| [c[0], 0.0, c[1]]);
    let normals = corners.iter().flat_map(|_| [0.0, 1.0, 0.0]);
    let uvs = corners.iter().flat_map(|c| [c[0] / 6.0 + 0.5, c[1] / 6.0 + 0.5]);
    let numbers = positions.chain(normals).chain(uvs.clone()).chain(uvs);
    let mut bin: Vec<u8> = numbers.flat_map(f32::to_le_bytes).collect();
    bin.extend([0u16, 1, 2, 0, 2, 3].into_iter().flat_map(u16::to_le_bytes));
    let gltf = r#"{ "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }],
      "nodes": [{ "mesh": 0 }],
      "meshes": [{ "primitives": [{ "indices": 4, "attributes":
        { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TEXCOORD_1": 3 } }] }],
      "buffers": [{ "uri": "floor.bin", "byteLength": 172 }],
      "bufferViews": [
        { "buffer": 0, "byteOffset": 0, "byteLength": 48 }, { "buffer": 0, "byteOffset": 48, "byteLength": 48 },
        { "buffer": 0, "byteOffset": 96, "byteLength": 32 }, { "buffer": 0, "byteOffset": 128, "byteLength": 32 },
        { "buffer": 0, "byteOffset": 160, "byteLength": 12 }],
      "accessors": [
        { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-3, 0, -3], "max": [3, 0, 3] },
        { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" },
        { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2" },
        { "bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC2" },
        { "bufferView": 4, "componentType": 5123, "count": 6, "type": "SCALAR" }] }"#;
    (gltf.into(), bin)
}

fn bake(files: &Files) -> BakedLighting {
    let mut baked = None;
    Game::new("Bake", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(files.clone());
        baked = Some(ctx.bake_level("a.json").unwrap());
        // What moves isn't in it, nor what hangs on that.
        let left_out: Vec<Entity> = ctx.world.query::<(Entity, &Unbaked)>().iter().map(|(e, _)| e).collect();
        let name = |&e: &Entity| ctx.world.get_json(e, "EntityName").unwrap();
        let mut left_out: Vec<String> = left_out.iter().map(|e| name(e).as_str().unwrap().into()).collect();
        left_out.sort();
        assert_eq!(left_out, ["Door", "Sign"]);
    });
    baked.unwrap()
}

/// How many models have a lightmap, and what is wrong with the look, with
/// the level loaded at `quality`.
fn load(files: &Files, quality: GraphicsQuality) -> (usize, Vec<String>) {
    let mut out = (0, Vec::new());
    Game::new("Play", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(files.clone());
        ctx.scene3d.set_quality(quality);
        ctx.load_scene("a.json").unwrap();
        let count = ctx.world.query::<(&Lightmapped, &Model)>().iter().count();
        out = (count, ctx.look_problems().to_vec());
    });
    out
}

#[test]
fn a_level_shows_the_bake_its_look_names_and_says_when_it_is_old() {
    let files = Files::default();
    files.put("a.json", LEVEL);
    let (gltf, bin) = floor();
    files.put("floor.gltf", gltf);
    files.put("floor.bin", bin);
    let baked = bake(&files);
    files.put("a.lit", baked.to_bytes());
    assert_eq!(load(&files, GraphicsQuality::Low), (1, vec![]));
    assert_eq!(load(&files, GraphicsQuality::High), (0, vec![]));
    files.put("a.json", LEVEL.replace("[0, 1, 0], \"scale\"", "[1, 1, 0], \"scale\""));
    let (_, problems) = load(&files, GraphicsQuality::Low);
    assert!(
        problems.len() == 1 && problems[0].contains("ponko bake a.json"),
        "{problems:?}"
    );
}
