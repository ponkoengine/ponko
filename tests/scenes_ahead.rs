//! Level files behind a loading screen (`AssetGroup::scene`, `level`), and
//! beside the level that is running (`Ctx::spawn_scene`, `enter_level`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ponko::assets::{AssetGroup, AssetSource, GroupId, GroupState, MemorySource};
use ponko::attach::Attached;
use ponko::d2::Transform as Transform2D;
use ponko::hierarchy::EntityName;
use ponko::prelude::*;
use ponko::tilemap::LevelOptions;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
struct Follows(Entity);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
struct Lever {
    pulled: bool,
}

/// Files in memory that count how often one is read.
#[derive(Clone)]
struct Counted {
    files: MemorySource,
    reads: Arc<AtomicU32>,
}

impl AssetSource for Counted {
    fn id(&self) -> &str {
        "counted"
    }

    fn contains(&self, name: &str) -> bool {
        self.files.contains(name)
    }

    fn size(&self, name: &str) -> Option<u64> {
        self.files.size(name)
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        if self.files.contains(name) {
            self.reads.fetch_add(1, Ordering::SeqCst);
        }
        self.files.read(name)
    }
}

fn png(shade: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(32, 32, image::Rgba([shade, 0, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

const MAP: &str = r#"<map version="1.10" orientation="orthogonal" width="2" height="1" tilewidth="16" tileheight="16">
 <tileset firstgid="1" name="t" tilewidth="16" tileheight="16" tilecount="4" columns="2"><image source="tiles.png" width="32" height="32"/></tileset>
 <layer id="1" name="ground" width="2" height="1"><data encoding="csv">1,2</data></layer>
 <objectgroup id="2" name="things"><object id="1" type="Bat" x="8" y="8"><point/></object></objectgroup>
</map>"#;

/// A hero with a hat, a lantern that a prefab makes (with a flame of another
/// prefab in it), a placed map, and a lever.
fn cave() -> Value {
    json!({ "format": "ponko-world", "version": 1, "entities": [
        { "entity": 3, "components": { "EntityName": "Hero", "Transform2D": { "position": [100.0, 50.0] },
            "Sprite": { "texture": "hero.png" } } },
        { "entity": 4, "components": { "EntityName": "Hat", "Transform2D": {}, "Follows": 9,
            "Attached": { "to": 3, "offset": [0.0, -10.0], "rotation": 0.0 }, "Sprite": { "texture": "hat.png" } } },
        { "entity": 9, "prefab": "lantern.json", "components": { "Transform2D": { "position": [10.0, 20.0] } } },
        { "entity": 12, "components": { "Transform2D": {}, "TileMapFile": { "path": "floor.tmx" } } },
        { "entity": 15, "components": { "EntityName": "Lever", "Transform2D": {}, "Lever": { "pulled": false } } }
    ] })
}

fn files() -> Counted {
    let sprite = |texture: &str| json!({ "Transform2D": {}, "Sprite": { "texture": texture } });
    let one = |c: Value| json!({ "format": "ponko-prefab", "version": 1, "components": c }).to_string();
    let lantern = json!({ "format": "ponko-prefab", "version": 2, "entities": [
        { "entity": 1, "components": sprite("lantern.png") },
        { "entity": 2, "prefab": "flame.json", "components": { "Attached": { "to": 1, "offset": [0.0, 4.0], "rotation": 0.0 } } }
    ] });
    let mut files = MemorySource::new("counted")
        .with("cave.json", cave().to_string())
        .with("lantern.json", lantern.to_string())
        .with("flame.json", one(sprite("flame.png")))
        .with("bat.json", one(sprite("bat.png")))
        .with("floor.tmx", MAP);
    for (i, name) in ["hero", "hat", "lantern", "flame", "bat", "tiles"].iter().enumerate() {
        files.insert(format!("{name}.png"), png(i as u8 * 40));
    }
    Counted {
        files,
        reads: Arc::default(),
    }
}

/// Runs `test` in a game that has these files.
fn with_files(files: &Counted, test: impl FnOnce(&mut Ctx)) {
    let source = files.clone();
    Game::new("scenes ahead", 1, 1)
        .hot_reload(false)
        .run_headless_with(0, move |ctx| {
            ctx.world.reflect::<Follows>();
            ctx.world.reflect::<Lever>();
            ctx.assets.add_background_source(source);
            test(ctx);
        });
}

/// Loads `group` a frame at a time; gives the progress of every frame.
fn load(ctx: &mut Ctx, group: AssetGroup) -> (GroupId, Vec<f32>) {
    let id = ctx.assets.start_group(group);
    let mut progress = vec![ctx.assets.group_progress(id).fraction()];
    let start = std::time::Instant::now();
    while ctx.assets.group_state(id) == GroupState::Loading {
        assert!(start.elapsed().as_secs() < 60, "the group never got ready");
        ctx.pump_asset_groups();
        progress.push(ctx.assets.group_progress(id).fraction());
        std::thread::yield_now();
    }
    (id, progress)
}

fn named(ctx: &mut Ctx, name: &str) -> Vec<Entity> {
    let mut q = ctx.world.query::<(Entity, &EntityName)>();
    q.iter().filter(|(_, n)| n.0 == name).map(|(e, _)| e).collect()
}

fn position(ctx: &Ctx, e: Entity) -> Vec2 {
    ctx.world.get::<Transform2D>(e).unwrap().position
}

#[test]
fn a_level_loaded_ahead_reads_no_file_when_it_is_opened() {
    let files = files();
    with_files(&files, |ctx| {
        let (id, progress) = load(ctx, AssetGroup::new("cave").scene("cave.json"));
        assert_eq!(
            ctx.assets.group_state(id),
            GroupState::Ready,
            "{:?}",
            ctx.assets.group_error(id)
        );
        let all = ctx.assets.group_progress(id);
        assert_eq!(all.total, all.loaded);
        // The level, two prefabs, the map and the five pictures of them.
        assert_eq!(all.total, 9);
        assert!(progress.is_sorted(), "never back: {progress:?}");
        assert!(progress[0] == 0.0 && progress.last() == Some(&1.0));

        files.reads.store(0, Ordering::SeqCst);
        ctx.load_scene("cave.json").unwrap();
        assert_eq!(files.reads.load(Ordering::SeqCst), 0, "all of it was there");
        assert_eq!(named(ctx, "Hero").len(), 1);
        assert_eq!(
            ctx.world.query::<&ponko::tilemap::LevelRoot>().count(),
            1,
            "the map is placed"
        );

        // Once: a level isn't kept in memory for good. The rest is.
        ctx.load_scene("cave.json").unwrap();
        assert_eq!(files.reads.load(Ordering::SeqCst), 2, "the level and its map");

        // Freed, with what it names; loading it again reads it again.
        let textures = ctx.live_counts().textures;
        ctx.assets.free_group(id);
        ctx.pump_asset_groups();
        assert_eq!(ctx.live_counts().textures, textures - 5);
        files.reads.store(0, Ordering::SeqCst);
        load(ctx, AssetGroup::new("cave").scene("cave.json"));
        assert_eq!(files.reads.load(Ordering::SeqCst), 9);
    });
}

#[test]
fn a_map_and_a_prefab_are_loaded_ahead_too() {
    let files = files();
    with_files(&files, |ctx| {
        let options = LevelOptions::default().prefab("Bat", "bat.json");
        let group = AssetGroup::new("floor")
            .level("floor.tmx", &options)
            .scene("lantern.json");
        let (id, _) = load(ctx, group);
        assert_eq!(
            ctx.assets.group_state(id),
            GroupState::Ready,
            "{:?}",
            ctx.assets.group_error(id)
        );
        files.reads.store(0, Ordering::SeqCst);
        ctx.enter_level("floor.tmx", Vec2::ZERO, options).unwrap();
        ctx.spawn_prefab("lantern.json", Vec2::ZERO).unwrap();
        assert_eq!(files.reads.load(Ordering::SeqCst), 0);

        let (id, _) = load(
            ctx,
            AssetGroup::new("gone").level("nowhere.tmx", &LevelOptions::default()),
        );
        assert_eq!(ctx.assets.group_state(id), GroupState::Failed);
        assert_eq!(ctx.assets.group_error(id).unwrap().path(), Some("nowhere.tmx"));
    });
}

#[test]
fn a_picture_that_is_missing_is_stood_in_for_and_a_prefab_that_is_missing_fails() {
    let mut files = files();
    let level = |c: Value| json!({ "format": "ponko-world", "version": 1, "entities": [c] }).to_string();
    let ghost = json!({ "entity": 1, "components": { "Transform2D": {}, "Sprite": { "texture": "ghost.png" } } });
    files.files.insert("ghost.json", level(ghost));
    files
        .files
        .insert("broken.json", level(json!({ "entity": 1, "prefab": "nowhere.json" })));
    with_files(&files, |ctx| {
        let (id, _) = load(ctx, AssetGroup::new("ghost").scene("ghost.json"));
        assert_eq!(
            ctx.assets.group_state(id),
            GroupState::Ready,
            "{:?}",
            ctx.assets.group_error(id)
        );
        ctx.load_scene("ghost.json").unwrap();

        let (id, _) = load(ctx, AssetGroup::new("broken").scene("broken.json"));
        assert_eq!(ctx.assets.group_state(id), GroupState::Failed);
        assert_eq!(ctx.assets.group_error(id).unwrap().path(), Some("nowhere.json"));
    });
}

#[test]
fn a_level_beside_the_running_one_comes_and_goes_as_one_thing() {
    with_files(&files(), |ctx| {
        ctx.load_scene("cave.json").unwrap();
        let there: Vec<Entity> = ctx.world.query::<Entity>().iter().collect();
        let hero = named(ctx, "Hero")[0];

        let a = ctx.spawn_scene("cave.json", vec2(1000.0, 0.0)).unwrap();
        let b = ctx.spawn_scene("cave.json", vec2(2000.0, 0.0)).unwrap();
        assert_eq!(named(ctx, "Hero").len(), 3);
        for (root, x) in [(a, 1000.0), (b, 2000.0)] {
            let level = ctx.world.get::<SceneRoot>(root).unwrap().clone();
            assert_eq!(level.path, "cave.json");
            let of = |id| level.entity(id).unwrap();
            assert_eq!(position(ctx, of(3)), vec2(x + 100.0, 50.0));
            assert_eq!(position(ctx, of(4)), vec2(x + 100.0, 40.0), "moved once, by the hero");
            assert_eq!(ctx.world.get::<Attached>(of(4)).unwrap().to, of(3));
            assert_eq!(ctx.world.get::<Follows>(of(4)), Some(&Follows(of(9))));
            let parts = &ctx.world.get::<PrefabParts>(of(9)).unwrap().0;
            assert_eq!(
                position(ctx, parts[0]),
                vec2(x + 10.0, 24.0),
                "the flame is in the lantern"
            );
            assert!(
                level
                    .entities()
                    .all(|e| ctx.world.get::<BelongsToLevel>(e) == Some(&BelongsToLevel(root)))
            );
        }
        // The hero of the first is taken along to where the game goes on.
        let taken = ctx.world.get::<SceneRoot>(a).unwrap().entity(3).unwrap();
        ctx.world.remove::<BelongsToLevel>(taken);
        assert!(ctx.despawn_level(a) && !ctx.despawn_level(a));
        assert!(ctx.despawn_level(b));
        let left: Vec<Entity> = ctx.world.query::<Entity>().iter().collect();
        assert!(ctx.world.is_alive(taken) && ctx.world.is_alive(hero));
        assert_eq!(
            left.len(),
            there.len() + 1,
            "the level that was there, and the one taken along"
        );

        // Nothing is left of one that can't be spawned.
        assert!(ctx.spawn_scene("lantern.json", Vec2::ZERO).is_err());
        assert_eq!(ctx.world.query::<Entity>().count(), left.len());
    });
}

#[test]
fn a_level_file_remembers_what_happened_in_it() {
    with_files(&files(), |ctx| {
        let enter = |ctx: &mut Ctx| {
            ctx.enter_level("cave.json", vec2(500.0, 0.0), LevelOptions::default())
                .unwrap()
        };
        let cave = enter(ctx);
        let of = |ctx: &Ctx, root, id| ctx.world.get::<SceneRoot>(root).unwrap().entity(id).unwrap();
        let lever = of(ctx, cave, 15);
        ctx.world.get_mut::<Lever>(lever).unwrap().pulled = true;
        let lantern = of(ctx, cave, 9);
        ctx.despawn_prefab(lantern);
        assert!(ctx.leave_level(cave));
        assert_eq!(ctx.world.query::<Entity>().count(), 0);

        let cave = enter(ctx);
        let lever = of(ctx, cave, 15);
        assert_eq!(ctx.world.get::<Lever>(lever), Some(&Lever { pulled: true }));
        assert!(!ctx.world.is_alive(of(ctx, cave, 9)), "the lantern is gone");
        let hero = named(ctx, "Hero")[0];
        assert_eq!(position(ctx, hero), vec2(600.0, 50.0));
    });
}
