//! 2D physics (feature `physics`): bodies, colliders, events, queries.
#![cfg(feature = "physics")]

#[allow(unused_imports)]
use ponko::d2::Transform as Transform2D;
#[allow(unused_imports)]
#[cfg(feature = "physics")]
use ponko::d2::{Collider, Hit as RayHit, RigidBody, Shape, Velocity};
use ponko::prelude::*;

const GRAVITY: Vec2 = Vec2::new(0.0, 980.0);

fn ball(at: Vec2) -> (Transform2D, RigidBody, Collider) {
    (Transform2D::at(at), RigidBody::dynamic(), Collider::circle(10.0))
}
fn ground(at: Vec2) -> (Transform2D, RigidBody, Collider) {
    (
        Transform2D::at(at),
        RigidBody::fixed(),
        Collider::rect(vec2(400.0, 20.0)),
    )
}
fn position(world: &mut World, e: Entity) -> Vec2 {
    world.get::<Transform2D>(e).unwrap().position
}

#[test]
fn a_falling_ball_comes_to_rest_on_the_ground() {
    let mut ball_entity = None;
    let mut world = Game::new("t", 1, 1).physics(GRAVITY).run_headless_with(180, |ctx| {
        ball_entity = Some(ctx.world.spawn(ball(vec2(0.0, 0.0))));
        ctx.world.spawn(ground(vec2(0.0, 200.0)));
    });
    // Ground top at 190, ball radius 10: it rests near y = 180.
    let y = position(&mut world, ball_entity.unwrap()).y;
    assert!((y - 180.0).abs() < 1.5, "rests at {y}");
}

#[test]
fn moving_the_transform_teleports_the_body() {
    let mut world = Game::new("t", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 5 {
                ctx.world
                    .query::<&mut Transform2D>()
                    .filter::<With<RigidBody>>()
                    .for_each(|t| t.position = vec2(500.0, 7.0));
            }
        })
        .run_headless_with(10, |ctx| {
            ctx.world.spawn(ball(vec2(0.0, 0.0)));
        });
    let p = world.query::<&Transform2D>().iter().next().unwrap().position;
    assert_eq!(p, vec2(500.0, 7.0), "no gravity, no speed: it stays where it was put");
}

#[test]
fn velocity_sets_and_reports_speed() {
    let mut world = Game::new("t", 1, 1).physics(Vec2::ZERO).run_headless_with(60, |ctx| {
        let (t, r, c) = ball(vec2(0.0, 0.0));
        ctx.world.spawn((t, r, c, Velocity::linear(vec2(120.0, 0.0))));
    });
    let (x, speed) = world
        .query::<(&Transform2D, &Velocity)>()
        .iter()
        .map(|(t, v)| (t.position.x, v.linear.x))
        .next()
        .unwrap();
    assert!((x - 120.0).abs() < 1.0, "one second at 120 px/s: {x}");
    assert!((speed - 120.0).abs() < 1e-3);
}

#[test]
fn bodies_without_a_velocity_component_keep_their_speed() {
    let mut world = Game::new("t", 1, 1).physics(GRAVITY).run_headless_with(60, |ctx| {
        ctx.world.spawn(ball(vec2(0.0, 0.0)));
    });
    let y = world.query::<&Transform2D>().iter().next().unwrap().position.y;
    assert!((y - 490.0).abs() < 10.0, "free fall for a second: {y}");
}

#[test]
fn body_counts_follow_the_world() {
    let counts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = counts.clone();
    Game::new("t", 1, 1)
        .add(Phase::BeforePhysics, |ctx: &mut Ctx| {
            let bodies: Vec<Entity> = ctx.world.query::<Entity>().filter::<With<RigidBody>>().iter().collect();
            match ctx.time.sim_tick() {
                1 => {
                    ctx.world.despawn(bodies[0]);
                }
                2 => {
                    ctx.world.remove::<Collider>(bodies[0]);
                }
                3 => {
                    // Reuses the despawned entity's index: a new body, not the old one.
                    ctx.world.spawn(ball(vec2(50.0, 0.0)));
                }
                _ => {}
            }
        })
        .physics(Vec2::ZERO)
        .sim_system(move |ctx: &mut Ctx| seen.borrow_mut().push(ctx.physics.body_count()))
        .run_headless_with(4, |ctx| {
            for x in 0..3 {
                ctx.world.spawn(ball(vec2(x as f32 * 100.0, 0.0)));
            }
        });
    assert_eq!(*counts.borrow(), [3, 2, 1, 2]);
}

#[derive(Default)]
struct Seen(Vec<(Entity, Entity, bool, bool)>);

#[test]
fn collisions_and_sensor_overlaps_arrive_as_events() {
    let mut ids = (None, None, None);
    let world = Game::new("t", 1, 1)
        .physics(GRAVITY)
        .sim_system(|ctx: &mut Ctx| {
            let mut seen = Vec::new();
            for c in ctx.events.read::<CollisionStarted>() {
                seen.push((c.a, c.b, c.sensor, true));
            }
            ctx.world.resource_mut::<Seen>().0.extend(seen);
        })
        .run_headless_with(120, |ctx| {
            ctx.world.insert_resource(Seen::default());
            ids.0 = Some(ctx.world.spawn(ball(vec2(0.0, 0.0))));
            ids.1 = Some(ctx.world.spawn((
                Transform2D::at(vec2(0.0, 100.0)),
                RigidBody::fixed(),
                Collider::rect(vec2(80.0, 20.0)).sensor(),
            )));
            ids.2 = Some(ctx.world.spawn(ground(vec2(0.0, 300.0))));
        });
    let (ball, trigger, floor) = (ids.0.unwrap(), ids.1.unwrap(), ids.2.unwrap());
    let seen = &world.resource::<Seen>().0;
    let pair = |x: Entity, y: Entity| {
        seen.iter()
            .find(|s| (s.0 == x && s.1 == y) || (s.0 == y && s.1 == x))
            .copied()
    };
    assert!(
        pair(ball, trigger).expect("passed through the sensor").2,
        "flagged as a sensor"
    );
    assert!(!pair(ball, floor).expect("landed on the floor").2);
    let y = world.get::<Transform2D>(ball).unwrap().position.y;
    assert!(y > 250.0, "the sensor didn't stop it: {y}");
}

#[derive(Default)]
struct Found {
    ray: Option<RayHit>,
    at: Vec<Entity>,
    near: Vec<Entity>,
    behind: Option<RayHit>,
}

#[test]
fn rays_and_overlap_queries_find_entities() {
    let mut wall = None;
    let mut world = Game::new("t", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            // Queries see the bodies once they have been stepped.
            if ctx.time.sim_tick() == 1 {
                let sensors = ponko::d2::QueryFilter::default().with_sensors();
                let mut found = Found {
                    ray: ctx.physics.cast_ray(vec2(0.0, 0.0), vec2(1.0, 0.0), 1000.0, sensors),
                    behind: ctx.physics.cast_ray(vec2(0.0, 0.0), vec2(-1.0, 0.0), 1000.0, sensors),
                    ..Found::default()
                };
                ctx.physics.overlap_point(vec2(300.0, 5.0), sensors, &mut found.at);
                ctx.physics
                    .overlap_circle(vec2(200.0, 0.0), 95.0, sensors, &mut found.near);
                ctx.world.insert_resource(found);
            }
        })
        .run_headless_with(2, |ctx| {
            wall = Some(ctx.world.spawn((
                Transform2D::at(vec2(100.0, 0.0)),
                RigidBody::fixed(),
                Collider::rect(vec2(20.0, 200.0)),
            )));
            ctx.world.spawn((
                Transform2D::at(vec2(300.0, 0.0)),
                RigidBody::fixed(),
                Collider::circle(10.0),
            ));
        });
    let found = world.remove_resource::<Found>().unwrap();
    let hit = found.ray.expect("the ray hits the wall");
    assert_eq!(hit.entity, wall.unwrap());
    assert!((hit.distance - 90.0).abs() < 1e-3, "{}", hit.distance);
    assert!((hit.point - vec2(90.0, 0.0)).length() < 1e-3);
    assert!((hit.normal - vec2(-1.0, 0.0)).length() < 1e-3);
    assert_eq!(found.at.len(), 1, "the point is inside the circle only");
    assert_eq!(found.near.len(), 2, "the circle reaches both");
    assert!(found.behind.is_none(), "nothing behind");
}

#[test]
fn impulses_push_dynamic_bodies() {
    let mut world = Game::new("t", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 1 {
                let e = ctx
                    .world
                    .query::<Entity>()
                    .filter::<With<RigidBody>>()
                    .iter()
                    .next()
                    .unwrap();
                let mass = ctx.physics.mass(e).unwrap();
                assert!(
                    (mass - std::f32::consts::PI * 100.0).abs() < 1.0,
                    "density 1 x area: {mass}"
                );
                assert!(ctx.physics.apply_impulse(e, vec2(mass * 60.0, 0.0)));
            }
        })
        .run_headless_with(61, |ctx| {
            ctx.world.spawn(ball(vec2(0.0, 0.0)));
        });
    let x = world.query::<&Transform2D>().iter().next().unwrap().position.x;
    assert!((x - 60.0).abs() < 2.0, "60 px/s for about a second: {x}");
}

fn pile(seed_offset: f32) -> Vec<(Vec2, f32)> {
    let mut world = Game::new("t", 1, 1).physics(GRAVITY).run_headless_with(240, |ctx| {
        ctx.world.spawn(ground(vec2(0.0, 300.0)));
        for i in 0..40 {
            let x = (i % 8) as f32 * 19.0 - 70.0 + seed_offset;
            let y = -(i / 8) as f32 * 25.0;
            let (t, r, _) = ball(vec2(x, y));
            ctx.world
                .spawn((t, r, Collider::rect(vec2(16.0, 16.0)).restitution(0.2)));
        }
    });
    world
        .query::<&Transform2D>()
        .filter::<With<RigidBody>>()
        .iter()
        .map(|t| (t.position, t.rotation))
        .collect()
}

#[test]
fn the_same_start_gives_the_same_pile() {
    let a = pile(0.0);
    let b = pile(0.0);
    assert_eq!(a, b, "bit-identical");
    assert_ne!(a, pile(0.5), "and the start matters");
}

#[test]
fn physics_components_are_reflected() {
    let mut world = Game::new("t", 1, 1).physics(Vec2::ZERO).run_headless_with(1, |ctx| {
        let (t, r, c) = ball(vec2(1.0, 2.0));
        ctx.world.spawn((t, r, c, Velocity::default()));
    });
    let e = world
        .query::<Entity>()
        .filter::<With<RigidBody>>()
        .iter()
        .next()
        .unwrap();
    let json = world.entity_json(e).unwrap();
    assert_eq!(json["RigidBody"]["kind"], "Dynamic");
    assert_eq!(json["Collider"]["shape"]["Circle"]["radius"], 10.0);
    world.set_json(e, "Velocity", json!({ "linear": [5.0, 0.0] })).unwrap();
    assert_eq!(world.get::<Velocity>(e).unwrap().linear, vec2(5.0, 0.0));
}

#[test]
fn changing_a_collider_rebuilds_it() {
    let mut world = Game::new("t", 1, 1)
        .physics(GRAVITY)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 10 {
                // The ball turns into a sensor and falls through the ground.
                ctx.world
                    .query::<&mut Collider>()
                    .filter::<With<RigidBody>>()
                    .for_each(|c| {
                        if matches!(c.shape, Shape::Circle { .. }) {
                            c.sensor = true;
                        }
                    });
            }
        })
        .run_headless_with(120, |ctx| {
            ctx.world.spawn(ball(vec2(0.0, 150.0)));
            ctx.world.spawn(ground(vec2(0.0, 200.0)));
        });
    let lowest = world
        .query::<&Transform2D>()
        .iter()
        .map(|t| t.position.y)
        .fold(f32::MIN, f32::max);
    assert!(lowest > 300.0, "fell through: {lowest}");
}

/// A wedge, flat side down: 60 wide, 30 high, corners around its position.
fn wedge() -> Collider {
    Collider::polygon(&[vec2(-30.0, 15.0), vec2(30.0, 15.0), vec2(-30.0, -15.0)])
}

#[test]
fn a_falling_polygon_comes_to_rest_on_its_flat_side() {
    let mut piece = None;
    let world = Game::new("t", 1, 1).physics(GRAVITY).run_headless_with(240, |ctx| {
        piece = Some(
            ctx.world
                .spawn((Transform2D::at(vec2(0.0, 0.0)), RigidBody::dynamic(), wedge())),
        );
        ctx.world.spawn(ground(vec2(0.0, 200.0)));
    });
    let t = *world.get::<Transform2D>(piece.unwrap()).unwrap();
    // Ground top at 190, flat side 15 below the position: rests near y = 175.
    assert!((t.position.y - 175.0).abs() < 1.5, "rests at {}", t.position.y);
    assert!(t.rotation.abs() < 0.01, "stays flat: {}", t.rotation);
}

#[test]
fn polygons_survive_save_and_load() {
    let mut world = World::new();
    world.reflect::<Collider>();
    let e = world.spawn((wedge(),));
    let save = world.save().unwrap();
    world.get_mut::<Collider>(e).unwrap().shape = Collider::circle(1.0).shape;
    world.load(&save).unwrap();
    assert_eq!(world.get::<Collider>(e).unwrap().shape.points(), wedge().shape.points());
}

#[test]
fn a_loaded_polygon_without_area_does_not_stop_the_game() {
    let mut world = Game::new("t", 1, 1).physics(GRAVITY).run_headless_with(3, |ctx| {
        ctx.world
            .spawn((Transform2D::at(vec2(5.0, 0.0)), wedge(), RigidBody::dynamic()));
        let mut save = ctx.world.save().unwrap();
        let shape = &mut save["entities"][0]["components"]["Collider"]["shape"]["Polygon"];
        shape["points"] = serde_json::json!(vec![[2.0, 2.0]; 8]);
        ctx.world.load(&save).unwrap();
    });
    let colliders: Vec<Vec2> = world.query::<&Collider>().iter().map(|c| c.shape.points()[0]).collect();
    assert_eq!(colliders, [vec2(2.0, 2.0)], "loaded, and stepped");
}

#[test]
#[should_panic(expected = "Collider::polygon: 3 to 8 points, got 2")]
fn a_polygon_needs_three_points() {
    let _ = Collider::polygon(&[Vec2::ZERO, Vec2::X]);
}

#[test]
#[should_panic(expected = "Collider::polygon: 3 to 8 points, got 9")]
fn a_polygon_has_at_most_eight_points() {
    let _ = Collider::polygon(&[Vec2::ONE; 9]);
}

#[test]
fn collider_json_needs_only_a_shape() {
    let mut world = World::new();
    world.reflect::<Collider>();
    let e = world.spawn((Transform2D::default(),));
    world
        .set_json(e, "Collider", json!({ "shape": { "Circle": { "radius": 4.0 } } }))
        .unwrap();
    assert_eq!(*world.get::<Collider>(e).unwrap(), Collider::circle(4.0));
}

/// Holds physics for ticks 10..30 from a sim system, which keeps running.
fn pause_menu(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    *ctx.world.resource_mut::<u64>() += 1;
    if tick == 10 {
        ctx.physics.pause();
    }
    if tick == 30 {
        ctx.physics.resume();
    }
}

#[test]
fn pausing_physics_holds_bodies_while_sim_systems_keep_running() {
    struct Heights(Vec<f32>);
    let mut entity = None;
    let world = Game::new("t", 1, 1)
        .physics(GRAVITY)
        .sim_system(pause_menu)
        .add(Phase::SimLast, move |ctx: &mut Ctx| {
            let y = ctx.world.query::<&Transform2D>().iter().next().unwrap().position.y;
            let paused = ctx.physics.is_paused();
            assert_eq!(
                paused,
                (10..30).contains(&ctx.time.sim_tick()),
                "flag at tick {}",
                ctx.time.sim_tick()
            );
            ctx.world.resource_mut::<Heights>().0.push(y);
        })
        .run_headless_with(60, |ctx| {
            ctx.world.insert_resource(0_u64);
            ctx.world.insert_resource(Heights(Vec::new()));
            entity = Some(ctx.world.spawn(ball(vec2(0.0, 0.0))));
        });
    assert_eq!(*world.resource::<u64>(), 60, "the sim system ran every tick");
    let heights = &world.resource::<Heights>().0;
    // Sim systems run after the step by default, so the menu's pause on
    // tick 10 holds ticks 11 to 30. The ball falls before the pause, holds
    // still through it, and falls on after.
    assert!(heights[10] > heights[0]);
    assert!(heights[11..=30].iter().all(|&y| y == heights[10]), "{heights:?}");
    assert!(heights[31] > heights[30]);

    // Twenty held ticks change nothing else: the ball ends where an
    // unpaused run puts it twenty ticks earlier.
    let mut unpaused = Game::new("t", 1, 1).physics(GRAVITY).run_headless_with(40, |ctx| {
        ctx.world.spawn(ball(vec2(0.0, 0.0)));
    });
    let mut world = world;
    let held = position(&mut world, entity.unwrap()).y;
    let free = unpaused.query::<&Transform2D>().iter().next().unwrap().position.y;
    assert_eq!(held, free);
}

#[test]
fn no_collision_events_arrive_while_physics_is_paused() {
    // The ball starts inside the ground: any step would report the touch.
    let run = |paused: bool| {
        let mut entity = None;
        let mut world = Game::new("t", 1, 1)
            .physics(GRAVITY)
            .sim_system(|ctx: &mut Ctx| {
                let started = ctx.events.read::<CollisionStarted>().len() as u32;
                *ctx.world.resource_mut::<u32>() += started;
            })
            .run_headless_with(30, |ctx| {
                ctx.world.insert_resource(0_u32);
                if paused {
                    ctx.physics.pause();
                }
                entity = Some(ctx.world.spawn(ball(vec2(0.0, 185.0))));
                ctx.world.spawn(ground(vec2(0.0, 200.0)));
            });
        (*world.resource::<u32>(), position(&mut world, entity.unwrap()).y)
    };
    assert_eq!(run(true), (0, 185.0), "held: no events, no movement");
    assert!(run(false).0 > 0, "the same scene unpaused reports the touch");
}

/// However a body leaves a sensor, the sensor hears it once, with the ids it
/// had; a changed setting is no leaving.
#[test]
fn a_sensor_hears_every_body_leave_and_no_setting_change() {
    type Change = fn(&mut Ctx, Entity);
    let cases: [(&str, usize, Change); 4] = [
        ("moved", 1, |ctx, e| {
            ctx.world.get_mut::<Transform2D>(e).unwrap().position.x = 900.0
        }),
        ("despawned", 1, |ctx, e| assert!(ctx.world.despawn(e))),
        ("collider removed", 1, |ctx, e| {
            ctx.world.remove::<Collider>(e);
        }),
        ("friction and damping changed", 0, |ctx, e| {
            ctx.world.get_mut::<Collider>(e).unwrap().friction = 0.9;
            ctx.world.get_mut::<RigidBody>(e).unwrap().linear_damping = 1.0;
        }),
    ];
    for (what, stops, change) in cases {
        let heard = std::rc::Rc::new(std::cell::RefCell::new((Vec::new(), Vec::new())));
        let ids = std::rc::Rc::new(std::cell::Cell::new(None));
        let (log, body) = (heard.clone(), ids.clone());
        Game::new("t", 1, 1)
            .add(Phase::BeforePhysics, move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 6 {
                    change(ctx, body.get().unwrap());
                }
            })
            .physics(Vec2::ZERO)
            .sim_system(move |ctx: &mut Ctx| {
                let (started, stopped) = &mut *log.borrow_mut();
                started.extend(ctx.events.read::<CollisionStarted>().iter().map(|c| (c.a, c.b)));
                stopped.extend(ctx.events.read::<CollisionStopped>().iter().map(|c| (c.a, c.b)));
            })
            .run_headless_with(12, |ctx| {
                let zone = Collider::circle(100.0).sensor();
                ctx.world.spawn((Transform2D::default(), RigidBody::fixed(), zone));
                let ball = (Transform2D::default(), RigidBody::dynamic(), Collider::circle(5.0));
                ids.set(Some(ctx.world.spawn(ball)));
            });
        let (started, stopped) = &*heard.borrow();
        assert_eq!((started.len(), stopped.len()), (1, stops), "{what}");
        if let Some(&(a, b)) = stopped.first() {
            let e = ids.get().unwrap();
            assert!(a == e || b == e, "{what}: the id it had");
        }
    }
}

/// Nothing is dynamic here: a top-down hero that a system moves walks
/// through a coin that stays put and one that is carried around.
#[test]
fn a_kinematic_body_sets_off_fixed_and_kinematic_sensors_once() {
    #[derive(Component)]
    struct Hero;
    for coin in [RigidBody::fixed(), RigidBody::kinematic()] {
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = heard.clone();
        Game::new("t", 1, 1)
            .sim_system(|ctx: &mut Ctx| {
                ctx.world
                    .query::<(&mut Transform2D, &Hero)>()
                    .for_each(|(t, _)| t.position.x += 5.0);
            })
            .physics(Vec2::ZERO)
            .sim_system(move |ctx: &mut Ctx| {
                let mut log = log.borrow_mut();
                log.extend(
                    ctx.events
                        .read::<CollisionStarted>()
                        .iter()
                        .map(|c| ("start", c.sensor)),
                );
                log.extend(ctx.events.read::<CollisionStopped>().iter().map(|c| ("stop", c.sensor)));
            })
            .run_headless_with(60, move |ctx| {
                let hero = (RigidBody::kinematic(), Collider::circle(10.0));
                ctx.world
                    .spawn((Transform2D::at(vec2(-100.0, 0.0)), hero.0, hero.1, Hero));
                ctx.world
                    .spawn((Transform2D::default(), coin, Collider::circle(8.0).sensor()));
                // A solid wall in the way of a kinematic body says nothing.
                let wall = Collider::rect(vec2(20.0, 20.0));
                ctx.world
                    .spawn((Transform2D::at(vec2(100.0, 0.0)), RigidBody::fixed(), wall));
            });
        assert_eq!(*heard.borrow(), [("start", true), ("stop", true)], "{coin:?}");
    }
}

#[test]
fn a_body_has_its_own_mass_and_center_and_spins_when_pushed_at_its_edge() {
    let mut world = Game::new("t", 1, 1)
        .physics(Vec2::ZERO)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 2 {
                return;
            }
            let mut found = Vec::new();
            ctx.world
                .query::<(Entity, &RigidBody)>()
                .for_each(|(e, body)| found.push((e, body.mass.is_some())));
            for (e, own) in found {
                assert_eq!(ctx.physics.mass(e), Some(if own { 50.0 } else { 400.0 }));
                assert!(ctx.physics.apply_impulse_at(e, vec2(0.0, 500.0), vec2(10.0, 0.0)));
                // The speed at a point is the body's and its spin's.
                let speed = |x: f32| ctx.physics.velocity_at(e, vec2(x, 0.0)).unwrap().y;
                let center = if own { 10.0 } else { 0.0 };
                assert!((speed(center) - 500.0 / if own { 50.0 } else { 400.0 }).abs() < 1e-3);
                assert_eq!(
                    speed(10.0) > speed(0.0) + 0.1,
                    !own,
                    "pushed at its center it doesn't spin"
                );
            }
        })
        .run_headless_with(4, |ctx| {
            let crate_ = Collider::rect(vec2(20.0, 20.0)).layer("ghost");
            let own = RigidBody::dynamic().mass(50.0).center_of_mass(vec2(10.0, 0.0));
            for body in [RigidBody::dynamic(), own] {
                ctx.world.spawn((Transform2D::default(), body, crate_));
            }
            let layers = CollisionLayers::new(["ghost"]).ignore("ghost", "ghost");
            ctx.world.insert_resource(layers);
        });
    world.query::<(&RigidBody, &Velocity)>().for_each(|(body, v)| {
        assert_eq!(v.angular.abs() > 0.01, body.mass.is_none(), "{v:?}");
    });
}

/// How far a crate goes with a platform that goes `way` in two seconds, moved
/// by its transform.
#[test]
fn a_platform_moved_by_its_transform_carries_a_crate() {
    #[derive(Clone, Copy, Component)]
    struct Platform(Vec2);
    for way in [vec2(120.0, 0.0), vec2(0.0, 120.0), vec2(0.0, -120.0)] {
        let mut world = Game::new("t", 1, 1)
            .physics(vec2(0.0, 980.0))
            .sim_system(move |ctx: &mut Ctx| {
                // It rests for a second first: a sleeping crate wakes up.
                let gone = ((ctx.time.sim_time() as f32 - 1.0) / 2.0).clamp(0.0, 1.0);
                ctx.world
                    .query::<(&Platform, &mut Transform2D)>()
                    .for_each(|(p, t)| t.position = p.0 + way * gone);
            })
            .run_headless_with(200, move |ctx| {
                let at = vec2(0.0, 100.0);
                ctx.world.spawn((
                    Transform2D::at(at),
                    Platform(at),
                    RigidBody::kinematic(),
                    Collider::rect(vec2(80.0, 10.0)),
                ));
                ctx.world.spawn((
                    Transform2D::at(vec2(0.0, 85.0)),
                    RigidBody::dynamic(),
                    Collider::rect(vec2(20.0, 20.0)),
                ));
            });
        let mut found = [Vec2::ZERO; 2];
        world
            .query::<(&Transform2D, Option<&Platform>, &Velocity)>()
            .for_each(|(t, p, v)| {
                found[usize::from(p.is_none())] = t.position;
                assert!(v.linear.length() < 1.0, "all is at rest at the end");
            });
        assert_eq!(found[0], vec2(0.0, 100.0) + way, "exactly where it was put");
        let gone = found[1] - vec2(0.0, 85.0);
        assert!((gone - way).length() < 12.0, "{way}: the crate went {gone}");
    }
}
