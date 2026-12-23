//! What happens when a save can't hold a value: it fails by name and leaves
//! the old one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ponko::prelude::*;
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
