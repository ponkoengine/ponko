//! Models loaded with `load_mesh` and its neighbours follow their file while
//! the game runs, under the handles the game holds.
#![cfg(feature = "3d")]

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ponko::anim::{AnimationClip, Skeleton};
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::render::{Material, Mesh, MeshLevels, Model};
use serde_json::{Value, json};

/// A folder in `assets/` of its own, gone with it.
struct Folder(common::TempAsset);

impl Folder {
    fn new() -> Self {
        let folder = common::TempAsset::new("model");
        std::fs::create_dir_all(folder.path()).unwrap();
        Folder(folder)
    }

    fn name(&self, file: &str) -> String {
        format!("{}/{file}", self.0.name())
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join(file)
    }

    fn png(&self, file: &str, rgba: [u8; 4]) {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba(rgba));
        image.save(self.path(file)).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.path());
    }
}

/// Buffer and JSON of a glTF file as it is put together.
struct Gltf {
    bytes: Vec<u8>,
    json: Value,
}

impl Gltf {
    /// A square on the ground of half size `half`, drawn with material 0,
    /// whose picture is `skin.png` beside it.
    fn floor(half: f32) -> Self {
        let mut file = Gltf {
            bytes: Vec::new(),
            json: json!({
                "asset": { "version": "2.0" },
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [{ "name": "Floor", "mesh": 0 }],
                "meshes": [{ "primitives": [{ "attributes": {}, "material": 0 }] }],
                "materials": [{ "name": "paint", "pbrMetallicRoughness": {
                    "baseColorTexture": { "index": 0 }, "roughnessFactor": 0.5 } }],
                "textures": [{ "source": 0 }],
                "images": [{ "uri": "skin.png" }],
                "bufferViews": [], "accessors": []
            }),
        };
        file.square(0, half);
        let indices = file.accessor(
            "SCALAR",
            5125,
            6,
            [0u32, 2, 1, 1, 2, 3].map(u32::to_le_bytes).as_flattened(),
        );
        file.json["meshes"][0]["primitives"][0]["indices"] = json!(indices);
        file
    }

    /// Gives mesh `mesh` the corners of a square of half size `half`.
    fn square(&mut self, mesh: usize, half: f32) {
        let corners = [
            [-half, 0.0, -half],
            [half, 0.0, -half],
            [-half, 0.0, half],
            [half, 0.0, half],
        ];
        let at = self.floats("VEC3", 4, corners.as_flattened());
        self.json["accessors"][at]["min"] = json!(corners[0]);
        self.json["accessors"][at]["max"] = json!(corners[3]);
        self.json["meshes"][mesh]["primitives"][0]["attributes"]["POSITION"] = json!(at);
    }

    fn floats(&mut self, kind: &str, count: usize, values: &[f32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.accessor(kind, 5126, count, &bytes)
    }

    fn accessor(&mut self, kind: &str, component: u32, count: usize, bytes: &[u8]) -> usize {
        let views = self.json["bufferViews"].as_array_mut().unwrap();
        let view = json!({ "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": bytes.len() });
        views.push(view);
        let view = views.len() - 1;
        self.bytes.extend_from_slice(bytes);
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let accessors = self.json["accessors"].as_array_mut().unwrap();
        accessors.push(json!({ "bufferView": view, "componentType": component, "count": count, "type": kind }));
        accessors.len() - 1
    }

    /// Hangs the square on a skeleton of `joints` under each other, with a
    /// clip that lifts the last of them by `rise` over `seconds`.
    fn rigged(mut self, joints: &[&str], clip: &str, rise: f32, seconds: f32) -> Self {
        let first = 1;
        let nodes = self.json["nodes"].as_array_mut().unwrap();
        for (i, name) in joints.iter().enumerate() {
            let mut node = json!({ "name": name });
            if i + 1 < joints.len() {
                node["children"] = json!([first + i + 1]);
            }
            nodes.push(node);
        }
        nodes[0]["skin"] = json!(0);
        self.json["scenes"][0]["nodes"] = json!([0, first]);
        let list: Vec<usize> = (0..joints.len()).map(|i| first + i).collect();
        self.json["skins"] = json!([{ "joints": list }]);
        let bones = self.accessor("VEC4", 5121, 4, &[0; 16]);
        let weights = self.floats("VEC4", 4, [[1.0, 0.0, 0.0, 0.0]; 4].as_flattened());
        self.json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(bones);
        self.json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(weights);
        let times = self.floats("SCALAR", 2, &[0.0, seconds]);
        self.json["accessors"][times]["min"] = json!([0.0]);
        self.json["accessors"][times]["max"] = json!([seconds]);
        let places = self.floats("VEC3", 2, &[0.0, 0.0, 0.0, 0.0, rise, 0.0]);
        self.json["animations"] = json!([{ "name": clip,
            "channels": [{ "sampler": 0, "target": { "node": first + joints.len() - 1, "path": "translation" } }],
            "samplers": [{ "input": times, "output": places }] }]);
        self
    }

    /// Writes it as `prop.gltf` with `prop.bin`.
    fn write(mut self, folder: &Folder) {
        self.json["buffers"] = json!([{ "byteLength": self.bytes.len(), "uri": "prop.bin" }]);
        std::fs::write(folder.path("prop.bin"), &self.bytes).unwrap();
        std::fs::write(folder.path("prop.gltf"), self.json.to_string()).unwrap();
    }
}

/// Writes with `write`, and makes sure the watcher sees every file of the
/// folder it changed.
fn export(folder: &Folder, write: impl FnOnce()) {
    let read = |file: &str| std::fs::read(folder.path(file)).ok();
    let files = ["prop.gltf", "prop.bin", "skin.png"];
    let before = files.map(read);
    write();
    for (file, before) in files.iter().zip(before) {
        if read(file) != before {
            common::reload::edit(&folder.path(file), || {});
        }
    }
}

fn game() -> Game {
    Game::new("models", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
}

/// Runs a game that does `setup`, then before tick `2 + 2 * i` each of
/// `steps` (its first half exports, its second looks a tick later).
#[allow(clippy::type_complexity)]
fn run<T: 'static>(
    game: Game,
    setup: impl FnOnce(&mut Ctx) -> T + 'static,
    steps: Vec<(Box<dyn Fn()>, Box<dyn Fn(&mut Ctx, &T)>)>,
) {
    let held = Arc::new(Mutex::new(None));
    let put = held.clone();
    let ticks = 2 * steps.len() as u64 + 2;
    let done = Arc::new(Mutex::new(0));
    let count = done.clone();
    let expected = steps.len();
    game.sim_system(move |ctx: &mut Ctx| {
        let tick = ctx.time.sim_tick();
        let held = held.lock().unwrap();
        let held = held.as_ref().unwrap();
        for (i, (export, look)) in steps.iter().enumerate() {
            let at = 2 + 2 * i as u64;
            if tick == at {
                export();
            } else if tick == at + 1 {
                look(ctx, held);
                *count.lock().unwrap() += 1;
            }
        }
    })
    .run_headless_with(ticks, move |ctx| {
        *put.lock().unwrap() = Some(setup(ctx));
    });
    assert_eq!(*done.lock().unwrap(), expected);
}

fn radius(ctx: &Ctx, mesh: Mesh) -> f32 {
    (ctx.gfx.mesh_bounds(mesh).unwrap().1 / 2f32.sqrt() * 100.0).round() / 100.0
}

#[test]
fn a_prop_exported_again_changes_under_its_handles() {
    let folder = Arc::new(Folder::new());
    folder.png("skin.png", [255, 0, 0, 255]);
    let with_level = |half: f32, level: f32| {
        let mut file = Gltf::floor(half);
        let mesh = file.json["meshes"][0].clone();
        file.json["meshes"].as_array_mut().unwrap().push(mesh);
        file.square(1, level);
        file.json["nodes"] = json!([{ "name": "Floor_LOD0", "mesh": 0 }, { "name": "Floor_LOD1", "mesh": 1 }]);
        file.json["scenes"][0]["nodes"] = json!([0, 1]);
        file
    };
    with_level(1.0, 0.9).write(&folder);
    let name = folder.name("prop.gltf");
    let texture = |ctx: &Ctx| ctx.gfx.loaded_materials("paint")[0].1.texture;

    let exports = |f: fn(&Folder)| {
        let folder = folder.clone();
        Box::new(move || export(&folder, || f(&folder))) as Box<dyn Fn()>
    };
    let bigger = {
        let folder = folder.clone();
        Box::new(move || export(&folder, || with_level(3.0, 2.0).write(&folder)))
    };
    let first_name = name.clone();
    run(
        game(),
        move |ctx| {
            let levels = ctx.gfx.load_mesh_levels(&first_name);
            assert_eq!(levels.levels.len(), 2);
            let material = ctx.gfx.loaded_materials("paint")[0].0;
            (levels, material, texture(ctx))
        },
        vec![
            (
                bigger,
                Box::new({
                    let name = name.clone();
                    move |ctx, (levels, material, picture): &(MeshLevels, Material, Option<Texture>)| {
                        assert_eq!(ctx.assets.reloaded_files(), std::slice::from_ref(&name));
                        assert_eq!(ctx.gfx.load_mesh(&name), levels.levels[0].mesh);
                        assert_eq!(radius(ctx, levels.levels[0].mesh), 3.0);
                        assert_eq!(radius(ctx, levels.levels[1].mesh), 2.0);
                        assert_eq!(ctx.gfx.loaded_materials("paint")[0].0, *material);
                        assert_eq!(texture(ctx), *picture, "its picture didn't change");
                    }
                }),
            ),
            (
                exports(|folder| folder.png("skin.png", [0, 0, 255, 255])),
                Box::new(move |ctx, (_, material, picture)| {
                    assert_eq!(ctx.gfx.loaded_materials("paint")[0].0, *material);
                    assert_ne!(texture(ctx), *picture, "only the picture was saved");
                }),
            ),
            (
                exports(|folder| Gltf::floor(5.0).write(folder)),
                Box::new(|ctx, (levels, ..)| {
                    assert_eq!(radius(ctx, levels.levels[0].mesh), 5.0);
                    assert_eq!(radius(ctx, levels.levels[1].mesh), 5.0, "a level that is gone");
                }),
            ),
            (
                exports(|folder| std::fs::write(folder.path("prop.gltf"), "{\"asset\":").unwrap()),
                Box::new(|ctx, (levels, ..)| {
                    assert!(ctx.assets.reloaded_files().is_empty());
                    assert_eq!(radius(ctx, levels.levels[0].mesh), 5.0, "half a file changes nothing");
                }),
            ),
            (
                exports(|folder| Gltf::floor(4.0).write(folder)),
                Box::new(move |ctx, (levels, ..)| {
                    assert_eq!(radius(ctx, levels.levels[0].mesh), 4.0);
                    ctx.gfx.unload_mesh(&name);
                }),
            ),
            (
                exports(|folder| Gltf::floor(6.0).write(folder)),
                Box::new(|ctx, _| assert!(ctx.assets.reloaded_files().is_empty(), "not watched any more")),
            ),
        ],
    );
}

#[test]
fn a_character_exported_again_plays_its_new_clip_where_it_was() {
    let folder = Arc::new(Folder::new());
    folder.png("skin.png", [255; 4]);
    Gltf::floor(1.0)
        .rigged(&["hip", "head"], "rise", 1.0, 1.0)
        .write(&folder);
    let name = folder.name("prop.gltf");
    let again = |joints: &'static [&'static str], clip: &'static str, rise: f32, seconds: f32| {
        let folder = folder.clone();
        Box::new(move || {
            let file = Gltf::floor(1.0).rigged(joints, clip, rise, seconds);
            export(&folder, || file.write(&folder));
        }) as Box<dyn Fn()>
    };
    let lifted = |clip: &AnimationClip, s: &Skeleton| {
        let mut s = s.clone();
        s.reset_pose();
        clip.sample(clip.duration(), &mut s);
        s.pose[s.find("head").unwrap()].position.y
    };
    run(
        game(),
        move |ctx| {
            let mesh = ctx.gfx.load_mesh(&name);
            let skeleton = ctx.gfx.load_skeleton(&name);
            let clip = ctx.gfx.load_clip(&name, "rise");
            assert_eq!(lifted(&clip, &skeleton), 1.0);
            let head = skeleton.find("head").unwrap();
            let e = ctx.world.spawn((Transform::default(), Model::new(mesh), skeleton));
            ctx.world.get_mut::<Skeleton>(e).unwrap().pose[head].position.x = 7.0;
            let hat = ctx
                .world
                .spawn((Transform::default(), ponko::anim::AttachToJoint::new(e, head)));
            (clip, e, head, hat)
        },
        vec![
            (
                again(&["hip", "head"], "rise", 2.0, 3.0),
                Box::new(
                    move |ctx, (clip, e, head, _): &(AnimationClip, Entity, usize, Entity)| {
                        let s = ctx.world.get::<Skeleton>(*e).unwrap();
                        assert_eq!(s.pose[*head].position.x, 7.0, "it keeps its pose");
                        assert_eq!((lifted(clip, s), clip.duration()), (2.0, 3.0));
                    },
                ),
            ),
            (
                again(&["hip", "neck", "head"], "raise", 4.0, 1.0),
                Box::new(move |ctx, (clip, e, head, hat)| {
                    let s = ctx.world.get::<Skeleton>(*e).unwrap();
                    let now = s.find("head").unwrap();
                    assert_ne!(now, *head);
                    assert_eq!(s.pose[now].position.x, 0.0, "other joints: at rest again");
                    assert_eq!(lifted(clip, s), 2.0, "a clip that is gone plays on");
                    let hat = ctx.world.get::<ponko::anim::AttachToJoint>(*hat).unwrap();
                    assert_eq!(hat.joint, now, "the hat stays on the head");
                }),
            ),
            (
                again(&["hip", "neck", "head"], "rise", 5.0, 1.0),
                Box::new(move |ctx, (clip, e, ..)| {
                    let s = ctx.world.get::<Skeleton>(*e).unwrap();
                    assert_eq!(lifted(clip, s), 5.0, "back under its old name");
                }),
            ),
        ],
    );
}

#[cfg(feature = "physics3d")]
#[test]
fn a_collision_mesh_exported_again_is_the_one_things_hit() {
    use ponko::d3::{Collider, QueryFilter, RigidBody};
    let folder = Arc::new(Folder::new());
    folder.png("skin.png", [255; 4]);
    Gltf::floor(1.0).write(&folder);
    let name = folder.name("prop.gltf");
    let hit = |ctx: &Ctx| {
        ctx.physics3d
            .cast_ray(vec3(2.5, 1.0, 2.0), Vec3::NEG_Y, 5.0, QueryFilter::default())
            .is_some()
    };
    let wider = {
        let folder = folder.clone();
        Box::new(move || export(&folder, || Gltf::floor(3.0).write(&folder)))
    };
    run(
        game().physics3d(Vec3::ZERO),
        move |ctx| {
            let solid = ctx.load_collision_mesh(&name);
            ctx.world
                .spawn((Transform::default(), RigidBody::fixed(), Collider::mesh(solid)));
        },
        vec![
            (Box::new(|| {}), Box::new(move |ctx, ()| assert!(!hit(ctx)))),
            (wider, Box::new(|_, ()| {})),
            (Box::new(|| {}), Box::new(move |ctx, ()| assert!(hit(ctx)))),
        ],
    );
}
