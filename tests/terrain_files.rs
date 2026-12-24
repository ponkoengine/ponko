//! Ground from terrain files (`"format": "ponko-terrain"`): an entity with
//! a `TerrainFile` gets it however it arrives (a prefab, JSON spawned while
//! the game runs), a missing file is an error naming it with nothing left
//! half made, and its collision goes with it when it moves or changes.
#![cfg(feature = "3d")]

use std::cell::RefCell;
use std::rc::Rc;

use ponko::assets::MemorySource;
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::reflect::WorldReflect;
use ponko::terrain::TerrainFile;
use serde_json::json;

/// A 16-bit greyscale PNG of `n` × `n` heights, all `level`.
fn flat_heights(n: u32, level: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, n, n);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Sixteen);
    let bytes: Vec<u8> = (0..n * n).flat_map(|_| level.to_be_bytes()).collect();
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&bytes))
        .unwrap();
    out
}

/// A flat 16-unit tile at height 2 (`terrain/flat.json`) and a prefab of
/// it (`prefabs/flat.json`), plus a prefab naming a file that isn't there.
fn assets(ctx: &mut Ctx) {
    let file = json!({"format": "ponko-terrain", "size": 16.0, "heights": "flat-heights.png", "low": 0.0, "high": 4.0});
    let prefab = |path: &str| {
        serde_json::to_vec(&json!({"format": "ponko-prefab", "version": 1, "components": {
            "Transform3D": {"position": [0.0, 0.0, 0.0]},
            "TerrainFile": {"path": path},
        }}))
        .unwrap()
    };
    ctx.assets.add_source(
        MemorySource::new("mem")
            .with("terrain/flat.json", serde_json::to_vec(&file).unwrap())
            .with("terrain/flat-heights.png", flat_heights(5, 32768))
            .with("prefabs/flat.json", prefab("terrain/flat.json"))
            .with("prefabs/lost.json", prefab("terrain/lost.json")),
    );
}

fn game() -> Game {
    Game::new("terrain files", 1, 1).hot_reload(false)
}

#[test]
fn a_prefab_naming_a_terrain_file_spawns_with_its_ground_where_it_is_placed() {
    game().run_headless_with(0, |ctx| {
        assets(ctx);
        let e = ctx.spawn_prefab("prefabs/flat.json", vec3(10.0, 0.0, -4.0)).unwrap();
        let height = |ctx: &Ctx, e| ctx.terrain(e).expect("it has its ground at once").height_at(3.0, 3.0);
        assert!((height(ctx, e).unwrap() - 2.0).abs() < 0.001);
        assert_eq!(ctx.world.get::<Transform>(e).unwrap().position, vec3(10.0, 0.0, -4.0));
        assert!((ctx.terrain_height(13.0, -1.0).unwrap() - 2.0).abs() < 0.001);
        // A second copy gets ground of its own.
        let other = ctx.spawn_prefab("prefabs/flat.json", vec3(30.0, 0.0, -4.0)).unwrap();
        ctx.edit_terrain(other, |map| map.set_limits(0.0..=8.0));
        ctx.edit_terrain(other, |map| {
            map.all().points().for_each(|(x, z)| map.set_height(x, z, 7.0))
        });
        assert!((height(ctx, other).unwrap() - 7.0).abs() < 0.001);
        assert!((height(ctx, e).unwrap() - 2.0).abs() < 0.001);
    });
}

#[test]
fn a_prefab_naming_a_missing_terrain_file_is_an_error_naming_it_and_spawns_nothing() {
    game().run_headless_with(0, |ctx| {
        assets(ctx);
        let before = ctx.world.len();
        let err = ctx.spawn_prefab("prefabs/lost.json", Vec3::ZERO).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotFound, "{err}");
        assert!(err.to_string().contains("terrain/lost.json"), "{err}");
        assert_eq!(ctx.world.len(), before, "nothing is left half made");
    });
}

#[test]
fn an_entity_spawned_from_json_while_the_game_runs_gets_its_ground_and_a_missing_file_despawns_it() {
    let spawned = Rc::new(RefCell::new(Vec::new()));
    let seen = spawned.clone();
    let seen_ground = Rc::new(std::cell::Cell::new(false));
    let ground = seen_ground.clone();
    let world = game()
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 0 {
                assets(ctx);
                for path in ["terrain/flat.json", "terrain/lost.json"] {
                    let e = ctx
                        .world
                        .spawn_json(
                            json!({"Transform3D": {"position": [4.0, 0.0, 4.0]}, "TerrainFile": {"path": path}}),
                        )
                        .unwrap();
                    seen.borrow_mut().push(e);
                }
            } else {
                ground.set(ctx.terrain(seen.borrow()[0]).is_some());
            }
        })
        .run_headless(2);
    let [found, lost] = spawned.borrow()[..] else {
        panic!("two spawned")
    };
    assert!(seen_ground.get(), "the ground is there after the spawn");
    assert_eq!(world.get::<TerrainFile>(found).unwrap().path, "terrain/flat.json");
    assert!(
        !world.is_alive(lost),
        "an entity whose file isn't there doesn't stay without its ground"
    );
}

#[cfg(feature = "physics3d")]
#[test]
fn moved_ground_is_solid_where_it_is_drawn_and_not_where_it_was() {
    use ponko::d3::{QueryFilter, TerrainCollider};
    let hits = Rc::new(RefCell::new(Vec::new()));
    let log = hits.clone();
    let tile = Rc::new(RefCell::new(None));
    let made = tile.clone();
    game()
        .physics3d(Vec3::ZERO)
        .sim_system(move |ctx: &mut Ctx| {
            let down = |ctx: &Ctx, x: f32| {
                ctx.physics3d
                    .cast_ray(vec3(x, 10.0, 8.0), Vec3::NEG_Y, 50.0, QueryFilter::default())
                    .map(|h| h.point.y)
            };
            match ctx.time.sim_tick() {
                0 => {
                    assets(ctx);
                    // As a scene or a prefab names them: the collider's mesh
                    // is made from the file with the tile.
                    let collider = serde_json::to_value(TerrainCollider::new(Handle::NONE)).unwrap();
                    let e = ctx
                        .world
                        .spawn_json(json!({
                            "Transform3D": {"position": [0.0, 0.0, 0.0]},
                            "TerrainFile": {"path": "terrain/flat.json"},
                            "TerrainCollider": collider,
                        }))
                        .unwrap();
                    *made.borrow_mut() = Some(e);
                }
                2 => {
                    log.borrow_mut().push((down(ctx, 8.0), down(ctx, 108.0)));
                    // Moved by code: 100 units along X.
                    let e = made.borrow().unwrap();
                    ctx.world.get_mut::<Transform>(e).unwrap().position.x = 100.0;
                }
                4 => log.borrow_mut().push((down(ctx, 8.0), down(ctx, 108.0))),
                _ => {}
            }
        })
        .run_headless(5);
    let hits = hits.borrow();
    let near = |h: Option<f32>| h.is_some_and(|y| (y - 2.0).abs() < 0.01);
    assert!(near(hits[0].0) && hits[0].1.is_none(), "before the move: {:?}", hits[0]);
    assert!(hits[1].0.is_none() && near(hits[1].1), "after the move: {:?}", hits[1]);
}

/// A crater a game digs is there for whoever stands on it, and a hole lets
/// them through.
#[cfg(feature = "physics3d")]
#[test]
fn ground_a_game_digs_into_is_solid_as_it_is_then() {
    use ponko::d3::{QueryFilter, TerrainCollider};
    let hits = Rc::new(RefCell::new(Vec::new()));
    let log = hits.clone();
    let mut hill = None;
    game()
        .physics3d(Vec3::ZERO)
        .sim_system(move |ctx: &mut Ctx| {
            let down = ctx
                .physics3d
                .cast_ray(vec3(7.9, 10.0, 7.9), Vec3::NEG_Y, 50.0, QueryFilter::default())
                .map(|h| h.point.y);
            match ctx.time.sim_tick() {
                0 => {
                    assets(ctx);
                    let e = TerrainFile::spawn(ctx, "terrain/flat.json", Vec3::ZERO).unwrap();
                    ctx.world.insert(e, TerrainCollider::new(Handle::NONE));
                    hill = Some(e);
                }
                2 => {
                    log.borrow_mut().push(down);
                    ctx.edit_terrain(hill.unwrap(), |map| map.set_height(2, 2, 0.5))
                        .unwrap();
                }
                4 => {
                    log.borrow_mut().push(down);
                    ctx.edit_terrain(hill.unwrap(), |map| map.set_hole(2, 2, true)).unwrap();
                }
                6 => log.borrow_mut().push(down),
                _ => {}
            }
        })
        .run_headless(7);
    let hits = hits.borrow();
    assert!((hits[0].unwrap() - 2.0).abs() < 0.01, "{hits:?}");
    assert!((hits[1].unwrap() - 0.5).abs() < 0.1, "{hits:?}");
    assert_eq!(hits[2], None, "through the hole");
}

/// Loading a level again brings the ground back as its file has it.
#[test]
fn a_level_loaded_again_has_the_ground_of_its_file() {
    game().run_headless_with(0, |ctx| {
        assets(ctx);
        let e = TerrainFile::spawn(ctx, "terrain/flat.json", vec3(4.0, 0.0, 4.0)).unwrap();
        let level = serde_json::to_vec(&ctx.world.save().unwrap()).unwrap();
        ctx.assets
            .add_source(MemorySource::new("levels").with("levels/one.json", level));
        ctx.edit_terrain(e, |map| map.set_height(1, 1, 0.0)).unwrap();
        assert!(ctx.terrain_height(8.0, 8.0).unwrap() < 0.001);
        ctx.load_scene("levels/one.json").unwrap();
        assert!((ctx.terrain_height(8.0, 8.0).unwrap() - 2.0).abs() < 0.001);
    });
}
