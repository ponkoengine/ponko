//! Maps as a component of a level, and tiles that change while the game runs.
#![cfg(feature = "physics")]

use ponko::assets::MemorySource;
use ponko::d2::{Collider, QueryFilter, Transform};
use ponko::prelude::*;
use ponko::tilemap::{LevelOptions, LevelRoot, LevelTile, TileMap, TileMapFile};

const TILES: &[u8] = include_bytes!("fixtures/tilemaps/tiles.png");

/// An infinite map: a floor of eight solid tiles, the first at (-2, 3), and
/// a hidden layer that is solid too.
const MAP: &str = r#"{
  "type": "map", "orientation": "orthogonal", "infinite": true, "width": 0, "height": 0,
  "tilewidth": 16, "tileheight": 16,
  "tilesets": [
    { "firstgid": 1, "name": "a", "image": "t.png", "imagewidth": 64, "imageheight": 32, "tilewidth": 16,
      "tileheight": 16, "tilecount": 8, "columns": 4,
      "tiles": [{ "id": 0, "properties": [{ "name": "solid", "type": "bool", "value": true }] }] },
    { "firstgid": 9, "name": "b", "image": "t.png", "imagewidth": 64, "imageheight": 32, "tilewidth": 16,
      "tileheight": 16, "tilecount": 8, "columns": 4 }
  ],
  "layers": [
    { "type": "tilelayer", "name": "Ground", "x": 0, "y": 0, "width": 8, "height": 1,
      "chunks": [{ "x": -2, "y": 3, "width": 8, "height": 1, "data": [1, 1, 1, 1, 1, 1, 1, 1] }] },
    { "type": "tilelayer", "name": "collision", "visible": false, "x": 0, "y": 0, "width": 1, "height": 1,
      "chunks": [{ "x": 0, "y": 0, "width": 1, "height": 1, "data": [2] }] }
  ]
}"#;

fn files() -> MemorySource {
    MemorySource::new("maps").with("m.tmj", MAP).with("t.png", TILES)
}

/// How far down from `y` = -200 something solid is at `x`.
fn ground(ctx: &mut Ctx, x: f32) -> Option<f32> {
    let hit = (ctx.physics).cast_ray(vec2(x, -200.0), Vec2::Y, 1000.0, QueryFilter::default());
    hit.map(|h| h.point.y.round())
}

/// Runs a game with the map at (100, 0); `step` is called every tick with
/// its number and the map's entity.
fn play(ticks: u64, mut step: impl FnMut(&mut Ctx, u32, Entity) + 'static) -> World {
    let mut n = 0;
    let mut root = None;
    Game::new("maps", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(move |ctx: &mut Ctx| {
            let root = *root.get_or_insert_with(|| {
                let mut maps = ctx.world.query::<(Entity, &TileMapFile)>();
                maps.iter().map(|(e, _)| e).next().unwrap()
            });
            step(ctx, n, root);
            n += 1;
        })
        .run_headless_with(ticks, |ctx| {
            ctx.assets.add_source(files());
            let at = Transform::at(vec2(100.0, 0.0));
            ctx.world.spawn((at, TileMapFile::new("m.tmj")));
        })
}

#[test]
fn a_map_named_by_a_component_is_there_and_goes_with_its_entity() {
    let mut world = play(8, |ctx, n, root| match n {
        2 => {
            assert_eq!(ground(ctx, 80.0), Some(48.0), "the floor");
            assert_eq!(ground(ctx, 108.0), Some(0.0), "the hidden layer");
            ctx.world.get_mut::<Transform>(root).unwrap().position.x += 32.0;
        }
        5 => {
            assert_eq!(ground(ctx, 110.0), Some(48.0));
            assert_eq!(ground(ctx, 98.0), None, "it moved along");
            assert_eq!(ground(ctx, 140.0), Some(0.0));
            let saved = ctx.world.save().unwrap();
            assert_eq!(saved["entities"].as_array().unwrap().len(), 1, "only the map's own");
            assert_eq!(
                saved["not_saved"],
                serde_json::json!({}),
                "the file brings back the rest"
            );
            ctx.world.despawn(root);
        }
        _ => {}
    });
    assert_eq!(world.query::<&TileMap>().iter().count(), 0);
    assert_eq!(world.query::<&Collider>().iter().count(), 0);
}

#[test]
fn what_is_dug_out_or_built_changes_the_picture_and_the_colliders() {
    play(8, |ctx, n, root| {
        let layer = ctx.level_layer(root, "Ground").unwrap();
        match n {
            1 => {
                let cell = ctx.level_cell_at(root, layer, vec2(101.0, 49.0)).unwrap();
                assert_eq!(cell, ivec2(0, 3));
                assert_eq!(ctx.level_tile(root, layer, cell), Some(LevelTile::new(0, 0)));
                let info = ctx.level_tile_info(root, LevelTile::new(0, 0)).unwrap();
                assert_eq!(info.properties.bool("solid"), Some(true));
                assert!(ctx.set_level_tile(root, layer, cell, None));
                // Past every edge, and from another tileset.
                assert!(ctx.set_level_tiles(
                    root,
                    layer,
                    &[
                        (ivec2(-40, -5), Some(LevelTile::new(0, 0))),
                        (ivec2(30, 3), Some(LevelTile::new(1, 2))),
                    ]
                ));
                assert!(!ctx.set_level_tile(root, layer, ivec2(0, 0), Some(LevelTile::new(7, 0))));
                assert!(!ctx.set_level_tile(root, 9, ivec2(0, 0), None));
            }
            4 => {
                assert_eq!(ground(ctx, 100.0 + 8.0), Some(0.0), "the hidden layer is as it was");
                assert_eq!(ground(ctx, 100.0 + 17.0), Some(48.0));
                assert_eq!(ground(ctx, 100.0 - 39.5 * 16.0), Some(-80.0));
                assert_eq!(ctx.level_tile(root, layer, ivec2(30, 3)), Some(LevelTile::new(1, 2)));
                assert_eq!(ctx.level_tile(root, layer, ivec2(0, 3)), None);
                // Each tile is drawn where its cell is.
                let entities = ctx.world.get::<LevelRoot>(root).unwrap().entities.clone();
                let mut drawn = Vec::new();
                for e in entities {
                    let Some(map) = ctx.world.get::<TileMap>(e) else {
                        continue;
                    };
                    let at = ctx.world.get::<Transform>(e).unwrap().position;
                    for (i, _) in map.tiles.iter().enumerate().filter(|(_, t)| **t != TileMap::EMPTY) {
                        let i = i as u32;
                        let cell = uvec2(i % map.size.x, i / map.size.x).as_vec2();
                        drawn.push(((at + cell * 16.0 - vec2(100.0, 0.0)) / 16.0).as_ivec2());
                    }
                }
                drawn.sort_by_key(|c| (c.x, c.y));
                let mut cells: Vec<IVec2> = (-2..6).filter(|x| *x != 0).map(|x| ivec2(x, 3)).collect();
                cells.insert(0, ivec2(-40, -5));
                cells.push(ivec2(30, 3));
                assert_eq!(drawn, cells);
            }
            _ => {}
        }
    });
}

#[test]
fn colliders_that_did_not_change_keep_their_entities() {
    let mut before = Vec::new();
    play(6, move |ctx, n, root| {
        let bodies = |ctx: &mut Ctx| {
            let mut all = ctx.world.query::<(Entity, &Collider)>();
            all.iter().map(|(e, _)| e).collect::<Vec<_>>()
        };
        match n {
            1 => {
                before = bodies(ctx);
                assert_eq!(before.len(), 2);
                ctx.set_level_tile(root, 0, ivec2(0, 6), Some(LevelTile::new(0, 0)));
            }
            3 => {
                let now = bodies(ctx);
                assert_eq!(now.len(), 3);
                assert!(before.iter().all(|e| now.contains(e)));
            }
            _ => {}
        }
    });
}

#[test]
fn a_scene_that_names_a_map_has_it_when_it_is_loaded() {
    let scene = r#"{ "format": "ponko-world", "version": 1, "entities": [
        { "entity": 3, "components": { "Transform2D": {}, "TileMapFile": { "path": "m.tmj", "z": -2 } } } ] }"#;
    Game::new("scene", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(files().with("one.json", scene));
        for _ in 0..2 {
            ctx.load_scene("one.json").unwrap();
            let mut maps = ctx.world.query::<&TileMap>();
            let z: Vec<f32> = maps.iter().map(|m| m.z).collect();
            assert_eq!(z, [-3.0], "one map, below the hidden top layer");
        }
    });
}

/// A field to dig in is a map in a level of the editor. What was dug stays
/// dug in a save, when the level is left, and when its map is saved again.
#[test]
fn a_level_remembers_the_tiles_of_the_maps_in_it() {
    const FIELD: &str = r#"{ "format": "ponko-world", "version": 1, "entities": [
        { "entity": 3, "components": { "Transform2D": {}, "TileMapFile": { "path": "m.tmj" } } } ] }"#;
    fn map(ctx: &mut Ctx) -> Entity {
        let maps = ctx.world.query::<Entity>().filter::<With<TileMapFile>>().single();
        maps.expect("the level has one map")
    }
    fn dug(ctx: &mut Ctx) -> [bool; 2] {
        let map = map(ctx);
        let layer = ctx.level_layer(map, "Ground").expect("the map is there");
        [0, 1].map(|x| ctx.level_tile(map, layer, ivec2(x, 3)).is_none())
    }
    fn dig(ctx: &mut Ctx, x: i32) {
        let map = map(ctx);
        assert!(ctx.set_level_tile(map, 0, ivec2(x, 3), None));
    }
    fn enter(ctx: &mut Ctx) {
        ctx.enter_level("field.json", Vec2::ZERO, LevelOptions::default())
            .unwrap();
    }
    let dir = std::env::temp_dir().join(format!("ponko-test-map-memory-{}", std::process::id()));
    let mut n = 0;
    Game::new("maps", 1, 1)
        .data_dir(&dir)
        .sim_system(move |ctx: &mut Ctx| {
            match n {
                1 => {
                    assert_eq!(dug(ctx), [false, false]);
                    dig(ctx, 0);
                    ctx.save_world("one").unwrap();
                    dig(ctx, 1);
                    let level = ctx.entered_level("field.json").unwrap();
                    ctx.leave_level(level);
                    enter(ctx);
                    // Saved before the map is there again.
                    ctx.save_world("two").unwrap();
                }
                3 => {
                    assert_eq!(dug(ctx), [true, true], "entered again");
                    ctx.load_world("one").unwrap();
                }
                5 => {
                    assert_eq!(dug(ctx), [true, false], "loaded");
                    ctx.load_world("two").unwrap();
                }
                7 => {
                    assert_eq!(dug(ctx), [true, true], "loaded");
                    let level = ctx.entered_level("field.json").unwrap();
                    ctx.leave_level(level);
                    ctx.forget_levels();
                    enter(ctx);
                }
                9 => assert_eq!(dug(ctx), [false, false], "a new game"),
                _ => {}
            }
            n += 1;
        })
        .run_headless_with(10, |ctx| {
            ctx.assets.add_source(files().with("field.json", FIELD));
            enter(ctx);
        });
    let _ = std::fs::remove_dir_all(dir);
}
