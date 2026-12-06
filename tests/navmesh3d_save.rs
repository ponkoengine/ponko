//! Saving a baked 3D navmesh and loading it back (`NavMesh3D::to_bytes`,
//! `from_bytes`, `load`, `hash_inputs`).
#![cfg(feature = "navmesh")]
use ponko::d3::{NavAgent, NavMesh, NavObstacle, Transform};
use ponko::nav::{NavBakeSettings, NavSource};
use ponko::prelude::*;
use ponko::render::MeshData;

fn at(mesh: MeshData, position: Vec3) -> NavSource {
    NavSource::from_mesh(&mesh, Transform::at(position))
}

/// A village: a big floor, houses and walls on it, a raised platform.
fn village() -> Vec<NavSource> {
    let mut sources = vec![
        at(MeshData::plane(48.0), Vec3::ZERO),
        at(MeshData::plane(8.0), vec3(10.0, 2.0, 10.0)),
    ];
    for (i, (x, z)) in [(-14.0, -8.0), (-4.0, 6.0), (6.0, -12.0), (14.0, 2.0), (-12.0, 14.0)]
        .into_iter()
        .enumerate()
    {
        sources.push(at(MeshData::cube(4.0 + i as f32), vec3(x, 2.5, z)));
    }
    sources
}

fn bake(carving: bool) -> NavMesh {
    let settings = NavBakeSettings {
        carving,
        ..Default::default()
    };
    NavMesh::bake(&village(), settings).unwrap()
}

fn drain(nav: &mut NavMesh) {
    for _ in 0..500 {
        if !nav.carving_pending() {
            return;
        }
        nav.update_carving(2).unwrap();
    }
    panic!("carving did not drain");
}

/// Points over the village, some on the platform, some inside the houses
/// and some off the map.
fn points() -> Vec<Vec3> {
    let mut points = Vec::new();
    for i in 0..9 {
        for j in 0..9 {
            points.push(vec3(i as f32 * 5.0 - 20.0, 0.0, j as f32 * 5.0 - 20.0));
        }
    }
    points.extend([
        vec3(10.0, 2.0, 10.0),
        vec3(12.0, 2.0, 8.0),
        vec3(100.0, 0.0, 0.0),
        vec3(0.0, 40.0, 0.0),
    ]);
    points
}

/// Every answer the navmesh gives over the points, as bits so `-0.0`
/// and `0.0` count as different and a NaN equals itself.
fn answers(nav: &NavMesh) -> Vec<Option<Vec<[u32; 3]>>> {
    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
    let points = points();
    let mut out = Vec::new();
    for (i, &a) in points.iter().enumerate() {
        out.push(nav.sample_position(a, 3.0).map(|p| vec![bits(p)]));
        for &b in points.iter().skip(i + 1).step_by(7) {
            out.push(nav.find_path(a, b).map(|p| p.into_iter().map(bits).collect()));
        }
    }
    out
}

#[test]
fn a_loaded_navmesh_answers_every_query_as_the_baked_one_does() {
    let baked = bake(false);
    let loaded = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    let (a, b) = (answers(&baked), answers(&loaded));
    assert!(
        a.iter().filter(|p| p.is_some()).count() > 100,
        "the queries find something"
    );
    assert!(a.iter().any(Option::is_none), "and fail somewhere");
    assert_eq!(a, b);
}

#[test]
fn a_loaded_navmesh_saves_the_same_bytes_again() {
    for carving in [false, true] {
        let bytes = bake(carving).to_bytes();
        assert_eq!(
            NavMesh::from_bytes(&bytes).unwrap().to_bytes(),
            bytes,
            "carving {carving}"
        );
    }
}

#[test]
fn the_same_inputs_save_the_same_bytes() {
    assert_eq!(bake(false).to_bytes(), bake(false).to_bytes());
    assert_ne!(bake(false).to_bytes(), bake(true).to_bytes());
}

#[test]
fn a_loaded_navmesh_blocks_and_reopens_with_obstacles_as_the_baked_one_does() {
    let mut baked = bake(false);
    let mut loaded = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    let wall = [NavObstacle::new(vec3(0.0, 1.0, 0.0), vec3(1.0, 1.0, 12.0))];
    for nav in [&mut baked, &mut loaded] {
        nav.set_obstacles(&wall);
    }
    assert!(baked.find_path(vec3(-5.0, 0.0, 0.0), vec3(5.0, 0.0, 0.0)).is_some());
    assert_eq!(answers(&baked), answers(&loaded));
    for nav in [&mut baked, &mut loaded] {
        nav.set_obstacles(&[]);
    }
    assert_eq!(answers(&baked), answers(&loaded));
}

#[test]
fn a_loaded_navmesh_carves_as_the_baked_one_does() {
    let mut baked = bake(true);
    let mut loaded = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    let mut a = NavObstacle::new(vec3(-4.0, 1.0, 6.0), vec3(2.0, 1.0, 3.0));
    a.carve = true;
    let mut b = NavObstacle::cylinder(vec3(8.0, 1.0, -4.0), 2.5, 1.0);
    b.carve = true;
    let uncarved = answers(&baked);
    for nav in [&mut baked, &mut loaded] {
        nav.set_obstacles(&[a, b]);
        assert!(nav.carving_pending());
        drain(nav);
    }
    let carved = answers(&baked);
    assert_ne!(uncarved, carved, "carving changed the answers (negative control)");
    assert_eq!(carved, answers(&loaded));
    // Moving one obstacle and removing the other reopens tiles the same way.
    a.center.x += 6.0;
    for nav in [&mut baked, &mut loaded] {
        nav.set_obstacles(&[a]);
        drain(nav);
    }
    assert_eq!(answers(&baked), answers(&loaded));
    for nav in [&mut baked, &mut loaded] {
        nav.set_obstacles(&[]);
        drain(nav);
    }
    assert_eq!(answers(&baked), uncarved);
    assert_eq!(answers(&loaded), uncarved);
}

#[test]
fn saving_after_carving_saves_the_bake_not_the_carved_tiles() {
    let mut baked = bake(true);
    let before = baked.to_bytes();
    let mut hole = NavObstacle::new(vec3(-4.0, 1.0, 6.0), vec3(3.0, 1.0, 3.0));
    hole.carve = true;
    baked.set_obstacles(&[hole]);
    drain(&mut baked);
    assert!(baked.find_path(vec3(-10.0, 0.0, 6.0), vec3(2.0, 0.0, 6.0)).is_some());
    assert!(baked.sample_position(vec3(-4.0, 0.0, 6.0), 0.2).is_none(), "carved");
    assert_eq!(baked.to_bytes(), before, "the file is the bake, carved or not");
    // A mesh loaded from it is the uncarved one; the obstacles come back
    // with the world, as they do after a bake.
    let mut loaded = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    assert!(loaded.sample_position(vec3(-4.0, 0.0, 6.0), 0.2).is_some());
    loaded.set_obstacles(&[hole]);
    drain(&mut loaded);
    assert_eq!(answers(&loaded), answers(&baked));
}

#[test]
fn agents_walk_a_loaded_navmesh_exactly_as_they_walk_the_baked_one() {
    let walk = |nav: NavMesh| {
        let mut world = Game::new("nav", 1, 1)
            .fixed_hz(60)
            .sim_system(ponko::systems::step_navmesh3d)
            .setup(move |ctx| {
                ctx.world.insert_resource(nav);
                ctx.world
                    .spawn((NavObstacle::new(vec3(0.0, 1.0, 0.0), vec3(1.0, 1.0, 6.0)),));
                for i in 0..8 {
                    let start = vec3(-18.0 + i as f32, 0.0, -16.0);
                    let agent = NavAgent {
                        destination: Some(vec3(18.0 - i as f32, 0.0, 16.0)),
                        avoidance: i % 2 == 0,
                        ..Default::default()
                    };
                    ctx.world.spawn((Transform::at(start), agent));
                }
            })
            .run_headless(240);
        let mut positions: Vec<[u32; 3]> = world
            .query::<&Transform>()
            .iter()
            .map(|t| t.position.to_array().map(f32::to_bits))
            .collect();
        positions.sort_unstable();
        positions
    };
    let baked = bake(false);
    let loaded = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    let (a, b) = (walk(baked), walk(loaded));
    assert!(a.iter().all(|p| p[0] != (-18.0f32).to_bits()), "the agents moved");
    assert_eq!(a, b);
}

#[test]
fn a_saved_navmesh_remembers_what_it_was_baked_from() {
    let settings = NavBakeSettings::default();
    let sources = village();
    let baked = NavMesh::bake(&sources, settings).unwrap();
    let hash = NavMesh::hash_inputs(&sources, &settings);
    assert_eq!(baked.inputs_hash(), hash);
    assert_eq!(NavMesh::from_bytes(&baked.to_bytes()).unwrap().inputs_hash(), hash);
    assert_ne!(hash, 0);
}

#[test]
fn the_inputs_hash_changes_with_any_geometry_or_setting_and_with_nothing_else() {
    let settings = NavBakeSettings::default();
    let sources = village();
    let hash = |sources: &[NavSource], settings: &NavBakeSettings| NavMesh::hash_inputs(sources, settings);
    let base = hash(&sources, &settings);

    // The same triangles in other sources: the same bake, the same hash.
    let (first, rest) = sources.split_at(1);
    let (head, tail) = rest.split_at(2);
    let merged = NavSource {
        triangles: first.iter().chain(head).flat_map(|s| s.triangles.clone()).collect(),
    };
    let regrouped = [vec![merged], tail.to_vec()].concat();
    assert_eq!(base, hash(&regrouped, &settings));

    // One vertex moved by one bit.
    let mut moved = sources.clone();
    let v = &mut moved[3].triangles[5][1].y;
    *v = f32::from_bits(v.to_bits() + 1);
    assert_ne!(base, hash(&moved, &settings));
    // A triangle fewer, in another order, a source dropped.
    let mut fewer = sources.clone();
    fewer[0].triangles.pop();
    assert_ne!(base, hash(&fewer, &settings));
    let mut swapped = sources.clone();
    swapped.swap(2, 3);
    assert_ne!(base, hash(&swapped, &settings));
    assert_ne!(base, hash(&sources[1..], &settings));
    // Every setting.
    let changed = [
        NavBakeSettings {
            agent_radius: 0.31,
            ..settings
        },
        NavBakeSettings {
            agent_height: 1.9,
            ..settings
        },
        NavBakeSettings {
            max_climb: 0.5,
            ..settings
        },
        NavBakeSettings {
            max_slope: 40.0,
            ..settings
        },
        NavBakeSettings {
            cell_size: 0.25,
            ..settings
        },
        NavBakeSettings {
            cell_height: 0.12,
            ..settings
        },
        NavBakeSettings {
            tile_size: 48,
            ..settings
        },
        NavBakeSettings {
            carving: true,
            ..settings
        },
    ];
    for (i, s) in changed.iter().enumerate() {
        assert_ne!(base, hash(&sources, s), "setting {i}");
    }
}

#[test]
fn a_stale_file_is_told_from_a_current_one_by_its_hash() {
    let settings = NavBakeSettings::default();
    let mut sources = village();
    let file = NavMesh::bake(&sources, settings).unwrap().to_bytes();
    let current = |sources: &[NavSource]| {
        NavMesh::from_bytes(&file).is_ok_and(|nav| nav.inputs_hash() == NavMesh::hash_inputs(sources, &settings))
    };
    assert!(current(&sources));
    sources.push(at(MeshData::cube(2.0), vec3(0.0, 1.0, -20.0)));
    assert!(!current(&sources), "a new building makes the file stale");
}

#[test]
fn a_navmesh_of_nothing_walkable_saves_and_loads() {
    let slope = NavSource::from_mesh(
        &MeshData::plane(12.0),
        Transform::default().rotated(Quat::from_rotation_x(60_f32.to_radians())),
    );
    let baked = NavMesh::bake(&[slope], NavBakeSettings::default()).unwrap();
    let loaded = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    assert!(loaded.sample_position(Vec3::ZERO, 5.0).is_none());
}

#[test]
fn a_navmesh_loads_from_the_asset_sources() {
    use ponko::assets::MemorySource;
    let baked = bake(false);
    let expected = answers(&baked);
    let files = MemorySource::new("test")
        .with("village.nav", baked.to_bytes())
        .with("bad.nav", b"PONKONAV".to_vec());
    Game::new("nav", 1, 1).run_headless(0, |ctx| {
        ctx.assets.add_source(files);
        let loaded = NavMesh::load(ctx, "village.nav").unwrap();
        assert_eq!(answers(&loaded), expected);
        let missing = NavMesh::load(ctx, "nowhere.nav").err().unwrap();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        let bad = NavMesh::load(ctx, "bad.nav").err().unwrap();
        assert_eq!(bad.kind(), ErrorKind::Decode);
        assert_eq!(bad.path(), Some("bad.nav"));
    });
}
