//! What a save keeps, and what happens when it can't: it fails by name and
//! leaves the old one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ponko::prelude::*;
use ponko::reflect::SaveFormat;
use serde::{Deserialize, Serialize};

/// Explored tiles by position: JSON has no such keys.
#[derive(Component, Clone, Default, Serialize, Deserialize)]
struct Seen(HashMap<(i32, i32), u8>);

#[derive(Clone, Default, Serialize, Deserialize)]
struct Explored(HashMap<(i32, i32), u8>);

/// Every file below `dir`, with its bytes.
fn all_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(all_files(&path));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            files.push((path, bytes));
        }
    }
    files.sort();
    files
}

#[test]
fn a_value_that_cannot_be_saved_fails_every_save_by_name_and_keeps_the_old_slot() {
    let dir = std::env::temp_dir().join(format!("ponko-save-integrity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        ctx.world.reflect::<Seen>();
        ctx.world.reflect_resource::<Explored>();
        ctx.world.insert_resource(Explored::default());
        ctx.storage.save_world(&ctx.world, "s").unwrap();
        let before = all_files(&dir);
        let refused = |ctx: &mut Ctx, named: &str| {
            let (storage, world) = (&mut ctx.storage, &ctx.world);
            for result in [
                storage.save_world(world, "s"),
                storage.save_world_in_background(world, "s").unwrap().wait(),
                storage.save_world_by_region(world, "s").unwrap().wait().map(drop),
                ctx.assets.save_scene(world, "test-integrity-refused.json"),
            ] {
                let error = result.unwrap_err().to_string();
                assert!(error.contains(named) && error.contains("list of pairs"), "{error}");
                assert_eq!(all_files(&dir), before, "the slot is as it was");
            }
        };
        let tiles = HashMap::from([((3, 4), 1)]);
        let bad = ctx.world.spawn((Seen(tiles.clone()),));
        refused(ctx, &format!("`Seen` on entity {}", bad.to_bits()));
        ctx.world.despawn(bad);
        ctx.world.insert_resource(Explored(tiles));
        refused(ctx, "resource `Explored`");
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[derive(Component, Clone, Debug, Serialize, Deserialize)]
struct Cooldown {
    left: f32,
    max: Option<f64>,
    by_level: HashMap<u8, f32>,
    kind: Kind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Kind {
    Named { name: String },
    Timed { at: [f32; 2] },
}

#[test]
fn infinity_and_nan_come_back_from_both_formats_and_the_backup() {
    let dir = std::env::temp_dir().join(format!("ponko-save-floats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        ctx.world.reflect::<Cooldown>();
        let odd_nan = f32::from_bits(0xffc0_0001);
        let e = ctx.world.spawn((Cooldown {
            left: f32::INFINITY,
            max: Some(f64::NEG_INFINITY),
            by_level: HashMap::from([(1, f32::NAN), (2, odd_nan), (3, 1.5)]),
            kind: Kind::Timed {
                at: [2.5, f32::INFINITY],
            },
        },));
        let want = format!("{:?}", ctx.world.save().unwrap());
        for format in [SaveFormat::Json, SaveFormat::Binary] {
            ctx.storage.set_save_format(format);
            // Twice: the second save's backup has to be good too.
            for _ in 0..2 {
                ctx.storage.save_world(&ctx.world, "s").unwrap();
                ctx.world.despawn(e);
                ctx.load_world("s").unwrap();
                let c = ctx.world.get::<Cooldown>(e).unwrap();
                assert_eq!((c.left, c.max), (f32::INFINITY, Some(f64::NEG_INFINITY)));
                assert!(
                    matches!(
                        c.kind,
                        Kind::Timed {
                            at: [2.5, f32::INFINITY]
                        }
                    ),
                    "{c:?}"
                );
                let by_level = &c.by_level;
                assert_eq!(by_level[&1].to_bits(), f32::NAN.to_bits());
                assert_eq!(by_level[&2].to_bits(), odd_nan.to_bits());
                assert_eq!(by_level[&3], 1.5);
                assert_eq!(format!("{:?}", ctx.world.save().unwrap()), want);
            }
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}
