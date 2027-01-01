#![cfg(feature = "navmesh")]
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::d3::Transform as Transform3D;
#[allow(unused_imports)]
#[cfg(feature = "navmesh")]
use ponko::d3::{NavAgent as NavAgent3D, NavAgentStatus, NavMesh as NavMesh3D, NavObstacle as NavObstacle3D};
#[allow(unused_imports)]
#[cfg(feature = "navmesh")]
use ponko::nav::{NavBakeSettings, NavCrowdStats, NavPathError, NavSource};
use ponko::prelude::*;
#[allow(unused_imports)]
#[cfg(feature = "3d")]
use ponko::render::MeshData;
use std::sync::{Arc, Mutex};

fn source(mesh: MeshData, position: Vec3) -> NavSource {
    NavSource::from_mesh(&mesh, Transform3D::at(position))
}
fn floor() -> NavSource {
    source(MeshData::plane(20.0), Vec3::ZERO)
}
fn bake(sources: &[NavSource]) -> NavMesh3D {
    NavMesh3D::bake(sources, NavBakeSettings::default()).unwrap()
}
fn carving_bake(sources: &[NavSource]) -> NavMesh3D {
    let settings = NavBakeSettings::default().with_carving(true);
    NavMesh3D::bake(sources, settings).unwrap()
}
#[test]
fn snaps_and_rejects_distant_points() {
    let nav = bake(&[floor()]);
    let p = nav.sample_position(vec3(1.0, 1.0, 2.0), 2.0).unwrap();
    assert!(p.distance(vec3(1.0, 0.0, 2.0)) < 0.2);
    assert!(nav.sample_position(Vec3::splat(100.0), 1.0).is_none());
}
#[test]
fn paths_around_a_solid_box() {
    let nav = bake(&[floor(), source(MeshData::cube(4.0), vec3(0.0, 2.0, 0.0))]);
    let path = nav.find_path(vec3(-7.0, 0.0, 0.0), vec3(7.0, 0.0, 0.0)).unwrap();
    assert!(path.iter().any(|p| p.z.abs() > 2.0), "{path:?}");
    assert!(path.len() >= 3);
}
/// The points of a grid around `center` that are ground at the height `y`.
fn ground(nav: &NavMesh3D, center: Vec3, half: f32, y: f32) -> usize {
    let steps = || (-4..=4).map(|i| i as f32 * half / 4.0);
    let points = steps().flat_map(|x| steps().map(move |z| vec3(center.x + x, y, center.z + z)));
    points
        .filter(|&p| nav.sample_position(p, 0.2).is_some_and(|at| at.distance(p) < 0.15))
        .count()
}
#[test]
fn the_floor_inside_a_solid_shape_is_not_ground() {
    let turned = |mesh: MeshData, y, size| {
        let mut at =
            Transform3D::at(vec3(0.0, y, 0.0)).rotated(Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.3));
        at.scale = size;
        NavSource::from_mesh(&mesh, at)
    };
    for (what, solid, half) in [
        ("a box", source(MeshData::cube(6.0), vec3(0.0, 3.0, 0.0)), 2.5),
        ("a sunk box", source(MeshData::cube(6.0), vec3(0.0, 1.3, 0.0)), 2.5),
        (
            "a turned box",
            turned(MeshData::cube(1.0), 2.0, vec3(8.0, 7.0, 9.0)),
            2.5,
        ),
        (
            "a mirrored box",
            turned(MeshData::cube(1.0), 2.0, vec3(-8.0, 7.0, 9.0)),
            2.5,
        ),
        ("a ball", source(MeshData::sphere(4.0, 24), vec3(0.0, 1.0, 0.0)), 2.3),
        ("a tower", turned(MeshData::cube(1.0), 0.0, vec3(8.0, 90.0, 8.0)), 1.5),
    ] {
        for bake in [bake, carving_bake] {
            let nav = bake(&[floor(), solid.clone()]);
            assert_eq!(ground(&nav, Vec3::ZERO, half, 0.0), 0, "{what}");
            assert_eq!(ground(&nav, vec3(8.5, 0.0, 8.5), 0.8, 0.0), 81, "around {what}");
        }
    }
    // Its top is ground as ever.
    let nav = bake(&[floor(), source(MeshData::cube(6.0), vec3(0.0, 3.0, 0.0))]);
    assert_eq!(ground(&nav, Vec3::ZERO, 2.5, 6.0), 81);
}
#[test]
fn halls_and_rooms_stay_open() {
    let cube = source(MeshData::cube(6.0), vec3(0.0, 3.0, 0.0));
    // Without the two walls across x: a way leads through.
    let mut hall = cube.clone();
    hall.triangles.retain(|[a, b, c]| (b - a).cross(c - a).x.abs() < 1e-3);
    // Walls that face its inside.
    let mut room = cube.clone();
    room.triangles.iter_mut().for_each(|t| t.swap(1, 2));
    // A door of a metre and a half in a wall.
    let mut door = cube.clone();
    door.triangles.retain(|t| t.iter().any(|p| p.x < 0.0));
    for (low, high, left, right) in [(0.0, 2.2, -3.0, -0.75), (0.0, 2.2, 0.75, 3.0), (2.2, 6.0, -3.0, 3.0)] {
        let [a, b, c, d] = [(low, right), (high, right), (high, left), (low, left)].map(|(y, z)| vec3(3.0, y, z));
        door.triangles.extend([[d, c, b], [d, b, a]]);
    }
    for (what, open) in [("hall", hall), ("room", room), ("door", door)] {
        let nav = bake(&[floor(), open]);
        assert_eq!(ground(&nav, Vec3::ZERO, 2.0, 0.0), 81, "{what}");
        let ways = nav.find_path(Vec3::ZERO, vec3(8.0, 0.0, 0.0));
        assert_eq!(ways.is_ok_and(|way| way.len() == 2), what != "room", "{what}");
    }
}
#[test]
fn a_path_tells_no_way_there_from_a_search_that_gave_up() {
    // Nothing leads to the second floor. On a small level the search knows;
    // on one of 10,000 polygons it stops at 8192.
    for (size, wanted) in [(20.0, NavPathError::NoRoute), (240.0, NavPathError::SearchLimit)] {
        let island = vec3(size, 0.0, 0.0);
        let sources = [
            source(MeshData::plane(size), Vec3::ZERO),
            source(MeshData::plane(size * 0.5), island),
        ];
        let settings = NavBakeSettings::default().with_tile_size(8).with_cell_size(0.3);
        let nav = NavMesh3D::bake(&sources, settings).unwrap();
        assert_eq!(nav.find_path(Vec3::ZERO, island), Err(wanted), "{size} m");
    }
}
#[test]
fn steep_slopes_are_not_walkable() {
    let mesh = MeshData::plane(12.0);
    let slope = NavSource::from_mesh(
        &mesh,
        Transform3D::default().rotated(Quat::from_rotation_x(60_f32.to_radians())),
    );
    let nav = bake(&[slope]);
    assert!(nav.sample_position(Vec3::ZERO, 1.0).is_none());
}
#[test]
fn low_steps_connect_but_tall_steps_do_not() {
    for (height, connected) in [(0.2, true), (1.0, false)] {
        let a = source(MeshData::plane(8.0), vec3(-4.0, 0.0, 0.0));
        let b = source(MeshData::plane(8.0), vec3(4.0, height, 0.0));
        let nav = bake(&[a, b]);
        assert_eq!(
            nav.find_path(vec3(-3.0, 0.0, 0.0), vec3(3.0, height, 0.0)).is_ok(),
            connected
        );
    }
}
#[test]
fn obstacles_block_and_removal_restores_paths() {
    let mut nav = bake(&[floor()]);
    let a = vec3(-7.0, 0.0, 0.0);
    let b = vec3(7.0, 0.0, 0.0);
    assert!(nav.find_path(a, b).is_ok());
    nav.set_obstacles(&[NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), vec3(1.0, 4.0, 40.0))]);
    assert!(nav.find_path(a, b).is_err());
    nav.set_obstacles(&[]);
    assert!(nav.find_path(a, b).is_ok());
}
// Built the pre-struct-update way on purpose: setting fields on a default
// keeps compiling and working.
#[test]
#[allow(clippy::field_reassign_with_default)]
fn agent_reaches_destination_headless() {
    let mut world = Game::new("navigation", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .run_headless_with(360, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            let mut agent = NavAgent3D::default();
            agent.destination = Some(vec3(5.0, 0.0, 0.0));
            ctx.world.spawn((Transform3D::at(vec3(-5.0, 0.0, 0.0)), agent));
        });
    let p = world.query::<&Transform3D>().iter().next().unwrap().position;
    assert!(p.distance(vec3(5.0, 0.1, 0.0)) < 0.25, "{p:?}");
}
#[test]
fn an_agent_takes_one_step_a_tick_whoever_runs_it() {
    let walk = |game: Game| {
        let mut world = game.fixed_hz(60).run_headless_with(60, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            let agent = NavAgent3D {
                destination: Some(vec3(5.0, 0.0, 0.0)),
                avoidance: false,
                ..Default::default()
            };
            ctx.world.spawn((Transform3D::at(vec3(-5.0, 0.0, 0.0)), agent));
        });
        world.query::<&Transform3D>().iter().next().unwrap().position.x
    };
    let game = || Game::new("navigation", 1, 1);
    let by_itself = walk(game());
    assert!((-4.5..0.0).contains(&by_itself), "{by_itself}");
    // Added where the game wants it, or called from a system of its own.
    assert_eq!(walk(game().add(Phase::Input, systems::step_navmesh3d)), by_itself);
    assert_eq!(
        walk(game().sim_system(|ctx: &mut Ctx| systems::step_navmesh3d(ctx))),
        by_itself
    );
    assert_eq!(walk(game().remove(Systems::STEP_NAVMESH3D)), -5.0);
}
#[test]
fn struct_update_agent_keeps_named_settings_and_defaults_the_rest() {
    let agent = NavAgent3D {
        speed: 2.0,
        radius: 0.25,
        destination: Some(vec3(5.0, 0.0, 0.0)),
        avoidance: false,
        ..Default::default()
    };
    let default = NavAgent3D::default();
    assert_eq!(agent.speed, 2.0);
    assert_eq!(agent.radius, 0.25);
    assert_eq!(agent.destination, Some(vec3(5.0, 0.0, 0.0)));
    assert_eq!(agent.acceleration, default.acceleration);
    assert!(!agent.avoidance && default.avoidance);
    assert_eq!(agent.avoidance_weight, default.avoidance_weight);
    assert_eq!(agent.neighbour_distance, default.neighbour_distance);

    // The settings it was built with are the ones the step uses: one second
    // at 2 units per second (after 0.2 s of acceleration) covers about 1.8.
    let start = vec3(-5.0, 0.0, 0.0);
    let mut world = Game::new("navigation", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .run_headless_with(60, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            ctx.world.spawn((Transform3D::at(start), agent));
        });
    let p = world.query::<&Transform3D>().iter().next().unwrap().position;
    let travelled = (p - start).with_y(0.0).length();
    assert!((1.6..=2.0).contains(&travelled), "{travelled}");
}
#[test]
fn agent_built_from_a_walking_agent_plans_its_own_path() {
    struct Walker {
        entity: Entity,
        tick: u32,
    }
    fn copy_at_tick_30(ctx: &mut Ctx) {
        let w = ctx.world.resource_mut::<Walker>();
        w.tick += 1;
        if w.tick != 30 {
            return;
        }
        let walker = w.entity;
        let walking = ctx.world.get::<NavAgent3D>(walker).unwrap().clone();
        // The copy carries the walker's progress; the step must replan it.
        let copy = NavAgent3D {
            destination: Some(vec3(5.0, 0.0, 4.0)),
            ..walking
        };
        ctx.world.spawn((Transform3D::at(vec3(-5.0, 0.0, 4.0)), copy));
    }
    let mut world = Game::new("navigation", 1, 1)
        .fixed_hz(60)
        .sim_system(copy_at_tick_30)
        .sim_system(systems::step_navmesh3d)
        .run_headless_with(480, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            let agent = NavAgent3D {
                destination: Some(vec3(5.0, 0.0, -4.0)),
                avoidance: false,
                ..Default::default()
            };
            let walker = ctx.world.spawn((Transform3D::at(vec3(-5.0, 0.0, -4.0)), agent));
            ctx.world.insert_resource(Walker {
                entity: walker,
                tick: 0,
            });
        });
    let mut arrived = 0;
    world.query::<(&Transform3D, &NavAgent3D)>().for_each(|(t, a)| {
        let target = a.destination.unwrap();
        assert!(
            t.position.with_y(0.0).distance(target) < 0.25,
            "{:?} -> {target:?}",
            t.position
        );
        arrived += 1;
    });
    assert_eq!(arrived, 2);
}
#[test]
fn baking_and_paths_are_repeatable() {
    let sources = [floor(), source(MeshData::cube(4.0), vec3(0.0, 2.0, 0.0))];
    let a = bake(&sources);
    let b = bake(&sources);
    let start = vec3(-7.0, 0.0, 0.0);
    let end = vec3(7.0, 0.0, 0.0);
    assert_eq!(a.find_path(start, end), b.find_path(start, end));
}

#[test]
fn invalid_inputs_return_errors_or_no_position() {
    let settings = NavBakeSettings::default().with_cell_size(0.0);
    assert!(NavMesh3D::bake(&[floor()], settings).is_err());
    assert!(
        NavMesh3D::bake(
            &[NavSource {
                triangles: vec![[Vec3::NAN; 3]],
                ..Default::default()
            }],
            NavBakeSettings::default()
        )
        .is_err()
    );
    let nav = bake(&[floor()]);
    assert!(nav.sample_position(Vec3::ZERO, -1.0).is_none());
    assert!(nav.find_path(Vec3::NAN, Vec3::ZERO).is_err());
}

#[test]
fn clearance_excludes_low_ceilings() {
    let mut ceiling = floor();
    for t in &mut ceiling.triangles {
        for p in t.iter_mut() {
            p.y = 1.0;
        }
        t.swap(1, 2);
    }
    let nav = bake(&[floor(), ceiling]);
    assert!(nav.sample_position(Vec3::ZERO, 0.3).is_none());
}

#[test]
fn agent_follows_detour_without_entering_solid_box() {
    fn check(ctx: &mut Ctx) {
        ctx.world.query::<&Transform3D>().for_each(|t| {
            assert!(t.position.x.abs() > 2.0 || t.position.z.abs() > 2.0, "{:?}", t.position);
        });
    }
    let mut world = Game::new("navigation", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .sim_system(check)
        .run_headless_with(600, |ctx| {
            ctx.world
                .insert_resource(bake(&[floor(), source(MeshData::cube(4.0), vec3(0.0, 2.0, 0.0))]));
            let agent = NavAgent3D {
                destination: Some(vec3(7.0, 0.0, 0.0)),
                avoidance: false,
                ..Default::default()
            };
            ctx.world.spawn((Transform3D::at(vec3(-7.0, 0.0, 0.0)), agent));
        });
    let position = world.query::<&Transform3D>().iter().next().unwrap().position;
    assert!(position.distance(vec3(7.0, 0.0, 0.0)) < 0.25, "{position:?}");
}

#[test]
fn mesh_replacement_invalidates_an_existing_agent_path() {
    struct Tick(u32);
    fn replace(ctx: &mut Ctx) {
        ctx.world.resource_mut::<Tick>().0 += 1;
        if ctx.world.resource::<Tick>().0 == 40 {
            let empty = NavSource::from_mesh(
                &MeshData::plane(12.0),
                Transform3D::default().rotated(Quat::from_rotation_x(60_f32.to_radians())),
            );
            ctx.world.insert_resource(bake(&[empty]));
        }
    }
    let mut world = Game::new("navigation", 1, 1)
        .fixed_hz(60)
        .sim_system(replace)
        .sim_system(systems::step_navmesh3d)
        .run_headless_with(300, |ctx| {
            ctx.world.insert_resource(Tick(0));
            ctx.world.insert_resource(bake(&[floor()]));
            let agent = NavAgent3D {
                destination: Some(vec3(7.0, 0.0, 0.0)),
                avoidance: false,
                ..Default::default()
            };
            ctx.world.spawn((Transform3D::at(vec3(-7.0, 0.0, 0.0)), agent));
        });
    let x = world.query::<&Transform3D>().iter().next().unwrap().position.x;
    assert!(x < -4.0, "{x}");
}

#[test]
fn obstacle_components_stop_agents_then_removal_replans_deterministically() {
    #[derive(Clone, Copy)]
    struct State {
        tick: u32,
        obstacle: Entity,
    }
    fn update(ctx: &mut Ctx) {
        let state = ctx.world.resource_mut::<State>();
        state.tick += 1;
        let state = *state;
        if state.tick == 30 {
            ctx.world.get_mut::<NavObstacle3D>(state.obstacle).unwrap().center.x = 0.0;
        }
        if state.tick == 100 {
            ctx.world
                .query::<&Transform3D>()
                .for_each(|t| assert!(t.position.x < 0.0));
            ctx.world.despawn(state.obstacle);
        }
    }
    let run = || {
        let mut world = Game::new("navigation", 1, 1)
            .fixed_hz(60)
            .sim_system(update)
            .sim_system(systems::step_navmesh3d)
            .run_headless_with(500, |ctx| {
                ctx.world.insert_resource(bake(&[floor()]));
                let obstacle = ctx
                    .world
                    .spawn((NavObstacle3D::cuboid(vec3(30.0, 1.0, 0.0), vec3(1.0, 4.0, 40.0)),));
                ctx.world.insert_resource(State { tick: 0, obstacle });
                let agent = NavAgent3D {
                    destination: Some(vec3(7.0, 0.0, 0.0)),
                    avoidance: false,
                    ..Default::default()
                };
                ctx.world.spawn((Transform3D::at(vec3(-7.0, 0.0, 0.0)), agent));
            });
        world.query::<&Transform3D>().iter().next().unwrap().position
    };
    let a = run();
    let b = run();
    assert_eq!(a, b);
    assert!(a.distance(vec3(7.0, 0.0, 0.0)) < 0.25, "{a:?}");
}

#[test]
fn agents_follow_steps_and_keep_their_floor_in_stacked_geometry() {
    for (upper, avoidance) in [(false, false), (true, false), (false, true), (true, true)] {
        let level = if upper { 4.0 } else { 0.0 };
        let mut world = Game::new("navigation", 1, 1)
            .fixed_hz(60)
            .sim_system(systems::step_navmesh3d)
            .run_headless_with(360, |ctx| {
                let sources = [
                    source(MeshData::plane(8.0), vec3(-4.0, level, 0.0)),
                    source(MeshData::plane(8.0), vec3(4.0, level + 0.2, 0.0)),
                    source(MeshData::plane(20.0), vec3(0.0, if upper { 0.0 } else { 4.0 }, 0.0)),
                ];
                ctx.world.insert_resource(bake(&sources));
                let agent = NavAgent3D {
                    destination: Some(vec3(3.0, level + 0.2, 0.0)),
                    avoidance,
                    ..Default::default()
                };
                ctx.world.spawn((Transform3D::at(vec3(-3.0, level, 0.0)), agent));
            });
        let position = world.query::<&Transform3D>().iter().next().unwrap().position;
        assert!(position.distance(vec3(3.0, level + 0.2, 0.0)) < 0.25, "{position:?}");
    }
}

/// Where an agent from `from` is and what it says after `ticks`, sent to
/// `to(tick)` in every tick.
fn chase(
    nav: NavMesh3D,
    from: Vec3,
    agent: NavAgent3D,
    ticks: u64,
    to: impl Fn(u64) -> Vec3 + Send + Sync + 'static,
) -> (Vec3, NavAgentStatus) {
    let mut world = Game::new("chase", 1, 1)
        .fixed_hz(60)
        .sim_system(move |ctx: &mut Ctx| {
            let to = to(ctx.time.sim_tick());
            ctx.world
                .query::<&mut NavAgent3D>()
                .for_each(|a| a.destination = Some(to));
        })
        .run_headless_with(ticks, move |ctx| {
            ctx.world.insert_resource(nav);
            ctx.world.spawn((Transform3D::at(from), agent));
        });
    let mut agents = world.query::<(&Transform3D, &NavAgent3D)>();
    let (t, a) = agents.iter().next().unwrap();
    (t.position, a.status())
}

#[test]
fn an_agent_goes_on_to_the_ground_below_a_target_that_jumps() {
    for avoidance in [false, true] {
        let agent = || NavAgent3D {
            avoidance,
            ..Default::default()
        };
        let from = vec3(-8.0, 0.0, 0.0);
        let hop = |tick: u64| vec3(8.0, 1.27 * (tick as f32 * 0.2).sin().abs(), 0.0);
        let (at, status) = chase(bake(&[floor()]), from, agent(), 120, hop);
        assert!(at.x > -3.5, "avoidance {avoidance}: held up by the jumps, at {at}");
        assert_eq!(status, NavAgentStatus::Moving);
        // High above the ground, and an agent that starts above it.
        let (at, status) = chase(bake(&[floor()]), from + Vec3::Y * 1.5, agent(), 600, |_| {
            vec3(5.0, 30.0, 1.0)
        });
        assert!(at.distance(vec3(5.0, 0.0, 1.0)) < 0.3, "avoidance {avoidance}: {at}");
        assert_eq!(status, NavAgentStatus::Arrived);
        // On an upper floor, it is the floor of the target that counts.
        let floors = [floor(), source(MeshData::plane(12.0), vec3(0.0, 4.0, 0.0))];
        let (at, _) = chase(bake(&floors), vec3(-4.0, 4.0, 0.0), agent(), 400, |_| {
            vec3(4.0, 5.5, 0.0)
        });
        assert!(at.distance(vec3(4.0, 4.0, 0.0)) < 0.4, "avoidance {avoidance}: {at}");
    }
}

#[test]
fn an_agent_goes_as_near_as_it_can_to_a_target_nothing_leads_to() {
    // A table of 3 m that is in the bake, with a surface of its own on top.
    let level = || bake(&[floor(), source(MeshData::cube(3.0), vec3(4.0, 0.0, 2.0))]);
    let from = vec3(-8.0, 0.0, 2.0);
    for avoidance in [false, true] {
        let agent = NavAgent3D {
            avoidance,
            ..Default::default()
        };
        let table = |_| vec3(3.6, 1.5, 2.0);
        let (at, status) = chase(level(), from, agent.clone(), 480, table);
        assert_eq!(status, NavAgentStatus::AsNearAsPossible, "avoidance {avoidance}: {at}");
        assert!(at.distance(vec3(2.1, 0.0, 2.0)) < 0.4, "avoidance {avoidance}: {at}");
        // Beside the floor, 6 m out.
        let (at, status) = chase(level(), from, agent.clone(), 600, |_| vec3(16.0, 0.0, -5.0));
        assert_eq!(status, NavAgentStatus::AsNearAsPossible, "avoidance {avoidance}: {at}");
        assert!(at.distance(vec3(9.6, 0.0, -5.0)) < 0.4, "avoidance {avoidance}: {at}");
        let stays = NavAgent3D {
            stay_if_unreachable: true,
            ..agent
        };
        let (at, status) = chase(level(), from, stays, 120, table);
        assert_eq!(status, NavAgentStatus::NoRoute);
        assert!(at.distance(from) < 0.2, "avoidance {avoidance}: {at}");
    }
}

fn crowd_agent(goal: Option<Vec3>) -> NavAgent3D {
    NavAgent3D {
        avoidance: true,
        destination: goal,
        ..Default::default()
    }
}
fn check_crowd(ctx: &mut Ctx) {
    let agents: Vec<_> = ctx
        .world
        .query::<(&Transform3D, &NavAgent3D)>()
        .iter()
        .map(|(t, a)| (t.position, a.radius))
        .collect();
    for (i, (p, r)) in agents.iter().enumerate() {
        assert!(
            ctx.world.resource::<NavMesh3D>().sample_position(*p, 0.02).is_some(),
            "off mesh {p:?}"
        );
        for (q, s) in &agents[i + 1..] {
            assert!((p - q).with_y(0.0).length() >= r + s - 0.025, "overlap {p:?} {q:?}");
        }
    }
}
#[test]
fn crowd_head_on_corridor_passes_and_arrives_repeatably() {
    let run = || {
        let mut world = Game::new("crowd", 1, 1)
            .fixed_hz(60)
            .sim_system(systems::step_navmesh3d)
            .sim_system(check_crowd)
            .run_headless_with(600, |ctx| {
                let floor = NavSource::from_mesh(
                    &MeshData::plane(20.0),
                    Transform3D {
                        scale: vec3(1.0, 1.0, 0.15),
                        ..Default::default()
                    },
                );
                ctx.world.insert_resource(bake(&[floor]));
                for sign in [-1.0, 1.0] {
                    ctx.world.spawn((
                        Transform3D::at(vec3(sign * 7.0, 0.0, 0.0)),
                        crowd_agent(Some(vec3(-sign * 7.0, 0.0, 0.0))),
                    ));
                }
            });
        world
            .query::<(&Transform3D, &NavAgent3D)>()
            .iter()
            .map(|(t, a)| {
                assert!(t.position.distance(a.destination.unwrap()) < 0.25, "{:?}", t.position);
                t.position
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}
#[test]
fn crowd_walks_around_a_stopped_agent() {
    let mut world = Game::new("crowd", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .sim_system(check_crowd)
        .run_headless_with(600, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            ctx.world.spawn((Transform3D::default(), crowd_agent(None)));
            ctx.world.spawn((
                Transform3D::at(vec3(-7.0, 0.0, 0.0)),
                crowd_agent(Some(vec3(7.0, 0.0, 0.0))),
            ));
        });
    world.query::<(&Transform3D, &NavAgent3D)>().for_each(|(t, a)| {
        let target = a.destination.unwrap_or(Vec3::ZERO);
        assert!(t.position.distance(target) < 0.25, "{:?}", t.position);
    });
}
#[test]
fn fifty_agents_reach_a_shared_goal_region_without_overlaps() {
    let mut world = Game::new("crowd", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .sim_system(check_crowd)
        .run_headless_with(1800, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            for i in 0..50 {
                let angle = i as f32 * std::f32::consts::TAU / 50.0;
                ctx.world.spawn((
                    Transform3D::at(vec3(angle.cos() * 8.0, 0.0, angle.sin() * 8.0)),
                    crowd_agent(Some(Vec3::ZERO)),
                ));
            }
        });
    // Fifty radius-.3 discs need a region, rather than a single occupied point.
    world
        .query::<&Transform3D>()
        .for_each(|t| assert!(t.position.with_y(0.0).length() < 4.5, "{:?}", t.position));
}

/// `n` agents in rows of 25, 0.72 apart, each walking one unit, for 60
/// ticks at 60 Hz.
fn walking_grid(n: usize) -> World {
    Game::new("crowd", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .run_headless_with(60, move |ctx| {
            ctx.world
                .insert_resource(bake(&[source(MeshData::plane(20.0), Vec3::ZERO)]));
            for i in 0..n {
                let position = vec3((i % 25) as f32 * 0.72 - 8.64, 0.0, (i / 25) as f32 * 0.72 - 6.84);
                let mut a = crowd_agent(Some(position + Vec3::Z));
                a.radius = 0.2;
                a.avoidance_weight = 0.0;
                ctx.world.spawn((Transform3D::at(position), a));
            }
        })
}

#[test]
fn five_hundred_agents_each_step_every_tick_with_work_that_grows_linearly() {
    let mut world = walking_grid(500);
    assert_eq!(world.query::<&NavAgent3D>().iter().count(), 500);
    world.query::<(&Transform3D, &NavAgent3D)>().for_each(|(t, a)| {
        assert!(
            t.position.with_y(0.0).distance(a.destination.unwrap()) < 0.999,
            "agent did not move: {:?}",
            t.position
        );
    });
    // Counted work, not time: one crowd step per 60 Hz tick, each moving
    // every agent, holds on a machine of any speed and any load.
    let many = world.resource::<NavMesh3D>().crowd_stats();
    assert_eq!((many.steps, many.agent_steps), (60, 60 * 500), "{many:?}");
    // A crowd step that grew with the square of the agents (or worse) would
    // do ten times the work per agent for ten times the agents at the same
    // spacing; a linear one does about the same (rows inside the grid have
    // more neighbours than the edge rows, so a little more).
    let few = walking_grid(50).resource::<NavMesh3D>().crowd_stats();
    assert_eq!((few.steps, few.agent_steps), (60, 60 * 50), "{few:?}");
    let per_agent = |s: NavCrowdStats| s.work as f64 / s.agent_steps as f64;
    let growth = per_agent(many) / per_agent(few);
    eprintln!(
        "work per agent step: {:.0} for 50, {:.0} for 500 ({growth:.2}x)",
        per_agent(few),
        per_agent(many)
    );
    assert!(
        growth < 2.0,
        "work per agent step grew {growth:.2}x: {few:?} -> {many:?}"
    );
}

#[test]
fn crowd_slots_survive_changes_without_reusing_another_agents_state() {
    struct State {
        tick: u32,
        moving: Entity,
        stopped: Entity,
    }
    fn edit(ctx: &mut Ctx) {
        let s = ctx.world.resource_mut::<State>();
        s.tick += 1;
        let (tick, moving, stopped) = (s.tick, s.moving, s.stopped);
        if tick == 60 {
            ctx.world.get_mut::<Transform3D>(moving).unwrap().position = vec3(-6.0, 0.0, 2.0);
            ctx.world.get_mut::<NavAgent3D>(moving).unwrap().destination = Some(vec3(6.0, 0.0, 2.0));
            ctx.world.despawn(stopped);
            // Cloning a live component must not clone ownership of its crowd slot.
            let mut clone = ctx.world.get::<NavAgent3D>(moving).unwrap().clone();
            clone.destination = Some(vec3(6.0, 0.0, -2.0));
            ctx.world.spawn((Transform3D::at(vec3(-6.0, 0.0, -2.0)), clone));
        }
        if tick == 120 {
            ctx.world.get_mut::<NavAgent3D>(moving).unwrap().avoidance = false;
        }
        if tick == 150 {
            ctx.world.get_mut::<NavAgent3D>(moving).unwrap().avoidance = true;
        }
        if tick == 180 {
            // More agents than the initial capacity forces a slot/corridor rebuild.
            for i in 0..20 {
                ctx.world.spawn((
                    Transform3D::at(vec3(-8.0 + (i % 10) as f32, 0.0, 5.0 + (i / 10) as f32)),
                    crowd_agent(None),
                ));
            }
        }
    }
    let mut world = Game::new("crowd", 1, 1)
        .fixed_hz(60)
        .sim_system(edit)
        .sim_system(systems::step_navmesh3d)
        .sim_system(check_crowd)
        .run_headless_with(600, |ctx| {
            ctx.world.insert_resource(bake(&[floor()]));
            let moving = ctx.world.spawn((
                Transform3D::at(vec3(-7.0, 0.0, 0.0)),
                crowd_agent(Some(vec3(7.0, 0.0, 0.0))),
            ));
            let stopped = ctx.world.spawn((Transform3D::default(), crowd_agent(None)));
            ctx.world.insert_resource(State {
                tick: 0,
                moving,
                stopped,
            });
        });
    world.query::<(&Transform3D, &NavAgent3D)>().for_each(|(t, a)| {
        if let Some(target) = a.destination {
            assert!(t.position.distance(target) < 0.25, "{:?}", t.position);
        }
    });
}

fn drain_carving(nav: &mut NavMesh3D, budget: usize) -> usize {
    let mut steps = 0;
    for _ in 0..200 {
        if !nav.carving_pending() {
            return steps;
        }
        let n = nav.update_carving(budget).unwrap();
        assert!(n <= budget);
        steps += n;
    }
    panic!("carving did not drain");
}
#[test]
fn carving_cuts_edges_and_removal_restores_straight_path() {
    let mut nav = carving_bake(&[floor()]);
    let from = vec3(-7.0, 0.0, 0.0);
    let to = vec3(7.0, 0.0, 0.0);
    let mut o = NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), vec3(1.0, 2.0, 4.0));
    o.carve = true;
    nav.set_obstacles(&[o]);
    assert!(nav.carving_pending());
    assert_eq!(nav.update_carving(0).unwrap(), 0);
    let rebuilt = drain_carving(&mut nav, 1);
    assert!(rebuilt > 0 && rebuilt <= 8, "{rebuilt}");
    let path = nav.find_path(from, to).unwrap();
    assert!(path.iter().any(|p| p.z.abs() > 2.0), "{path:?}");
    assert!(nav.sample_position(Vec3::ZERO, 0.2).is_none());
    o.center.x += 0.01;
    nav.set_obstacles(&[o]);
    assert!(!nav.carving_pending());
    assert_eq!(nav.update_carving(1).unwrap(), 0);
    o.center.x += 1.0;
    nav.set_obstacles(&[o]);
    assert!(drain_carving(&mut nav, 1) <= 16);
    nav.set_obstacles(&[]);
    drain_carving(&mut nav, 1);
    let path = nav.find_path(from, to).unwrap();
    assert!(path.iter().all(|p| p.z.abs() < 0.3), "{path:?}");
}
#[test]
fn carving_updates_received_while_pending_are_not_lost() {
    let mut nav = carving_bake(&[floor()]);
    let mut o = NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), Vec3::splat(2.0));
    o.carve = true;
    nav.set_obstacles(&[o]);
    nav.update_carving(1).unwrap();
    nav.set_obstacles(&[]);
    drain_carving(&mut nav, 1);
    assert!(nav.sample_position(Vec3::ZERO, 0.3).is_some());
}

#[test]
fn crowd_reroutes_when_a_hole_is_carved_across_its_path() {
    struct Tick(u32);
    fn drop_box(ctx: &mut Ctx) {
        let t = ctx.world.resource_mut::<Tick>();
        t.0 += 1;
        if t.0 == 30 {
            let mut o = NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), vec3(1.0, 2.0, 4.0));
            o.carve = true;
            ctx.world.spawn((o,));
        }
    }
    fn run() -> Vec3 {
        let mut w = Game::new("carving", 1, 1)
            .fixed_hz(60)
            .sim_system(drop_box)
            .sim_system(systems::step_navmesh3d)
            .sim_system(check_crowd)
            .run_headless_with(600, |ctx| {
                ctx.world.insert_resource(Tick(0));
                ctx.world.insert_resource(carving_bake(&[floor()]));
                ctx.world.spawn((
                    Transform3D::at(vec3(-7.0, 0.0, 0.0)),
                    crowd_agent(Some(vec3(7.0, 0.0, 0.0))),
                ));
            });
        w.query::<&Transform3D>().iter().next().unwrap().position
    }
    let a = run();
    assert!(a.distance(vec3(7.0, 0.1, 0.0)) < 0.3, "{a:?}");
    assert_eq!(a, run());
}

/// A smooth hill, 2 m tall at the origin: slopes up to about 20 degrees and
/// enough curvature that flat polygons alone miss the ground by most of a metre.
fn hill_height(x: f32, z: f32) -> f32 {
    2.0 * (-(x * x + z * z) / (2.0 * 3.5 * 3.5)).exp()
}
fn hill() -> NavSource {
    let (step, half) = (0.5, 12.0);
    let n = (2.0 * half / step) as i32;
    let at = |i: i32, j: i32| {
        let (x, z) = (i as f32 * step - half, j as f32 * step - half);
        vec3(x, hill_height(x, z), z)
    };
    let mut triangles = Vec::new();
    for i in 0..n {
        for j in 0..n {
            let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j), at(i + 1, j + 1));
            triangles.push([a, b, c]);
            triangles.push([c, b, d]);
        }
    }
    NavSource {
        triangles,
        ..Default::default()
    }
}
/// The largest gap between the mesh's surface and the hill at points around
/// `center`, between `inner` and `outer` metres from it.
fn surface_error(nav: &NavMesh3D, center: Vec3, inner: f32, outer: f32) -> f32 {
    let mut worst = 0.0f32;
    for i in 0..48 {
        let a = i as f32 * std::f32::consts::TAU / 48.0;
        for r in [inner, (inner + outer) / 2.0, outer] {
            let (x, z) = (center.x + r * a.cos(), center.z + r * a.sin());
            let p = nav.sample_position(vec3(x, hill_height(x, z), z), 0.6).unwrap();
            worst = worst.max((p.y - hill_height(p.x, p.z)).abs());
        }
    }
    worst
}
fn is_carved(nav: &NavMesh3D, p: Vec3) -> bool {
    nav.sample_position(p, 0.2).is_none()
}
fn is_open(nav: &NavMesh3D, p: Vec3) -> bool {
    nav.sample_position(p + Vec3::Y * 0.1, 0.3)
        .is_some_and(|q| (q - p).with_y(0.0).length() < 0.05)
}
fn carve(mut o: NavObstacle3D) -> NavObstacle3D {
    o.carve = true;
    o
}

#[test]
fn carving_a_turned_box_cuts_the_box_not_its_bounds() {
    let mut nav = carving_bake(&[floor()]);
    let mut o = NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), vec3(6.0, 2.0, 0.6));
    o.yaw = std::f32::consts::FRAC_PI_4;
    nav.set_obstacles(&[carve(o)]);
    drain_carving(&mut nav, 1);
    // Positive yaw turns +X toward -Z: the box runs from (+x, -z) to (-x, +z).
    for t in [-2.0, -1.0, 0.0, 1.0, 2.0] {
        assert!(is_carved(&nav, vec3(t, 0.0, -t)), "{t}");
    }
    // Corners of the box's world bounds stay walkable.
    for p in [vec3(1.8, 0.0, 1.8), vec3(-1.8, 0.0, -1.8)] {
        assert!(is_open(&nav, p), "{p}");
    }
    let path = nav.find_path(vec3(-7.0, 0.0, -7.0), vec3(7.0, 0.0, 7.0)).unwrap();
    assert!(path.iter().all(|p| p.x.abs() < 7.5 && p.z.abs() < 7.5), "{path:?}");
}
#[test]
fn carving_a_cylinder_cuts_a_round_hole() {
    let mut nav = carving_bake(&[floor()]);
    nav.set_obstacles(&[carve(NavObstacle3D::cylinder(vec3(0.0, 1.0, 0.0), 2.0, 1.5))]);
    drain_carving(&mut nav, 1);
    for p in [
        Vec3::ZERO,
        vec3(1.2, 0.0, 0.0),
        vec3(0.0, 0.0, -1.2),
        vec3(0.9, 0.0, 0.9),
    ] {
        assert!(is_carved(&nav, p), "{p}");
    }
    // Inside the cylinder's bounding box (grown by the agent), outside its circle.
    assert!(is_open(&nav, vec3(1.75, 0.0, 1.75)));
    assert!(is_open(&nav, vec3(-1.75, 0.0, -1.75)));
}
#[test]
fn carving_a_convex_polygon_cuts_the_polygon() {
    let mut nav = carving_bake(&[floor()]);
    let wedge = [vec2(-2.0, -1.5), vec2(2.0, -1.5), vec2(0.0, 2.5)];
    nav.set_obstacles(&[carve(NavObstacle3D::convex(vec3(0.0, 1.0, 0.0), &wedge, 2.0).unwrap())]);
    drain_carving(&mut nav, 1);
    for p in [Vec3::ZERO, vec3(0.0, 0.0, 2.0), vec3(-1.5, 0.0, -1.2)] {
        assert!(is_carved(&nav, p), "{p}");
    }
    // Inside the wedge's bounds, beside its slanted sides.
    assert!(is_open(&nav, vec3(1.8, 0.0, 1.8)));
    assert!(is_open(&nav, vec3(-1.8, 0.0, 1.8)));
    // Turning it half a circle points the tip the other way.
    let mut turned = NavObstacle3D::convex(vec3(0.0, 1.0, 0.0), &wedge, 2.0).unwrap();
    turned.yaw = std::f32::consts::PI;
    nav.set_obstacles(&[carve(turned)]);
    drain_carving(&mut nav, 1);
    assert!(is_carved(&nav, vec3(0.0, 0.0, -2.0)));
    assert!(is_open(&nav, vec3(0.0, 0.0, 2.6)));
}
#[test]
fn blocking_shapes_close_paths_and_invalid_turns_block_everything() {
    let mut nav = bake(&[floor()]);
    let (from, to) = (vec3(-7.0, 0.0, 0.0), vec3(7.0, 0.0, 0.0));
    let mut wall = NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), vec3(0.6, 2.0, 28.0));
    wall.yaw = 0.3;
    for o in [
        wall,
        NavObstacle3D::cylinder(vec3(0.0, 1.0, 0.0), 2.0, 12.0),
        NavObstacle3D::convex(
            vec3(0.0, 1.0, 0.0),
            &[vec2(-1.0, -12.0), vec2(1.0, -12.0), vec2(0.0, 12.0)],
            2.0,
        )
        .unwrap(),
    ] {
        nav.set_obstacles(&[o]);
        assert!(nav.find_path(from, to).is_err(), "{o:?}");
    }
    let mut small = NavObstacle3D::cylinder(vec3(0.0, 1.0, 6.0), 2.0, 0.5);
    nav.set_obstacles(&[small]);
    assert!(nav.find_path(from, to).is_ok());
    small.yaw = f32::NAN;
    nav.set_obstacles(&[small]);
    assert!(nav.find_path(from, to).is_err());
    assert!(nav.sample_position(vec3(0.0, 0.0, -6.0), 0.3).is_none());
    nav.set_obstacles(&[]);
    assert!(nav.find_path(from, to).is_ok());
}
#[test]
fn turning_a_carving_obstacle_rebuilds_only_past_half_a_cell() {
    let mut nav = carving_bake(&[floor()]);
    let mut o = carve(NavObstacle3D::cuboid(vec3(0.0, 1.0, 0.0), vec3(4.0, 2.0, 0.6)));
    nav.set_obstacles(&[o]);
    drain_carving(&mut nav, 1);
    // The far corner moves about 0.02 m: not worth a rebuild.
    o.yaw = 0.01;
    nav.set_obstacles(&[o]);
    assert!(!nav.carving_pending());
    o.yaw = 0.5;
    nav.set_obstacles(&[o]);
    assert!(nav.carving_pending());
    assert!(drain_carving(&mut nav, 1) > 0);
}
#[test]
fn carved_tiles_keep_detail_heights_on_a_hill() {
    let center = vec3(2.5, 0.0, 0.0);
    let mut nav = carving_bake(&[hill()]);
    let before = surface_error(&nav, center, 1.6, 3.0);
    let mut o = NavObstacle3D::cuboid(center + Vec3::Y * hill_height(center.x, center.z), vec3(1.6, 2.0, 0.8));
    o.yaw = 0.7;
    nav.set_obstacles(&[carve(o)]);
    assert!(drain_carving(&mut nav, 1) > 0);
    assert!(is_carved(&nav, center + Vec3::Y * hill_height(center.x, center.z)));
    let after = surface_error(&nav, center, 1.6, 3.0);
    // As close to the ground as an ordinary bake's detail mesh, give or take
    // the cell of 0.05 m that carving counts heights in.
    let plain = surface_error(&bake(&[hill()]), center, 1.6, 3.0);
    assert!(
        before <= plain + 0.05 && after <= plain + 0.05 && after < 0.12,
        "ordinary {plain}, before {before}, after {after}"
    );
}
#[test]
fn agents_stay_on_a_hill_next_to_carved_shapes_and_repeat_exactly() {
    struct Tick(u32);
    fn edit(ctx: &mut Ctx) {
        let t = ctx.world.resource_mut::<Tick>();
        t.0 += 1;
        let tick = t.0;
        let on_hill = |x: f32, z: f32| vec3(x, hill_height(x, z) + 0.5, z);
        if tick == 5 {
            // Each one stands across an agent's straight line.
            let mut post = NavObstacle3D::cuboid(on_hill(1.0, 0.0), vec3(2.0, 2.0, 0.6));
            post.yaw = 0.6;
            ctx.world.spawn((carve(post),));
            ctx.world
                .spawn((carve(NavObstacle3D::cylinder(on_hill(-2.5, 0.2), 2.0, 0.6)),));
            let wedge = [vec2(-0.6, -0.5), vec2(0.6, -0.5), vec2(0.0, 0.7)];
            ctx.world
                .spawn((carve(NavObstacle3D::convex(on_hill(0.3, -2.5), &wedge, 2.0).unwrap()),));
        }
        if tick == 60 {
            ctx.world.query::<&mut NavObstacle3D>().for_each(|o| {
                o.yaw += if o.shape == ponko::d3::NavObstacleShape::Box {
                    0.5
                } else {
                    0.0
                }
            });
        }
    }
    fn check(ctx: &mut Ctx) {
        let shapes: Vec<NavObstacle3D> = ctx.world.query::<&NavObstacle3D>().iter().copied().collect();
        ctx.world.query::<(&Transform3D, &NavAgent3D)>().for_each(|(t, _)| {
            let p = t.position;
            // The mesh itself is up to 0.25 m off the hill (see above).
            assert!((p.y - hill_height(p.x, p.z)).abs() < 0.3, "off the surface at {p}");
            for o in &shapes {
                let d = (p - o.center).with_y(0.0);
                let (c, s) = (o.yaw.cos(), o.yaw.sin());
                let local = vec2(d.x * c - d.z * s, d.x * s + d.z * c);
                let inside = match o.shape {
                    ponko::d3::NavObstacleShape::Cylinder => local.length() < o.size.x * 0.5,
                    // The wedge's inscribed circle.
                    ponko::d3::NavObstacleShape::Convex(_) => local.length() < 0.3,
                    _ => local.x.abs() < o.size.x * 0.5 && local.y.abs() < o.size.z * 0.5,
                };
                assert!(!inside, "inside {o:?} at {p}");
            }
        });
    }
    fn run() -> Vec<Vec3> {
        let mut w = Game::new("carving", 1, 1)
            .fixed_hz(60)
            .sim_system(edit)
            .sim_system(systems::step_navmesh3d)
            .sim_system(check)
            .run_headless_with(700, |ctx| {
                ctx.world.insert_resource(Tick(0));
                ctx.world.insert_resource(carving_bake(&[hill()]));
                for (from, to) in [
                    (vec3(-6.0, 0.0, 0.5), vec3(6.0, 0.0, -0.5)),
                    (vec3(0.5, 0.0, -6.0), vec3(-0.5, 0.0, 6.0)),
                ] {
                    let agent = NavAgent3D {
                        destination: Some(to.with_y(hill_height(to.x, to.z))),
                        avoidance: false,
                        ..Default::default()
                    };
                    ctx.world
                        .spawn((Transform3D::at(from.with_y(hill_height(from.x, from.z))), agent));
                }
            });
        w.query::<&Transform3D>().iter().map(|t| t.position).collect()
    }
    let a = run();
    for p in &a {
        assert!(p.with_y(0.0).length() > 5.0, "did not arrive: {p}");
    }
    assert_eq!(a, run());
}

// Issue #797. With default settings a tile is 6.4 m wide, and on a 36 m floor
// tile borders run along x and z = -11.6, -5.2, 1.2, 7.6 and 14.0. The two
// tiles' edges on a border can be an f32 ulp apart, so a route sample landing
// exactly on one belongs to neither tile's polygon.
const TILE_BORDERS: [f32; 5] = [-11.6, -5.2, 1.2, 7.6, 14.0];

/// One agent's route: where it goes, the tick it must arrive by, and the tick
/// it first came within 0.1 m (horizontally) of its destination.
struct Route {
    agent: Entity,
    from: Vec3,
    to: Vec3,
    deadline: u32,
    arrived: Option<u32>,
}
struct Routes {
    tick: u32,
    list: Vec<Route>,
}
fn record_arrivals(ctx: &mut Ctx) {
    let mut routes = ctx.world.remove_resource::<Routes>().unwrap();
    routes.tick += 1;
    for r in &mut routes.list {
        let p = ctx.world.get::<Transform3D>(r.agent).unwrap().position;
        if r.arrived.is_none() && p.with_y(0.0).distance(r.to.with_y(0.0)) < 0.1 {
            r.arrived = Some(routes.tick);
        }
    }
    ctx.world.insert_resource(routes);
}

/// Walks every `(from, to, path length)` route with its own agent (agents
/// without avoidance do not see each other) and fails, listing them, for
/// routes that did not arrive within `path length / speed` plus 10 % and a
/// second for acceleration.
fn assert_routes_arrive(nav: NavMesh3D, routes: &[(Vec3, Vec3, f32)]) {
    let speed = NavAgent3D::default().speed;
    let deadline = |length: f32| ((length * 1.1 / speed + 1.0) * 60.0).ceil() as u32;
    let ticks = routes.iter().map(|r| deadline(r.2)).max().unwrap() + 1;
    let routes = routes.to_vec();
    let mut world = Game::new("navigation", 1, 1)
        .fixed_hz(60)
        .sim_system(systems::step_navmesh3d)
        .sim_system(record_arrivals)
        .run_headless_with(u64::from(ticks), move |ctx| {
            ctx.world.insert_resource(nav);
            let list = routes
                .iter()
                .map(|&(from, to, length)| Route {
                    agent: ctx.world.spawn((
                        Transform3D::at(from),
                        NavAgent3D {
                            destination: Some(to),
                            avoidance: false,
                            ..Default::default()
                        },
                    )),
                    from,
                    to,
                    deadline: deadline(length),
                    arrived: None,
                })
                .collect();
            ctx.world.insert_resource(Routes { tick: 0, list });
        });
    let routes = world.remove_resource::<Routes>().unwrap();
    let late: Vec<String> = routes
        .list
        .iter()
        .filter(|r| r.arrived.is_none_or(|t| t > r.deadline))
        .map(|r| {
            let p = world.get::<Transform3D>(r.agent).unwrap().position;
            format!(
                "{} -> {}: arrived {:?}, deadline {}, ended {:.2} m away",
                r.from,
                r.to,
                r.arrived,
                r.deadline,
                p.with_y(0.0).distance(r.to.with_y(0.0))
            )
        })
        .collect();
    assert!(
        late.is_empty(),
        "{} of {} routes late:\n{}",
        late.len(),
        routes.list.len(),
        late.join("\n")
    );
}
fn floor_36m() -> NavMesh3D {
    bake(&[source(MeshData::plane(36.0), Vec3::ZERO)])
}

#[test]
fn agent_walks_a_straight_axis_aligned_route_across_tiles() {
    // The route from the issue: 24 m along +Z through x = 0.
    let from = vec3(0.0, 0.0, -12.0);
    let to = vec3(0.0, 0.0, 12.0);
    assert_routes_arrive(floor_36m(), &[(from, to, 24.0)]);
}

#[test]
fn straight_routes_in_every_direction_arrive_across_tile_borders() {
    let b = TILE_BORDERS;
    // On a tile corner, on one border, near but off a border, and in a tile.
    let starts = [
        vec3(b[0], 0.0, b[0]),
        vec3(b[2], 0.0, b[1]),
        vec3(0.0, 0.0, -12.0),
        vec3(0.37, 0.0, -12.0),
        vec3(b[1], 0.0, 0.37),
        vec3(-14.0, 0.0, -14.0),
        vec3(b[3], 0.0, b[3]),
        vec3(12.0, 0.0, 12.0),
    ];
    let d = std::f32::consts::FRAC_1_SQRT_2;
    let directions = [
        vec3(1.0, 0.0, 0.0),
        vec3(-1.0, 0.0, 0.0),
        vec3(0.0, 0.0, 1.0),
        vec3(0.0, 0.0, -1.0),
        vec3(d, 0.0, d),
        vec3(-d, 0.0, d),
        vec3(d, 0.0, -d),
        vec3(-d, 0.0, -d),
    ];
    // Short ones inside a tile, whole tiles (ending on a border from a border
    // start), and long ones over three to four borders.
    let lengths = [1.0, 3.2, 6.4, 9.6, 12.8, 19.2, 24.0, 28.0];
    let mut routes = Vec::new();
    for &from in &starts {
        for &direction in &directions {
            for &length in &lengths {
                let to = from + direction * length;
                if to.x.abs() <= 16.0 && to.z.abs() <= 16.0 {
                    routes.push((from, to, length));
                }
            }
        }
    }
    assert!(routes.len() > 200, "{}", routes.len());
    assert_routes_arrive(floor_36m(), &routes);
}

#[test]
fn routes_between_four_boxes_arrive() {
    // From a comment on issue #797: four boxes make polygon edges inside the
    // tiles, and these routes used to stop as the straight ones did.
    let boxes = [
        (5.0, vec3(-6.0, 2.0, -6.0)),
        (6.0, vec3(6.0, 2.0, -6.0)),
        (7.0, vec3(-6.0, 2.0, 6.0)),
        (5.0, vec3(6.0, 2.0, 6.0)),
    ];
    let mut sources = vec![source(MeshData::plane(36.0), Vec3::ZERO)];
    sources.extend(boxes.iter().map(|&(size, at)| source(MeshData::cube(size), at)));
    let nav = bake(&sources);
    let pairs = [
        (vec3(-12.0, 0.0, -12.0), vec3(12.0, 0.0, 12.0)),
        (vec3(12.0, 0.0, 12.0), vec3(-12.0, 0.0, -12.0)),
        (vec3(-12.0, 0.0, -12.0), vec3(-12.0, 0.0, 12.0)),
        (vec3(-12.0, 0.0, 12.0), vec3(12.0, 0.0, 12.0)),
        (vec3(0.0, 0.0, -14.0), vec3(0.0, 0.0, 14.0)),
        (vec3(-14.0, 0.0, 0.0), vec3(14.0, 0.0, 0.0)),
        (vec3(12.0, 0.0, -12.0), vec3(-12.0, 0.0, 12.0)),
    ];
    let routes: Vec<_> = pairs
        .iter()
        .map(|&(from, to)| {
            let path = nav.find_path(from, to).unwrap();
            assert!(path.len() >= 2, "{from} -> {to}: {path:?}");
            let length = path.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
            (from, to, length)
        })
        .collect();
    assert_routes_arrive(nav, &routes);
}

// ---- Replans (#1116): agents keep their speed, and an obstacle only makes
// the agents plan again whose route it can affect.

/// A flat 60 m mesh around the origin.
fn floor_60m() -> NavMesh3D {
    NavMesh3D::bake(&[source(MeshData::plane(60.0), Vec3::ZERO)], NavBakeSettings::default()).unwrap()
}

/// What moves each tick in [`walked`].
#[derive(Clone, Copy, PartialEq)]
enum Moves {
    Nothing,
    /// The destination, 1 m/s sideways.
    Target,
    /// An obstacle 25 m to the side, at 1 m/s.
    Obstacle,
    /// The whole mesh is replaced by the same bake after a second.
    Mesh,
}

/// Metres one agent walks in 3 s at speed 3 and 60 Hz toward a point 20 m off.
fn walked(avoidance: bool, moves: Moves) -> f32 {
    let mut game = Game::new("t", 1, 1).fixed_hz(60);
    game = game.add(Phase::BeforePhysics, move |ctx: &mut Ctx| {
        let t = ctx.time.sim_tick() as f32 / 60.0;
        match moves {
            Moves::Nothing => {}
            Moves::Target => ctx
                .world
                .query::<&mut NavAgent3D>()
                .for_each(|a| a.destination = Some(vec3(20.0, 0.0, t))),
            Moves::Obstacle => ctx
                .world
                .query::<&mut NavObstacle3D>()
                .for_each(|o| o.center.x = t * 1.0),
            Moves::Mesh if ctx.time.sim_tick() == 60 => ctx.world.insert_resource(floor_60m()),
            Moves::Mesh => {}
        }
    });
    let mut world = game
        .sim_system(systems::step_navmesh3d)
        .run_headless_with(180, move |ctx| {
            ctx.world.insert_resource(floor_60m());
            if moves == Moves::Obstacle {
                ctx.world
                    .spawn((NavObstacle3D::cuboid(vec3(0.0, 0.5, 25.0), Vec3::splat(1.0)),));
            }
            let agent = NavAgent3D {
                speed: 3.0,
                destination: Some(vec3(20.0, 0.0, 0.0)),
                avoidance,
                ..Default::default()
            };
            ctx.world.spawn((Transform3D::default(), agent));
        });
    world
        .query::<(&Transform3D, &NavAgent3D)>()
        .iter()
        .map(|(t, _)| t.position.length())
        .next()
        .unwrap()
}

#[test]
fn an_agent_keeps_its_speed_when_its_target_an_obstacle_or_the_mesh_changes() {
    for avoidance in [false, true] {
        let still = walked(avoidance, Moves::Nothing);
        assert!(still > 8.0, "the agent walks: {still} m");
        for (what, moves) in [
            ("a moving target", Moves::Target),
            ("a moving obstacle off its route", Moves::Obstacle),
            ("a replaced mesh", Moves::Mesh),
        ] {
            let m = walked(avoidance, moves);
            eprintln!("avoidance {avoidance}, {what}: {m:.2} m, nothing moving: {still:.2} m");
            assert!(m >= still * 0.9, "avoidance {avoidance}, {what}: {m} m of {still} m");
        }
    }
}

/// A stair of one step and a ramp, each on its own: whether a path leads up.
#[cfg(feature = "physics3d")]
#[test]
fn a_mesh_for_a_character_leads_it_only_where_it_can_climb() {
    use ponko::d3::Character;
    let up = |settings: NavBakeSettings, height: f32, slope: f32| {
        // Low ground on the left, high on the right, a ramp between.
        let low = Transform3D::at(vec3(-5.0, 0.0, 0.0)).scaled(1.0);
        let run = height / slope.tan();
        let high = Transform3D::at(vec3(5.0 + run, height, 0.0));
        let ground = |t: Transform3D| NavSource::from_mesh(&MeshData::plane(10.0), t);
        let [a, b] = [vec3(0.0, 0.0, 5.0), vec3(0.0, 0.0, -5.0)];
        let [c, d] = [vec3(run, height, 5.0), vec3(run, height, -5.0)];
        let ramp = NavSource {
            triangles: vec![[a, c, d], [a, d, b]],
            ..Default::default()
        };
        let nav = NavMesh3D::bake(&[ground(low), ground(high), ramp], settings).unwrap();
        nav.find_path(vec3(-5.0, 0.0, 0.0), vec3(5.0 + run, height, 0.0))
            .is_ok()
    };
    const STEP: f32 = 89.9;
    let hero = Character::new(1.8, 0.3); // steps of 0.35 m, slopes of 45 degrees
    let short = Character {
        step_height: 0.2,
        max_slope: 30f32.to_radians(),
        ..hero
    };
    for (who, steps, slopes) in [(hero, [0.3, 0.37], [44.0, 47.0]), (short, [0.15, 0.22], [29.0, 32.0])] {
        let settings = NavBakeSettings::for_character(&who);
        assert_eq!(
            steps.map(|h| up(settings, h, STEP.to_radians())),
            [true, false],
            "{steps:?}"
        );
        assert_eq!(
            slopes.map(|a: f32| up(settings, 3.0, a.to_radians())),
            [true, false],
            "{slopes:?}"
        );
    }
    // The defaults are for the same character.
    assert!(up(NavBakeSettings::default(), 3.0, 44f32.to_radians()));
    assert!(!up(NavBakeSettings::default(), 0.41, STEP.to_radians()));
}

#[test]
fn a_slope_in_degrees_is_refused_with_what_to_write() {
    let settings = NavBakeSettings::default().with_max_slope(45.0);
    let message = NavMesh3D::bake(&[floor()], settings).err().unwrap().to_string();
    assert!(message.contains("45f32.to_radians()"), "{message}");
}

#[cfg(feature = "physics3d")]
#[test]
fn a_level_bakes_from_its_standing_colliders() {
    use ponko::d3::{Collider, CollisionMeshData, RigidBody, Shape};
    Game::new("level", 1, 1)
        .physics3d(Vec3::ZERO)
        .run_headless_with(0, |ctx| {
            let settings = NavBakeSettings::default();
            assert!(NavMesh3D::bake_level(ctx, settings).is_err(), "nothing to walk on");
            let floor = Collider::cuboid(vec3(20.0, 1.0, 20.0));
            ctx.world.spawn((Transform3D::at(vec3(0.0, -0.5, 0.0)), floor));
            // As large as its entity.
            let mut at = Transform3D::at(vec3(0.0, 2.0, 0.0));
            at.scale = vec3(1.0, 4.0, 12.0);
            ctx.world.spawn((at, Collider::cuboid(Vec3::ONE), RigidBody::fixed()));
            // Neither a trigger nor a crate that may be pushed away is a wall.
            let side = Collider::cuboid(vec3(1.0, 4.0, 4.0));
            ctx.world.spawn((Transform3D::at(vec3(0.0, 2.0, 8.0)), side.sensor()));
            ctx.world
                .spawn((Transform3D::at(vec3(0.0, 2.0, -8.0)), side, RigidBody::dynamic()));
            // Two solid blocks in one.
            let blocks = [-2.5, 2.5].map(|x| {
                (
                    vec3(x, 2.0, 0.0),
                    Quat::IDENTITY,
                    Shape::Cuboid { size: Vec3::splat(4.0) },
                )
            });
            let blocks = CollisionMeshData::compound(&blocks).unwrap();
            let blocks = Collider::mesh(ctx.physics3d.add_mesh(&blocks));
            ctx.world.spawn((Transform3D::at(vec3(-5.0, 0.0, -7.0)), blocks));
            let mesh = NavMesh3D::bake_level(ctx, settings).unwrap();
            assert!(mesh.sample_position(vec3(5.0, 0.0, 0.0), 0.3).is_some());
            for x in [-7.5, -2.5] {
                assert_eq!(ground(&mesh, vec3(x, 0.0, -7.0), 1.5, 0.0), 0, "in a block");
            }
            let path = mesh.find_path(vec3(-5.0, 0.0, 0.0), vec3(5.0, 0.0, 0.0)).unwrap();
            assert!(path.iter().any(|p| p.z.abs() > 6.0), "around the wall: {path:?}");
        });
}

#[cfg(feature = "physics3d")]
#[test]
fn agents_stand_while_the_physics_is_paused_and_walk_on_after() {
    let agent = |ctx: &mut Ctx| {
        ctx.world
            .query::<(&Transform3D, &NavAgent3D)>()
            .iter()
            .next()
            .unwrap()
            .0
            .position
    };
    let mut world = Game::new("pause", 1, 1)
        .physics3d(Vec3::ZERO)
        .setup(|ctx| {
            ctx.world.insert_resource(floor_36m());
            let walker = NavAgent3D {
                destination: Some(vec3(9.0, 0.0, 0.0)),
                avoidance: false,
                ..Default::default()
            };
            ctx.world.spawn((Transform3D::default(), walker));
        })
        .sim_system(move |ctx: &mut Ctx| match ctx.time.sim_tick() {
            10 => {
                assert!(agent(ctx).x > 0.0, "it walks by itself");
                ctx.physics3d.pause();
                let here = agent(ctx);
                ctx.world.insert_resource(Held(here));
            }
            40 => {
                assert_eq!(agent(ctx), ctx.world.resource::<Held>().0, "it stands during the pause");
                ctx.physics3d.resume();
            }
            _ => {}
        })
        .run_headless(60);
    let held = world.resource::<Held>().0;
    let end = world
        .query::<(&Transform3D, &NavAgent3D)>()
        .iter()
        .next()
        .unwrap()
        .0
        .position;
    assert!(end.x > held.x, "it walks on after");
}

#[cfg(feature = "physics3d")]
struct Held(Vec3);

/// The warnings that name `part`.
fn said(part: &str) -> Vec<ponko::messages::Message> {
    let all = ponko::messages::all().into_iter();
    all.filter(|m| m.text.contains(part)).collect()
}

/// One test for the texts, which all tests of this file share.
#[test]
fn agents_that_have_nowhere_to_walk_say_so_once() {
    let agent = || NavAgent3D {
        destination: Some(vec3(5.0, 0.0, 0.0)),
        avoidance: false, // they share a destination
        ..Default::default()
    };
    let status = |world: &mut World| world.query::<&NavAgent3D>().iter().next().unwrap().status();
    let none = "but there is no NavMesh to walk on";
    let mut world = Game::new("no mesh", 1, 1).run_headless_with(60, move |ctx| {
        for _ in 0..3 {
            ctx.world.spawn((Transform3D::default(), agent()));
        }
    });
    assert_eq!(status(&mut world), NavAgentStatus::NoNavMesh);
    let once = said(none);
    assert_eq!((once.len(), once[0].count), (1, 1), "{once:?}");
    assert!(once[0].text.contains("3 NavAgents"), "{once:?}");

    // A save that was made so says it again where it is loaded; with a mesh
    // they walk.
    let save = world.save().unwrap();
    for mesh in [false, true] {
        let save = save.clone();
        let mut world = Game::new("loaded", 1, 1).run_headless_with(400, move |ctx| {
            ctx.world.load(&save).unwrap();
            if mesh {
                ctx.world.insert_resource(bake(&[floor()]));
            }
        });
        let now = [NavAgentStatus::NoNavMesh, NavAgentStatus::Arrived][usize::from(mesh)];
        assert_eq!(status(&mut world), now);
        assert_eq!(said(none).iter().map(|m| m.count).sum::<u32>(), 2);
    }

    // Beside the mesh.
    for avoidance in [false, true] {
        let agent = NavAgent3D { avoidance, ..agent() };
        let (_, status) = chase(bake(&[floor()]), vec3(77.0, 3.0, 0.0), agent, 60, |_| Vec3::ZERO);
        assert_eq!(status, NavAgentStatus::NoRoute);
    }
    let beside = said("no navmesh below it at [77, 3, 0]");
    assert_eq!(beside.iter().map(|m| m.count).sum::<u32>(), 2, "{beside:?}");
}

/// How far over the ground an agent is, at most and at least, that walks from
/// `from` to `to` over `level`, whose ground is at `height`.
fn over_the_ground(
    level: &[NavSource],
    s: NavBakeSettings,
    [from, to]: [Vec3; 2],
    height: impl Fn(Vec3) -> f32 + Send + 'static,
) -> [f32; 2] {
    let seen = Arc::new(Mutex::new([f32::INFINITY, f32::NEG_INFINITY]));
    let (level, out) = (level.to_vec(), seen.clone());
    let mut world = Game::new("ground", 1, 1)
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() < 2 {
                return;
            }
            let mut agents = ctx.world.query::<(&NavAgent3D, &Transform3D)>();
            let (_, t) = agents.iter().next().unwrap();
            let over = t.position.y - height(t.position);
            let mut seen = out.lock().unwrap();
            *seen = [seen[0].min(over), seen[1].max(over)];
        })
        .run_headless_with(400, move |ctx| {
            ctx.world.insert_resource(NavMesh3D::bake(&level, s).unwrap());
            let agent = NavAgent3D {
                destination: Some(to),
                ..Default::default()
            };
            ctx.world.spawn((Transform3D::at(from), agent));
        });
    let mut agents = world.query::<(&NavAgent3D, &Transform3D)>();
    let (_, t) = agents.iter().next().unwrap();
    assert!((t.position - to).with_y(0.0).length() < 0.5, "it is at {}", t.position);
    *seen.lock().unwrap()
}

#[test]
fn agents_stand_on_the_floor() {
    for cell in [0.05, 0.25] {
        for top in [0.0f32, 0.03, 1.37] {
            for carving in [false, true] {
                // A floor of any thickness, with a hollow beside it.
                let level = [
                    source(MeshData::cuboid(vec3(12.0, 0.73, 12.0)), Vec3::Y * (top - 0.365)),
                    source(MeshData::plane(4.0), vec3(20.0, top - 2.111, 0.0)),
                ];
                let s = NavBakeSettings::default().with_cell_height(cell).with_carving(carving);
                let way = [vec3(-4.0, top, -4.0), vec3(4.0, top, 3.0)];
                let over = over_the_ground(&level, s, way, move |_| top);
                assert!(
                    over[0] > -0.001 && over[1] < 0.01,
                    "cells of {cell}, floor at {top}, carving {carving}: {over:?}"
                );
            }
        }
    }
}

#[test]
fn agents_on_a_slope_are_not_in_the_ground() {
    /// 30 degrees up along x.
    fn hill(p: Vec3) -> f32 {
        p.x * 30f32.to_radians().tan()
    }
    let corner = |x: f32, z: f32| vec3(x, hill(vec3(x, 0.0, z)), z);
    let slope = MeshData {
        positions: vec![
            corner(-8.0, -8.0),
            corner(-8.0, 8.0),
            corner(8.0, 8.0),
            corner(8.0, -8.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Default::default()
    };
    for carving in [false, true] {
        let s = NavBakeSettings::default().with_carving(carving);
        let way = [corner(-5.0, -4.0), corner(5.0, 4.0)];
        let over = over_the_ground(&[source(slope.clone(), Vec3::ZERO)], s, way, hill);
        assert!(over[0] > -0.02 && over[1] < 0.2, "carving {carving}: {over:?}");
    }
}
