//! What a shot hits and a step stands on is made of (`Surface`,
//! `ctx.surface`, `Character::ground`), and queries that look through the one
//! asking and what they carry.
#![cfg(all(feature = "physics", feature = "physics3d"))]

use std::cell::RefCell;
use std::rc::Rc;

use ponko::assets::MemorySource;
use ponko::attach::{Attached, Attached3D};
use ponko::prelude::*;
use ponko::tilemap::LevelOptions;
use serde_json::json;

/// Runs `setup`, then `each` on every simulation tick, and gives back what
/// `each` pushed.
fn play<T: 'static>(
    ticks: u64,
    setup: impl FnOnce(&mut Ctx) + 'static,
    each: impl Fn(&mut Ctx, &mut Vec<T>) + 'static,
) -> Vec<T> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&seen);
    Game::new("surfaces", 1, 1)
        .physics(Vec2::ZERO)
        .physics3d(vec3(0.0, -9.8, 0.0))
        .hot_reload(false)
        .sim_system(move |ctx: &mut Ctx| each(ctx, &mut out.borrow_mut()))
        .run_headless_with(ticks, setup);
    seen.take()
}

/// One mesh with three walls side by side along X, each 2 wide, facing +Z,
/// with a material of its own: wood at x 0, stone at 2, glass at 4. Two
/// nodes use it: the house, and a shed 10 further that says it is of metal.
fn house() -> MemorySource {
    let (mut points, mut corners) = (Vec::new(), Vec::new());
    for wall in 0..3_u16 {
        let x = f32::from(wall) * 2.0;
        for (dx, y) in [(-1.0, 0.0), (1.0, 0.0), (1.0, 2.0), (-1.0, 2.0)] {
            points.extend([x + dx, y, 0.0_f32].map(f32::to_le_bytes).concat());
        }
        corners.extend([0, 1, 2, 0, 2, 3].map(|i: u16| (wall * 4 + i).to_le_bytes()).concat());
    }
    let positions = points.len();
    points.extend(corners);
    let part = |i: usize| json!({ "attributes": { "POSITION": 0 }, "indices": i + 1, "material": i });
    let mut accessors = vec![
        json!({ "bufferView": 0, "componentType": 5126, "count": 12, "type": "VEC3",
        "min": [-1.0, 0.0, 0.0], "max": [5.0, 2.0, 0.0] }),
    ];
    accessors.extend((0..3).map(
        |i| json!({ "bufferView": 1, "byteOffset": i * 12, "componentType": 5123, "count": 6, "type": "SCALAR" }),
    ));
    let file = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "name": "House", "mesh": 0, "extras": { "ponko:collider": "trimesh" } },
            { "name": "Shed", "mesh": 0, "translation": [10.0, 0.0, 0.0],
              "extras": { "ponko:collider": "trimesh", "ponko:surface": "metal" } }
        ],
        "meshes": [{ "primitives": [part(0), part(1), part(2)] }],
        "materials": [{ "name": "wood" }, { "name": "stone" }, { "name": "glass" }],
        "buffers": [{ "byteLength": points.len(), "uri": "house.bin" }],
        "bufferViews": [
            { "buffer": 0, "byteLength": positions },
            { "buffer": 0, "byteOffset": positions, "byteLength": points.len() - positions }
        ],
        "accessors": accessors
    });
    MemorySource::new("mem")
        .with("house.gltf", serde_json::to_vec(&file).unwrap())
        .with("house.bin", points)
}

#[test]
fn a_shot_at_each_wall_of_one_house_tells_its_material() {
    let said = play(
        2,
        |ctx| {
            ctx.assets.add_source(house());
            ctx.spawn_prefab("house.gltf", Vec3::ZERO).unwrap();
            // The same file as one collision mesh, high above.
            let mesh = ctx.load_collision_mesh("house.gltf");
            let above = d3::Transform::at(vec3(0.0, 10.0, 0.0));
            ctx.world
                .spawn((above, d3::RigidBody::fixed(), d3::Collider::mesh(mesh)));
        },
        |ctx, said| {
            if ctx.time.sim_tick() == 0 {
                return; // nothing is in the physics world yet
            }
            for (x, y) in [
                (0.0, 1.0),
                (2.0, 1.0),
                (4.0, 1.0),
                (10.0, 1.0),
                (0.0, 11.0),
                (4.0, 11.0),
            ] {
                // From both sides: the back of a triangle is the same triangle.
                for (z, way) in [(5.0, Vec3::NEG_Z), (-5.0, Vec3::Z)] {
                    let hit = ctx
                        .physics3d
                        .cast_ray(vec3(x + 0.2, y, z), way, 100.0, d3::QueryFilter::default())
                        .expect("a wall is there");
                    assert!(hit.triangle.is_some());
                    said.push(ctx.surface(&hit).as_str());
                }
            }
        },
    );
    let walls = ["wood", "stone", "glass", "metal", "wood", "glass"];
    assert_eq!(said, walls.map(|name| [name; 2]).concat());
}

/// An image of `n` × `n` pixels.
fn png(n: u32, color: png::ColorType, depth: png::BitDepth, pixel: impl Fn(u32) -> Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, n, n);
    encoder.set_color(color);
    encoder.set_depth(depth);
    let bytes: Vec<u8> = (0..n).flat_map(|_| (0..n).flat_map(&pixel)).collect();
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&bytes))
        .unwrap();
    out
}

#[test]
fn steps_on_a_terrain_change_where_its_paint_does() {
    let rgba = (png::ColorType::Rgba, png::BitDepth::Eight);
    let walked = play(
        120,
        move |ctx| {
            // Grass on the first half along X, cliffs on the second.
            let paint = |x| if x < 8 { vec![255, 0, 0, 0] } else { vec![0, 255, 0, 0] };
            let file = json!({"format": "ponko-terrain", "size": 16.0, "heights": "heights.png", "high": 4.0,
                "layers": [{ "texture": "grass.png" }, { "texture": "cliff_01.png", "surface": "rock" }],
                "weights": ["weights.png"]});
            let flat = png(5, png::ColorType::Grayscale, png::BitDepth::Sixteen, |_| vec![0, 0]);
            let white = png(4, rgba.0, rgba.1, |_| vec![255; 4]);
            ctx.assets.add_source(
                MemorySource::new("mem")
                    .with("hill.json", serde_json::to_vec(&file).unwrap())
                    .with("heights.png", flat)
                    .with("weights.png", png(16, rgba.0, rgba.1, paint))
                    .with("grass.png", white.clone())
                    .with("cliff_01.png", white),
            );
            // Its collision comes with the tile, from the file.
            let solid = serde_json::to_value(d3::TerrainCollider::new(Handle::NONE)).unwrap();
            let ground = json!({"Transform3D": {}, "TerrainFile": {"path": "hill.json"}, "TerrainCollider": solid});
            ctx.world.spawn_json(ground).unwrap();
            let walker = d3::Character::new(1.8, 0.3);
            ctx.world.spawn((d3::Transform::at(vec3(2.0, 0.1, 8.0)), walker));
        },
        |ctx, walked| {
            for walker in ctx.world.query::<&mut d3::Character>().iter() {
                walker.velocity.x = 4.0;
                let Some(ground) = walker.ground else { continue };
                assert!(walker.grounded && ground.normal.y > 0.99, "{ground:?}");
                if walked.last() != Some(&ground.surface) {
                    walked.push(ground.surface);
                }
            }
        },
    );
    assert_eq!(walked, ["grass", "rock"]);
}

#[test]
fn a_shot_from_inside_the_player_looks_through_them_and_what_they_carry() {
    let seen = play(
        2,
        |ctx| {
            let block = |size: f32| d3::Collider::cuboid(Vec3::splat(size));
            let fixed = d3::RigidBody::fixed();
            let at = |z: f32| d3::Transform::at(vec3(0.0, 0.0, z));
            let player = ctx.world.spawn((at(0.0), fixed, block(1.0), Surface::new("player")));
            let hand = ctx.world.spawn((at(0.0),));
            let gun = ctx.world.spawn((at(-1.0), fixed, block(0.4)));
            ctx.world.insert(hand, Attached3D::to(player));
            ctx.world.insert(gun, Attached3D::to(hand).offset(at(-1.0)));
            ctx.world.spawn((at(-3.0), fixed, block(1.0), Surface::new("crate")));
            ctx.world.spawn((at(-6.0), fixed, block(1.0), Surface::new("wall")));
            ctx.world.insert_resource(Player(player));
        },
        |ctx, seen| {
            if ctx.time.sim_tick() == 0 {
                return;
            }
            let player = ctx.world.resource::<Player>().0;
            let shot = |filter: d3::QueryFilter| {
                let hit = ctx.physics3d.cast_ray(Vec3::ZERO, Vec3::NEG_Z, 100.0, filter);
                hit.map(|hit| (hit.entity, ctx.surface(&hit).as_str()))
            };
            let all = d3::QueryFilter::default();
            // The gun says nothing of its own: it is part of the player.
            let (gun, name) = shot(all.exclude(player)).unwrap();
            assert!(gun != player && name == "player");
            let (target, name) = shot(all.exclude_tree(player)).unwrap();
            seen.push(name);
            // A second one adds to the first.
            seen.push(shot(all.exclude_tree(player).exclude(target)).unwrap().1);
            seen.push(shot(all.exclude(player).exclude(gun)).unwrap().1);
        },
    );
    assert_eq!(seen, ["crate", "wall", "crate"]);
}

#[derive(Component)]
struct Player(Entity);

#[test]
fn the_tiles_of_a_level_are_made_of_their_class_in_2d() {
    let level = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tilemaps/level.tmx");
    let seen = play(
        2,
        |ctx| {
            ctx.spawn_level_with(level, Vec2::ZERO, LevelOptions::default())
                .unwrap();
            let mut ball = |y: f32| {
                let (at, body) = (d2::Transform::at(vec2(40.0, y)), d2::RigidBody::fixed());
                ctx.world.spawn((at, body, d2::Collider::circle(4.0)))
            };
            let (player, shield) = (ball(20.0), ball(30.0));
            ctx.world.insert(shield, Attached::to(player).offset(vec2(0.0, 10.0)));
            ctx.world.insert_resource(Player(player));
        },
        |ctx, seen| {
            if ctx.time.sim_tick() == 0 {
                return;
            }
            let player = ctx.world.resource::<Player>().0;
            let filter = d2::QueryFilter::default().exclude_tree(player);
            let hit = ctx.physics.cast_ray(vec2(40.0, 20.0), Vec2::Y, 500.0, filter).unwrap();
            seen.push(ctx.surface(&hit).to_string());
        },
    );
    assert_eq!(seen, ["Wall"]);
}
