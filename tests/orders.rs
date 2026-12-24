//! Orders to a group: `ctx.order_move` on a navigation mesh,
//! `ctx.order_move_2d` on a grid, and the 2D agents that walk there.
use ponko::flow::{FlowStatus, Formation, NavGrid, OrderId};
use ponko::prelude::*;

/// What a run remembers of its order.
#[derive(Default)]
struct Given {
    units: Vec<Entity>,
    order: Option<OrderId>,
    done_at: Option<u64>,
}

/// Notes the first tick at which the order was done.
fn watch(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    let given = ctx.world.resource::<Given>();
    if let (Some(order), None) = (given.order, given.done_at)
        && ctx.order_done(order)
    {
        ctx.world.resource_mut::<Given>().done_at = Some(tick);
    }
}

/// The least distance between two of `at`.
fn closest(at: &[Vec2]) -> f32 {
    let mut least = f32::INFINITY;
    for (i, a) in at.iter().enumerate() {
        for b in &at[..i] {
            least = least.min(a.distance(*b));
        }
    }
    least
}

mod flat {
    use super::*;
    use ponko::d2::{NavAgent, Transform};

    /// 40 × 30 cells of 16, cut in two by a wall with a door of two cells.
    fn door() -> NavGrid {
        let mut nav = NavGrid::new(40, 30, 16.0);
        for y in (0..30).filter(|y| !(14..16).contains(y)) {
            nav.set_cost(20, y, NavGrid::WALL);
        }
        nav
    }

    fn block(n: usize, first: Vec2) -> Vec<Vec2> {
        (0..n)
            .map(|i| first + vec2((i % 7) as f32, (i / 7) as f32) * 22.0)
            .collect()
    }

    /// Sends agents that stand at `from` to `target` and runs `ticks`.
    fn send(nav: NavGrid, from: Vec<Vec2>, target: Vec2, how: Formation, ticks: u64) -> (Vec<Vec2>, Given, World) {
        let mut world = Game::new("orders", 1, 1)
            .fixed_hz(60)
            .sim_system(watch)
            .run_headless_with(ticks, move |ctx| {
                ctx.world.insert_resource(nav);
                let units: Vec<Entity> = from
                    .iter()
                    .map(|&at| ctx.world.spawn((Transform::at(at), NavAgent::default())))
                    .collect();
                let order = ctx.order_move_2d(&units, target, how).map(|order| order.id);
                ctx.world.insert_resource(Given {
                    units,
                    order,
                    done_at: None,
                });
            });
        let given = std::mem::take(world.resource_mut::<Given>());
        let at = given
            .units
            .iter()
            .map(|&e| world.get::<Transform>(e).unwrap().position)
            .collect();
        (at, given, world)
    }

    #[test]
    fn fifty_go_through_a_door_and_stand_beside_each_other() {
        let target = vec2(480.0, 240.0);
        let (at, given, mut world) = send(door(), block(50, vec2(40.0, 160.0)), target, Formation::Loose, 1500);
        let done = given.done_at.expect("the order ends");
        assert!(done > 200, "not before they are there: {done}");
        let beyond = at.iter().filter(|p| p.x > 344.0).count();
        assert_eq!(beyond, 50, "{at:?}");
        assert!(closest(&at) > 15.0, "none in another: {}", closest(&at));
        let far = at.iter().map(|p| p.distance(target)).fold(0.0, f32::max);
        assert!(far < 140.0, "together: {far}");
        for a in world.query::<&NavAgent>().iter() {
            assert_eq!(a.velocity(), Vec2::ZERO, "they stand");
        }
    }

    #[test]
    fn nobody_is_sent_behind_a_wall_or_onto_one() {
        // Right beside the wall, far from the door.
        let (at, given, _) = send(
            door(),
            block(20, vec2(40.0, 40.0)),
            vec2(310.0, 60.0),
            Formation::Loose,
            1200,
        );
        assert!(given.done_at.is_some());
        assert!(at.iter().all(|p| p.x < 320.0), "{at:?}");
        // On the wall itself: beside it, on their side.
        let (at, given, mut world) = send(
            door(),
            block(3, vec2(40.0, 40.0)),
            vec2(328.0, 60.0),
            Formation::Loose,
            900,
        );
        assert!(given.done_at.is_some());
        assert!(at.iter().all(|p| p.x < 320.0 && p.x > 250.0), "{at:?}");
        let near = FlowStatus::AsNearAsPossible;
        assert!(world.query::<&NavAgent>().iter().all(|a| a.status() == Some(near)));
    }

    #[test]
    fn a_single_agent_goes_to_the_target_itself_and_rows_are_rows() {
        let target = vec2(200.0, 333.0);
        let (at, _, _) = send(door(), vec![vec2(40.0, 40.0)], target, Formation::Loose, 400);
        assert_eq!(at, [target]);
        let rows = Formation::Rows { columns: 4 };
        let (mut at, given, _) = send(door(), block(8, vec2(40.0, 60.0)), vec2(200.0, 330.0), rows, 700);
        assert!(given.done_at.is_some());
        // Two lines across the way they came: 22 apart, and in each 22 apart.
        at.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert!((closest(&at) - 22.0).abs() < 3.0, "{}", closest(&at));
    }

    #[test]
    fn a_new_destination_takes_an_agent_out_of_its_order() {
        let mut world = Game::new("orders", 1, 1)
            .sim_system(|ctx: &mut Ctx| {
                let Given { units, order, .. } = ctx.world.resource::<Given>();
                let (units, order) = (units.clone(), order.unwrap());
                if ctx.time.sim_tick() == 30 {
                    assert!(!ctx.order_done(order));
                    // One is sent elsewhere, one stays where it is, one dies.
                    ctx.world.get_mut::<NavAgent>(units[0]).unwrap().destination = Some(vec2(20.0, 400.0));
                    ctx.world.get_mut::<NavAgent>(units[1]).unwrap().destination = None;
                    ctx.world.despawn(units[2]);
                    assert!(ctx.order_done(order), "nobody follows it any more");
                }
            })
            .run_headless_with(400, |ctx| {
                ctx.world.insert_resource(NavGrid::new(40, 30, 16.0));
                let units: Vec<Entity> = block(3, vec2(100.0, 100.0))
                    .into_iter()
                    .map(|at| ctx.world.spawn((Transform::at(at), NavAgent::default())))
                    .collect();
                let order = ctx.order_move_2d(&units, vec2(600.0, 100.0), Formation::Loose);
                ctx.world.insert_resource(Given {
                    units,
                    order: order.map(|o| o.id),
                    done_at: None,
                });
            });
        let units = std::mem::take(&mut world.resource_mut::<Given>().units);
        assert_eq!(world.get::<Transform>(units[0]).unwrap().position, vec2(20.0, 400.0));
        assert!(world.get::<Transform>(units[1]).unwrap().position.x < 200.0);
    }

    #[test]
    fn enemies_chase_a_player_who_hugs_a_wall_without_steering_code() {
        let player = vec2(329.0, 60.0); // on the wall's cells
        let mut world = Game::new("chase", 1, 1)
            .sim_system(move |ctx: &mut Ctx| {
                ctx.world
                    .query::<&mut NavAgent>()
                    .for_each(|a| a.destination = Some(player));
            })
            .run_headless_with(900, |ctx| {
                ctx.world.insert_resource(door());
                for at in block(12, vec2(500.0, 300.0)) {
                    ctx.world.spawn((Transform::at(at), NavAgent::default()));
                }
            });
        let at: Vec<Vec2> = world.query::<&Transform>().iter().map(|t| t.position).collect();
        assert!(at.iter().all(|p| p.distance(player) < 90.0), "{at:?}");
        assert!(closest(&at) > 12.0, "side by side: {}", closest(&at));
    }

    #[test]
    fn a_saved_group_walks_on_as_if_nothing_had_happened() {
        let run = |save_at: Option<u64>| {
            let mut world = Game::new("orders", 1, 1)
                .sim_system(move |ctx: &mut Ctx| {
                    if Some(ctx.time.sim_tick()) == save_at {
                        let units = ctx.world.resource::<Given>().units.clone();
                        for e in units {
                            let saved = ctx.world.get_json(e, "NavAgent2D").unwrap();
                            ctx.world.set_json(e, "NavAgent2D", saved).unwrap();
                        }
                    }
                })
                .run_headless_with(200, |ctx| {
                    ctx.world.insert_resource(door());
                    let units: Vec<Entity> = block(12, vec2(100.0, 200.0))
                        .into_iter()
                        .map(|at| ctx.world.spawn((Transform::at(at), NavAgent::default())))
                        .collect();
                    ctx.order_move_2d(&units, vec2(480.0, 240.0), Formation::Loose.at_one_speed());
                    ctx.world.insert_resource(Given {
                        units,
                        ..Default::default()
                    });
                });
            let at: Vec<Vec2> = world.query::<&Transform>().iter().map(|t| t.position).collect();
            at
        };
        assert_eq!(run(Some(90)), run(None));
    }
}

#[cfg(feature = "navmesh")]
mod deep {
    use super::*;
    use ponko::d3::{NavAgent, NavAgentStatus, NavMesh, Transform};
    use ponko::nav::{NavBakeSettings, NavSource};
    use ponko::render::MeshData;

    /// A floor of 40 m, cut in two by a wall along x = 0 with a door of 3 m.
    fn door() -> NavMesh {
        let mut sources = vec![NavSource::from_mesh(&MeshData::plane(40.0), Transform::default())];
        for z in [-10.75, 10.75] {
            let mut at = Transform::at(vec3(0.0, 1.5, z));
            at.scale = vec3(1.0, 3.0, 18.5);
            sources.push(NavSource::from_mesh(&MeshData::cube(1.0), at));
        }
        NavMesh::bake(&sources, NavBakeSettings::default()).unwrap()
    }

    fn block(n: usize, first: Vec3) -> Vec<Vec3> {
        (0..n)
            .map(|i| first + vec3((i % 7) as f32, 0.0, (i / 7) as f32) * 0.9)
            .collect()
    }

    fn flat(p: Vec3) -> Vec2 {
        vec2(p.x, p.z)
    }

    fn send(from: Vec<Vec3>, target: Vec3, how: Formation, ticks: u64) -> (Vec<Vec3>, Given, World) {
        let mut world = Game::new("orders", 1, 1)
            .fixed_hz(60)
            .sim_system(watch)
            .run_headless_with(ticks, move |ctx| {
                ctx.world.insert_resource(door());
                let units: Vec<Entity> = from
                    .iter()
                    .map(|&at| ctx.world.spawn((Transform::at(at), NavAgent::default())))
                    .collect();
                let order = ctx.order_move(&units, target, how).map(|order| order.id);
                ctx.world.insert_resource(Given {
                    units,
                    order,
                    done_at: None,
                });
            });
        let given = std::mem::take(world.resource_mut::<Given>());
        let at = given
            .units
            .iter()
            .map(|&e| world.get::<Transform>(e).unwrap().position)
            .collect();
        (at, given, world)
    }

    #[test]
    fn fifty_go_through_a_door_and_stand_beside_each_other() {
        let target = vec3(9.0, 0.0, 2.0);
        let (at, given, mut world) = send(block(50, vec3(-12.0, 0.0, -3.0)), target, Formation::Loose, 1800);
        let done = given.done_at.expect("the order ends");
        assert!(done > 200, "not before they are there: {done}");
        assert_eq!(at.iter().filter(|p| p.x > 0.5).count(), 50, "{at:?}");
        let flat: Vec<Vec2> = at.iter().map(|&p| flat(p)).collect();
        assert!(closest(&flat) > 0.6, "none in another: {}", closest(&flat));
        let far = at.iter().map(|p| p.distance(target)).fold(0.0, f32::max);
        assert!(far < 5.5, "together: {far}");
        for a in world.query::<&NavAgent>().iter() {
            assert!(a.velocity().length() < 0.05, "they stand: {}", a.velocity());
        }
    }

    #[test]
    fn nobody_is_sent_behind_a_wall() {
        let (at, given, _) = send(
            block(20, vec3(-12.0, 0.0, 6.0)),
            vec3(-1.2, 0.0, 12.0),
            Formation::Loose,
            1200,
        );
        assert!(given.done_at.is_some());
        assert!(at.iter().all(|p| p.x < 0.0), "{at:?}");
    }

    #[test]
    fn a_single_agent_goes_to_the_target_itself_and_one_off_the_mesh_moves_nobody() {
        let target = vec3(-4.0, 0.0, -7.0);
        let (at, given, mut world) = send(vec![vec3(-12.0, 0.0, 6.0)], target, Formation::Loose, 600);
        assert!(given.done_at.is_some());
        assert!(flat(at[0]).distance(flat(target)) < 0.3, "{at:?}");
        let status = world.query::<&NavAgent>().iter().next().unwrap().status();
        assert_eq!(status, NavAgentStatus::Arrived);
        // 6 m beside the floor: the nearest point is too far away.
        let start = vec3(-12.0, 0.0, 6.0);
        let (at, given, _) = send(vec![start], vec3(-26.5, 0.0, 0.0), Formation::Loose, 60);
        assert!(given.order.is_none());
        assert!(at[0].distance(start) < 0.2, "{at:?}");
    }

    #[test]
    fn new_agents_do_not_walk_into_each_other() {
        let mut world = Game::new("orders", 1, 1).fixed_hz(60).run_headless_with(300, |ctx| {
            ctx.world.insert_resource(door());
            for x in [-14.0, -6.0] {
                let to = vec3(-20.0 - x, 0.0, 0.0);
                let agent = NavAgent {
                    destination: Some(to),
                    ..Default::default()
                };
                ctx.world.spawn((Transform::at(vec3(x, 0.0, 0.0)), agent));
            }
            ctx.world.insert_resource(f32::INFINITY);
        });
        let at: Vec<Vec3> = world.query::<&Transform>().iter().map(|t| t.position).collect();
        assert!(at[0].x > -7.0 && at[1].x < -13.0, "past each other: {at:?}");
    }

    #[test]
    fn a_group_goes_at_the_speed_of_its_slowest() {
        let run = |how: ponko::flow::Arrangement| {
            let mut world = Game::new("orders", 1, 1)
                .fixed_hz(60)
                .run_headless_with(120, move |ctx| {
                    ctx.world.insert_resource(door());
                    let units: Vec<Entity> = [2.0, 6.0]
                        .iter()
                        .enumerate()
                        .map(|(i, &speed)| {
                            let agent = NavAgent {
                                speed,
                                ..Default::default()
                            };
                            let at = Transform::at(vec3(-17.0, 0.0, i as f32 * 2.0));
                            ctx.world.spawn((at, agent))
                        })
                        .collect();
                    ctx.order_move(&units, vec3(-3.0, 0.0, 2.0), how).unwrap();
                });
            let at: Vec<f32> = world.query::<&Transform>().iter().map(|t| t.position.x).collect();
            at[1] - at[0]
        };
        assert!(run(Formation::Loose.into()) > 4.0, "each at its own");
        assert!(run(Formation::Loose.at_one_speed()).abs() < 0.7, "together");
    }
}
