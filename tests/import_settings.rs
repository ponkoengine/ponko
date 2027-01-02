//! What an `import.json` says of images, sounds and models holds when they
//! are loaded by name, and follows the file while the game runs.
#![cfg(all(feature = "physics3d", feature = "audio"))]

mod common;

use std::rc::Rc;

use ponko::assets::MemorySource;
use ponko::d3::{Collider, RigidBody, Shape, Transform};
use ponko::prelude::*;
use ponko::render::Model;
use serde_json::{Value, json};

/// A file of settings with these entries.
fn import(files: Value) -> String {
    json!({ "format": "ponko-import", "version": 1, "files": files }).to_string()
}

/// A tower, 100 by 100 and 200 high along Z, on one joint that its clip
/// "Take 001" lifts by 100 within two seconds, as a program that counts in
/// centimeters writes it. Its corners are stored `shrunk` times as small, for
/// its joint to put right.
fn tower(shrunk: f32) -> Vec<u8> {
    let corners: [[f32; 3]; 4] = [[0.0; 3], [100.0, 0.0, 0.0], [0.0, 100.0, 0.0], [0.0, 0.0, 200.0]];
    let corners = corners.map(|corner| corner.map(|v| v / shrunk));
    let mut bytes: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut add = |kind: &str, component: u32, count: usize, data: Vec<u8>| {
        views.push(json!({ "buffer": 0, "byteOffset": bytes.len(), "byteLength": data.len() }));
        accessors.push(json!({ "bufferView": views.len() - 1, "componentType": component,
            "count": count, "type": kind }));
        bytes.extend(data);
        accessors.len() - 1
    };
    let floats = |values: &[f32]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let at = add("VEC3", 5126, 4, floats(corners.as_flattened()));
    let faces = [0u32, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3].map(u32::to_le_bytes);
    let faces = add("SCALAR", 5125, 12, faces.as_flattened().to_vec());
    let bones = add("VEC4", 5121, 4, vec![0; 16]);
    let weights = add("VEC4", 5126, 4, floats([[1.0, 0.0, 0.0, 0.0]; 4].as_flattened()));
    let times = add("SCALAR", 5126, 2, floats(&[0.0, 2.0]));
    let lifts = add("VEC3", 5126, 2, floats(&[0.0, 0.0, 0.0, 0.0, 0.0, 100.0]));
    let bind = Mat4::from_scale(Vec3::splat(shrunk));
    let binds = add("MAT4", 5126, 1, floats(&bind.to_cols_array()));
    accessors[at]["min"] = json!([0.0, 0.0, 0.0]);
    accessors[at]["max"] = json!([100.0 / shrunk, 100.0 / shrunk, 200.0 / shrunk]);
    accessors[times]["min"] = json!([0.0]);
    accessors[times]["max"] = json!([2.0]);
    let json = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [{ "name": "Tower", "mesh": 0, "skin": 0 }, { "name": "Root" }],
        "skins": [{ "joints": [1], "inverseBindMatrices": binds }],
        "meshes": [{ "primitives": [{ "indices": faces,
            "attributes": { "POSITION": at, "JOINTS_0": bones, "WEIGHTS_0": weights } }] }],
        "animations": [{ "name": "Take 001",
            "channels": [{ "sampler": 0, "target": { "node": 1, "path": "translation" } }],
            "samplers": [{ "input": times, "output": lifts }] }],
        "buffers": [{ "byteLength": bytes.len() }],
        "bufferViews": views,
        "accessors": accessors,
    });
    let mut text = json.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend((28 + text.len() as u32 + bytes.len() as u32).to_le_bytes());
    for (kind, chunk) in [(b"JSON", &text), (b"BIN\0", &bytes)] {
        glb.extend((chunk.len() as u32).to_le_bytes());
        glb.extend(kind);
        glb.extend(chunk);
    }
    glb
}

fn near(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 0.01, "{a} instead of {b}");
}

#[test]
fn a_model_is_the_size_its_settings_say_with_its_clips_and_its_collider() {
    let settings = import(json!({
        "**/*.glb": { "scale": 0.01, "up": "z" },
        "figure.glb": { "collider": "hull" },
        "tower.glb": { "collider": "box", "clips": {
            "rise": { "from": "Take 001", "start": 0.5, "end": 1.5, "once": true, "events": { "0.5": "creak" } },
            "gone": { "from": "Take 002", "start": 0.0, "end": 1.0 }
        } }
    }));
    let source = MemorySource::new("towers")
        .with("props/tower.glb", tower(1.0))
        .with("props/figure.glb", tower(50.0))
        .with("props/import.json", settings);
    let game = Game::new("t", 1, 1).physics3d(Vec3::ZERO);
    game.sim_system(|ctx: &mut Ctx| {
        // The first tick sees the bodies of the second.
        if ctx.time.sim_tick() == 1 {
            let down = |ctx: &Ctx, x: f32| {
                let ray = ctx
                    .physics3d
                    .cast_ray(vec3(x, 50.0, -0.5), Vec3::NEG_Y, 100.0, Default::default());
                ray.map(|hit| hit.point.y)
            };
            let top = down(ctx, 0.5).expect("the tower is solid");
            assert!((top - 2.0).abs() < 0.01, "{top}");
            let top = down(ctx, 101.0).expect("the one that is twice as large too");
            assert!((top - 4.0).abs() < 0.01, "{top}");
            assert!(down(ctx, 201.0).is_none(), "one with its own collider keeps it");
            let slope = down(ctx, 300.2).expect("a figure is as large as it stands");
            assert!(slope > 0.1 && slope < 2.0, "{slope}");
        }
    })
    .run_headless_with(3, move |ctx| {
        ctx.assets.add_source(source);
        let mesh = ctx.gfx.load_mesh("props/tower.glb");
        let (middle, _) = ctx.gfx.mesh_bounds(mesh).unwrap();
        near(middle, vec3(0.5, 1.0, -0.5));

        // One object of the file, by its name.
        let part = ctx.gfx.load_mesh("props/tower.glb#Tower");
        near(ctx.gfx.mesh_bounds(part).unwrap().0, middle);
        let none = ctx.gfx.try_load_mesh("props/tower.glb#Door").unwrap_err().to_string();
        assert!(none.contains("it has: Tower"), "{none}");

        let skeleton = ctx.gfx.load_skeleton("props/tower.glb");
        let posed = ctx.gfx.try_load_posed_mesh_data("props/tower.glb", &skeleton).unwrap();
        let high = posed.positions.iter().copied().reduce(Vec3::max).unwrap();
        near(high, vec3(1.0, 2.0, 0.0));

        let clips = ctx.gfx.load_clips("props/tower.glb");
        let rise = clips
            .iter()
            .find(|c| c.name() == "rise")
            .expect("a clip cut out of another");
        assert!((rise.duration() - 1.0).abs() < 1e-4 && !rise.is_looping());
        assert_eq!(&*rise.events()[0].name, "creak");
        assert!(clips.iter().any(|c| c.name() == "Take 001" && c.is_looping()));
        assert!(clips.iter().all(|c| c.name() != "gone"));

        ctx.world.spawn((Transform::default(), Model::new(mesh)));
        let mut large = Transform::at(vec3(100.0, 0.0, 0.0));
        large.scale = Vec3::splat(2.0);
        ctx.world.spawn((large, Model::new(mesh)));
        let own = (
            Transform::at(vec3(200.0, 0.0, 0.0)),
            Model::new(mesh),
            Collider::sphere(0.1),
        );
        ctx.world.spawn(own);
        let figure = ctx.gfx.load_mesh("props/figure.glb");
        ctx.world
            .spawn((Transform::at(vec3(300.0, 0.0, 0.0)), Model::new(figure)));
    });
}

/// A triangle for each of these materials, its corners in `corners.bin`.
fn plant(materials: Value) -> Vec<u8> {
    let count = materials.as_array().map_or(0, Vec::len);
    let face = |i: usize| json!({ "attributes": { "POSITION": 0 }, "material": i });
    let faces: Vec<Value> = (0..count).map(face).collect();
    let json = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": faces }],
        "materials": materials,
        "buffers": [{ "byteLength": 36, "uri": "corners.bin" }],
        "bufferViews": [{ "buffer": 0, "byteLength": 36 }],
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0] }],
    });
    json.to_string().into_bytes()
}

#[test]
fn a_tree_moves_in_the_wind_and_its_leaves_let_light_through() {
    let bark = json!([{ "name": "bark" }]);
    let leaves = json!([{ "name": "leaves", "alphaMode": "MASK" }]);
    let settings = import(json!({
        "trees/*.gltf": { "sway": 1.0 },
        "trees/shrub.gltf": { "sway": 2.0, "light_through": 0.2 },
        "trees/wrong.gltf": { "light_through": 2.0 }
    }));
    let corners = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f32::to_le_bytes);
    let source = MemorySource::new("plants")
        .with("corners.bin", corners.as_flattened().to_vec())
        .with("trees/corners.bin", corners.as_flattened().to_vec())
        .with("trees/bark.gltf", plant(bark.clone()))
        .with("trees/leaves.gltf", plant(leaves.clone()))
        .with("trees/shrub.gltf", plant(leaves.clone()))
        .with("trees/wrong.gltf", plant(leaves.clone()))
        .with("paper.gltf", plant(leaves))
        .with("import.json", settings);
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        ctx.assets.add_source(source);
        let mut of = |name: &str| {
            let mesh = ctx.gfx.load_mesh(name);
            let desc = ctx.gfx.mesh_material(mesh).and_then(|m| ctx.gfx.material_desc(m));
            desc.map(|d| (d.sway, d.light_through)).expect("it has a material")
        };
        assert_eq!(of("trees/bark.gltf"), (1.0, 0.0), "bark is thick");
        assert_eq!(of("trees/leaves.gltf"), (1.0, 0.5));
        assert_eq!(of("trees/shrub.gltf"), (2.0, 0.2));
        assert_eq!(of("paper.gltf"), (0.0, 0.0), "nothing is said of it");
        let wrong = ctx.gfx.try_load_mesh("trees/wrong.gltf").unwrap_err().to_string();
        assert!(wrong.contains("light_through") && wrong.contains("0 to 1"), "{wrong}");
    });
}

#[test]
fn a_sound_has_the_ends_the_volume_and_the_loop_its_settings_say() {
    let mut wav = b"RIFF".to_vec();
    wav.extend(2036u32.to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(1000u32.to_le_bytes());
    wav.extend(2000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(2000u32.to_le_bytes());
    wav.resize(wav.len() + 2000, 0);
    let settings = import(
        json!({ "steps/*.wav": { "volume": 0.5, "vary": 0.1, "trim": [0.25, 0.75] },
        "wrong.wav": { "scale": 2.0 } }),
    );
    let source = MemorySource::new("sounds")
        .with("steps/1.wav", wav.clone())
        .with("wrong.wav", wav)
        .with("import.json", settings);
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        ctx.assets.add_source(source);
        let step = ctx.audio.load_sound("steps/1.wav");
        assert!((step.seconds() - 0.5).abs() < 0.01, "{}", step.seconds());
        let wrong = ctx.audio.try_load_sound("wrong.wav").unwrap_err().to_string();
        assert!(wrong.contains("import.json") && wrong.contains("scale"), "{wrong}");
    });
}

#[test]
fn settings_saved_while_the_game_runs_reach_what_is_loaded() {
    let folder = common::TempAsset::new("import");
    std::fs::create_dir_all(folder.path()).unwrap();
    let write = |name: &str, bytes: &[u8]| std::fs::write(folder.path().join(name), bytes).unwrap();
    write("tower.glb", &tower(1.0));
    write(
        "import.json",
        import(json!({ "tower.glb": { "scale": 0.01 } })).as_bytes(),
    );
    let name = format!("{}/tower.glb", folder.name());
    let settings = folder.path().join("import.json");
    let tall = |ctx: &Ctx, mesh| ctx.gfx.mesh_bounds(mesh).unwrap().0.length();
    let was = Rc::new(std::cell::Cell::new(None));
    let mesh = was.clone();
    let looked = Rc::new(std::cell::Cell::new(false));
    let look = looked.clone();
    Game::new("t", 1, 1)
        .physics3d(Vec3::ZERO)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let (mesh, before): (_, f32) = was.get().unwrap();
            let solid = |ctx: &mut Ctx| {
                let mut found = ctx.world.query::<(&Collider, &RigidBody)>();
                found.iter().map(|(c, _)| c.shape).next()
            };
            match ctx.time.sim_tick() {
                2 => {
                    assert_eq!(solid(ctx), None);
                    let now = json!({ "tower.glb": { "scale": 0.02, "collider": "hull" } });
                    common::reload::rewrite(&settings, import(now));
                }
                5 => {
                    assert!((tall(ctx, mesh) - 2.0 * before).abs() < 0.01);
                    assert!(matches!(solid(ctx), Some(Shape::Mesh(_))));
                    look.set(true);
                }
                _ => {}
            }
        })
        .run_headless_with(8, move |ctx| {
            let loaded = ctx.gfx.load_mesh(&name);
            ctx.world.spawn((Transform::default(), Model::new(loaded)));
            mesh.set(Some((loaded, tall(ctx, loaded))));
        });
    std::fs::remove_dir_all(folder.path()).unwrap();
    assert!(looked.get());
}

#[test]
fn an_image_larger_than_its_limit_is_made_smaller_and_shown_as_large() {
    let mut png = std::io::Cursor::new(Vec::new());
    let image = image::RgbaImage::from_pixel(256, 64, image::Rgba([255; 4]));
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let source = MemorySource::new("images").with("wall.png", png.into_inner()).with(
        "import.json",
        import(json!({ "wall.png": { "limit": 64, "filter": "nearest" } })),
    );
    Game::new("t", 1, 1).run_headless_with(0, move |ctx| {
        ctx.assets.add_source(source);
        let wall = ctx.gfx.load_texture("wall.png");
        assert_eq!(ctx.gfx.texture_size(wall), vec2(256.0, 64.0));
    });
}
