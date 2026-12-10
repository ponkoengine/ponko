//! Region saves (`Storage::save_world_by_region`): a slot saved region by
//! region loads back as the world; only regions and sections that changed
//! are written again; files of regions that are gone are deleted.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ponko::prelude::*;
use ponko::reflect::{SaveFormat, world_hash};
use ponko::storage::{RegionSaveStats, SaveRegion, SaveSection, SectionWriter};
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Serialize, Deserialize, Debug, PartialEq)]
struct Health(i32);

#[derive(Clone, Serialize, Deserialize)]
struct Clock {
    day: u32,
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-regions-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Bytes a game keeps outside the ECS, behind a shared handle.
#[derive(Clone, Default)]
struct Blob(Arc<Mutex<Vec<u8>>>);

impl SaveSection for Blob {
    fn capture(&self, _world: &World) -> SectionWriter {
        let copy = self.0.lock().unwrap().clone();
        Box::new(move |out| out.extend_from_slice(&copy))
    }
    fn restore(&self, _world: &mut World, bytes: &[u8]) -> Result<(), String> {
        if bytes.first() == Some(&0xFF) {
            return Err("a damaged blob".into());
        }
        *self.0.lock().unwrap() = bytes.to_vec();
        Ok(())
    }
}

fn setup(ctx: &mut Ctx, format: SaveFormat) {
    ctx.storage.set_save_format(format);
    ctx.world.reflect::<Health>();
    ctx.world.reflect_resource::<Clock>();
}

/// 4 regions of 25 entities each, and 10 entities without a region.
fn populate(world: &mut World) {
    world.insert_resource(Clock { day: 1 });
    for i in 0..100 {
        world.spawn((Health(i), SaveRegion((i % 4) as u64)));
    }
    for i in 0..10 {
        world.spawn((Health(1000 + i),));
    }
}

fn save(ctx: &mut Ctx) -> RegionSaveStats {
    ctx.storage
        .save_world_by_region(&ctx.world, "world")
        .unwrap()
        .wait()
        .expect("written")
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("saves/world.regions"))
        .map(|d| d.map(|e| e.unwrap().file_name().into_string().unwrap()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_region_slot_loads_back_as_the_world() {
    for format in [SaveFormat::Json, SaveFormat::Binary] {
        let dir = temp_dir(&format!("round-{format:?}"));
        let blob = Blob::default();
        *blob.0.lock().unwrap() = vec![1, 2, 3];
        let mut expected = 0;
        let b = blob.clone();
        Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
            setup(ctx, format);
            ctx.storage.add_save_section("blob", b).unwrap();
            populate(&mut ctx.world);
            // Holes in the ids, so they must be kept.
            let gone: Vec<Entity> = ctx.world.query::<Entity>().iter().step_by(9).collect();
            for e in gone {
                ctx.world.despawn(e);
            }
            expected = world_hash(&ctx.world);
            let stats = save(ctx);
            assert_eq!((stats.regions, stats.regions_written), (5, 5));
            assert_eq!((stats.sections, stats.sections_written), (1, 1));
            assert_eq!(ctx.storage.world_slots().unwrap(), ["world"]);
        });
        *blob.0.lock().unwrap() = Vec::new();
        let b = blob.clone();
        let world = Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
            setup(ctx, format);
            ctx.storage.add_save_section("blob", b).unwrap();
            ctx.load_world("world").unwrap();
        });
        assert_eq!(world_hash(&world), expected, "{format:?}");
        assert_eq!(*blob.0.lock().unwrap(), [1, 2, 3]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn only_what_changed_is_written_again() {
    let dir = temp_dir("dirty");
    let blob = Blob::default();
    let b = blob.clone();
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        setup(ctx, SaveFormat::Binary);
        ctx.storage.add_save_section("blob", b.clone()).unwrap();
        populate(&mut ctx.world);
        assert_eq!(save(ctx).regions_written, 5);
        let first = files(&dir);

        // Nothing changed: nothing is written.
        let again = save(ctx);
        assert_eq!(
            (again.regions_written, again.sections_written, again.bytes_written),
            (0, 0, 0)
        );
        assert_eq!(files(&dir), first);

        // One region changes.
        ctx.world.query::<(&mut Health, &SaveRegion)>().for_each(|(h, r)| {
            if r.0 == 2 {
                h.0 += 1;
            }
        });
        assert_eq!(save(ctx).regions_written, 1);

        // A resource lives in the region without a key.
        ctx.world.resource_mut::<Clock>().day = 2;
        assert_eq!(save(ctx).regions_written, 1);

        // A section that changed.
        b.0.lock().unwrap().push(7);
        let s = save(ctx);
        assert_eq!((s.regions_written, s.sections_written), (0, 1));

        // A region that is gone: its file goes too.
        let gone: Vec<Entity> = ctx
            .world
            .query::<(Entity, &SaveRegion)>()
            .iter()
            .filter(|(_, r)| r.0 == 3)
            .map(|(e, _)| e)
            .collect();
        for e in gone {
            ctx.world.despawn(e);
        }
        let s = save(ctx);
        assert_eq!((s.regions, s.regions_written), (4, 0));
        let names = files(&dir);
        // The manifest, its backup, 4 regions and the section.
        assert_eq!(names.len(), 7, "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with("r0000000000000003")), "{names:?}");
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_region_slot_and_a_single_file_slot_replace_each_other() {
    let dir = temp_dir("replace");
    let world = Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        setup(ctx, SaveFormat::Binary);
        populate(&mut ctx.world);
        save(ctx);
        // A single-file save of the slot makes the region save old.
        ctx.world.spawn((Health(-5),));
        ctx.storage.save_world(&ctx.world, "world").unwrap();
        assert!(files(&dir).is_empty(), "{:?}", files(&dir));
        assert_eq!(ctx.storage.world_slots().unwrap(), ["world"]);
        // And back.
        ctx.world.spawn((Health(-6),));
        save(ctx);
        assert!(!ctx.storage.exists("saves/world.save"));
        assert_eq!(ctx.storage.world_slots().unwrap(), ["world"]);
        let n = ctx.world.len();
        ctx.load_world("world").unwrap();
        assert_eq!(ctx.world.len(), n);
        ctx.storage.delete_world("world").unwrap();
        assert!(ctx.storage.world_slots().unwrap().is_empty());
        assert!(files(&dir).is_empty());
    });
    assert!(!world.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_section_the_game_lacks_or_cant_restore_fails_the_load() {
    let dir = temp_dir("sections");
    let blob = Blob::default();
    let b = blob.clone();
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        setup(ctx, SaveFormat::Json);
        ctx.storage.add_save_section("blob", b).unwrap();
        assert!(ctx.storage.add_save_section("not/a name", Blob::default()).is_err());
        ctx.world.spawn((Health(1),));
        save(ctx);
    });
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        setup(ctx, SaveFormat::Json);
        let e = ctx.world.spawn((Health(9),));
        let err = ctx.load_world("world").unwrap_err();
        assert!(err.to_string().contains("add_save_section"), "{err}");
        assert_eq!(ctx.world.get::<Health>(e), Some(&Health(9)), "the world is as it was");
    });
    *blob.0.lock().unwrap() = vec![0xFF];
    let b = blob.clone();
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        setup(ctx, SaveFormat::Json);
        ctx.storage.add_save_section("blob", b.clone()).unwrap();
        ctx.world.spawn((Health(1),));
        save(ctx);
        let err = ctx.load_world("world").unwrap_err();
        assert!(err.to_string().contains("a damaged blob"), "{err}");
    });
    let _ = std::fs::remove_dir_all(dir);
}
