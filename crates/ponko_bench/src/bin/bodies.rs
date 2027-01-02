//! What a tick of 2D and of 3D physics costs with N boxes falling into a pile,
//! to see from how many bodies several threads are worth it.
//!
//! Run with: cargo run --release -p ponko_bench --bin bodies [-- 10 100 1000]
//! Once as it is and once with `--features rapier-parallel`. Every run does
//! the same work tick for tick, so what is printed is the average over the
//! ticks of the fastest that each was in any run: other programs that want the
//! processor disturb some ticks of a run, rarely the same in all. The hash is the
//! world's at the end, which must not depend on threads.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ponko::prelude::*;
use ponko::{d2, d3};

const TICKS: u64 = 200;
const RUNS: usize = 25;

/// How long each tick took, and the world's hash at the end.
type Run = (Vec<Duration>, u64);

fn falling_2d(n: usize) -> Run {
    let per_row = (n as f32).sqrt().ceil() as usize * 2;
    let width = per_row as f32 * 12.0;
    measure(Game::new("bodies", 1, 1).physics(vec2(0.0, 980.0)), move |ctx| {
        let sides = [
            (0.0, 100.0, width + 40.0, 20.0),
            (-width / 2.0 - 10.0, -500.0, 20.0, 1200.0),
            (width / 2.0 + 10.0, -500.0, 20.0, 1200.0),
        ];
        for (x, y, w, h) in sides {
            let wall = d2::Collider::rect(vec2(w, h));
            ctx.world
                .spawn((d2::Transform::at(vec2(x, y)), d2::RigidBody::fixed(), wall));
        }
        for i in 0..n {
            let (x, y) = ((i % per_row) as f32, (i / per_row) as f32);
            ctx.world.spawn((
                d2::Transform::at(vec2(x * 12.0 - width / 2.0 + 6.0, -y * 12.0)),
                d2::RigidBody::dynamic(),
                d2::Collider::rect(vec2(10.0, 10.0)),
            ));
        }
    })
}

fn falling_3d(n: usize) -> Run {
    let side = ((n as f32 / 4.0).sqrt().ceil() as usize).max(1);
    let width = side as f32 * 0.6;
    measure(Game::new("bodies", 1, 1).physics3d(vec3(0.0, -9.81, 0.0)), move |ctx| {
        let (far, long) = (width / 2.0 + 0.5, width + 2.0);
        let sides = [
            (vec3(0.0, -0.5, 0.0), vec3(long, 1.0, long)),
            (vec3(-far, 10.0, 0.0), vec3(1.0, 20.0, long)),
            (vec3(far, 10.0, 0.0), vec3(1.0, 20.0, long)),
            (vec3(0.0, 10.0, -far), vec3(long, 20.0, 1.0)),
            (vec3(0.0, 10.0, far), vec3(long, 20.0, 1.0)),
        ];
        for (at, size) in sides {
            let wall = d3::Collider::cuboid(size);
            ctx.world.spawn((d3::Transform::at(at), d3::RigidBody::fixed(), wall));
        }
        for i in 0..n {
            let at = vec3(
                (i % side) as f32 * 0.6 - width / 2.0 + 0.3,
                0.5 + (i / (side * side)) as f32 * 0.6,
                (i / side % side) as f32 * 0.6 - width / 2.0 + 0.3,
            );
            ctx.world.spawn((
                d3::Transform::at(at),
                d3::RigidBody::dynamic(),
                d3::Collider::cuboid(Vec3::splat(0.5)),
            ));
        }
    })
}

fn measure(game: Game, spawn: impl FnOnce(&mut Ctx) + 'static) -> Run {
    let begun: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let log = begun.clone();
    let world = game
        .sim_system(move |_: &mut Ctx| log.lock().expect("one thread").push(Instant::now()))
        .run_headless_with(TICKS, spawn);
    let begun = begun.lock().expect("one thread");
    let ticks = begun.windows(2).map(|two| two[1] - two[0]).collect();
    (ticks, ponko::reflect::world_hash(&world))
}

fn best(falling: fn(usize) -> Run, n: usize) -> (f64, u64) {
    let (mut fastest, hash) = falling(n);
    for _ in 1..RUNS {
        let (ticks, again) = falling(n);
        assert_eq!(again, hash, "the same start, another end");
        for (fastest, tick) in fastest.iter_mut().zip(ticks) {
            *fastest = tick.min(*fastest);
        }
    }
    let all: Duration = fastest.iter().sum();
    (all.as_secs_f64() * 1000.0 / fastest.len() as f64, hash)
}

fn main() {
    let asked: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let counts = if asked.is_empty() {
        vec![10, 30, 100, 300, 1_000, 3_000, 10_000]
    } else {
        asked
    };
    println!("{} threads, ms a tick, {RUNS} runs", rayon::current_num_threads());
    println!("bodies        2D  hash 2D                 3D  hash 3D");
    for n in counts {
        let ((flat, flat_hash), (deep, deep_hash)) = (best(falling_2d, n), best(falling_3d, n));
        println!("{n:>6}  {flat:>8.4}  {flat_hash:016x}  {deep:>8.4}  {deep_hash:016x}");
    }
}
