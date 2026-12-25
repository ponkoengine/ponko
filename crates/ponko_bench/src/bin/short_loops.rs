//! Loops over a few hundred entities, as a game has them: one after a pause,
//! in which the other threads have gone to sleep. Every size runs on one core
//! (`for_each`) and on all (`par_for_each`) in turn, so both see the same
//! machine.
//!
//! `cargo run --release -p ponko_bench --bin short_loops [busy threads]`:
//! that many threads work on something else meanwhile.
use std::hint::black_box;
use std::time::{Duration, Instant};

use ponko_ecs::{Component, World};

#[derive(Component)]
struct Value(f32);

fn work(v: &mut Value, rounds: u32) {
    for _ in 0..rounds {
        v.0 = (v.0 + 1.0).sin();
    }
}

fn main() {
    let busy: usize = std::env::args().nth(1).map_or(0, |n| n.parse().expect("a number"));
    for i in 0..busy {
        std::thread::spawn(move || {
            let mut v = Value(i as f32);
            loop {
                work(&mut v, 1000);
                black_box(&v);
            }
        });
    }
    // How many rounds a microsecond is.
    let mut v = Value(1.0);
    let mut best = Duration::MAX;
    for _ in 0..4000 {
        let start = Instant::now();
        work(&mut v, 10_000);
        best = best.min(start.elapsed());
    }
    black_box(&v);
    let rounds = 10_000.0 / (best.as_nanos() as f64 / 1000.0);

    println!("| Entities | Each | One core: median, p90, mean | All cores: median, p90, mean | Median | Mean |");
    println!("|---|---|---|---|---|---|");
    let cases: [(usize, f64); 11] = [
        (50, 3.5),
        (100, 3.5),
        (200, 3.5),
        (500, 3.5),
        (1000, 3.5),
        (5000, 3.5),
        (20, 25.0),
        (300, 0.35),
        (500, 0.35),
        (2000, 0.03),
        (10_000, 0.025),
    ];
    for (rows, each) in cases {
        let rounds = (rounds * each).round().max(1.0) as u32;
        let mut world = World::new();
        world.spawn_batch((0..rows).map(|i| (Value(i as f32),)));
        let mut times = [Vec::new(), Vec::new()];
        for run in 0..500 {
            let all = run % 2;
            // The rest of the frame.
            let start = Instant::now();
            while start.elapsed() < Duration::from_micros(700) {
                std::hint::spin_loop();
            }
            let start = Instant::now();
            let mut query = world.query::<&mut Value>();
            if all == 1 {
                query.par_for_each(|v| work(v, rounds));
            } else {
                query.for_each(|v| work(v, rounds));
            }
            if run >= 20 {
                times[all].push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        let [one, all] = times.map(|mut t| {
            let mean = t.iter().sum::<f64>() / t.len() as f64;
            t.sort_by(f64::total_cmp);
            [t[t.len() / 2], t[t.len() * 9 / 10], mean]
        });
        println!(
            "| {rows} | {each} µs | {:.3}, {:.3}, {:.3} | {:.3}, {:.3}, {:.3} | {:.1}x | {:.1}x |",
            one[0],
            one[1],
            one[2],
            all[0],
            all[1],
            all[2],
            one[0] / all[0],
            one[2] / all[2]
        );
    }
}
