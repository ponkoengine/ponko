//! Built-in shapes: textures and meshes loaded by name without a file, and
//! the list of components a tool reads.

use ponko::assets::BUILT_IN_TEXTURES;
use ponko::prelude::*;

#[test]
fn built_in_textures_load_by_name_once() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        for name in BUILT_IN_TEXTURES {
            let texture = ctx.gfx.load_texture(name);
            assert_eq!(texture, ctx.gfx.load_texture(name), "{name}");
            assert_eq!((texture.width(), texture.height()), (128, 128), "{name}");
        }
        let missing = ctx.gfx.try_load_texture("shape:dodecahedron").unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
    });
}

#[test]
fn a_scene_with_a_built_in_texture_loads_and_saves_its_name() {
    let scene = serde_json::json!({
        "format": "ponko-world", "version": 1, "resources": {},
        "entities": [{ "entity": 0, "components": {
            "Transform2D": { "position": [3.0, 4.0] },
            "Sprite": { "texture": "shape:circle" },
        } }],
    });
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        ctx.world.load(&scene).unwrap_err();
        ctx.gfx.load_texture("shape:circle");
        ctx.world.load(&scene).unwrap();
        let saved = ctx.world.save().unwrap();
        assert_eq!(saved["entities"][0]["components"]["Sprite"]["texture"], "shape:circle");
    });
}

#[cfg(feature = "3d")]
#[test]
fn built_in_meshes_face_outwards_and_fit_their_bounds() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        for name in ponko::assets::BUILT_IN_MESHES {
            let mesh = ctx.gfx.load_mesh(name);
            assert_eq!(mesh, ctx.gfx.load_mesh(name), "{name}");
            let (center, radius) = ctx.gfx.mesh_bounds(mesh).unwrap();
            assert!(
                center.length() < 1e-3 && radius <= 1.01,
                "{name}: center {center}, radius {radius}"
            );
            let data = ctx.gfx.load_mesh_data(name);
            assert!(data.check().is_ok(), "{name}");
            for corners in data.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| data.positions[corners[i] as usize]);
                let normal = data.normals[corners[0] as usize];
                let face = (b - a).cross(c - a);
                assert!(face.dot(normal) > 0.0, "{name}: a face looks inwards");
            }
        }
        assert!(ctx.gfx.mesh_bounds(ponko::render::Mesh::NONE).is_none());
    });
}

#[test]
fn the_component_list_names_each_component_with_its_default() {
    let mut world = Game::new("t", 1, 1).run_headless(0);
    let entities = world.len();
    let list = ponko::reflect::component_list(&mut world);
    let component = |name: &str| {
        let all = list["components"].as_array().unwrap();
        all.iter().find(|c| c["name"] == name).unwrap().clone()
    };
    let transform = component("Transform2D");
    assert_eq!(transform["default"]["scale"], serde_json::json!([1.0, 1.0]));
    assert_eq!(transform["schema"]["type"], "object");
    assert_eq!(world.len(), entities, "it leaves nothing behind");
}
