//! Capturing a large world for a save or a lockstep join, split by stage:
//! what the game thread pays (the pause) and what runs on another thread.
//!
//! Run with: `cargo run --release -p ponko_bench --bin capture [-- entities...]`
//! (default: 100000 and 1000000).
//!
//! The world, a mix with several archetypes: every entity has a
//! `Transform2D` and a `Health`; half a `Velocity`; a third a `Mind` (an
//! enum); a quarter a `Name` (a `String`); an eighth an `Inventory` (a
//! `Vec`); half a `Cache` the game doesn't save (not reflected); 1% are
//! `NotSaved`. One reflected resource. Each step runs `RUNS` times; the
//! table shows the median and the fastest run.
use std::time::{Duration, Instant};

use ponko::prelude::*;
use ponko::reflect::{SaveFormat, WorldHashParts};
use ponko::reflect::NotSaved;
use serde::{Deserialize, Serialize};

const RUNS: usize = 5;

#[derive(Serialize, Deserialize, Component, Clone)]
struct Health {
    current: f32,
    max: f32,
}

#[derive(Serialize, Deserialize, Component, Clone)]
struct Velocity {
    v: [f32; 2],
}

#[derive(Serialize, Deserialize, Component, Clone)]
enum Mind {
    Idle,
    Walk { to: [f32; 2] },
    Fight(u32),
}

#[derive(Serialize, Deserialize, Component, Clone)]
struct Name(String);

#[derive(Serialize, Deserialize, Component, Clone)]
struct Inventory(Vec<u32>);

/// Per-entity state the game rebuilds and never saves (never read here).
#[derive(Component, Clone)]
struct Cache(#[allow(dead_code)] [f32; 8]);

#[derive(Serialize, Deserialize, Clone)]
struct Clock {
    day: u32,
}

fn world(n: usize) -> World {
    let mut w = World::new();
    w.reflect::<ponko::d2::Transform>();
    w.reflect::<Health>();
    w.reflect::<Velocity>();
    w.reflect::<Mind>();
    w.reflect::<Name>();
    w.reflect::<Inventory>();
    w.reflect_resource::<Clock>();
    w.insert_resource(Clock { day: 3 });
    for i in 0..n {
        let f = i as f32;
        let e = w.spawn((
            ponko::d2::Transform::at(vec2(f * 0.37 % 1000.0, f * 1.13 % 700.0)),
            Health {
                current: (i % 100) as f32,
                max: 100.0,
            },
        ));
        if i % 2 == 0 {
            w.insert(e, Velocity { v: [f.sin(), f.cos()] });
            w.insert(e, Cache([f; 8]));
        }
        if i % 3 == 0 {
            let mind = match i % 9 {
                0 => Mind::Idle,
                3 => Mind::Walk { to: [f, -f] },
                _ => Mind::Fight(i as u32),
            };
            w.insert(e, mind);
        }
        if i % 4 == 0 {
            w.insert(e, Name(format!("unit {i}")));
        }
        if i % 8 == 0 {
            w.insert(e, Inventory(vec![i as u32, 7, 9]));
        }
        if i % 100 == 0 {
            w.insert(e, NotSaved);
        }
    }
    w
}

/// Median and fastest of `RUNS` runs of `f`; the last run's result.
fn time<R>(mut f: impl FnMut() -> R) -> (Duration, Duration, R) {
    let mut times = Vec::with_capacity(RUNS);
    let mut last = None;
    for _ in 0..RUNS {
        // Freed outside the timing.
        drop(last.take());
        let t = Instant::now();
        let r = f();
        times.push(t.elapsed());
        last = Some(r);
    }
    times.sort();
    (times[RUNS / 2], times[0], last.expect("RUNS > 0"))
}

fn row(what: &str, (median, min): (Duration, Duration)) {
    println!(
        "| {what:<58} | {:>9.2} | {:>9.2} |",
        median.as_secs_f64() * 1e3,
        min.as_secs_f64() * 1e3
    );
}

fn header(title: &str) {
    println!("\n{title}\n");
    println!("| {:<58} | {:>9} | {:>9} |", "stage", "median ms", "min ms");
    println!("|{:-<60}|{:->11}|{:->11}|", "", "", "");
}

fn bench(n: usize, dir: &std::path::Path) {
    let threads = rayon::current_num_threads();
    let mut w = world(n);
    println!(
        "\n## {n} entities, {} archetypes, {threads} threads, {RUNS} runs each",
        w.raw_ref().archetypes().iter().filter(|a| !a.is_empty()).count()
    );

    header("Stages of today's capture (all on the game thread unless noted)");
    let (m, f, save) = time(|| w.save());
    row("World::save (reflected JSON values)", (m, f));
    let (m, f, _) = time(|| WorldHashParts::of(&w));
    row("WorldHashParts::of (join capture)", (m, f));
    let (m, f, arrangement) = time(|| {
        let mut out = Vec::new();
        w.save_arrangement(&mut out);
        out
    });
    row("World::save_arrangement (join capture)", (m, f));
    let (m, f, bytes) = time(|| SaveFormat::Binary.encode(&save));
    row("encode binary (MessagePack + LZ4), job thread", (m, f));
    let file = dir.join("slot.save");
    let (m, f, ()) = time(|| {
        let tmp = dir.join("slot.save.tmp");
        std::fs::write(&tmp, &bytes).expect("write");
        std::fs::rename(&tmp, &file).expect("rename");
    });
    row("write file (write + rename), job thread", (m, f));
    let (m, f, _) = time(|| drop(w.save()));
    row("World::save and free it", (m, f));
    println!(
        "\nsave {:.1} MiB binary, arrangement {:.1} MiB",
        bytes.len() as f64 / 1048576.0,
        arrangement.len() as f64 / 1048576.0
    );
    drop((save, bytes));

    header("Candidate: a column copy of archetype storage");
    let mut snapshot = ponko::ecs_core::WorldSnapshot::new();
    let t = Instant::now();
    w.save_snapshot(&mut snapshot).expect("cloneable");
    row("World::save_snapshot, first (allocates)", (t.elapsed(), t.elapsed()));
    let (m, f, ()) = time(|| w.save_snapshot(&mut snapshot).expect("cloneable"));
    row("World::save_snapshot, again (memory reused)", (m, f));
    println!("\nsnapshot {:.1} MiB", snapshot.heap_bytes() as f64 / 1048576.0);
    let _ = &mut w;
}

fn main() {
    let sizes: Vec<usize> = std::env::args().skip(1).map(|a| a.parse().expect("entity count")).collect();
    let sizes = if sizes.is_empty() {
        vec![100_000, 1_000_000]
    } else {
        sizes
    };
    let dir = std::env::temp_dir().join(format!("ponko-bench-capture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    for n in sizes {
        bench(n, &dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
