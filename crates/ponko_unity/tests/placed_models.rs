//! Model files (FBX) placed in scenes: the objects Unity makes of them,
//! with the scene's overrides, additions and removals.

use ponko_unity::*;
use serde_json::Value as Json;

// The ids Unity gives the objects of `car.fbx`: hashes of their paths.
const ROOT: i64 = 919_132_149_155_446_097;
const ROOT_TRANSFORM: i64 = -8_679_921_383_154_817_045;
const WHEEL: i64 = 901_897_122_485_332_503;
const WHEEL_TRANSFORM: i64 = 2_512_243_300_098_982_147;
const WHEEL_RENDERER: i64 = -8_719_454_951_683_086_028;

/// A project of its own per test, removed at the end.
struct Fixture(std::path::PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str, meta: &str, model: &[u8]) -> (Fixture, Project) {
    let dir = std::env::temp_dir().join(format!("ponko_unity_placed_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Assets")).unwrap();
    let write = |file: &str, bytes: &[u8]| std::fs::write(dir.join("Assets").join(file), bytes).unwrap();
    write("Car.fbx", model);
    write(
        "Car.fbx.meta",
        format!("guid: car00000\nModelImporter:\n{meta}").as_bytes(),
    );
    write("Tent.blend", b"");
    write("Tent.blend.meta", b"guid: tent0000\n");
    write(
        "Chrome.mat",
        b"--- !u!21 &2100000\nMaterial:\n  m_Name: Chrome\n  m_Shader: {fileID: 0}\n",
    );
    write("Chrome.mat.meta", b"guid: chrome00\n");
    let project = Project::open(&dir).unwrap();
    (Fixture(dir), project)
}

/// An override line of a prefab instance.
fn change(target: i64, path: &str, value: &str) -> String {
    format!(
        "    - target: {{fileID: {target}, guid: car00000, type: 3}}\n      propertyPath: {path}\n      value: {value}\n      objectReference: {{fileID: 0}}\n"
    )
}

/// The model placed at (10, 0, 5) as "Taxi", with more `changes` and the
/// lines of `after` below them.
fn placed(guid: &str, changes: &str, after: &str) -> String {
    let place = [
        change(ROOT_TRANSFORM, "m_LocalPosition.x", "10"),
        change(ROOT_TRANSFORM, "m_LocalPosition.y", "0"),
        change(ROOT_TRANSFORM, "m_LocalPosition.z", "5"),
        change(ROOT, "m_Name", "Taxi"),
    ]
    .concat();
    format!(
        "%YAML 1.1\n--- !u!1001 &500\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications:\n{place}{changes}{after}  m_SourcePrefab: {{fileID: 100100000, guid: {guid}, type: 3}}\n"
    )
}

fn import(project: &Project, dir: &Fixture, scene: &str) -> (Hierarchy, Json, Report) {
    let hierarchy = Hierarchy::build(&UnityFile::parse(scene).unwrap(), project).unwrap();
    let mut importer = Importer::new(project, dir.0.join("out"), "out/");
    let world = importer.scene(&hierarchy).unwrap();
    (hierarchy, world, importer.finish().unwrap())
}

fn object<'a>(scene: &'a Hierarchy, name: &str) -> &'a GameObject {
    let names: Vec<_> = scene.objects.iter().map(|o| &o.name).collect();
    scene
        .objects
        .iter()
        .find(|o| o.name == name)
        .unwrap_or_else(|| panic!("no {name} in {names:?}"))
}

/// Where the drawn entities are, in order.
fn places(world: &Json) -> Vec<[f64; 3]> {
    let drawn = world["entities"].as_array().unwrap().iter();
    drawn
        .map(|e| &e["components"])
        .filter(|c| c.get("Model").is_some())
        .map(|c| [0, 1, 2].map(|i| c["Transform3D"]["position"][i].as_f64().unwrap()))
        .collect()
}

#[test]
fn a_placed_model_comes_over_with_its_children() {
    let (dir, project) = fixture("children", "", include_bytes!("fixtures/car.fbx"));
    let (scene, world, report) = import(&project, &dir, &placed("car00000", "", ""));
    // The one object at the top of the file is the root itself.
    let names: Vec<_> = scene.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["Taxi", "Wheel", "Seat", "Bolt"]);
    assert!(scene.objects[0].model.is_some());
    // Unity mirrors x, Ponko z: the wheel, 2 m to the file's right, is 2 m
    // to the left of the car, and the bolt 3 m further.
    assert_eq!(places(&world), [[10.0, 0.0, -5.0], [8.0, 0.0, -5.0], [8.0, 0.0, -8.0]]);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(report.meshes, 3);
}

#[test]
fn changes_to_a_placed_models_objects_apply() {
    let (dir, project) = fixture("changes", "", include_bytes!("fixtures/car.fbx"));
    let changes = [
        change(WHEEL_TRANSFORM, "m_LocalPosition.y", "0.25"),
        change(WHEEL_TRANSFORM, "m_LocalScale.x", "2"),
        // Editor-only, and something the file no longer has.
        change(WHEEL_TRANSFORM, "m_LocalEulerAnglesHint.x", "90"),
        change(123, "m_Radius", "2"),
        format!("    - target: {{fileID: {WHEEL_RENDERER}, guid: car00000, type: 3}}\n      propertyPath: m_Materials.Array.data[0]\n      value:\n      objectReference: {{fileID: 2100000, guid: chrome00, type: 2}}\n"),
    ]
    .concat();
    let (scene, world, report) = import(&project, &dir, &placed("car00000", &changes, ""));
    let wheel = object(&scene, "Wheel");
    assert_eq!((wheel.local_position()[1], wheel.local_scale()[0]), (0.25, 2.0));
    assert_eq!(places(&world)[1], [8.0, 0.25, -5.0]);
    let renderer = wheel.component(23).unwrap();
    assert_eq!(
        renderer.body["m_Materials"][0].obj_ref().unwrap().guid.as_deref(),
        Some("chrome00")
    );
    let missed: Vec<_> = report.skipped.keys().collect();
    assert_eq!(missed, ["a change to something a model doesn't have: m_Radius"]);
}

#[test]
fn objects_hang_from_a_placed_models_children() {
    let (dir, project) = fixture("added", "", include_bytes!("fixtures/car.fbx"));
    let scene = placed("car00000", "", "")
        + &format!(
            "--- !u!4 &700 stripped\nTransform:\n  m_CorrespondingSourceObject: {{fileID: {WHEEL_TRANSFORM}, guid: car00000, type: 3}}\n  m_PrefabInstance: {{fileID: 500}}\n\
             --- !u!1 &40\nGameObject:\n  m_Name: Mud\n  m_IsActive: 1\n\
             --- !u!4 &41\nTransform:\n  m_GameObject: {{fileID: 40}}\n  m_Father: {{fileID: 700}}\n"
        );
    let (scene, ..) = import(&project, &dir, &scene);
    let mud = object(&scene, "Mud");
    assert_eq!(scene.objects[mud.parent.unwrap()].name, "Wheel");
    assert!(mud.model_attach.is_none());
}

#[test]
fn a_model_in_a_prefab_keeps_both_their_changes() {
    let (dir, _) = fixture("nested", "", include_bytes!("fixtures/car.fbx"));
    let assets = dir.0.join("Assets");
    let garage = placed("car00000", &change(WHEEL_TRANSFORM, "m_LocalPosition.y", "0.5"), "");
    std::fs::write(assets.join("Garage.prefab"), garage).unwrap();
    std::fs::write(assets.join("Garage.prefab.meta"), "guid: car00001\n").unwrap();
    let project = Project::open(&dir.0).unwrap();
    // The scene moves the prefab's wheel further, by the id it has there.
    let wheel = (500 ^ WHEEL_TRANSFORM) & i64::MAX;
    let scene = format!(
        "--- !u!1001 &800\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications:\n{}  m_SourcePrefab: {{fileID: 100100000, guid: car00001, type: 3}}\n",
        change(wheel, "m_LocalPosition.z", "1").replace("car00000", "car00001")
    );
    let (scene, world, report) = import(&project, &dir, &scene);
    let wheel = object(&scene, "Wheel");
    let [x, y, z] = wheel.local_position();
    assert!((x + 2.0).abs() < 1e-5 && y == 0.5 && z == 1.0, "{x} {y} {z}");
    assert_eq!(places(&world)[0], [10.0, 0.0, -5.0]);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
}

#[test]
fn a_removed_object_takes_everything_below_it_along() {
    let (dir, project) = fixture("removed", "", include_bytes!("fixtures/car.fbx"));
    let removed = format!("    m_RemovedGameObjects:\n    - {{fileID: {WHEEL}, guid: car00000, type: 3}}\n");
    let (scene, world, _) = import(&project, &dir, &placed("car00000", "", &removed));
    let names: Vec<_> = scene.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["Taxi", "Seat"], "the bolt on the wheel is gone too");
    assert_eq!(places(&world).len(), 1);
}

#[test]
fn settings_of_the_model_decide_what_its_objects_have() {
    let meta = "  meshes:\n    preserveHierarchy: 1\n    addColliders: 1\n";
    let (dir, project) = fixture("settings", meta, include_bytes!("fixtures/car.fbx"));
    let (scene, world, _) = import(&project, &dir, &placed("car00000", "", ""));
    // The root is an object of its own, above the file's.
    let body = object(&scene, "Body");
    assert_eq!(scene.objects[body.parent.unwrap()].name, "Taxi");
    assert_eq!(places(&world)[0], [10.0, 1.0, -5.0]);
    assert!(body.component(64).is_some(), "a mesh collider");
}

#[test]
fn a_model_that_cannot_be_read_says_which_and_why() {
    let (dir, project) = fixture(
        "unread",
        "",
        b"version https://git-lfs.github.com/spec/v1\noid sha256:0\n",
    );
    let (scene, _, report) = import(&project, &dir, &placed("car00000", "", ""));
    assert_eq!(scene.objects.len(), 1);
    assert_eq!(object(&scene, "Taxi").local_position(), [10.0, 0.0, 5.0]);
    let why: Vec<_> = report.skipped.keys().collect();
    assert_eq!(
        why,
        [
            "a model that can't be read: Assets/Car.fbx: only a Git LFS pointer, not the file itself (run `git lfs pull` in the Unity project)"
        ]
    );
    let (_, _, report) = import(&project, &dir, &placed("tent0000", "", ""));
    let why: Vec<_> = report.skipped.keys().collect();
    assert_eq!(why, ["an instance of a .blend file (only FBX and OBJ are read)"]);
}

#[test]
fn characters_that_stand_alike_share_a_file() {
    let (dir, project) = fixture("skins", "", include_bytes!("fixtures/skinned.fbx"));
    let two = placed("car00000", "", "")
        + &placed("car00000", "", "")
            .replace("&500", "&9000")
            .replace("value: 10", "value: 20");
    let (_, world, report) = import(&project, &dir, &two.replacen("%YAML 1.1\n", "", 2));
    let at = places(&world);
    assert_eq!(at.len(), 2);
    assert_eq!(at[1][0] - at[0][0], 10.0);
    assert_eq!(report.meshes, 1, "{world}");
}
