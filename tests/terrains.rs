//! Terrains: which tiles a painted shape gets.

use std::collections::HashMap;

use ponko::d2::Transform;
use ponko::prelude::*;
use ponko::tilemap::{TerrainCell, TerrainMarks, TerrainSet, TileMapFile};
use serde_json::{Value, json};

type Map = HashMap<IVec2, (u32, u8)>;

/// A tileset of one set, its tiles in the order of `marks`.
fn tileset(kind: &str, colors: &[&str], marks: &[[u8; 8]], middles: &str) -> Value {
    let tiles = marks.iter().enumerate();
    json!({ "wangsets": [{
        "name": "ground", "type": kind,
        "colors": colors.iter().map(|name| json!({ "name": name, "color": "#00ff00", "probability": 1, "tile": 0 })).collect::<Vec<_>>(),
        "wangtiles": tiles.map(|(id, marks)| json!({ "tileid": id, "wangid": marks })).collect::<Vec<_>>(),
        "properties": [{ "name": "middles", "type": "string", "value": middles }],
    }] })
}

/// All 47 tiles of one ground, in an order of their own.
fn blob() -> Value {
    let mut marks = Vec::new();
    for mask in 0..256_u32 {
        let bit = |i: usize| (mask >> (i % 8)) as u8 & 1;
        if (1..8)
            .step_by(2)
            .all(|i| bit(i) == 0 || bit(i - 1) == 1 && bit(i + 1) == 1)
        {
            marks.push(std::array::from_fn(bit));
        }
    }
    marks.rotate_left(13);
    assert_eq!(marks.len(), 47);
    let alone = marks.iter().position(|marks| *marks == [0; 8]).unwrap();
    tileset("mixed", &["grass"], &marks, &format!("{alone}=1"))
}

/// All tiles of corners between terrains that touch in `pairs`.
fn corners(colors: &[&str], pairs: &[(u8, u8)]) -> Value {
    let mut marks: Vec<[u8; 8]> = Vec::new();
    for (a, b) in pairs {
        for mask in 0..16_u32 {
            let marks_of = std::array::from_fn(|i| {
                if i % 2 == 0 {
                    0
                } else {
                    [*a, *b][(mask >> (i / 2)) as usize & 1]
                }
            });
            if marks_of != [0; 8] && !marks.contains(&marks_of) {
                marks.push(marks_of);
            }
        }
    }
    tileset("corner", colors, &marks, "")
}

fn paint(set: &TerrainSet, map: &mut Map, cells: &[IVec2], terrain: u8) -> usize {
    let changes = set.paint(cells, terrain, false, |cell| match map.get(&cell) {
        Some((id, flip)) => TerrainCell::Tile(*id, *flip),
        None => TerrainCell::Empty,
    });
    let bad = changes.iter().filter(|change| !change.fits).count();
    for change in changes {
        match change.tile {
            Some(tile) => map.insert(change.cell, tile),
            None => map.remove(&change.cell),
        };
    }
    bad
}

/// A shape with everything in it: a hole, a single cell, narrow parts and
/// cells that touch at a corner only.
fn shape() -> Vec<IVec2> {
    let rows = [
        "#####..#", "#...#...", "#.#.###.", "#...#..#", "######..", "..#....#", ".##...#.",
    ];
    let cells = rows.iter().enumerate().flat_map(|(y, row)| {
        let row = row.bytes().enumerate().filter(|(_, c)| *c == b'#');
        row.map(move |(x, _)| ivec2(x as i32, y as i32))
    });
    cells.collect()
}

fn set_of(tileset: &Value) -> TerrainSet {
    TerrainSet::from_tiled(tileset).remove(0)
}

#[test]
fn the_same_shape_gets_the_same_tiles_in_whatever_order_it_is_painted() {
    // Two tiles for the middle of the ground too.
    let mut twice = blob();
    let tiles = twice["wangsets"][0]["wangtiles"].as_array_mut().unwrap();
    tiles.push(json!({ "tileid": 60, "wangid": [1, 1, 1, 1, 1, 1, 1, 1] }));
    for tileset in [twice, corners(&["grass", "sand"], &[(0, 1), (1, 2)])] {
        let set = set_of(&tileset);
        let shape = shape();
        let mut once = Map::new();
        paint(&set, &mut once, &shape, 1);
        assert_eq!(shape.len(), 27, "each step below reaches all cells");
        for step in [1, 5, 7] {
            let mut map = Map::new();
            for i in 0..shape.len() {
                paint(&set, &mut map, &[shape[(i * step + 5) % shape.len()]], 1);
            }
            assert_eq!(map, once, "step {step}");
        }
        // What is painted more and taken away again leaves nothing.
        if set.kind == ponko::tilemap::TerrainKind::Both {
            let mut map = once.clone();
            let more = [ivec2(1, 1), ivec2(2, 1), ivec2(7, 6)];
            paint(&set, &mut map, &more, 1);
            assert_ne!(map, once);
            paint(&set, &mut map, &more, 0);
            assert_eq!(map, once);
        }
    }
}

#[test]
fn each_tile_shows_what_is_around_it() {
    let tileset = blob();
    let set = set_of(&tileset);
    let mut map = Map::new();
    assert_eq!(paint(&set, &mut map, &shape(), 1), 0, "all of them fit");
    assert_eq!(map.len(), shape().len());
    for (cell, (id, _)) in &map {
        let marks = set.tiles[id];
        for (i, by) in TerrainMarks::PLACES.into_iter().enumerate().step_by(2) {
            assert_eq!(marks.around[i] == 1, map.contains_key(&(*cell + by)), "{cell} {i}");
        }
    }
    assert_eq!(set.missing(), []);
}

#[test]
fn grounds_that_have_no_tile_together_get_a_third_between_them() {
    let set = set_of(&corners(&["grass", "sand", "water"], &[(1, 2), (2, 3)]));
    let field: Vec<IVec2> = (0..144).map(|i| ivec2(i % 12, i / 12)).collect();
    let mut map = Map::new();
    paint(&set, &mut map, &field, 1);
    assert_eq!(map.len(), 144, "no tile fades out: nothing grows past the edge");
    assert_eq!(paint(&set, &mut map, &[ivec2(5, 5), ivec2(6, 5)], 3), 0);
    let is = |x: i32| set.tiles[&map[&ivec2(x, 5)].0].around;
    assert_eq!(is(5), [0, 3, 0, 3, 0, 3, 0, 3]);
    assert_eq!(is(7), [0, 2, 0, 2, 0, 3, 0, 3]);
    assert_eq!(is(8), [0, 1, 0, 1, 0, 2, 0, 2]);
    assert_eq!(is(9), [0, 1, 0, 1, 0, 1, 0, 1]);
}

#[test]
fn what_isnt_there_is_named_and_the_nearest_is_taken() {
    // A ground of nine tiles, and nothing for narrow parts or inner corners.
    let mut marks = Vec::new();
    for (up, down) in [(0, 1), (1, 1), (1, 0)] {
        for (left, right) in [(0, 1), (1, 1), (1, 0)] {
            marks.push([up, up & right, right, down & right, down, down & left, left, up & left]);
        }
    }
    let set = set_of(&tileset("mixed", &["grass"], &marks, ""));
    let missing = set.missing();
    assert_eq!(missing.len(), 47 - 9);
    let mut map = Map::new();
    let cells: Vec<IVec2> = (0..9).map(|i| ivec2(i % 3, i / 3)).collect();
    assert_eq!(paint(&set, &mut map, &cells, 1), 0);
    let tiles: Vec<u32> = cells.iter().map(|cell| map[cell].0).collect();
    assert_eq!(tiles, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    // One more to the right in the middle row: an inner corner is missing.
    assert!(paint(&set, &mut map, &[ivec2(3, 1)], 1) > 0);
    assert_eq!(map[&ivec2(2, 1)].0, 4, "the full tile is nearest");
}

#[test]
fn a_tile_put_by_hand_stays_until_something_beside_it_changes() {
    let set = set_of(&blob());
    let mut map = Map::new();
    paint(&set, &mut map, &shape(), 1);
    let odd = (set.tiles.iter().find(|(_, marks)| marks.around == [0; 8]).unwrap().0, 0);
    map.insert(ivec2(0, 2), (*odd.0, 0));
    paint(&set, &mut map, &[ivec2(7, 6)], 1);
    assert_eq!(map[&ivec2(0, 2)], (*odd.0, 0));
    paint(&set, &mut map, &[ivec2(1, 2)], 1);
    assert_ne!(map[&ivec2(0, 2)], (*odd.0, 0));
}

#[test]
fn flipped_tiles_stand_in_where_a_tileset_allows_it() {
    // An end, a straight piece, a bend, a crossing of three and of four.
    let marks = [
        [1, 0, 0, 0, 0, 0, 0, 0],
        [1, 0, 0, 0, 1, 0, 0, 0],
        [1, 0, 1, 0, 0, 0, 0, 0],
        [1, 0, 1, 0, 1, 0, 0, 0],
        [1, 0, 1, 0, 1, 0, 1, 0],
        [0; 8],
    ];
    let mut roads = tileset("edge", &["road"], &marks, "5=1");
    assert_eq!(set_of(&roads).missing().len(), 16 - 6);
    roads["transformations"] = json!({ "hflip": false, "vflip": false, "rotate": true });
    let set = set_of(&roads);
    assert_eq!(set.missing(), []);
    let mut map = Map::new();
    assert_eq!(paint(&set, &mut map, &shape(), 1), 0);
    for (cell, (id, flip)) in &map {
        let marks = set.tiles[id].flipped(*flip);
        for (i, by) in TerrainMarks::PLACES.into_iter().enumerate().step_by(2) {
            assert_eq!(marks.around[i] == 1, map.contains_key(&(*cell + by)), "{cell} {i}");
        }
    }
}

#[test]
fn digging_in_a_running_game_mends_the_borders() {
    let mut tiles = blob();
    let more = json!({ "firstgid": 1, "name": "a", "image": "t.png", "imagewidth": 128, "imageheight": 96,
        "tilewidth": 16, "tileheight": 16, "tilecount": 48, "columns": 8 });
    for (key, value) in more.as_object().unwrap() {
        tiles[key] = value.clone();
    }
    let layer = json!({ "type": "tilelayer", "name": "Ground", "x": 0, "y": 0, "width": 4, "height": 3, "data": [0,0,0,0,0,0,0,0,0,0,0,0] });
    let map = json!({ "type": "map", "orientation": "orthogonal", "infinite": false, "width": 4, "height": 3,
        "tilewidth": 16, "tileheight": 16, "tilesets": [tiles], "layers": [layer] });
    let picture: &[u8] = include_bytes!("fixtures/tilemaps/tiles.png");
    let files = ponko::assets::MemorySource::new("maps")
        .with("m.tmj", map.to_string())
        .with("t.png", picture);
    let set = set_of(&tiles);
    let mut n = 0;
    Game::new("terrains", 1, 1)
        .sim_system(move |ctx: &mut Ctx| {
            n += 1;
            if n != 3 {
                return;
            }
            let root = ctx
                .world
                .query::<(Entity, &TileMapFile)>()
                .iter()
                .map(|(e, _)| e)
                .next()
                .unwrap();
            let all: Vec<IVec2> = (0..12).map(|i| ivec2(i % 4, i / 4)).collect();
            assert!(ctx.paint_level_terrain(root, 0, &all, Some("grass")));
            assert!(!ctx.paint_level_terrain(root, 0, &all, Some("lava")));
            assert!(!ctx.paint_level_terrain(root, 0, &[ivec2(-1, 0)], Some("grass")));
            let marks =
                |ctx: &mut Ctx, x: i32, y: i32| set.tiles[&ctx.level_tile(root, 0, ivec2(x, y)).unwrap().id].around;
            assert_eq!(marks(ctx, 0, 0), [1; 8], "ground goes on past the edge");
            assert!(ctx.paint_level_terrain(root, 0, &[ivec2(1, 1)], None));
            assert_eq!(ctx.level_tile(root, 0, ivec2(1, 1)), None);
            assert_eq!(marks(ctx, 0, 1), [1, 0, 0, 0, 1, 1, 1, 1]);
            assert_eq!(marks(ctx, 0, 0), [1, 1, 1, 0, 1, 1, 1, 1]);
            assert_eq!(ctx.level_terrain(root, 0, ivec2(0, 0)).as_deref(), Some("grass"));
        })
        .run_headless_with(4, |ctx| {
            ctx.assets.add_source(files);
            ctx.world.spawn((Transform::default(), TileMapFile::new("m.tmj")));
        });
}
