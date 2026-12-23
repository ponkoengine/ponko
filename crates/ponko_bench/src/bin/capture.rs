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
use ponko::reflect::NotSaved;
use ponko::reflect::{SaveFormat, WorldCapture, WorldHashParts};
use ponko::streaming::Job;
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

fn bench(ctx: &mut Ctx, n: usize, dir: &std::path::Path) {
    let threads = rayon::current_num_threads();
    ctx.world = world(n);
    println!(
        "\n## {n} entities, {} archetypes, {threads} threads, {RUNS} runs each",
        ctx.world
            .raw_ref()
            .archetypes()
            .iter()
            .filter(|a| !a.is_empty())
            .count()
    );

    header("Stages of today's capture (all on the game thread unless noted)");
    let (m, f, save) = time(|| ctx.world.save().unwrap());
    row("World::save (reflected JSON values)", (m, f));
    let (m, f, _) = time(|| WorldHashParts::of(&ctx.world));
    row("WorldHashParts::of (join capture)", (m, f));
    let (m, f, arrangement) = time(|| {
        let mut out = Vec::new();
        ctx.world.save_arrangement(&mut out);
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
    let (m, f, _) = time(|| drop(ctx.world.save().unwrap()));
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
    ctx.world.save_snapshot(&mut snapshot).expect("cloneable");
    row("World::save_snapshot, first (allocates)", (t.elapsed(), t.elapsed()));
    let (m, f, ()) = time(|| ctx.world.save_snapshot(&mut snapshot).expect("cloneable"));
    row("World::save_snapshot, again (memory reused)", (m, f));
    println!(
        "\nsnapshot {:.1} MiB (every component)",
        snapshot.heap_bytes() as f64 / 1048576.0
    );
    drop(snapshot);

    header("After: WorldCapture (copy of the reflected columns)");
    let (m, f, _) = time(|| {
        let mut capture = WorldCapture::new();
        capture.capture(&ctx.world);
        capture
    });
    row("WorldCapture::capture, new capture (join: the pause)", (m, f));
    let mut capture = WorldCapture::new();
    capture.capture(&ctx.world);
    let (m, f, ()) = time(|| capture.capture(&ctx.world));
    row("WorldCapture::capture, reused (autosave: the pause)", (m, f));
    assert!(capture.uncopied().is_none());
    // The rest runs on a job, as the engine runs it: in the job pool.
    let capture = std::sync::Arc::new(capture);
    let on_job = |f: fn(&WorldCapture)| {
        let c = std::sync::Arc::clone(&capture);
        time(move || {
            let c = std::sync::Arc::clone(&c);
            Job::spawn(move || {
                let t = Instant::now();
                f(&c);
                t.elapsed()
            })
            .wait()
        })
        .2
    };
    let mut job_rows = Vec::new();
    for (what, f) in [
        (
            "capture.save(), job thread",
            (|c: &WorldCapture| drop(c.save().unwrap())) as fn(&WorldCapture),
        ),
        ("capture.hash_parts(), job thread", |c: &WorldCapture| {
            drop(c.hash_parts())
        }),
        ("capture.save_arrangement(), job thread", |c: &WorldCapture| {
            let mut out = Vec::new();
            c.save_arrangement(&mut out);
        }),
    ] {
        let mut times: Vec<Duration> = (0..RUNS).map(|_| on_job(f)).collect();
        times.sort();
        job_rows.push((what, (times[RUNS / 2], times[0])));
    }
    for (what, t) in job_rows {
        row(what, t);
    }
    drop(capture);

    header("The game thread's pause, before and after");
    ctx.storage.set_save_format(SaveFormat::Binary);
    let (m, f, ()) = time(|| drop(ctx.world.save().unwrap()));
    row("before: background save (World::save on the game thread)", (m, f));
    let (m, f, ()) = time(|| {
        drop(ctx.world.save().unwrap());
        drop(WorldHashParts::of(&ctx.world));
        let mut out = Vec::new();
        ctx.world.save_arrangement(&mut out);
    });
    row("before: lockstep join capture (save + hash + arrangement)", (m, f));
    let (mut calls, mut written) = (Vec::new(), Vec::new());
    for _ in 0..RUNS {
        let start = Instant::now();
        let job = ctx.save_world_in_background("slot").expect("started");
        calls.push(start.elapsed());
        job.wait().expect("written");
        written.push(start.elapsed());
    }
    calls.sort();
    written.sort();
    row("after: save_world_in_background, the call", (calls[RUNS / 2], calls[0]));
    row("after: ... until the file is written", (written[RUNS / 2], written[0]));
    let (m, f, _) = time(|| {
        let mut capture = WorldCapture::new();
        capture.capture(&ctx.world);
        capture
    });
    row("after: lockstep join capture (a new WorldCapture)", (m, f));

    // What the game feels while a save runs: one pass over every
    // health, alone and while background saves are on their way.
    header("A game pass (every Health + 1) while saving");
    let pass = |w: &mut World| {
        let t = Instant::now();
        w.query::<&mut Health>().for_each(|h| h.current += 1.0);
        t.elapsed()
    };
    let mut idle: Vec<Duration> = (0..20).map(|_| pass(&mut ctx.world)).collect();
    idle.sort();
    let mut busy = Vec::new();
    for _ in 0..3 {
        let job = ctx.save_world_in_background("slot").expect("started");
        while ctx.storage.is_saving() {
            busy.push(pass(&mut ctx.world));
        }
        job.wait().expect("written");
    }
    busy.sort();
    row("pass, nothing saving", (idle[idle.len() / 2], idle[0]));
    row(
        &format!("pass, background save running ({} passes)", busy.len()),
        (busy[busy.len() / 2], busy[0]),
    );
    // The tail says whether anything on the game thread waited for the
    // save. The control runs the same passes beside as many threads as the
    // save uses, spinning: what the OS alone takes from the game thread.
    let spinners = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).max(1);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut control = Vec::new();
    std::thread::scope(|s| {
        for _ in 0..spinners {
            s.spawn(|| {
                let mut x = 0u64;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(1));
                }
            });
        }
        let start = Instant::now();
        while control.len() < busy.len() && start.elapsed() < Duration::from_secs(10) {
            control.push(pass(&mut ctx.world));
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    control.sort();
    let tail = |what: &str, v: &[Duration]| {
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize].as_secs_f64() * 1e3;
        println!(
            "{what}: p99 {:.2} ms, p99.9 {:.2} ms, worst {:.2} ms ({} passes)",
            at(0.99),
            at(0.999),
            at(1.0),
            v.len()
        );
    };
    println!();
    tail("passes while saving", &busy);
    tail(&format!("control, {spinners} threads spinning"), &control);
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("entity count"))
        .collect();
    let sizes = if sizes.is_empty() {
        vec![100_000, 1_000_000]
    } else {
        sizes
    };
    let dir = std::env::temp_dir().join(format!("ponko-bench-capture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    for n in sizes {
        Game::new("capture", 1, 1)
            .data_dir(&dir)
            .run_headless_with(0, |ctx| bench(ctx, n, &dir));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
