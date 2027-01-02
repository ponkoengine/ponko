//! With the feature `physics-parallel` the physics step runs on several
//! threads: the same world and the same events in the same order, however many
//! there are. `tests/same_everywhere.rs` holds the results of one thread
//! without the feature, and passes with it too.
#![cfg(all(feature = "physics", feature = "physics3d", feature = "physics-parallel"))]

use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use ponko::collision::{CollisionStarted, CollisionStopped};
use ponko::prelude::*;
use ponko::reflect::world_hash;
use ponko::{d2, d3};

const TICKS: u64 = 600;
const BODIES: usize = 1500;

/// A game and what fills its world.
type Play = (Game, fn(&mut Ctx));

/// What happened: who touched whom when, and the world at the end.
#[derive(PartialEq, Default, Clone, Debug)]
struct Course {
    events: Vec<(u64, u64, u64, bool)>,
    hash: u64,
}

/// Runs what `game` makes with `threads` of them.
fn with(threads: usize, game: fn() -> Play) -> Course {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
    pool.expect("threads").install(|| {
        let (game, setup) = game();
        let events: Arc<Mutex<Vec<_>>> = Arc::default();
        let log = events.clone();
        let world = game
            .sim_system(move |ctx: &mut Ctx| {
                let (tick, mut log) = (ctx.time.sim_tick(), log.lock().expect("one thread"));
                let started = ctx.events.read::<CollisionStarted>();
                log.extend(started.iter().map(|c| (tick, c.a.to_bits(), c.b.to_bits(), true)));
                let stopped = ctx.events.read::<CollisionStopped>();
                log.extend(stopped.iter().map(|c| (tick, c.a.to_bits(), c.b.to_bits(), false)));
            })
            .run_headless_with(TICKS, setup);
        let events = events.lock().expect("one thread").clone();
        Course {
            events,
            hash: world_hash(&world),
        }
    })
}

fn the_same_on_any_number(game: fn() -> Play) {
    let one = with(1, game);
    assert!(one.events.len() > BODIES, "they do touch: {}", one.events.len());
    for threads in [4, 14] {
        let many = with(threads, game);
        // Not `assert_eq`: it would print thousands of events.
        let first = one.events.iter().zip(&many.events).position(|(a, b)| a != b);
        assert_eq!(first, None, "the first other event with {threads} threads");
        assert_eq!(many.events.len(), one.events.len(), "{threads} threads");
        assert_eq!(many.hash, one.hash, "{threads} threads");
    }
}

/// Crates and balls that fall through one-way planks and a sensor into a pit,
/// some on ropes.
fn flat() -> Play {
    (Game::new("flat", 1, 1).physics(vec2(0.0, 980.0)), |ctx| {
        for (at, size) in [
            (vec2(0.0, 300.0), vec2(700.0, 20.0)),
            (vec2(-340.0, -200.0), vec2(20.0, 1000.0)),
            (vec2(340.0, -200.0), vec2(20.0, 1000.0)),
        ] {
            let wall = (d2::Transform::at(at), d2::RigidBody::fixed(), d2::Collider::rect(size));
            ctx.world.spawn(wall);
        }
        for i in 0..8 {
            let at = vec2(i as f32 * 80.0 - 280.0, 120.0);
            let plank = d2::Collider::rect(vec2(50.0, 6.0)).one_way(Vec2::NEG_Y);
            ctx.world.spawn((d2::Transform::at(at), d2::RigidBody::fixed(), plank));
        }
        let light = d2::Collider::rect(vec2(660.0, 20.0)).sensor();
        ctx.world.spawn((d2::Transform::at(vec2(0.0, 0.0)), light));
        let mut last = None;
        for i in 0..BODIES {
            let (x, y) = ((i % 50) as f32, (i / 50) as f32);
            let at = vec2(x * 12.6 - 310.0 + y % 3.0, -40.0 - y * 12.0);
            let shape = if i % 3 == 0 {
                d2::Collider::circle(5.0)
            } else {
                d2::Collider::rect(vec2(10.0, 9.0)).restitution(0.3)
            };
            let body = (d2::Transform::at(at), d2::RigidBody::dynamic(), shape);
            let e = ctx.world.spawn(body);
            if let Some(last) = last.filter(|_| i % 10 == 1) {
                ctx.world.spawn((d2::Joint::rope(last, e, 30.0),));
            }
            last = Some(e);
        }
    })
}

/// The same in 3D, with a belt, and a hook that makes some things slide.
fn deep() -> Play {
    (Game::new("deep", 1, 1).physics3d(vec3(0.0, -9.81, 0.0)), |ctx| {
        for (at, size) in [
            (vec3(0.0, -0.5, 0.0), vec3(12.0, 1.0, 12.0)),
            (vec3(-5.5, 10.0, 0.0), vec3(1.0, 20.0, 12.0)),
            (vec3(5.5, 10.0, 0.0), vec3(1.0, 20.0, 12.0)),
            (vec3(0.0, 10.0, -5.5), vec3(12.0, 20.0, 1.0)),
            (vec3(0.0, 10.0, 5.5), vec3(12.0, 20.0, 1.0)),
        ] {
            let wall = d3::Collider::cuboid(size);
            ctx.world.spawn((d3::Transform::at(at), d3::RigidBody::fixed(), wall));
        }
        let belt = (
            d3::Transform::at(vec3(0.0, 0.1, 0.0)),
            d3::RigidBody::fixed(),
            d3::Collider::cuboid(vec3(3.0, 0.2, 3.0)),
            d3::ContactModifier::conveyor(vec3(1.0, 0.0, 0.5)),
        );
        ctx.world.spawn(belt);
        let light = d3::Collider::cuboid(vec3(9.0, 0.5, 9.0)).sensor();
        ctx.world.spawn((d3::Transform::at(vec3(0.0, 1.0, 0.0)), light));

        // A hook is called on the thread that steps, whoever does the rest.
        let here: ThreadId = std::thread::current().id();
        ctx.physics3d.set_contact_hook(move |pair| {
            assert_eq!(std::thread::current().id(), here);
            pair.set_friction(0.0);
        });
        let mut last = None;
        for i in 0..BODIES {
            let (x, y, z) = ((i % 12) as f32, (i / 144) as f32, (i / 12 % 12) as f32);
            let at = vec3(x * 0.8 - 4.4 + y % 2.0 * 0.1, 1.6 + y * 0.7, z * 0.8 - 4.4);
            let shape = if i % 3 == 0 {
                d3::Collider::sphere(0.25)
            } else {
                d3::Collider::cuboid(vec3(0.5, 0.45, 0.5))
            };
            let e = ctx
                .world
                .spawn((d3::Transform::at(at), d3::RigidBody::dynamic(), shape));
            if i % 7 == 0 {
                ctx.world.insert(e, d3::ContactModifier::hook());
            }
            if let Some(last) = last.filter(|_| i % 10 == 1) {
                ctx.world.spawn((d3::Joint::rope(last, e, 1.2),));
            }
            last = Some(e);
        }
    })
}

#[test]
fn a_heap_in_2d_falls_the_same_on_any_number_of_threads() {
    the_same_on_any_number(flat);
}

#[test]
fn a_heap_in_3d_falls_the_same_on_any_number_of_threads() {
    the_same_on_any_number(deep);
}
