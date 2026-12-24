#![cfg(feature = "navmesh")]
//! Baking a part of a level again gives what a bake of the whole level gives,
//! and leaves the rest and the agents alone.
use ponko::d3::{NavAgent, NavAgentStatus, NavLink, NavMesh, NavObstacle, Transform};
use ponko::nav::{NavArea, NavBakeSettings, NavSource, NavZone};
use ponko::prelude::*;
use ponko::render::MeshData;

fn slab(center: Vec3, size: Vec3) -> NavSource {
    let mut at = Transform::at(center);
    at.scale = size;
    NavSource::from_mesh(&MeshData::cube(1.0), at)
}

/// A floor with houses on it, 40 m square.
fn town() -> Vec<NavSource> {
    let mut town = vec![slab(vec3(0.0, -0.5, 0.0), vec3(40.0, 1.0, 40.0))];
    for i in 0..25 {
        let at = vec3((i % 5) as f32 * 8.0 - 16.0, 1.5, (i / 5) as f32 * 8.0 - 16.0);
        town.push(slab(at, vec3(3.0, 3.0, 3.0 + (i % 3) as f32)));
    }
    town
}

/// The ground under a grid of points, and the ways between some of them.
fn answers(nav: &NavMesh) -> Vec<Vec<Vec3>> {
    let mut all = Vec::new();
    for x in -13..=13 {
        for z in -13..=13 {
            let at = vec3(x as f32 * 1.5, 0.0, z as f32 * 1.5);
            all.push(nav.sample_position(at, 3.0).into_iter().collect());
            if x % 4 == 0 && z % 4 == 0 {
                all.push(nav.find_path(at, vec3(-19.0, 0.0, 19.0)).unwrap_or_default());
            }
        }
    }
    all
}

fn assert_same(a: &NavMesh, b: &NavMesh, what: &str) {
    for (a, b) in answers(a).iter().zip(answers(b)) {
        // Ways may bend at another of two corners that are as good.
        let long = |p: &[Vec3]| p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        let same = a.len() == 1 && b.len() == 1 && a[0].distance(b[0]) < 1e-3;
        assert!(
            same || (a.is_empty() == b.is_empty() && (long(a) - long(&b)).abs() < 0.05),
            "{what}: {a:?} or {b:?}"
        );
    }
}

#[test]
fn a_part_baked_again_is_as_the_whole_level_baked_again() {
    for carving in [false, true] {
        let settings = NavBakeSettings::default().with_carving(carving);
        let old = town();
        // A house falls, another is built on the road, a pit is dug, and mud
        // is poured, each where it is.
        let mut fell = old.clone();
        fell.remove(13);
        let mut built = old.clone();
        built.push(slab(vec3(4.0, 1.5, 4.0), vec3(5.0, 3.0, 1.0)));
        let mut dug = old.clone();
        dug[0] = slab(vec3(-10.0, -0.5, 0.0), vec3(20.0, 1.0, 40.0));
        dug.push(slab(vec3(12.0, -0.5, 0.0), vec3(16.0, 1.0, 40.0)));
        dug.push(slab(vec3(2.0, -3.0, 0.0), vec3(6.0, 1.0, 40.0)));
        let mut mud = old.clone();
        let puddle = NavZone::cuboid(vec3(4.0, 0.0, -4.0), vec3(3.0, 1.0, 3.0), NavArea::new(1));
        mud.push(NavSource::zone(puddle.unwrap()));
        for (what, level, center, size) in [
            ("fell", &fell, vec3(0.0, 1.5, 0.0), vec3(3.0, 3.0, 5.0)),
            ("built", &built, vec3(4.0, 1.5, 4.0), vec3(5.0, 3.0, 1.0)),
            ("dug", &dug, vec3(2.0, -1.5, 0.0), vec3(6.0, 3.0, 40.0)),
            ("mud", &mud, vec3(4.0, 0.0, -4.0), vec3(3.0, 1.0, 3.0)),
        ] {
            let what = format!("{what}, carving {carving}");
            // As well on a mesh from a file.
            let baked = NavMesh::bake(&old, settings).unwrap();
            let mut nav = NavMesh::from_bytes(&baked.to_bytes()).unwrap();
            let mut whole = NavMesh::bake(level, settings).unwrap();
            let tiles = nav.rebake(level, center, size).unwrap();
            assert!(tiles > 0 && (size.z > 30.0 || tiles <= 9), "{what}: {tiles} tiles");
            assert_eq!(nav.inputs_hash(), whole.inputs_hash());
            for nav in [&mut nav, &mut whole] {
                nav.set_area_cost(NavArea::new(1), 30.0);
            }
            assert_same(&nav, &whole, &what);
            let saved = NavMesh::from_bytes(&nav.to_bytes()).unwrap();
            assert_eq!(saved.inputs_hash(), whole.inputs_hash());
        }
    }
}

#[test]
fn what_obstacles_close_and_links_join_stays_so() {
    let two = |gap: f32| {
        [
            slab(vec3(-10.0, -0.5, 0.0), vec3(18.0, 1.0, 20.0)),
            slab(vec3(10.0, -0.5, 0.0), vec3(18.0, 1.0, 20.0)),
            slab(vec3(0.0, -0.5, gap), vec3(12.0, 1.0, 2.0)),
        ]
    };
    for carving in [false, true] {
        let settings = NavBakeSettings::default().with_carving(carving);
        let mut wall = NavObstacle::cuboid(vec3(-7.0, 1.0, 2.0), vec3(1.0, 2.0, 4.0));
        wall.carve = carving;
        let set = |nav: &mut NavMesh, walls: &[NavObstacle]| {
            nav.set_links(&[NavLink::jump(vec3(-1.3, 0.0, 5.0), vec3(1.3, 0.0, 5.0)).both_ways()]);
            nav.set_obstacles(walls);
            while nav.carving_pending() {
                nav.update_carving(8).unwrap();
            }
        };
        // A bridge goes; then only the link leads across.
        let mut nav = NavMesh::bake(&two(-6.0), settings).unwrap();
        set(&mut nav, &[wall]);
        nav.rebake(&two(-6.0)[..2], Vec3::ZERO, vec3(14.0, 2.0, 18.0)).unwrap();
        let mut fresh = NavMesh::bake(&two(-6.0)[..2], settings).unwrap();
        set(&mut fresh, &[wall]);
        assert_same(&nav, &fresh, "with the wall");
        let (a, b) = (vec3(-14.0, 0.0, 0.0), vec3(12.0, 0.0, 0.0));
        let around = nav.find_path(a, b);
        set(&mut nav, &[]);
        let straight = nav.find_path(a, b).unwrap();
        assert!(
            straight.iter().any(|p| (p.z - 5.0).abs() < 0.6),
            "over the link: {straight:?}"
        );
        assert_ne!(around, Ok(straight), "the wall stood");
    }
}

#[test]
fn a_part_outside_is_refused_and_changes_nothing() {
    let old = town();
    let mut nav = NavMesh::bake(&old, NavBakeSettings::default()).unwrap();
    let before = nav.to_bytes();
    let mut longer = old.clone();
    longer.push(slab(vec3(30.0, -0.5, 0.0), vec3(20.0, 1.0, 10.0)));
    let error = nav
        .rebake(&longer, vec3(30.0, 0.0, 0.0), vec3(20.0, 1.0, 10.0))
        .unwrap_err();
    assert!(error.to_string().contains("bake the whole level"), "{error}");
    assert!(nav.rebake(&old, Vec3::NAN, Vec3::ONE).is_err());
    assert!(nav.rebake(&[], Vec3::ZERO, Vec3::ONE).is_err());
    assert!(nav.to_bytes() == before);
    // Nothing there: nothing to do, and no error.
    assert_eq!(nav.rebake(&old, vec3(500.0, 0.0, 0.0), Vec3::ONE).unwrap(), 0);
}

#[test]
fn agents_walk_on_and_take_the_new_way() {
    let wall = |z: f32, long: f32| slab(vec3(0.0, 1.5, z), vec3(1.0, 3.0, long));
    let floor = slab(vec3(0.0, -0.5, 0.0), vec3(40.0, 1.0, 40.0));
    for avoidance in [false, true] {
        let whole = [floor.clone(), wall(0.0, 30.0)];
        let broken = [floor.clone(), wall(-9.0, 12.0), wall(9.0, 12.0)];
        let mut nav = NavMesh::bake(&whole, NavBakeSettings::default()).unwrap();
        let mut world = Game::new("a wall falls", 1, 1)
            .fixed_hz(60)
            .sim_system(move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 60 {
                    let nav = ctx.world.resource_mut::<NavMesh>();
                    nav.rebake(&broken, Vec3::Y, vec3(1.0, 3.0, 6.0)).unwrap();
                }
            })
            .run_headless_with(460, move |ctx| {
                nav.set_links(&[]);
                ctx.world.insert_resource(nav);
                let destination = Some(vec3(10.0, 0.0, 0.0));
                let agent = NavAgent {
                    destination,
                    avoidance,
                    ..Default::default()
                };
                ctx.world.spawn((Transform::at(vec3(-8.0, 0.0, 0.0)), agent));
            });
        let mut agents = world.query::<(&Transform, &NavAgent)>();
        let (t, a) = agents.iter().next().unwrap();
        // Around the wall it would still be on its way: 34 m at 3 m/s.
        assert_eq!(
            a.status(),
            NavAgentStatus::Arrived,
            "avoidance {avoidance}, at {}",
            t.position
        );
    }
}
