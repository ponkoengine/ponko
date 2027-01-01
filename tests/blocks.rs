//! Levels of blocks ([`ponko::blocks`]): what is in the cells, what is drawn
//! and solid of it, and blocks from a model file.
#![cfg(all(feature = "physics", feature = "physics3d", feature = "navmesh"))]

mod common;

use common::{TempAsset, base64};
use ponko::blocks::{BlockPart, GREY_BLOCKS};
use ponko::d3;
use ponko::nav::NavBakeSettings;
use ponko::prelude::*;

fn cube() -> Option<Block> {
    Some(Block::new("cube"))
}

/// A floor at height 0 along Z, 4 cells wide.
fn floor(from: i32, to: i32) -> BlockMap {
    let mut map = BlockMap::default();
    map.fill(ivec3(0, -1, from), ivec3(3, -1, to), cube());
    map
}

/// Where somebody is after each tick who walks on `map` from `at` at
/// `velocity`, and whether it stood on something.
fn walk(map: BlockMap, at: Vec3, velocity: Vec3, ticks: u64) -> Vec<(Vec3, bool)> {
    walk_as(d3::Character::new(1.8, 0.3), map, at, velocity, ticks, |_| {})
}

/// [`walk`] as `who`, with more in the world, by `more`.
fn walk_as(
    who: d3::Character,
    map: BlockMap,
    at: Vec3,
    velocity: Vec3,
    ticks: u64,
    more: impl Fn(&mut Ctx) + 'static,
) -> Vec<(Vec3, bool)> {
    let mut world = Game::new("walk", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .setup(move |ctx| {
            more(ctx);
            ctx.world.spawn((d3::Transform::default(), map));
            ctx.world.spawn((d3::Transform::at(at), who));
            ctx.world.insert_resource(Vec::<(Vec3, bool)>::new());
        })
        .sim_system(move |ctx: &mut Ctx| {
            let mut now = (Vec3::ZERO, false);
            ctx.world
                .query::<(&mut d3::Character, &d3::Transform)>()
                .for_each(|(c, t)| {
                    c.velocity.x = velocity.x;
                    c.velocity.z = velocity.z;
                    now = (t.position, c.grounded);
                });
            ctx.world.resource_mut::<Vec<(Vec3, bool)>>().push(now);
        })
        .run_headless(ticks);
    std::mem::take(world.resource_mut::<Vec<(Vec3, bool)>>())
}

/// The least it came on along Z in a tick, once it stands.
fn slowest(way: &[(Vec3, bool)]) -> f32 {
    let steps = way[10..].windows(2).map(|w| w[0].0.z - w[1].0.z);
    steps.fold(f32::MAX, f32::min)
}

#[test]
fn cells_are_put_read_and_counted() {
    let mut map = BlockMap::new(vec3(2.0, 3.0, 2.0));
    assert!(map.fill(ivec3(-20, 0, -1), ivec3(19, 0, 1), cube()));
    assert!(map.set(ivec3(0, 1, 0), Some(Block::new("ramp").turned(-1))));
    assert_eq!(map.len(), 121);
    assert_eq!(map.bounds(), Some((ivec3(-20, 0, -1), ivec3(19, 1, 1))));
    let ramp = map.get(ivec3(0, 1, 0)).unwrap();
    assert_eq!((ramp.name(), ramp.turns()), ("ramp", 3));
    assert_eq!(map.cell_at(vec3(-0.1, 2.9, 3.0)), ivec3(-1, 0, 1));
    assert_eq!(map.floor_of(ivec3(1, 1, 0)), vec3(3.0, 3.0, 1.0));
    map.fill(ivec3(-20, 0, -1), ivec3(-1, 0, 1), None);
    map.set(ivec3(0, 1, 0), None);
    assert_eq!(map.len(), 60);
    assert!(!map.set(ivec3(i32::MAX, 0, 0), cube()));
    assert!(map.set_floor(ivec3(0, 1, 0), Some(Block::new("floor"))));
    assert_eq!((map.len(), map.get(ivec3(0, 1, 0))), (61, None));
    assert_eq!(map.floor(ivec3(0, 1, 0)).unwrap().name(), "floor");
    assert_eq!(map.bounds().unwrap().1, ivec3(19, 1, 1));
    map.clear();
    assert!(map.is_empty() && map.bounds().is_none());
}

#[test]
fn a_map_is_the_same_after_json() {
    let mut map = floor(-20, 20).with_set("kits/castle.glb");
    map.set(ivec3(1, 0, 3), Some(Block::new("wall").turned(2)));
    map.fill(ivec3(17, -1, 3), ivec3(40, -1, 3), Some(Block::new("half")));
    map.fill_floor(ivec3(-3, 1, 0), ivec3(3, 1, 0), Some(Block::new("floor")));
    let json = serde_json::to_value(&map).unwrap();
    let flat = json!([{ "block": "floor", "at": [[-3, 1, 0, 7]] }]);
    assert_eq!(json["floors"], flat);
    let wall = json!({ "block": "wall", "turned": 2, "at": [[1, 0, 3, 1]] });
    assert!(json["cells"].as_array().unwrap().contains(&wall), "{json}");
    let half = json!({ "block": "half", "at": [[17, -1, 3, 24]] });
    assert!(json["cells"].as_array().unwrap().contains(&half), "{json}");
    assert_eq!(serde_json::from_value::<BlockMap>(json).unwrap(), map);
    for at in [[0, 0, 0, 0], [0, 0, 0, i32::MAX], [i32::MAX, 0, 0, 2]] {
        let bad = json!({ "cells": [{ "block": "cube", "at": [at] }] });
        assert!(serde_json::from_value::<BlockMap>(bad).is_err(), "{at:?}");
    }
}

#[test]
fn somebody_walks_over_flat_blocks_without_catching() {
    // Over the edges of parts, straight and at a slant.
    for velocity in [vec3(0.0, 0.0, -4.0), vec3(0.35, 0.0, -4.0)] {
        let way = walk(floor(-20, 20), vec3(2.03, 0.05, 38.0), velocity, 700);
        let usual = 4.0 / 50.0;
        assert!(slowest(&way) > 0.9 * usual, "{}", slowest(&way));
        assert!(way[10..].iter().all(|(at, stands)| *stands && at.y.abs() < 0.03));
    }
}

#[test]
fn ramps_and_stairs_lead_up_and_down_again() {
    let low = |z| [(z, "low_ramp"), (z - 1, "high_ramp")].to_vec();
    for up in [vec![(-5, "ramp")], vec![(-5, "stairs")], low(-5)] {
        let mut map = floor(-20, 20);
        let far = up.last().unwrap().0 - 1;
        for (z, name) in &up {
            map.fill(ivec3(0, 0, *z), ivec3(3, 0, *z), Some(Block::new(*name)));
        }
        map.fill(ivec3(0, 0, far), ivec3(3, 0, far - 3), cube());
        let down = Block::new("ramp").turned(2);
        map.fill(ivec3(0, 0, far - 4), ivec3(3, 0, far - 4), Some(down));
        let way = walk(map, vec3(4.1, 0.05, 4.0), vec3(0.1, 0.0, -4.0), 500);
        let top = way.iter().map(|(at, _)| at.y).fold(0.0, f32::max);
        let end = way.last().unwrap().0;
        let name = up[0].1;
        assert!((top - 2.0).abs() < 0.05, "{name}: it came up to {top}");
        assert!(end.y.abs() < 0.05 && end.z < -28.0, "{name}: it is at {end}");
        assert!(slowest(&way) > 0.03, "{name}: it was caught, {}", slowest(&way));
    }
}

#[test]
fn a_storey_stands_on_the_walls_of_the_one_below() {
    let floor = || Some(Block::new("floor"));
    let mut map = BlockMap::default();
    map.fill_floor(ivec3(0, 0, -8), ivec3(3, 0, 8), floor());
    map.fill_floor(ivec3(0, 1, -8), ivec3(3, 1, 1), floor());
    // A wall around the edge upstairs, on a floor, over a wall downstairs.
    for y in [0, 1] {
        map.fill(ivec3(0, y, -8), ivec3(3, y, -8), Some(Block::new("wall")));
    }
    map.fill(ivec3(0, 0, 2), ivec3(3, 0, 2), Some(Block::new("stairs")));
    let way = walk(map.clone(), vec3(3.0, 0.05, 12.0), vec3(0.0, 0.0, -4.0), 500);
    let end = way.last().unwrap().0;
    assert!((end.y - 2.0).abs() < 0.05, "upstairs, not at {end}");
    assert!(end.z > -15.9 && end.z < -15.0, "at the wall, not at {end}");
    assert!(way[10..].iter().all(|(_, stands)| *stands));
    // And below it, under the ceiling.
    let way = walk(map, vec3(3.0, 0.05, 1.0), vec3(0.0, 0.0, -4.0), 300);
    let end = way.last().unwrap().0;
    assert!(end.y.abs() < 0.05 && end.z > -15.9 && end.z < -15.0, "{end}");
}

#[test]
fn walls_stop_and_doors_let_through() {
    for (name, passes) in [("wall", false), ("window", false), ("door", true), ("pillar", false)] {
        let mut map = floor(-8, 8);
        map.fill(ivec3(0, 0, 0), ivec3(3, 0, 0), Some(Block::new(name)));
        let way = walk(map, vec3(3.0, 0.05, 8.0), vec3(0.0, 0.0, -4.0), 200);
        assert_eq!(way.last().unwrap().0.z < -2.0, passes, "{name}");
    }
}

#[test]
fn a_doorstep_is_climbed_where_the_door_leaves_no_room_for_a_higher_one() {
    // The floor behind the door is 15 cm over the ground, and a character may
    // climb 35 cm: with its head under the door it can't be lifted that far.
    let mut map = BlockMap::new(vec3(2.0, 3.0, 2.0));
    map.fill_floor(ivec3(0, 0, 0), ivec3(0, 0, 3), Some(Block::new("floor")));
    map.set(ivec3(0, 0, 3), Some(Block::new("door").turned(2)));
    let who = d3::Character::new(2.0, 0.4);
    let way = walk_as(who, map, vec3(1.0, 0.0, 11.0), vec3(0.0, 0.0, -3.0), 150, |ctx| {
        let ground = d3::Collider::cuboid(vec3(20.0, 1.0, 20.0));
        ctx.world.spawn((d3::Transform::at(vec3(1.0, -0.65, 18.0)), ground));
    });
    let (at, stands) = *way.last().unwrap();
    assert!(at.z < 6.0 && stands, "through the door, not at {at}");
}

#[test]
fn a_game_changes_blocks_while_it_runs() {
    let mut world = Game::new("dig", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .setup(|ctx| {
            let at = d3::Transform::at(vec3(10.0, 0.0, 0.0));
            ctx.world.spawn((at, floor(-8, 8)));
            let hero = d3::Transform::at(vec3(13.0, 0.05, 1.0));
            ctx.world.spawn((hero, d3::Character::new(1.8, 0.3)));
        })
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let down = |ctx: &Ctx, x: f32| {
                let all = d3::QueryFilter::default();
                ctx.physics3d.cast_ray(vec3(x, 5.0, 7.0), Vec3::NEG_Y, 20.0, all)
            };
            if tick == 20 {
                // A pickaxe: from what a ray hits to the block.
                let hit = down(ctx, 15.0).expect("the floor");
                let &BlockPart(root) = ctx.world.get(hit.entity).expect("a part of the map");
                let at = *ctx.world.get::<d3::Transform>(root).unwrap();
                let map = ctx.world.get_mut::<BlockMap>(root).unwrap();
                let point = at.to_local(&d3::Transform::at(hit.point - hit.normal * 0.01));
                let cell = map.cell_at(point.position);
                assert_eq!(cell, ivec3(2, -1, 3));
                map.set(cell, None);
                map.set(ivec3(1, -1, 0), None);
                map.set(ivec3(3, 0, 3), cube());
            }
            if tick == 23 {
                assert!(down(ctx, 15.0).is_none(), "dug through");
                assert_eq!(down(ctx, 17.0).map(|hit| hit.point.y.round()), Some(2.0));
            }
        })
        .run_headless(80);
    let mut hero = 0.0;
    world
        .query::<(&d3::Character, &d3::Transform)>()
        .for_each(|(_, t)| hero = t.position.y);
    assert!(hero < -3.0, "the ground went from under it: {hero}");
}

#[test]
fn what_is_made_for_a_map_goes_with_it_and_comes_with_a_save() {
    let mut tick = 0;
    let dir = std::env::temp_dir().join(format!("ponko-blocks-{}", std::process::id()));
    Game::new("saves", 1, 1)
        .data_dir(&dir)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .sim_system(move |ctx: &mut Ctx| {
            // The one of the game goes back with the world.
            tick += 1;
            let parts = |ctx: &mut Ctx| ctx.world.query::<(&BlockPart, &ponko::render::Model)>().count();
            let solid = |ctx: &Ctx, x: f32| {
                let all = d3::QueryFilter::default();
                ctx.physics3d
                    .cast_ray(vec3(x, 5.0, 1.0), Vec3::NEG_Y, 20.0, all)
                    .is_some()
            };
            let map = ctx.world.query::<(Entity, &BlockMap)>().iter().next().map(|(e, _)| e);
            match tick {
                2 => {
                    ctx.world.spawn((d3::Transform::default(), floor(-20, 20)));
                }
                4 => {
                    assert_eq!(parts(ctx), 4, "four parts along Z");
                    assert!(solid(ctx, 1.0));
                    ctx.save_world("slot").unwrap();
                    let at = ctx.world.get_mut::<d3::Transform>(map.unwrap()).unwrap();
                    at.position.x = 100.0;
                }
                6 => {
                    assert!(solid(ctx, 101.0) && !solid(ctx, 1.0), "it moved");
                    ctx.world.set_disabled(map.unwrap(), true);
                }
                8 => {
                    assert!(!solid(ctx, 101.0), "switched off");
                    ctx.load_world("slot").unwrap();
                    assert_eq!(parts(ctx), 4, "there as soon as it is loaded");
                }
                10 => {
                    assert!(solid(ctx, 1.0) && !solid(ctx, 101.0));
                    ctx.world.despawn(map.unwrap());
                }
                12 => {
                    assert_eq!(parts(ctx), 0);
                    assert!(!solid(ctx, 1.0));
                    let left = ctx.live_counts();
                    assert_eq!((left.meshes, left.collision_meshes), (0, 0), "{left:?}");
                }
                _ => {}
            }
        })
        .run_headless(13);
    let _ = std::fs::remove_dir_all(dir);
}

/// A model file with an object `Wall` (a box over the whole cell of 2 m) away
/// from the middle, and `Stub`, 1 m high.
fn kit() -> String {
    let mut bytes = Vec::new();
    for high in [2.0f32, 1.0] {
        for i in 0..8 {
            let at = |bit: i32, lo: f32, hi: f32| if i & bit == 0 { lo } else { hi };
            for v in [at(1, -1.0, 1.0), at(2, 0.0, high), at(4, -1.0, 1.0)] {
                bytes.extend(v.to_le_bytes());
            }
        }
    }
    let faces: [u16; 36] = [
        1, 3, 5, 3, 7, 5, 0, 4, 2, 2, 4, 6, 2, 6, 3, 3, 6, 7, 0, 1, 4, 1, 5, 4, 4, 5, 6, 5, 7, 6, 0, 2, 1, 1, 2, 3,
    ];
    bytes.extend(faces.iter().flat_map(|i| i.to_le_bytes()));
    let mesh = |points: u32| json!({ "primitives": [{ "attributes": { "POSITION": points }, "indices": 2 }] });
    let points = |view: u32, high: f32| json!({ "bufferView": view, "componentType": 5126, "count": 8, "type": "VEC3", "min": [-1, 0, -1], "max": [1, high, 1] });
    json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "name": "Wall", "mesh": 0, "translation": [30, 0, 5] },
            { "name": "Stub", "mesh": 1, "translation": [34, 0, 5] },
        ],
        "meshes": [mesh(0), mesh(1)],
        "accessors": [points(0, 2.0), points(1, 1.0), { "bufferView": 2, "componentType": 5123, "count": 36, "type": "SCALAR" }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 96 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 96 },
            { "buffer": 0, "byteOffset": 192, "byteLength": 72 },
        ],
        "buffers": [{ "byteLength": bytes.len(), "uri": format!("data:application/octet-stream;base64,{}", base64(&bytes)) }],
    })
    .to_string()
}

#[test]
fn a_model_file_gives_the_blocks_it_has_and_the_others_stay_grey() {
    let file = TempAsset::new("kit.gltf");
    file.write(&kit());
    let set = file.name().to_string();
    Game::new("kit", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .setup(move |ctx| {
            let mut map = BlockMap::default().with_set(set.as_str());
            map.set(ivec3(0, 0, 0), Some(Block::new("wall").turned(1)));
            map.set(ivec3(2, 0, 0), Some(Block::new("Stub")));
            map.set(ivec3(4, 0, 0), Some(Block::new("half")));
            ctx.world.spawn((d3::Transform::default(), map));
        })
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 3 {
                return;
            }
            // Its thin grey wall isn't in the middle of the cell, the file's is.
            for (x, high) in [(1.0, 2.0), (5.0, 1.0), (9.0, 1.0)] {
                let all = d3::QueryFilter::default();
                let hit = ctx.physics3d.cast_ray(vec3(x, 5.0, 1.0), Vec3::NEG_Y, 20.0, all);
                let y = hit.expect("a block").point.y;
                assert!((y - high).abs() < 0.01, "at {x}: {y}");
            }
        })
        .run_headless(5);
}

#[test]
fn every_grey_block_can_be_stood_on_at_every_turn() {
    for name in GREY_BLOCKS {
        for turn in 0..4 {
            Game::new("grey", 1, 1)
                .physics3d(vec3(0.0, -9.81, 0.0))
                .setup(move |ctx| {
                    let mut map = BlockMap::new(vec3(2.0, 3.0, 4.0));
                    map.set(ivec3(0, 0, 0), Some(Block::new(name).turned(turn)));
                    ctx.world.spawn((d3::Transform::default(), map));
                })
                .sim_system(move |ctx: &mut Ctx| {
                    if ctx.time.sim_tick() != 2 {
                        return;
                    }
                    let mut tops = Vec::new();
                    for (x, z) in (0..16).flat_map(|x| (0..32).map(move |z| (x, z))) {
                        let from = vec3(x as f32 * 0.125 + 0.06, 5.0, z as f32 * 0.125 + 0.06);
                        let all = d3::QueryFilter::default();
                        let hit = ctx.physics3d.cast_ray(from, Vec3::NEG_Y, 9.0, all);
                        tops.extend(hit.map(|hit| hit.point.y));
                    }
                    let top = tops.iter().copied().fold(0.0, f32::max);
                    let high = match name {
                        "floor" => 0.0,
                        "half" | "low_ramp" => 1.5,
                        _ => 3.0,
                    };
                    assert!(!tops.is_empty() && (top - high).abs() < 0.2, "{name} {turn}: {top}");
                    let whole = ["cube", "half", "floor", "stairs"].contains(&name) || name.ends_with("ramp");
                    assert_eq!(tops.len() == 512, whole, "{name} {turn}: {}", tops.len());
                })
                .run_headless(3);
        }
    }
}

#[test]
fn a_walk_is_planned_around_the_walls() {
    let mut map = floor(-4, 4);
    map.fill(ivec3(0, 0, 0), ivec3(2, 0, 0), cube());
    let made = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let to = made.clone();
    Game::new("way", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .setup(move |ctx| {
            ctx.world.spawn((d3::Transform::default(), map.clone()));
        })
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 3 {
                let mesh = d3::NavMesh::bake_level(ctx, NavBakeSettings::default());
                let way = mesh.unwrap().find_path(vec3(1.0, 0.0, 6.0), vec3(1.0, 0.0, -5.0));
                *to.lock().unwrap() = way.unwrap_or_default();
            }
        })
        .run_headless(4);
    let way = made.lock().unwrap();
    assert!(way.iter().any(|p| p.x > 6.0), "around the end of the wall: {way:?}");
}

#[test]
fn a_navmesh_baked_in_the_tick_the_blocks_are_spawned_has_them() {
    let mut world = Game::new("blocks", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .run_headless_with(400, |ctx| {
            ctx.world.spawn((d3::Transform::default(), floor(0, 9)));
            let mesh = d3::NavMesh::bake_level(ctx, NavBakeSettings::default()).unwrap();
            ctx.world.insert_resource(mesh);
            let agent = d3::NavAgent {
                destination: Some(vec3(2.0, 0.0, 8.0)),
                ..Default::default()
            };
            ctx.world.spawn((d3::Transform::at(vec3(2.0, 0.0, 2.0)), agent));
        });
    let mut agents = world.query::<&d3::NavAgent>();
    assert_eq!(agents.iter().next().unwrap().status(), d3::NavAgentStatus::Arrived);
}
