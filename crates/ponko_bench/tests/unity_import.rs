//! Levels that `ponko_unity` imports, loaded with the engine: neither of
//! the two crates depends on the other.

use std::path::{Path, PathBuf};

use ponko::assets::MemorySource;
use ponko::hierarchy::EntityName;
use ponko::prelude::*;
use ponko_unity::{Hierarchy, Importer, Project, Report, UnityFile};

/// A Unity project and what is imported from it, removed at the end.
struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Imports `scene` of a project with these `files` (name, content), each
/// with the GUID `file0000`, `file0001`, ... in order, into `level/`.
fn import(name: &str, files: &[(&str, &[u8])], scene: &str) -> (Fixture, Report) {
    let dir = std::env::temp_dir().join(format!("ponko_load_unity_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fixture = Fixture(dir);
    let assets = fixture.0.join("Assets");
    std::fs::create_dir_all(&assets).expect("writable");
    for (i, (file, content)) in files.iter().enumerate() {
        std::fs::write(assets.join(file), content).expect("writable");
        std::fs::write(assets.join(format!("{file}.meta")), format!("guid: file{i:04}\n")).expect("writable");
    }
    let project = Project::open(&fixture.0).expect("a project");
    let hierarchy = Hierarchy::build(&UnityFile::parse(scene).expect("a scene"), &project).expect("objects");
    let out = fixture.0.join("out");
    let mut importer = Importer::new(&project, out.join("level"), "level");
    let world = importer.scene(&hierarchy).expect("imported");
    let report = importer.finish().expect("written");
    std::fs::write(out.join("level/Level.json"), world.to_string()).expect("writable");
    (fixture, report)
}

/// Everything below `dir`, by its name from there, as a game has it.
fn assets(dir: &Path) -> MemorySource {
    let mut source = MemorySource::new("imported");
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("readable") {
            let path = entry.expect("readable").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path
                .strip_prefix(dir)
                .expect("below it")
                .to_string_lossy()
                .replace('\\', "/");
            source = source.with(name, std::fs::read(&path).expect("readable"));
        }
    }
    source
}

/// Loads the level in a game and hands the world to `look`.
fn load(fixture: &Fixture, look: impl FnOnce(&mut Ctx)) {
    Game::new("imported", 1, 1)
        .hot_reload(false)
        .run_headless_with(0, |ctx| {
            ctx.assets.add_source(assets(&fixture.0.join("out")));
            if let Err(e) = ctx.load_scene("level/Level.json") {
                panic!("the imported level doesn't load: {e}");
            }
            look(ctx);
        });
}

/// Object `id` called `name`, `x` to the right, with the `components` (class
/// number, type and fields) after its transform.
fn object(id: u32, name: &str, x: f32, components: &[(u32, &str, &str)]) -> String {
    let listed: String = (0..=components.len())
        .map(|i| format!("  - component: {{fileID: {}}}\n", id as usize + 1 + i))
        .collect();
    let mut text = format!(
        "--- !u!1 &{id}\nGameObject:\n  m_Component:\n{listed}  m_Name: {name}\n  m_IsActive: 1\n\
         --- !u!4 &{}\nTransform:\n  m_GameObject: {{fileID: {id}}}\n  m_LocalPosition: {{x: {x}, y: 0, z: 0}}\n",
        id + 1
    );
    for ((class, kind, fields), at) in components.iter().zip(id + 2..) {
        text += &format!("--- !u!{class} &{at}\n{kind}:\n  m_GameObject: {{fileID: {id}}}\n{fields}");
    }
    text
}

/// Unity's own cube with the material `guid`.
fn cube(guid: &str) -> [String; 2] {
    [
        "  m_Mesh: {fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}\n".into(),
        format!("  m_Enabled: 1\n  m_Materials:\n  - {{fileID: 2100000, guid: {guid}, type: 2}}\n"),
    ]
}

#[test]
fn a_level_with_a_broken_texture_loads() {
    let wall = b"--- !u!21 &2100000\nMaterial:\n  m_Name: Wall\n  m_SavedProperties:\n    m_TexEnvs:\n\
        \x20   - _MainTex:\n        m_Texture: {fileID: 2800000, guid: file0002, type: 3}\n";
    let plain = b"--- !u!21 &2100000\nMaterial:\n  m_Name: Plain\n";
    let pointer = b"version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 9\n";
    let [mesh, painted] = cube("file0000");
    let [_, bare] = cube("file0001");
    let scene = object(
        10,
        "Wall",
        0.0,
        &[(33, "MeshFilter", &mesh), (23, "MeshRenderer", &painted)],
    ) + &object(
        20,
        "Block",
        3.0,
        &[(33, "MeshFilter", &mesh), (23, "MeshRenderer", &bare)],
    );
    let files: [(&str, &[u8]); 3] = [("Wall.mat", wall), ("Plain.mat", plain), ("Wall.png", pointer)];
    let (fixture, report) = import("texture", &files, &scene);
    let why: Vec<_> = report.skipped.keys().collect();
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(
        why[0].contains("Assets/Wall.png") && why[0].contains("git lfs pull"),
        "{why:?}"
    );
    load(&fixture, |ctx| {
        assert_eq!(ctx.world.query::<&Model>().count(), 2, "both cubes are there");
    });
}

#[test]
fn a_level_keeps_its_names_and_lights() {
    let light =
        |kind: u32| format!("  m_Enabled: 1\n  m_Type: {kind}\n  m_Intensity: 1\n  m_Range: 5\n  m_SpotAngle: 40\n");
    let (spot, sun, point) = (light(0), light(1), light(2));
    let scene = object(10, "SpawnPoint", 4.0, &[])
        + &object(20, "Lamp", 1.0, &[(108, "Light", &point)])
        + &object(30, "Torch", 2.0, &[(108, "Light", &spot)])
        + &object(40, "Sun", 0.0, &[(108, "Light", &sun)]);
    let (fixture, report) = import("names", &[], &scene);
    assert_eq!(report.lights, 3);
    load(&fixture, |ctx| {
        let spawn = ctx
            .world
            .query::<(&EntityName, &d3::Transform)>()
            .iter()
            .find(|(name, _)| name.0 == "SpawnPoint")
            .map(|(_, at)| at.position);
        assert_eq!(spawn, Some(vec3(4.0, 0.0, 0.0)));
        assert_eq!(ctx.world.query::<&d3::PointLight>().count(), 1);
        assert_eq!(ctx.world.query::<&d3::SpotLight>().count(), 1);
        let look = ctx.world.get_resource::<LevelLook>().expect("the level's look");
        assert_eq!(look.sun.height, Some(0.0), "it shines level, as an unturned light does");
    });
}
