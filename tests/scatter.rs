//! Forests, rocks and grass from scatter files (`"format": "ponko-scatter"`):
//! pieces find their places by rules, the same every time, keep them when the
//! rules change, are solid only near somebody, and stay felled in a save.
#![cfg(feature = "3d")]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use ponko::assets::MemorySource;
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::roads::{Bend, RoadKind, RoadNetwork};
use ponko::terrain::{
    ScatterFile, ScatterId, ScatterItem, ScatterMap, ScatterPiece, TerrainFile, TerrainLayer, TerrainMap,
};
use serde_json::json;

/// A picture of one color.
fn plain(rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&rgba.repeat(16)))
        .unwrap();
    out
}

/// 64 m of flat ground at height 2, its right half of rock, and a forest
/// painted on 48 m x 48 m of it, with trees that have a collider.
fn assets(ctx: &mut Ctx) {
    let mut ground = TerrainMap::flat(65, 64.0, 0.0..=20.0, 2.0);
    let layers = vec![TerrainLayer::new("grass.png"), TerrainLayer::new("rock.png")];
    ground.set_layers(layers).unwrap();
    let side = ground.weight_side();
    for (x, z) in ground.all_weights().points().collect::<Vec<_>>() {
        let rock = x * 2 > side;
        ground.set_weights_at(
            x,
            z,
            if rock {
                [0, 255, 0, 0, 0, 0, 0, 0]
            } else {
                [255, 0, 0, 0, 0, 0, 0, 0]
            },
        );
    }
    let mut source = MemorySource::new("mem")
        .with("terrain/grass.png", plain([80, 140, 60, 255]))
        .with("terrain/rock.png", plain([120, 120, 120, 255]));
    for (name, bytes) in ground
        .files("terrain/flat.json")
        .into_iter()
        .chain(forest().files("scatter/forest.json"))
    {
        source = source.with(name, bytes);
    }
    let tree = json!({"format": "ponko-prefab", "version": 1, "components": {
        "Transform3D": {}, "Collider3D": {"shape": {"Cuboid": {"size": [0.6, 4.0, 0.6]}}, "offset": [0.0, 2.0, 0.0]},
    }});
    ctx.assets
        .add_source(source.with("prefabs/tree.json", serde_json::to_vec(&tree).unwrap()));
}

fn forest() -> ScatterMap {
    let mut map = ScatterMap::new([ScatterItem::new("prefabs/tree.json")]);
    for (x, z) in (8..56).flat_map(|z| (8..56).map(move |x| (x, z))) {
        map.set_density(ivec2(x, z), 255);
    }
    map.rules.per_100_m2 = 8.0;
    map
}

fn game() -> Game {
    Game::new("scatter", 1, 1).hot_reload(false)
}

/// Every piece by its id, with its height.
fn all(ctx: &Ctx) -> BTreeMap<ScatterId, Vec3> {
    let near = ctx.scatter_near(vec3(32.0, 0.0, 32.0), 1000.0);
    near.into_iter().map(|p| (p.id, p.transform.position)).collect()
}

/// Runs `then` a frame after ground and forest are there, with the forest.
fn with_forest(then: impl Fn(&mut Ctx, Entity, u64) + 'static) -> World {
    let forest = Rc::new(RefCell::new(None));
    // Its own count: a load sets the game's ticks back.
    let mut next = 0;
    game()
        .sim_system(move |ctx: &mut Ctx| {
            let tick = next;
            next += 1;
            if tick == 0 {
                assets(ctx);
                ctx.world
                    .spawn((Transform::default(), TerrainFile::new("terrain/flat.json")));
                let e = ctx
                    .world
                    .spawn((Transform::default(), ScatterFile::new("scatter/forest.json")));
                *forest.borrow_mut() = Some(e);
            } else {
                let e = forest.borrow().expect("spawned in the first tick");
                then(ctx, e, tick);
            }
        })
        .run_headless(6)
}

#[test]
fn a_forest_stands_on_its_ground_spaced_apart_and_the_same_every_time() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    for _ in 0..2 {
        let seen = seen.clone();
        with_forest(move |ctx, _, tick| {
            if tick == 1 {
                seen.borrow_mut().push(all(ctx));
            }
        });
    }
    let seen = seen.borrow();
    assert_eq!(seen[0], seen[1]);
    let places: Vec<Vec3> = seen[0].values().copied().collect();
    // 48 m x 48 m with up to 8 on 100 m²: some of them are too close.
    assert!((100..=190).contains(&places.len()), "{}", places.len());
    for (i, a) in places.iter().enumerate() {
        assert!((a.y - 2.0).abs() < 0.01, "{a}");
        assert!((7.0..57.0).contains(&a.x) && (7.0..57.0).contains(&a.z), "{a}");
        assert!(places[..i].iter().all(|b| a.distance(*b) >= 2.0));
    }
}

#[test]
fn trees_keep_their_places_when_there_are_more_of_them_and_follow_the_ground_and_what_it_is_made_of() {
    with_forest(|ctx, forest, tick| match tick {
        1 => {
            let before = all(ctx);
            ctx.world.insert_resource(before);
            ctx.edit_scatter(forest, |map| {
                map.rules.min_distance = 0.0;
                map.rules.per_100_m2 = 4.0;
            });
        }
        2 => {
            let few = all(ctx);
            ctx.world.insert_resource(few);
            ctx.edit_scatter(forest, |map| map.rules.per_100_m2 = 40.0);
        }
        3 => {
            let few = ctx.world.resource::<BTreeMap<ScatterId, Vec3>>().clone();
            let many = all(ctx);
            assert!(many.len() > few.len() * 8, "{} and {}", many.len(), few.len());
            for (id, place) in &few {
                assert_eq!(many.get(id), Some(place));
            }
            ctx.edit_scatter(forest, |map| map.rules.only_on = vec!["rock".into()]);
            let ground = ctx.world.query::<(Entity, &TerrainFile)>().iter().next().unwrap().0;
            ctx.edit_terrain(ground, |map| {
                map.all()
                    .points()
                    .filter(|(_, z)| *z > 40)
                    .for_each(|(x, z)| map.set_height(x, z, 5.0));
            });
        }
        4 => {
            let on_rock = all(ctx);
            assert!(!on_rock.is_empty());
            for place in on_rock.values() {
                assert!(place.x > 31.0, "{place}");
                let height = ctx.terrain_height(place.x, place.z).unwrap();
                assert!((place.y - height).abs() < 0.01, "{place} on ground at {height}");
                assert!(!(40.1..40.9).contains(&place.z), "too steep: {place}");
            }
            assert!(on_rock.values().any(|p| p.y > 4.9));
        }
        _ => {}
    });
}

#[test]
fn paths_and_roads_stay_free_and_a_piece_put_by_hand_stays_whatever_the_rules_say() {
    with_forest(|ctx, forest, tick| match tick {
        1 => {
            let way = Path::smooth([vec3(0.0, 2.0, 20.0), vec3(30.0, 2.0, 26.0), vec3(64.0, 2.0, 18.0)]);
            ctx.world.spawn((Transform::default(), way));
            // A bird's way leaves the trees below alone.
            let high = Path::straight([vec3(0.0, 40.0, 34.0), vec3(64.0, 40.0, 34.0)]);
            ctx.world.spawn((Transform::default(), high));
            let mut roads = RoadNetwork::new(RoadKind::country());
            let end = |x: f32| vec3(x, 2.0, 45.0);
            let plan = roads.plan(&|_: Vec2| 2.0, end(-20.0), end(84.0), Bend::Straight);
            roads.build(&plan).expect("a road on flat ground");
            ctx.world.insert_resource(roads);
        }
        2 => {
            let ways: Vec<Path> = ctx.world.query::<&Path>().iter().cloned().collect();
            let trees = all(ctx);
            let flat = |p: Vec3| p.with_y(2.0);
            for p in trees.values() {
                assert!(
                    ways[0].nearest(flat(*p)).position.distance(flat(*p)) > 1.4,
                    "on the path: {p}"
                );
                assert!(
                    ctx.world.resource::<RoadNetwork>().beside(vec2(p.x, p.z)) >= 1.5,
                    "on the road: {p}"
                );
            }
            assert!(trees.values().any(|p| (p.z - 34.0).abs() < 1.0));
            ctx.edit_scatter(forest, |map| {
                map.place(0, vec3(30.0, 0.5, 45.0), Quat::IDENTITY, 2.0);
                map.rules.per_100_m2 = 0.0;
            });
        }
        3 => {
            let left = ctx.scatter_near(vec3(32.0, 0.0, 32.0), 1000.0);
            assert_eq!(left.len(), 1);
            let at = left[0].transform.position;
            assert!(at.distance(vec3(30.0, 2.5, 45.0)) < 0.01, "{at}");
        }
        _ => {}
    });
}

#[test]
fn a_felled_tree_is_gone_at_once_and_a_save_remembers_it() {
    let felled: RefCell<Option<(ScatterPiece, usize)>> = RefCell::default();
    let checked = Rc::new(RefCell::new(0));
    let checks = checked.clone();
    with_forest(move |ctx, forest, tick| match tick {
        1 => {
            let near = ctx.scatter_near(vec3(30.0, 2.0, 30.0), 10.0);
            let tree = near.first().expect("a tree in the middle of the forest").clone();
            assert_eq!(tree.piece, "prefabs/tree.json");
            assert!(ctx.remove_scatter(&tree));
            assert!(!ctx.remove_scatter(&tree), "it is gone already");
            assert!(ctx.scatter_near(tree.transform.position, 0.1).is_empty());
            *felled.borrow_mut() = Some((tree, all(ctx).len()));
            let save = serde_json::to_vec(&ctx.world.save().unwrap()).unwrap();
            assert!(
                save.len() < 2000,
                "no tree is in the save: {}",
                String::from_utf8_lossy(&save)
            );
            ctx.assets
                .add_source(MemorySource::new("saves").with("save.json", save));
            // Everything is back without its id.
            ctx.world.get_mut::<ScatterFile>(forest).unwrap().removed.clear();
        }
        2 => {
            let (_, left) = felled.borrow().clone().unwrap();
            assert_eq!(all(ctx).len(), left + 1);
            ctx.load_scene("save.json").unwrap();
        }
        3 => {
            let (tree, left) = felled.borrow().clone().unwrap();
            assert_eq!(all(ctx).len(), left);
            assert!(ctx.scatter_near(tree.transform.position, 0.1).is_empty());
            *checks.borrow_mut() += 1;
        }
        _ => {}
    });
    assert_eq!(*checked.borrow(), 1);
}

#[test]
fn what_is_wrong_with_a_file_is_said() {
    let read = |text: &str| {
        let missing = |name: &str| Err(ponko::error::Error::new(ErrorKind::NotFound, name));
        ScatterMap::read("f.json", text, &mut { missing })
            .unwrap_err()
            .to_string()
    };
    let with = |rest: &str| read(&format!(r#"{{"format": "ponko-scatter", "items": []{rest}}}"#));
    assert!(read("{}").contains("format"));
    assert!(with(r#", "per_100m2": 5"#).contains("per_100m2"));
    assert!(with(r#", "scale": [2, 1]"#).contains("scale"));
    assert!(with(r#", "painted": {"density": "d.png", "from": [0, 0], "every": 0}"#).contains("every"));
    assert!(with(r#", "painted": {"density": "d.png", "from": [0, 0]}"#).contains("d.png"));
}

#[test]
fn a_forest_of_far_too_many_trees_shows_none_until_there_are_fewer() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let counts = seen.clone();
    with_forest(move |ctx, e, tick| {
        counts.borrow_mut().push(ctx.scatter_count(e));
        let rules = |ctx: &mut Ctx, per_100_m2: f32, min_distance: f32| {
            ctx.edit_scatter(e, |map| {
                for (x, z) in (0..400).flat_map(|z| (0..400).map(move |x| (x, z))) {
                    map.set_density(ivec2(x, z), 255);
                }
                (map.rules.per_100_m2, map.rules.min_distance) = (per_100_m2, min_distance);
            });
        };
        match tick {
            1 => rules(ctx, 1e9, 0.0),
            // Many are asked for, but few have room.
            3 => rules(ctx, 1e9, 4.0),
            _ => {}
        }
    });
    let seen = seen.borrow();
    assert!(seen[0] > 50 && seen[1] == 0 && seen[3] > 50, "{seen:?}");
}

#[test]
fn a_map_written_to_files_and_read_again_is_the_same() {
    let mut map = forest().with_every(0.5);
    map.rules.scale = [0.7, 1.3];
    map.rules.only_on = vec!["grass".into()];
    map.set_density(ivec2(-40, 3), 77);
    map.set_model_height(ivec2(20, 20), Some(4.0));
    map.set_model_height(ivec2(21, 20), Some(6.0));
    map.place(0, vec3(1.0, 0.0, 2.0), Quat::from_rotation_y(1.0), 1.5);
    map.removed.insert(ScatterId([1, -2, 0]));
    let files: BTreeMap<String, Vec<u8>> = map.files("scatter/a.json").into_iter().collect();
    assert_eq!(files.len(), 3);
    let text = String::from_utf8(files["scatter/a.json"].clone()).unwrap();
    assert!(text.contains("0.7,") && !text.contains("0.6999"), "{text}");
    let back = ScatterMap::read("scatter/a.json", &text, &mut |name| Ok(files[name].clone())).unwrap();
    assert_eq!(back.density(ivec2(-40, 3)), 77);
    assert_eq!(back.model_height(ivec2(21, 20)), Some(6.0));
    // Read and written once more, nothing is lost.
    assert_eq!(back.files("scatter/a.json"), map.files("scatter/a.json"));
}

#[cfg(feature = "physics3d")]
#[test]
fn trees_are_solid_near_a_character_only_and_one_that_is_hit_can_be_felled() {
    use ponko::d3::{Character, Collider};
    with_forest(|ctx, _, tick| {
        let solids = |ctx: &mut Ctx| {
            ctx.world
                .query::<(Entity, &Collider)>()
                .iter()
                .map(|(e, _)| e)
                .collect::<Vec<_>>()
        };
        let walker = |ctx: &mut Ctx| ctx.world.query::<(Entity, &Character)>().iter().next().map(|(e, _)| e);
        match tick {
            1 => {
                assert!(solids(ctx).is_empty(), "nobody is there yet");
                ctx.world
                    .spawn((Transform::at(vec3(20.0, 3.0, 20.0)), Character::new(1.8, 0.35)));
            }
            2 => {
                let near = solids(ctx);
                assert!(!near.is_empty() && near.len() < 60, "{}", near.len());
                let tree = ctx.scatter_piece(near[0]).expect("a tree of the forest");
                assert!(ctx.remove_scatter(&tree));
                assert!(!solids(ctx).contains(&near[0]), "gone at once");
                assert_eq!(solids(ctx).len(), near.len() - 1);
                let walker = walker(ctx).unwrap();
                ctx.world.get_mut::<Transform>(walker).unwrap().position = vec3(200.0, 3.0, 200.0);
            }
            3 => assert!(solids(ctx).is_empty(), "the character went away"),
            _ => {}
        }
    });
}

/// How much of a red hero a third-person camera sees past a green ball at
/// `z`, which leaves `leaves` of itself when it is in the way; and how much
/// green there is. `None` without a GPU.
fn hero_seen(name: &str, leaves: f32, z: f32) -> Option<(usize, usize)> {
    let path = std::env::temp_dir().join(format!("ponko-between-{}-{name}.png", std::process::id()));
    let to = path.clone();
    Game::new("between", 128, 128)
        .hot_reload(false)
        .draw_offscreen(true)
        .system(move |ctx: &mut Ctx| {
            if ctx.time.frame() == 40 {
                ctx.gfx.save_screenshot(&to);
            }
        })
        .run_headless_with(50, |ctx| {
            let ball = json!({"format": "ponko-prefab", "version": 1, "components": {
                "Transform3D": {"scale": [3.0, 3.0, 3.0]},
                "Model": {"mesh": "shape:sphere", "color": {"r": 0.0, "g": 1.0, "b": 0.0, "a": 1.0}},
            }});
            let one = json!({"format": "ponko-scatter", "version": 1, "seed": 1, "scale": [1, 1],
                "items": [{"piece": "prefabs/ball.json"}],
                "placed": [{"id": 0, "item": 0, "position": [0.0, 0.0, z]}]});
            let source = MemorySource::new("mem")
                .with("prefabs/ball.json", serde_json::to_vec(&ball).unwrap())
                .with("scatter/one.json", serde_json::to_vec(&one).unwrap());
            ctx.assets.add_source(source);
            ctx.scene3d.sky.atmosphere = false;
            ctx.gfx.clear(Color::BLACK);
            ctx.world
                .spawn((Transform::default(), ScatterFile::new("scatter/one.json")));
            let material = ctx.gfx.create_material(ponko::render::MaterialDesc::default());
            let cube = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(1.0), material);
            let red = ponko::render::Model::new(cube).with_color(Color::rgb(1.0, 0.0, 0.0));
            ctx.world
                .spawn((Transform::default(), red, ponko::camera::CameraTarget));
            let mut rig = ponko::d3::ThirdPersonCamera::default();
            (rig.pitch, rig.height, rig.distance, rig.fade_between) = (0.0, 0.0, 10.0, leaves);
            ctx.world.insert_resource(rig);
        });
    let picture = image::open(&path).ok()?.to_rgb8();
    std::fs::remove_file(&path).ok();
    let more = |a: usize, b: usize| picture.pixels().filter(|p| p.0[a] > 60 && p.0[a] / 2 > p.0[b]).count();
    Some((more(0, 1), more(1, 0)))
}

#[test]
fn a_crown_between_the_camera_and_the_hero_is_looked_through() {
    let shots = [
        ("whole", 1.0, 4.0),
        ("faded", 0.2, 4.0),
        ("gone", 0.0, 4.0),
        ("behind", 0.2, -4.0),
    ];
    let mut seen = Vec::new();
    for (name, leaves, z) in shots {
        let Some(shot) = hero_seen(name, leaves, z) else { return };
        seen.push(shot);
    }
    let [whole, faded, gone, behind] = seen[..] else {
        panic!()
    };
    assert_eq!(whole.0, 0, "it hides the hero: {seen:?}");
    assert!(gone.0 > 100 && gone.1 == 0, "nothing is left of it: {seen:?}");
    let share = faded.0 as f32 / gone.0 as f32;
    assert!((0.7..0.9).contains(&share), "a fifth is left: {seen:?}");
    let left = faded.1 as f32 / whole.1 as f32;
    assert!((0.1..0.3).contains(&left), "a fifth is left: {seen:?}");
    // Green there mixes into the hero's edge.
    assert!(behind.0 > 100 && behind.1 > 280, "behind the hero it stays: {seen:?}");
}
