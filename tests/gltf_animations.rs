//! The animations of glTF files spawned as scenes, headless: a windmill that
//! turns by a property, a door that code opens and shuts by clip name and
//! that pushes what stands in its way, a guard whose skeleton breathes. The
//! fixtures are `.gltf` files written here.
#![cfg(feature = "3d")]

mod common;

use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex};

use common::{TempAsset, base64};
use ponko::anim::Skeleton;
use ponko::d3::{GltfAnimation, GltfRoot, Transform};
use ponko::prelude::*;
use serde_json::{Value, json};

/// A `.gltf` file as it is put together: nodes, meshes of one box each, and
/// clips.
#[derive(Default)]
struct File {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
    skins: Vec<Value>,
    clips: Vec<Value>,
    more: Value,
}

impl File {
    fn accessor(&mut self, bytes: &[u8], count: usize, component: u32, kind: &str) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        self.views
            .push(json!({ "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": bytes.len() }));
        self.bytes.extend_from_slice(bytes);
        self.accessors.push(json!({
            "bufferView": self.views.len() - 1, "componentType": component, "count": count, "type": kind
        }));
        self.accessors.len() - 1
    }

    fn floats(&mut self, values: &[f32], kind: &str) -> usize {
        let width = match kind {
            "SCALAR" => 1,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => 16,
        };
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let at = self.accessor(&bytes, values.len() / width, 5126, kind);
        if kind != "VEC4" && width <= 3 {
            let of = |f: fn(f32, f32) -> f32| -> Vec<f32> {
                (0..width)
                    .map(|i| values.iter().skip(i).step_by(width).copied().reduce(f).unwrap())
                    .collect()
            };
            self.accessors[at]["min"] = json!(of(f32::min));
            self.accessors[at]["max"] = json!(of(f32::max));
        }
        at
    }

    /// A box from `lo` to `hi`; with `joint`, its vertices follow that slot
    /// of a skin. Returns the mesh.
    fn mesh(&mut self, lo: Vec3, hi: Vec3, joint: Option<u8>) -> usize {
        let corners: Vec<f32> = (0..8)
            .flat_map(|i| {
                let pick = |bit: usize, lo: f32, hi: f32| if i >> bit & 1 == 0 { lo } else { hi };
                [pick(0, lo.x, hi.x), pick(1, lo.y, hi.y), pick(2, lo.z, hi.z)]
            })
            .collect();
        let quads = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let indices: Vec<u8> = quads
            .iter()
            .flat_map(|q: &[u16; 4]| [q[0], q[1], q[2], q[0], q[2], q[3]])
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut attributes = json!({ "POSITION": self.floats(&corners, "VEC3") });
        if let Some(joint) = joint {
            attributes["JOINTS_0"] = json!(self.accessor(&[joint, 0, 0, 0].repeat(8), 8, 5121, "VEC4"));
            attributes["WEIGHTS_0"] = json!(self.floats(&[1.0, 0.0, 0.0, 0.0].repeat(8), "VEC4"));
        }
        let indices = self.accessor(&indices, 36, 5123, "SCALAR");
        self.meshes
            .push(json!({ "primitives": [{ "attributes": attributes, "indices": indices }] }));
        self.meshes.len() - 1
    }

    fn node(&mut self, node: Value) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// A clip `name` of one node's `path` ("rotation", ...): keys of time
    /// and value.
    fn clip(&mut self, name: &str, node: usize, path: &str, keys: &[(f32, &[f32])]) {
        let times: Vec<f32> = keys.iter().map(|k| k.0).collect();
        let values: Vec<f32> = keys.iter().flat_map(|k| k.1.iter().copied()).collect();
        let input = self.floats(&times, "SCALAR");
        let kind = match path {
            "rotation" => "VEC4",
            "weights" => "SCALAR",
            _ => "VEC3",
        };
        let output = self.floats(&values, kind);
        self.clips.push(json!({
            "name": name,
            "samplers": [{ "input": input, "output": output }],
            "channels": [{ "sampler": 0, "target": { "node": node, "path": path } }]
        }));
    }

    fn text(&self) -> String {
        let children: Vec<u64> = self
            .nodes
            .iter()
            .flat_map(|n| n["children"].as_array().cloned().unwrap_or_default())
            .filter_map(|c| c.as_u64())
            .collect();
        let top: Vec<u64> = (0..self.nodes.len() as u64).filter(|i| !children.contains(i)).collect();
        let mut out = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": top }],
            "nodes": self.nodes,
            "meshes": self.meshes,
            "buffers": [{ "byteLength": self.bytes.len(), "uri": format!("data:application/octet-stream;base64,{}", base64(&self.bytes)) }],
            "bufferViews": self.views,
            "accessors": self.accessors,
        });
        if !self.skins.is_empty() {
            out["skins"] = json!(self.skins);
        }
        if !self.clips.is_empty() {
            out["animations"] = json!(self.clips);
        }
        for (key, value) in self.more.as_object().into_iter().flatten() {
            out[key] = value.clone();
        }
        out.to_string()
    }

    fn save(&self, name: &str) -> TempAsset {
        TempAsset::with_contents(name, &self.text())
    }
}

fn turned(axis: Vec3, degrees: f32) -> [f32; 4] {
    Quat::from_axis_angle(axis, degrees.to_radians()).to_array()
}

/// A tower whose blades turn once around in 4 seconds, with a lamp on the
/// end of one; `play` is the blades' `ponko:play`.
fn windmill(play: Value) -> File {
    let mut f = File::default();
    let mesh = f.mesh(vec3(-0.2, -2.0, -0.1), vec3(0.2, 2.0, 0.1), None);
    f.node(json!({ "name": "Tower", "mesh": mesh, "children": [1] }));
    f.node(
        json!({ "name": "Blades", "mesh": mesh, "translation": [0.0, 5.0, 1.0], "children": [2],
                   "extras": { "ponko:play": play } }),
    );
    f.node(json!({ "name": "Lamp", "translation": [0.0, 2.0, 0.0] }));
    let keys: Vec<(f32, [f32; 4])> = (0..=4).map(|i| (i as f32, turned(Vec3::Z, i as f32 * 90.0))).collect();
    let keys: Vec<(f32, &[f32])> = keys.iter().map(|(t, q)| (*t, &q[..])).collect();
    f.clip("turn", 1, "rotation", &keys);
    f
}

/// A door hinged on one side (2 m wide, 2 m high) that "open" turns by 90
/// degrees towards +Z in a second, in a frame that holds still.
fn door(extras: Value) -> File {
    let mut f = File::default();
    let mesh = f.mesh(vec3(0.0, 0.0, -0.05), vec3(2.0, 2.0, 0.05), None);
    f.node(json!({ "name": "Gate", "translation": [10.0, 0.0, 0.0], "children": [1] }));
    f.node(json!({ "name": "Door", "mesh": mesh, "extras": extras, "children": [2] }));
    f.node(json!({ "name": "Handle", "translation": [2.0, 1.0, 0.0] }));
    let (shut, open) = (turned(Vec3::Y, 0.0), turned(Vec3::Y, -90.0));
    f.clip("open", 1, "rotation", &[(0.0, &shut), (1.0, &open)]);
    f
}

/// A skinned body, moved away from the bones it hangs beside, whose spine
/// "idle" bends by 90 degrees and back in 2 seconds; a lamp in its hand.
fn guard() -> File {
    let mut f = File::default();
    let mesh = f.mesh(vec3(-0.1, 1.0, -0.1), vec3(0.1, 2.0, 0.1), Some(1));
    f.node(
        json!({ "name": "Guard", "translation": [3.0, 0.0, 0.0], "children": [1, 2],
                   "extras": { "ponko:play": "idle" } }),
    );
    f.node(json!({ "name": "Body", "mesh": mesh, "skin": 0, "translation": [0.0, 7.0, 0.0] }));
    f.node(json!({ "name": "Hips", "translation": [0.0, 0.5, 0.0], "children": [3] }));
    f.node(json!({ "name": "Spine", "translation": [0.0, 0.5, 0.0], "children": [4] }));
    f.node(json!({ "name": "Lamp", "translation": [0.0, 1.0, 0.0] }));
    let bind = |y: f32| Mat4::from_translation(vec3(0.0, -y, 0.0)).to_cols_array();
    let binds = [bind(0.5), bind(1.0)].concat();
    let binds = f.floats(&binds, "MAT4");
    f.skins.push(json!({ "joints": [2, 3], "inverseBindMatrices": binds }));
    let (up, bent) = (turned(Vec3::Z, 0.0), turned(Vec3::Z, 90.0));
    f.clip("idle", 3, "rotation", &[(0.0, &up), (1.0, &bent), (2.0, &up)]);
    f
}

fn game() -> Game {
    Game::new("gltf animations", 1, 1)
}

fn node(world: &mut World, path: &str) -> Entity {
    let root = world.query::<&GltfRoot>().iter().next().expect("a scene").clone();
    root.entity(path).unwrap_or_else(|| panic!("no node {path}"))
}

fn place(world: &mut World, path: &str) -> Transform {
    let e = node(world, path);
    *world.get::<Transform>(e).unwrap()
}

fn clips<'a>(world: &'a mut World, path: &str) -> &'a mut GltfAnimation {
    let e = node(world, path);
    world.get_mut::<GltfAnimation>(e).unwrap()
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 2e-3
}

#[test]
fn a_windmill_turns_by_a_property_with_what_hangs_from_it() {
    let file = windmill(json!("turn")).save("windmill.gltf");
    let mut world = game().run_headless_with(60, |ctx| {
        ctx.spawn_prefab(file.name(), Transform::at(vec3(100.0, 0.0, 0.0)))
            .unwrap();
        assert!(near(
            place(&mut ctx.world, "Tower/Blades/Lamp").position,
            vec3(100.0, 7.0, 1.0)
        ));
    });
    // A quarter turn after a second: what was up points to -X.
    let lamp = place(&mut world, "Tower/Blades/Lamp");
    assert!(near(lamp.position, vec3(98.0, 5.0, 1.0)), "{lamp:?}");
    assert!(near(place(&mut world, "Tower").position, vec3(100.0, 0.0, 0.0)));
    let clips = clips(&mut world, "Tower/Blades");
    assert_eq!(clips.playing(), Some("turn"));
    assert!((clips.time() - 1.0).abs() < 1e-3);
    assert_eq!(clips.clips().collect::<Vec<_>>(), ["turn"]);
}

#[test]
fn true_plays_the_first_clip_and_it_loops() {
    let file = windmill(json!(true)).save("windmill.gltf");
    let mut world = game().run_headless_with(5 * 60, |ctx| {
        ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
    });
    let lamp = place(&mut world, "Tower/Blades/Lamp");
    assert!(
        near(lamp.position, vec3(-2.0, 5.0, 1.0)),
        "a turn and a quarter: {lamp:?}"
    );
}

#[test]
fn a_clip_name_that_is_wrong_is_an_error_that_suggests_the_right_one() {
    let file = windmill(json!("trun")).save("windmill.gltf");
    let still = {
        let mut f = windmill(json!(true));
        f.clips.clear();
        f.save("still.gltf")
    };
    game().run_headless_with(0, |ctx| {
        let e = ctx
            .spawn_prefab(file.name(), Transform::default())
            .unwrap_err()
            .to_string();
        assert!(e.contains("Tower/Blades") && e.contains("did you mean \"turn\""), "{e}");
        let e = ctx
            .spawn_prefab(still.name(), Transform::default())
            .unwrap_err()
            .to_string();
        assert!(e.contains("ponko:play") && e.contains("no animation"), "{e}");
        assert_eq!(ctx.world.query::<&GltfRoot>().iter().count(), 0);
    });
}

#[test]
fn a_door_opens_and_shuts_from_where_it_is_by_clip_name() {
    let file = door(json!({})).save("door.gltf");
    let mut world = game()
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let handle = place(&mut ctx.world, "Gate/Door/Handle").position;
            let door = clips(&mut ctx.world, "Gate/Door");
            match tick {
                1 => {
                    assert!(near(handle, vec3(12.0, 1.0, 0.0)), "nothing plays by itself");
                    assert!(!door.play_once("opne"));
                    assert!(door.play_once("open"));
                }
                // Called again and again, it goes on.
                2..=30 => {
                    door.play_once("open");
                }
                31 => {
                    assert!((door.time() - 0.5).abs() < 1e-3, "{}", door.time());
                    door.play_once_backwards("open");
                }
                32..=61 => assert!(door.time() < 0.5 && !(door.finished() && tick < 61)),
                62 => {
                    assert!(door.finished() && door.time() == 0.0 && door.playing().is_none());
                    door.play_once("open");
                }
                _ => {}
            }
        })
        .run_headless_with(200, |ctx| {
            ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
        });
    let handle = place(&mut world, "Gate/Door/Handle").position;
    assert!(near(handle, vec3(10.0, 1.0, 2.0)), "it stays open: {handle}");
    assert!(clips(&mut world, "Gate/Door").finished());
}

#[test]
fn a_clip_on_the_scene_moves_everything_and_one_closer_by_comes_first() {
    let file = door(json!({})).save("door.gltf");
    let mut world = game()
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 1 {
                let mut roots = ctx.world.query::<(Entity, &GltfRoot)>();
                let roots: Vec<(Entity, Entity)> =
                    roots.iter().map(|(e, r)| (e, r.entity("Gate/Door").unwrap())).collect();
                for (i, (root, door)) in roots.into_iter().enumerate() {
                    ctx.world.get_mut::<GltfAnimation>(root).unwrap().play_once("open");
                    if i == 1 {
                        let door = ctx.world.get_mut::<GltfAnimation>(door).unwrap();
                        door.play("open");
                        door.speed = 0.0;
                    }
                }
            }
        })
        .run_headless_with(90, |ctx| {
            for _ in 0..2 {
                ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
            }
        });
    let roots: Vec<GltfRoot> = world.query::<&GltfRoot>().iter().cloned().collect();
    let turns: Vec<f32> = roots
        .iter()
        .map(|r| world.get::<Transform>(r.entity("Gate/Door").unwrap()).unwrap())
        .map(|t| t.rotation.angle_between(Quat::IDENTITY))
        .collect();
    assert!((turns[0] - FRAC_PI_2).abs() < 1e-3 && turns[1] < 1e-3, "{turns:?}");
}

#[test]
fn a_guard_breathes_and_what_its_hand_holds_moves_along() {
    let file = guard().save("guard.gltf");
    let top = vec3(0.0, 2.0, 0.0);
    /// Where the skin puts the mesh's point `p`, in the world.
    fn skinned(world: &mut World, p: Vec3) -> Vec3 {
        let body = node(world, "Guard/Body");
        let at = world.get::<Transform>(body).unwrap().matrix();
        let skeleton = world.get::<Skeleton>(body).expect("a skeleton");
        let spine = skeleton.find("Spine").expect("a spine");
        at.transform_point3(skeleton.joint_matrix(spine).transform_point3(p - vec3(0.0, 1.0, 0.0)))
    }
    let mut world = game().headless_frames(true).run_headless_with(60, move |ctx| {
        ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
        let rest = skinned(&mut ctx.world, top);
        assert!(
            near(rest, vec3(3.0, 2.0, 0.0)),
            "the bones place the mesh, not its node: {rest}"
        );
    });
    let bent = skinned(&mut world, top);
    assert!(near(bent, vec3(2.0, 1.0, 0.0)), "{bent}");
    let lamp = place(&mut world, "Guard/Hips/Spine/Lamp").position;
    assert!(near(lamp, vec3(2.0, 1.0, 0.0)), "{lamp}");
}

#[test]
fn a_hundred_spawns_hold_the_clips_and_skeletons_once() {
    let file = guard().save("guard.gltf");
    let mut world = game().run_headless_with(1, |ctx| {
        for i in 0..100 {
            ctx.spawn_prefab(file.name(), Transform::at(vec3(i as f32, 0.0, 0.0)))
                .unwrap();
        }
    });
    let mut joints: Vec<_> = world.query::<&Skeleton>().iter().map(|s| s.joints().as_ptr()).collect();
    assert_eq!(joints.len(), 100);
    joints.dedup();
    assert_eq!(joints.len(), 1);
    let mut clips = world.query::<&GltfAnimation>();
    let mut names: Vec<_> = clips.iter().map(|a| a.clips().next().unwrap().as_ptr()).collect();
    names.dedup();
    assert_eq!(names.len(), 1);
}

#[test]
fn a_new_export_goes_on_with_the_clip_and_stops_one_that_is_gone() {
    let run = |after: File| {
        let file = windmill(json!("turn")).save("windmill.gltf");
        let (path, after) = (file.path(), after.text());
        let times = Arc::new(Mutex::new(Vec::new()));
        let log = times.clone();
        let mut world = game()
            .hot_reload(true)
            .headless_frame_duration(common::reload::FRAME)
            .sim_system(move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 30 {
                    common::reload::rewrite(&path, &after);
                }
                log.lock().unwrap().push(clips(&mut ctx.world, "Tower/Blades").time());
            })
            .run_headless_with(60, |ctx| {
                ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
            });
        let playing = clips(&mut world, "Tower/Blades").playing().map(str::to_string);
        let times = times.lock().unwrap().clone();
        (playing, times, place(&mut world, "Tower/Blades/Lamp").position)
    };
    // The same clip, with the lamp further out.
    let mut longer = windmill(json!("turn"));
    longer.nodes[2]["translation"] = json!([0.0, 3.0, 0.0]);
    let (playing, times, lamp) = run(longer);
    assert_eq!(playing.as_deref(), Some("turn"));
    assert!(
        times.windows(2).all(|t| t[1] > t[0]),
        "it never started again: {times:?}"
    );
    assert!(near(lamp, vec3(-3.0, 5.0, 1.0)), "{lamp}");

    // Another name, and the file no longer asks for it.
    let mut renamed = windmill(json!(false));
    renamed.clips[0]["name"] = json!("spin");
    assert_eq!(run(renamed).0, None);
}

#[test]
fn a_saved_game_keeps_a_door_open() {
    let file = door(json!({})).save("door.gltf");
    let dir = std::env::temp_dir().join(format!("ponko-gltf-clips-{}", std::process::id()));
    // A loaded game goes on at the tick it was saved at.
    let mut loaded = false;
    let mut world = game()
        .data_dir(&dir)
        .sim_system(move |ctx: &mut Ctx| match ctx.time.sim_tick() {
            1 => {
                clips(&mut ctx.world, "Gate/Door").play_once("open");
            }
            31 if !loaded => ctx.save_world("half").unwrap(),
            60 if !loaded => {
                loaded = true;
                let name = ctx.world.query::<&GltfRoot>().iter().next().unwrap().path.clone();
                ctx.load_world("half").unwrap();
                ctx.spawn_prefab(&name, Transform::default()).unwrap();
                let door = clips(&mut ctx.world, "Gate/Door");
                assert!((door.time() - 0.5).abs() < 0.02, "{}", door.time());
                assert_eq!(door.playing(), Some("open"));
            }
            _ => {}
        })
        .run_headless_with(120, |ctx| {
            ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
        });
    let _ = std::fs::remove_dir_all(dir);
    let handle = place(&mut world, "Gate/Door/Handle").position;
    assert!(
        near(handle, vec3(10.0, 1.0, 2.0)),
        "it opened the rest of the way: {handle}"
    );
}

// ANCHOR: courtyard_door
/// Slides the courtyard's door open or shut, from wherever it is.
fn move_door(ctx: &mut Ctx, level: Entity, open: bool) {
    let door = ctx.world.get::<GltfRoot>(level).and_then(|l| l.entity("Gate/Door"));
    if let Some(door) = door.and_then(|d| ctx.world.get_mut::<GltfAnimation>(d)) {
        if open {
            door.play_once("open");
        } else {
            door.play_once_backwards("open");
        }
    }
}
// ANCHOR_END: courtyard_door

#[test]
fn the_guide_courtyards_door_slides_open() {
    let mut world = game().run_headless_with(90, |ctx| {
        let level = ctx.spawn_prefab("levels/courtyard.gltf", Transform::default()).unwrap();
        move_door(ctx, level, true);
    });
    let door = place(&mut world, "Gate/Door").position;
    assert!(near(door, vec3(2.0, 1.0, -6.0)), "{door}");
}

#[test]
fn a_read_scene_says_what_moves() {
    let file = guard().save("guard.gltf");
    game().run_headless_with(0, |ctx| {
        let moving = |ctx: &Ctx, path: &str| -> Vec<String> {
            let scene = ponko::d3::GltfScene::load(ctx, path).unwrap();
            scene.nodes.into_iter().filter(|n| n.moves).map(|n| n.path).collect()
        };
        assert_eq!(moving(ctx, "levels/courtyard.gltf"), ["Gate/Door"]);
        let guard = moving(ctx, file.name());
        assert_eq!(guard, ["Guard/Body", "Guard/Hips/Spine", "Guard/Hips/Spine/Lamp"]);
    });
}

/// What a file has that scenes don't use is said once, in one line.
#[test]
fn what_a_scene_leaves_out_is_named() {
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "left_out_child", "--nocapture"])
        .env("PONKO_LEFT_OUT_CHILD", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    let lines: Vec<&str> = stderr.lines().filter(|l| l.contains("not used:")).collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    for what in ["1 camera", "clip \"open\" on \"Gate/Door\" (a dynamic body"] {
        assert!(lines[0].contains(what), "{}", lines[0]);
    }
}

#[test]
fn left_out_child() {
    if std::env::var_os("PONKO_LEFT_OUT_CHILD").is_none() {
        return;
    }
    let mut f = door(json!({ "ponko:collider": "box", "ponko:body": "dynamic" }));
    f.more = json!({ "cameras": [{ "type": "perspective", "perspective": { "yfov": 1.0, "znear": 0.1 } }] });
    f.node(json!({ "name": "Camera", "camera": 0 }));
    let file = f.save("door.gltf");
    game().run_headless_with(1, |ctx| {
        for _ in 0..2 {
            ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
        }
    });
}

#[cfg(feature = "physics3d")]
mod physics {
    use super::*;
    use ponko::attach::Attached3D;
    use ponko::d3::{Collider, RigidBody, Velocity};

    const GRAVITY: Vec3 = vec3(0.0, -9.81, 0.0);

    /// A crate on the ground beside the door's end, on the side it opens to.
    fn crate_in_the_way(ctx: &mut Ctx) -> Entity {
        let ground = Collider::cuboid(vec3(40.0, 1.0, 40.0));
        ctx.world
            .spawn((Transform::at(vec3(0.0, -0.5, 0.0)), RigidBody::fixed(), ground));
        ctx.world.spawn((
            Transform::at(vec3(11.6, 0.25, 0.6)),
            RigidBody::dynamic(),
            Collider::cuboid(Vec3::splat(0.5)),
        ))
    }

    #[test]
    fn a_door_with_a_collider_pushes_what_stands_in_its_way() {
        let file = door(json!({ "ponko:collider": "box" })).save("door.gltf");
        let mut world = game()
            .physics3d(GRAVITY)
            .sim_system(|ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let door = node(&mut ctx.world, "Gate/Door");
                let at = *ctx.world.get::<Transform>(door).unwrap();
                let turn = at.rotation.angle_between(Quat::IDENTITY);
                match tick {
                    1 => {
                        assert!(ctx.world.has::<Attached3D>(door), "it stands still with its gate");
                        clips(&mut ctx.world, "Gate/Door").play_once("open");
                    }
                    31 => {
                        // On its way, where its clip is, with its hinge
                        // where it was.
                        let time = clips(&mut ctx.world, "Gate/Door").time();
                        assert!(time > 0.4 && time < 0.8, "{time}");
                        assert!((turn - FRAC_PI_2 * time).abs() < 1e-3, "{turn} at {time}");
                        assert!(near(at.position, vec3(10.0, 0.0, 0.0)), "{at:?}");
                        let v = ctx.world.get::<Velocity>(door).unwrap();
                        assert!((v.angular.y + FRAC_PI_2).abs() < 0.02, "{v:?}");
                        // What hangs from it follows at the end of each tick.
                        let handle = place(&mut ctx.world, "Gate/Door/Handle").position;
                        let end = at.matrix().transform_point3(vec3(2.0, 1.0, 0.0));
                        assert!(handle.distance(end) < 0.08, "{handle} by {end}");
                    }
                    _ => {}
                }
            })
            .run_headless_with(120, |ctx| {
                ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
                crate_in_the_way(ctx);
            });
        let mut crates = world.query::<(&Transform, &RigidBody)>();
        let pushed = crates
            .iter()
            .find(|(_, b)| b.kind == BodyKind::Dynamic)
            .unwrap()
            .0
            .position;
        assert!(pushed.z > 1.5 && pushed.y > 0.0, "the door pushed the crate: {pushed}");
        let door = node(&mut world, "Gate/Door");
        let at = *world.get::<Transform>(door).unwrap();
        assert!(
            (at.rotation.angle_between(Quat::IDENTITY) - FRAC_PI_2).abs() < 3e-3,
            "{at:?}"
        );
        assert!(world.has::<Attached3D>(door), "and stands still again");
        let handle = place(&mut world, "Gate/Door/Handle").position;
        assert!(near(handle, vec3(10.0, 1.0, 2.0)), "with its handle: {handle}");
        assert_eq!(world.get::<Velocity>(door).copied(), Some(Velocity::default()));
    }

    #[test]
    fn a_door_that_nothing_moves_yet_stands_where_the_file_puts_it() {
        let file = door(json!({ "ponko:collider": "box" })).save("door.gltf");
        let mut world = game().physics3d(GRAVITY).run_headless_with(60, |ctx| {
            ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
            crate_in_the_way(ctx);
        });
        assert!(near(place(&mut world, "Gate/Door").position, vec3(10.0, 0.0, 0.0)));
    }
}

/// Two heads with the shape keys "smile", "blink" and "beard", one of them
/// skinned. In "talk" they smile unlike each other and the first blinks; in
/// "blink" only the first moves, and only its eyes.
fn heads() -> File {
    let mut f = File::default();
    let plain = f.mesh(vec3(-0.1, 0.0, -0.1), vec3(0.1, 0.3, 0.1), None);
    let skinned = f.mesh(vec3(-0.1, 0.0, -0.1), vec3(0.1, 0.3, 0.1), Some(0));
    for mesh in [plain, skinned] {
        let up = f.floats(&[0.0, 0.1, 0.0].repeat(8), "VEC3");
        f.meshes[mesh]["weights"] = json!([0.0, 0.25, 0.0]);
        f.meshes[mesh]["extras"] = json!({ "targetNames": ["smile", "blink", "beard"] });
        f.meshes[mesh]["primitives"][0]["targets"] =
            json!([{ "POSITION": up }, { "POSITION": up }, { "POSITION": up }]);
    }
    f.node(json!({ "name": "Heads", "children": [1, 2, 3], "translation": [0.0, 1.0, 0.0] }));
    f.node(json!({ "name": "Ada", "mesh": plain }));
    f.node(json!({ "name": "Ben", "mesh": skinned, "skin": 0 }));
    f.node(json!({ "name": "Neck" }));
    let binds = f.floats(&Mat4::IDENTITY.to_cols_array(), "MAT4");
    f.skins.push(json!({ "joints": [3], "inverseBindMatrices": binds }));
    f.clip(
        "talk",
        1,
        "weights",
        &[(0.0, &[0.0, 0.0, 0.0]), (2.0, &[1.0, 1.0, 0.0])],
    );
    f.clip(
        "talk",
        2,
        "weights",
        &[(0.0, &[1.0, 0.25, 0.0]), (2.0, &[0.0, 0.25, 0.0])],
    );
    f.clip(
        "blink",
        1,
        "weights",
        &[(0.0, &[0.0, 0.0, 0.0]), (1.0, &[0.0, 1.0, 0.0])],
    );
    // Blender names the shape keys a clip has keys for.
    for (clip, keys) in [
        (0, json!(["smile", "blink"])),
        (1, json!(["smile"])),
        (2, json!(["blink"])),
    ] {
        f.clips[clip]["extras"] = json!({ "ponkoAnimatedTargets": keys });
    }
    // One clip with two channels.
    let mut second = f.clips.remove(1);
    second["channels"][0]["sampler"] = json!(1);
    let (sampler, channel) = (second["samplers"][0].clone(), second["channels"][0].clone());
    f.clips[0]["samplers"].as_array_mut().unwrap().push(sampler);
    f.clips[0]["channels"].as_array_mut().unwrap().push(channel);
    f
}

#[test]
fn shape_keys_play_on_each_node_of_a_scene_and_the_rest_stay_the_games() {
    use ponko::anim::MorphWeights;
    let file = heads().save("heads.gltf");
    let faces = |world: &mut World| {
        ["Heads/Ada", "Heads/Ben"].map(|path| {
            let e = node(world, path);
            world.get::<MorphWeights>(e).expect("weights").0.clone()
        })
    };
    let close = |a: &[Vec<f32>; 2], b: [[f32; 3]; 2]| {
        let all = a.iter().flatten().zip(b.iter().flatten());
        a.iter().all(|w| w.len() == 3) && all.into_iter().all(|(a, b)| (a - b).abs() < 1e-3)
    };
    game()
        .headless_frames(true)
        .sim_system(move |ctx: &mut Ctx| {
            // What the last frame showed.
            let world = &mut ctx.world;
            let now = faces(world);
            match ctx.time.sim_tick() {
                1 => {
                    assert!(close(&now, [[0.0, 0.25, 0.0]; 2]), "as in the file: {now:?}");
                    for path in ["Heads/Ada", "Heads/Ben"] {
                        let e = node(world, path);
                        world.get_mut::<MorphWeights>(e).unwrap().set(2, 0.8);
                    }
                    let clips = clips(world, "Heads");
                    assert_eq!(clips.clips().collect::<Vec<_>>(), ["talk", "blink"]);
                    clips.play("talk");
                    assert_eq!(clips.duration(), 2.0);
                    clips.set_time(1.0);
                    clips.speed = 0.0;
                }
                5 => {
                    assert!(close(&now, [[0.5, 0.5, 0.8], [0.5, 0.25, 0.8]]), "{now:?}");
                    clips(world, "Heads").set_time(1.5);
                }
                10 => {
                    assert!(close(&now, [[0.75, 0.75, 0.8], [0.25, 0.25, 0.8]]), "{now:?}");
                    let clips = clips(world, "Heads");
                    clips.play("blink");
                    clips.set_time(0.5);
                }
                15 => {
                    assert!(close(&now, [[0.0, 0.5, 0.8], [0.0, 0.25, 0.8]]), "{now:?}");
                }
                _ => {}
            }
        })
        .run_headless_with(20, |ctx| {
            ctx.spawn_prefab(file.name(), Transform::default()).unwrap();
        });
}
