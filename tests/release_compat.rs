//! Files every release wrote keep loading with the same meaning
//! (STABILITY.md, "After 1.0", "Files").
//!
//! `tests/fixtures/releases/<tag>/` holds what one release wrote, built
//! against that release's own engine by `scripts/release-fixtures.py
//! generate <tag>` (its generator is `scripts/release-fixtures/generate.rs`,
//! and the values asserted here are the ones it writes). For every release
//! folder these tests load its saved world (JSON, and binary where the
//! release had it), the same file as a scene, its prefab, and its asset pack
//! (where the release had packs), and check what comes back.
//!
//! A new release's folder is picked up without a change here. These tests
//! only read the checked-in bytes; `release-fixtures.py check` keeps them
//! as recorded. Never edit or regenerate a release's fixtures to make a test
//! pass: a failure means files that release wrote no longer load.

mod common;

use std::path::{Path, PathBuf};

use common::TempAsset;
#[allow(unused_imports)]
use ponko::d2::Transform as Transform2D;
use ponko::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

// The generator's game-side types: their names and fields are part of the
// fixtures.

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Component)]
struct Health {
    current: f32,
    max: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
struct Team(u8);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
struct Follows(Entity);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Component)]
struct Label {
    name: String,
    note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
enum Mood {
    Calm,
    Alert { since: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Score {
    red: u32,
    blue: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Round(u32);

fn reflect_all(w: &mut World) {
    w.reflect::<Transform2D>();
    w.reflect::<ponko::attach::Attached>();
    w.reflect::<Health>();
    w.reflect::<Team>();
    w.reflect::<Follows>();
    w.reflect::<Label>();
    w.reflect::<Mood>();
    w.reflect_resource::<Score>();
    w.reflect_resource::<Round>();
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/releases")
}

/// Every release folder (`v*`), oldest first.
fn releases() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(fixtures())
        .expect("tests/fixtures/releases exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir() && p.file_name().unwrap().to_string_lossy().starts_with('v'))
        .collect();
    found.sort();
    assert!(!found.is_empty(), "no release fixtures found");
    found
}

fn tag(dir: &Path) -> String {
    dir.file_name().unwrap().to_string_lossy().into_owned()
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("can't read {}: {e}", path.display()))
}

fn text(path: &Path) -> String {
    String::from_utf8(read(path)).unwrap_or_else(|e| panic!("{} is not UTF-8: {e}", path.display()))
}

fn manifest(dir: &Path) -> Value {
    serde_json::from_str(&text(&dir.join("manifest.json"))).expect("manifest.json is JSON")
}

/// The releases whose manifest lists `file`.
fn releases_with(file: &str) -> Vec<PathBuf> {
    releases()
        .into_iter()
        .filter(|d| manifest(d)["files"].get(file).is_some())
        .collect()
}

fn find(world: &mut World, name: &str) -> Entity {
    let mut q = world.query::<(Entity, &Label)>();
    let found: Vec<Entity> = q.iter().filter(|(_, l)| l.name == name).map(|(e, _)| e).collect();
    assert_eq!(found.len(), 1, "one entity labelled {name:?}");
    found[0]
}

/// What the generator's world holds, however a release numbered its
/// entities.
fn assert_generated_world(world: &mut World, release: &str) {
    assert_eq!(
        world.len(),
        4,
        "{release}: four saved entities (the unreflected one is not saved)"
    );
    let base = find(world, "Base \"north\" ✓");
    let t = world.get::<Transform2D>(base).unwrap();
    assert_eq!(
        (t.position, t.rotation, t.scale),
        (vec2(120.5, -64.0), 0.25, vec2(2.0, -1.0)),
        "{release}"
    );
    assert_eq!(
        world.get::<Health>(base),
        Some(&Health {
            current: 37.5,
            max: 100.0
        })
    );
    assert_eq!(world.get::<Team>(base), Some(&Team(1)));
    assert_eq!(world.get::<Mood>(base), Some(&Mood::Alert { since: 42 }));
    assert_eq!(
        world.get::<Label>(base).unwrap().note.as_deref(),
        Some("line one\nline two")
    );

    let mut attached = world.query::<(Entity, &ponko::attach::Attached)>();
    let turrets: Vec<_> = attached.iter().map(|(e, a)| (e, a.to)).collect();
    assert_eq!(turrets.len(), 1, "{release}: one attached entity");
    let (turret, to) = turrets[0];
    assert_eq!(to, base, "{release}: the attachment still points at the base");
    assert_eq!(world.get::<Team>(turret), Some(&Team(1)));

    let mut follows = world.query::<(&Follows, &Mood, &Team)>();
    let scouts: Vec<_> = follows.iter().map(|(f, m, t)| (*f, *m, *t)).collect();
    assert_eq!(
        scouts,
        vec![(Follows(base), Mood::Calm, Team(2))],
        "{release}: an entity id inside a game component is remapped with the rest"
    );

    let marker = find(world, "marker");
    assert_eq!(world.get::<Transform2D>(marker).unwrap().position, vec2(-1.0, 0.5));
    assert_eq!(world.get::<Label>(marker).unwrap().note, None);

    assert_eq!(*world.resource::<Score>(), Score { red: 3, blue: 7 });
    assert_eq!(world.resource::<Round>().0, 12);
}

#[test]
fn every_release_folder_has_a_manifest_that_names_it() {
    for dir in releases() {
        let m = manifest(&dir);
        let release = tag(&dir);
        assert_eq!(m["tag"], json!(release));
        assert_eq!(
            format!("v{}", m["engine_version"].as_str().unwrap()),
            release,
            "the tag's crate version"
        );
        let revision = m["engine_revision"].as_str().unwrap_or_default();
        assert!(
            revision.len() == 40 && revision.chars().all(|c| c.is_ascii_hexdigit()),
            "{release}: engine_revision is a full commit id"
        );
        for file in m["files"].as_object().unwrap().keys() {
            assert!(dir.join(file).exists(), "{release}/{file} is listed and present");
        }
    }
}

#[test]
fn every_releases_saved_world_loads_with_the_same_meaning() {
    for dir in releases_with("world.json") {
        let release = tag(&dir);
        let save: Value = serde_json::from_str(&text(&dir.join("world.json"))).unwrap();
        assert_eq!(save["format"], "ponko-world", "{release}");
        assert_eq!(save["not_saved"], json!({ "Secret": 1 }), "{release}");
        let mut world = World::new();
        reflect_all(&mut world);
        world
            .load(&save)
            .unwrap_or_else(|e| panic!("{release}'s world.json no longer loads: {e}"));
        assert_generated_world(&mut world, &release);
    }
}

#[test]
fn every_releases_binary_save_holds_its_json_save() {
    use ponko::reflect::SaveFormat;
    let found = releases_with("world.save");
    assert!(!found.is_empty(), "a release with binary saves (0.2.0-rc.1 on)");
    for dir in found {
        let release = tag(&dir);
        let bytes = read(&dir.join("world.save"));
        assert_eq!(SaveFormat::detect(&bytes), SaveFormat::Binary, "{release}");
        let decoded =
            SaveFormat::decode(&bytes).unwrap_or_else(|e| panic!("{release}'s world.save no longer decodes: {e}"));
        let json: Value = serde_json::from_str(&text(&dir.join("world.json"))).unwrap();
        assert_eq!(decoded, json, "{release}: the binary save is the JSON save");
        let mut world = World::new();
        reflect_all(&mut world);
        world.load(&decoded).unwrap();
        assert_generated_world(&mut world, &release);
    }
}

#[test]
fn every_releases_saved_world_loads_as_a_scene() {
    for dir in releases_with("world.json") {
        let release = tag(&dir);
        let file = TempAsset::with_contents("release-scene.json", &text(&dir.join("world.json")));
        let mut world = Game::new("release compat", 1, 1).run_headless_with(0, |ctx| {
            reflect_all(&mut ctx.world);
            ctx.world.spawn((Team(99),)); // replaced by the scene
            ctx.load_scene(file.name())
                .unwrap_or_else(|e| panic!("{release}'s world no longer loads as a scene: {e}"));
        });
        assert_generated_world(&mut world, &release);
    }
}

#[test]
fn every_releases_prefab_spawns_with_its_saved_components() {
    for dir in releases_with("prefab.json") {
        let release = tag(&dir);
        let file = TempAsset::with_contents("release-prefab.json", &text(&dir.join("prefab.json")));
        let mut spawned = None;
        let world = Game::new("release compat", 1, 1).run_headless_with(0, |ctx| {
            reflect_all(&mut ctx.world);
            spawned = Some(
                ctx.spawn_prefab(file.name(), vec2(10.0, 20.0))
                    .unwrap_or_else(|e| panic!("{release}'s prefab no longer spawns: {e}")),
            );
        });
        let e = spawned.unwrap();
        let t = world.get::<Transform2D>(e).unwrap();
        assert_eq!(t.position, vec2(10.0, 20.0), "{release}: the spawner's position");
        assert_eq!((t.rotation, t.scale), (0.75, vec2(1.5, 1.5)), "{release}");
        assert_eq!(
            world.get::<Health>(e),
            Some(&Health {
                current: 8.0,
                max: 12.0
            })
        );
        assert_eq!(world.get::<Team>(e), Some(&Team(3)));
        assert_eq!(world.get::<Mood>(e), Some(&Mood::Alert { since: 7 }));
        let label = world.get::<Label>(e).unwrap();
        assert_eq!(label.name, "Palm \"tall\" ✓");
        assert_eq!(label.note.as_deref(), Some("two\nlines"));
    }
}

/// The files of `tests/fixtures/releases/pack-input`, by pack name.
fn pack_input() -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.push((name, read(&path)));
            }
        }
    }
    let root = fixtures().join("pack-input");
    let mut out = Vec::new();
    walk(&root, &root, &mut out);
    out.sort();
    out
}

#[test]
fn every_releases_asset_pack_opens_with_the_same_files() {
    use ponko::assets::{AssetSource, PackSource};
    let found = releases_with("assets.pack");
    assert!(!found.is_empty(), "a release with asset packs (0.2.0-rc.1 on)");
    let expected = pack_input();
    for dir in found {
        let release = tag(&dir);
        let pack = PackSource::from_bytes(release.clone(), read(&dir.join("assets.pack")))
            .unwrap_or_else(|e| panic!("{release}'s assets.pack no longer opens: {e}"));
        let names: Vec<&str> = pack.names().collect();
        let want: Vec<&str> = expected.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, want, "{release}: the pack's names");
        for (name, bytes) in &expected {
            assert_eq!(
                &pack.read(name).unwrap_or_else(|e| panic!("{release}: {name}: {e}")),
                bytes,
                "{release}: {name} unpacks to the bytes that were packed"
            );
        }
    }
}
