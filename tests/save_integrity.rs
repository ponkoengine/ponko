//! What a save keeps, and what happens when it can't: it fails by name and
//! leaves the old one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ponko::d2::Transform as Transform2D;
use ponko::prelude::*;
use ponko::reflect::{NotSaved, SaveFormat};
use ponko::state::State;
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

#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Targets(Vec<Entity>);

#[test]
fn a_reference_to_an_entity_that_was_not_saved_never_finds_a_later_one() {
    let dir = std::env::temp_dir().join(format!("ponko-save-references-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // A cart that lost a part, and a turret that aims at two entities the
    // save doesn't hold.
    let mut ids = None;
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        ctx.world.reflect::<Targets>();
        let cart = ctx.spawn_prefab("prefabs/cart.json", vec2(0.0, 0.0)).unwrap();
        let part = ctx.world.get::<PrefabParts>(cart).unwrap().0[0];
        ctx.world.despawn(part);
        let scenery = ctx.world.spawn((NotSaved,));
        let shot = ctx.world.spawn((Targets(vec![]),));
        ctx.world.despawn(shot);
        let turret = ctx.world.spawn((Targets(vec![scenery, shot, cart]),));
        ctx.storage.save_world(&ctx.world, "s").unwrap();
        ids = Some((cart, turret, vec![scenery, shot, cart]));
    });
    let (cart, turret, aims) = ids.unwrap();
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        ctx.world.reflect::<Targets>();
        ctx.load_world("s").unwrap();
        let later: Vec<Entity> = (0..20).map(|_| ctx.world.spawn((Targets(vec![]),))).collect();
        let targets = ctx.world.get::<Targets>(turret).unwrap().0.clone();
        assert_eq!(targets, aims, "references read back as they were");
        let alive: Vec<bool> = targets.iter().map(|&e| ctx.world.is_alive(e)).collect();
        assert_eq!(alive, [false, false, true]);
        ctx.despawn_prefab(cart);
        assert!(later.iter().all(|&e| ctx.world.is_alive(e)), "only the cart is gone");
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_scene_that_cannot_be_written_leaves_the_old_file_and_nothing_beside_it() {
    let folder = PathBuf::from(format!("assets/test-integrity-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("folder.json")).unwrap();
    let file = folder.join("scene.json");
    let name = |file: &str| format!("test-integrity-{}/{file}", std::process::id());
    Game::new("t", 1, 1).run_headless(0, |ctx| {
        ctx.assets.save_scene(&ctx.world, &name("scene.json")).unwrap();
        let before = all_files(&folder);
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).unwrap();
        ctx.world.spawn((Transform2D::default(),));
        // Refused before the write, and at the rename over a folder.
        assert!(ctx.assets.save_scene(&ctx.world, &name("scene.json")).is_err());
        assert!(ctx.assets.save_scene(&ctx.world, &name("folder.json")).is_err());
        assert_eq!(all_files(&folder), before);
        let _ = std::fs::remove_file(&file);
        ctx.assets.save_scene(&ctx.world, &name("scene.json")).unwrap();
    });
    let _ = std::fs::remove_dir_all(folder);
}

/// The same enum before and after it moved to another module.
mod screens {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub enum Screen {
        #[default]
        Title,
        Playing,
    }
}
mod ui {
    pub mod screens {
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        pub enum Screen {
            #[default]
            Title,
            Playing,
        }
    }
}

#[test]
fn a_state_enum_that_moved_to_another_module_still_loads() {
    let mut before = World::new();
    before.reflect_resource::<State<screens::Screen>>();
    before.insert_resource(State::new(screens::Screen::Playing));
    let save = before.save().unwrap();
    // As saved up to 0.2, with the path.
    let mut old = save.clone();
    let value = old["resources"]
        .as_object_mut()
        .unwrap()
        .remove("State<Screen>")
        .unwrap();
    old["resources"]["State<my_game::screens::Screen>"] = value;
    for save in [save, old] {
        let mut after = World::new();
        after.reflect_resource::<State<ui::screens::Screen>>();
        after.load(&save).unwrap();
        assert_eq!(
            after.resource::<State<ui::screens::Screen>>().get(),
            &ui::screens::Screen::Playing
        );
    }
}

/// The simulation time an ability is ready at.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct ReadyAt(f64);

#[test]
fn a_loaded_slot_goes_on_with_the_simulation_clock() {
    let dir = std::env::temp_dir().join(format!("ponko-save-clock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Game::new("t", 1, 1)
        .data_dir(&dir)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 600 {
                ctx.world.spawn((ReadyAt(ctx.time.sim_time() + 2.0),));
                ctx.storage.save_world(&ctx.world, "file").unwrap();
                ctx.storage
                    .save_world_by_region(&ctx.world, "regions")
                    .unwrap()
                    .wait()
                    .unwrap();
            }
        })
        .run_headless(601, |ctx| ctx.world.reflect::<ReadyAt>());
    for slot in ["file", "regions"] {
        let mut world = Game::new("t", 1, 1)
            .data_dir(&dir)
            .sim_system(move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 3 {
                    ctx.load_world(slot).unwrap();
                    assert_eq!(ctx.time.sim_tick(), 600);
                }
                ctx.world.insert_resource(ctx.time.sim_time());
            })
            .run_headless(5, |ctx| ctx.world.reflect::<ReadyAt>());
        // One tick after the load.
        let ready = world.query::<&ReadyAt>().iter().next().unwrap().0;
        let left = ready - world.resource::<f64>();
        assert!((left - (2.0 - 1.0 / 60.0)).abs() < 1e-6, "{slot}: {left} s left");
    }
    let _ = std::fs::remove_dir_all(dir);
}
