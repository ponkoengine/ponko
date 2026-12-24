//! What a load menu shows of the save slots: text, time, playtime, version,
//! and what is damaged.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ponko::prelude::*;
use ponko::reflect::{SaveFormat, SaveMigrations};
use ponko::storage::SaveNote;

/// A folder of the test's own, gone at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ponko-slots-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join("saves").join(name)
    }

    /// What is in `saves/`, without backups.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join("saves"))
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn play(dir: &Folder, ticks: u64, step: impl FnOnce(&mut Ctx)) {
    Game::new("slots", 320, 180)
        .data_dir(&dir.0)
        .run_headless_with(ticks, |ctx| {
            ctx.world.spawn((d2::Transform::at(vec2(1.0, 2.0)),));
            step(ctx);
        });
}

fn cut(file: &Path) {
    let bytes = std::fs::read(file).unwrap();
    std::fs::write(file, &bytes[..bytes.len() / 2]).unwrap();
}

#[test]
fn every_kind_of_save_is_listed_with_its_text_and_playtime() {
    let dir = Folder::new("kinds");
    play(&dir, 0, |ctx| {
        ctx.time.set_playtime(Duration::from_secs(3 * 3600 + 12 * 60));
        ctx.save_slot("one", "Forest, level 7").unwrap();
        ctx.storage.set_save_note("Cave");
        ctx.storage.set_save_format(SaveFormat::Binary);
        ctx.save_world_in_background("two").unwrap();
        ctx.save_world_by_region("three").unwrap();
        let slots = ctx.storage.slots().unwrap();
        let mut seen: Vec<_> = slots.iter().map(|s| (&*s.name, &*s.text)).collect();
        seen.sort_unstable();
        assert_eq!(seen, [("one", "Forest, level 7"), ("three", "Cave"), ("two", "Cave")]);
        for slot in &slots {
            assert!(slot.loads(), "{slot:?}");
            assert_eq!(slot.playtime.unwrap().as_secs(), 11_520, "{slot:?}");
            assert!(slot.ago().unwrap() < Duration::from_secs(60), "{slot:?}");
        }
    });
}

#[test]
fn the_playtime_leaves_out_pauses_and_goes_on_from_the_save() {
    let dir = Folder::new("playtime");
    let mut tick = 0;
    Game::new("slots", 320, 180)
        .data_dir(&dir.0)
        .headless_frames(true)
        .fixed_hz(10)
        .system(move |ctx: &mut Ctx| {
            tick += 1;
            match tick {
                // Ten frames of 0.1 seconds.
                10 => {
                    assert!((ctx.time.playtime().as_secs_f64() - 1.0).abs() < 1e-6);
                    ctx.time.pause();
                }
                20 => {
                    assert!((ctx.time.playtime().as_secs_f64() - 1.0).abs() < 1e-6);
                    ctx.save_world("a").unwrap();
                    ctx.time.set_playtime(Duration::ZERO);
                    ctx.load_world("a").unwrap();
                    assert!((ctx.time.playtime().as_secs_f64() - 1.0).abs() < 1e-6);
                    let slot = ctx.storage.latest_slot().unwrap().unwrap();
                    assert!((slot.playtime.unwrap().as_secs_f64() - 1.0).abs() < 1e-6);
                }
                _ => {}
            }
        })
        .run_headless(20);
}

#[test]
fn continue_takes_the_newest_save_that_can_be_loaded() {
    let dir = Folder::new("latest");
    play(&dir, 0, |ctx| {
        assert!(ctx.storage.latest_slot().unwrap().is_none());
        for name in ["old", "whole", "flipped", "cut"] {
            ctx.save_slot(name, name).unwrap();
            std::thread::sleep(Duration::from_millis(3));
        }
        ctx.world.insert_resource(SaveMigrations::new(2));
    });
    cut(&dir.file("cut.json"));
    // As long as it was, and yet not the same.
    let whole = std::fs::read(dir.file("flipped.json")).unwrap();
    std::fs::write(dir.file("flipped.json"), vec![0; whole.len()]).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    play(&dir, 0, |ctx| {
        ctx.world.insert_resource(SaveMigrations::new(2));
        ctx.save_slot("newer", "newer").unwrap();
    });
    play(&dir, 0, |ctx| {
        let slots = ctx.storage.slots().unwrap();
        let names: Vec<_> = slots.iter().map(|s| &*s.name).collect();
        assert_eq!(
            names,
            ["newer", "cut", "flipped", "whole", "old"],
            "the newest first: {slots:?}"
        );
        assert!(slots[0].from_newer_version && !slots[0].loads());
        assert!(slots[1].broken);
        let last = ctx.storage.latest_slot().unwrap().unwrap();
        assert_eq!(last.name, "whole");
        ctx.load_world(&last.name).unwrap();
    });
}

#[test]
fn a_save_without_its_note_is_listed_with_what_it_says_itself() {
    let dir = Folder::new("alone");
    play(&dir, 0, |ctx| {
        ctx.time.set_playtime(Duration::from_secs(90));
        ctx.save_slot("a", "Forest").unwrap();
    });
    // Copied from another computer without the file beside it.
    std::fs::remove_file(dir.file("a.about")).unwrap();
    play(&dir, 0, |ctx| {
        let slot = ctx.storage.latest_slot().unwrap().unwrap();
        assert_eq!((&*slot.name, &*slot.text), ("a", ""));
        assert_eq!(slot.playtime, Some(Duration::from_secs(90)));
        assert!(slot.saved_at.is_some());
    });
}

#[test]
fn a_deleted_slot_leaves_nothing_and_a_new_save_has_no_old_picture() {
    let dir = Folder::new("delete");
    play(&dir, 0, |ctx| {
        ctx.save_slot("a", SaveNote::text("Forest").with_picture()).unwrap();
        ctx.save_world_by_region("b").unwrap().wait().unwrap();
        for name in ["a.png", "b.png"] {
            std::fs::write(dir.file(name), b"a picture").unwrap();
        }
        ctx.save_world("a").unwrap();
        assert!(!dir.file("a.png").exists());
        ctx.storage.delete_world("a").unwrap();
        ctx.storage.delete_world("b").unwrap();
        let left: Vec<_> = dir.files().into_iter().filter(|name| name != "b.regions").collect();
        assert!(left.is_empty(), "{left:?}");
    });
}
