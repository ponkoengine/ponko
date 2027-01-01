//! Lockstep: joining a running game, leaving it, and what a join costs.
//!
//! Whole headless games over the in-memory loopback, one thread per peer.
//! The protocol's corner cases (loss, reordering, damage, rejoining) are
//! pinned with a simulated clock in `crates/ponko_net/src/lockstep_conformance.rs`.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ponko::net::{JoinStats, Lockstep, LockstepState, PlayerChange};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// A unit a player's input made; it walks by seeded randomness.
#[derive(Serialize, Deserialize, Clone, Copy, Component)]
struct Unit {
    owner: u32,
    x: f32,
    age: u32,
}

/// Static bulk: a world of this many entities is what a joiner downloads.
#[derive(Serialize, Deserialize, Clone, Copy, Component)]
struct Rock {
    at: Vec2,
    kind: u32,
}

/// On an entity that is gone long before anyone joins, and in no save.
#[derive(Clone, Copy, Component)]
struct Spark;

/// Every peer's view of one run.
#[derive(Default)]
struct Seen {
    /// The world's hash at the end tick, per endpoint.
    hashes: Vec<Option<u64>>,
    /// Per endpoint: (tick, change).
    changes: Vec<Vec<(u64, PlayerChange)>>,
    /// Per endpoint: the longest wall time between two ticks before the
    /// joiner came, and after.
    longest_gap: Vec<(Duration, Duration)>,
    stats: Vec<Option<JoinStats>>,
    /// The joiner was started.
    joining: bool,
}

/// One input byte per player per tick; one in four spawns a unit, every
/// second of them through the commands, whose ids must agree too.
fn play_along(ctx: &mut Ctx) {
    let byte = (ctx.time.sim_tick() as usize * 7 + ctx.net.lockstep.player() * 13) as u8;
    ctx.net.lockstep.set_input(&byte);
}

fn walk(ctx: &mut Ctx) {
    // Components the joiner's world never holds an entity of.
    if ctx.time.sim_tick() == 0 {
        ctx.world.spawn((Spark, Lifetime::seconds(0.05)));
    }
    for p in 0..ctx.net.lockstep.players() {
        if let Some(b) = ctx.net.lockstep.input::<u8>(p)
            && b % 4 == 0
        {
            let unit = Unit {
                owner: p as u32,
                x: f32::from(b),
                age: 0,
            };
            if b % 8 == 0 {
                ctx.commands.spawn((unit,));
            } else {
                ctx.world.spawn((unit,));
            }
        }
    }
    let random = ctx.random();
    let mut old = Vec::new();
    for (e, u) in ctx.world.query::<(Entity, &mut Unit)>().iter() {
        u.x += random.of(e).range(-1.0, 1.0);
        u.age += 1;
        if u.age > 90 {
            old.push(e);
        }
    }
    for e in old {
        ctx.world.despawn(e);
    }
}

/// Runs `endpoint` with `net` until its tick `end`, paced to `hz` from
/// `start` (a peer catching up runs flat out), recording into `seen`.
#[allow(clippy::too_many_arguments)]
fn peer(
    endpoint: usize,
    net: Lockstep,
    end: u64,
    hz: f64,
    rocks: usize,
    start: Instant,
    progress: Arc<AtomicU64>,
    seen: Arc<Mutex<Seen>>,
) {
    let last = Arc::new(Mutex::new(None::<Instant>));
    let seen2 = seen.clone();
    let world = Game::new("join", 1, 1)
        .lockstep(net)
        .sim_system(play_along)
        .sim_system(walk)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            if endpoint == 0 {
                progress.store(tick, Ordering::Relaxed);
            }
            let mut s = seen2.lock().unwrap();
            for &c in ctx.net.lockstep.player_changes() {
                s.changes[endpoint].push((tick, c));
            }
            // How long the players already in waited between ticks.
            let now = Instant::now();
            let mut last = last.lock().unwrap();
            if let Some(before) = *last
                && endpoint < 2
            {
                let joining = s.joining;
                let (quiet, join) = &mut s.longest_gap[endpoint];
                let gap = if joining { join } else { quiet };
                *gap = (*gap).max(now - before);
            }
            *last = Some(now);
            if tick + 1 == end {
                s.hashes[endpoint] = Some(ponko::reflect::world_hash(&ctx.world));
                s.stats[endpoint] = ctx.net.lockstep.join_stats();
                ctx.quit();
                return;
            }
            drop(s);
            drop(last);
            // Real time for the players who are in; none for a catch-up.
            let due = start + Duration::from_secs_f64((tick + 1) as f64 / hz);
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            }
        })
        .run_headless_with(u64::MAX, |ctx| {
            ctx.world.reflect::<Unit>();
            ctx.world.reflect::<Rock>();
            let mut rng = ctx.random().stream(3);
            ctx.world.spawn_batch((0..rocks).map(|i| {
                (Rock {
                    at: vec2(rng.range(0.0, 1000.0), rng.range(0.0, 1000.0)),
                    kind: i as u32 % 5,
                },)
            }));
        });
    let _ = world;
}

/// Two players run `end` ticks at `hz`; a third joins once the host is at
/// tick `join_at`.
fn run(end: u64, join_at: u64, hz: f64, rocks: usize) -> Seen {
    let mut nets = Lockstep::loopback(3);
    let joiner = nets.pop().unwrap();
    let guest = nets.pop().unwrap();
    let host = nets.pop().unwrap().start_with(2);
    let seen = Arc::new(Mutex::new(Seen {
        hashes: vec![None; 3],
        changes: vec![Vec::new(); 3],
        longest_gap: vec![(Duration::ZERO, Duration::ZERO); 3],
        stats: vec![None; 3],
        joining: false,
    }));
    let progress = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let mut runs = Vec::new();
    for (i, net) in [host, guest].into_iter().enumerate() {
        let (progress, seen) = (progress.clone(), seen.clone());
        runs.push(thread::spawn(move || {
            peer(i, net, end, hz, rocks, start, progress, seen)
        }));
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    while progress.load(Ordering::Relaxed) < join_at {
        assert!(Instant::now() < deadline, "the host never got to tick {join_at}");
        thread::sleep(Duration::from_millis(1));
    }
    seen.lock().unwrap().joining = true;
    {
        let (progress, seen) = (progress.clone(), seen.clone());
        runs.push(thread::spawn(move || {
            peer(2, joiner, end, hz, rocks, start, progress, seen)
        }));
    }
    for r in runs {
        r.join().unwrap();
    }
    Arc::try_unwrap(seen).ok().unwrap().into_inner().unwrap()
}

#[test]
fn a_player_joins_a_running_game_and_ends_with_the_same_world() {
    let seen = run(400, 120, 600.0, 2_000);
    let hashes: Vec<u64> = seen
        .hashes
        .iter()
        .enumerate()
        .map(|(i, h)| h.unwrap_or_else(|| panic!("endpoint {i} never got to the end")))
        .collect();
    assert_eq!(hashes[0], hashes[1]);
    assert_eq!(hashes[0], hashes[2], "the joiner ended with another world");
    // Everyone saw the join in the same tick; the joiner from its own
    // first tick on.
    let joined = |i: usize| {
        seen.changes[i]
            .iter()
            .find(|(_, c)| *c == PlayerChange::Joined(2))
            .map(|&(t, _)| t)
    };
    assert_eq!(joined(0), joined(1));
    assert!(
        joined(0).is_some_and(|t| t > 120),
        "changes {:?}, stats {:?}",
        seen.changes,
        seen.stats
    );
    assert_eq!(joined(2), joined(0));
    let stats = seen.stats[2].expect("the joiner's stats");
    assert!(stats.tick >= 120 && stats.bytes > 0, "{stats:?}");
}

#[test]
fn a_join_that_fails_leaves_the_slot_to_the_next_one() {
    /// A joiner whose game isn't the host's.
    struct Other;
    impl ponko::net::JoinState for Other {
        fn capture(&mut self, _: &World, _: &mut Vec<u8>) {}
        fn restore(&mut self, _: &mut World, _: &[u8]) -> Result<(), Error> {
            Ok(())
        }
    }
    let ticks = |net: Lockstep, ticks: u64| {
        let ran = Arc::new(AtomicU64::new(0));
        let count = ran.clone();
        Game::new("join", 1, 1)
            .lockstep(net)
            .sim_system(move |ctx: &mut Ctx| {
                if count.fetch_add(1, Ordering::Relaxed) + 1 == ticks {
                    ctx.quit();
                }
                thread::sleep(Duration::from_millis(1));
            })
            .run_headless(u64::MAX);
        ran.load(Ordering::Relaxed)
    };
    let host = Lockstep::host("127.0.0.1:0", 2).unwrap().start_with(1);
    let at = host.local_addr().unwrap();
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = done.clone();
    let (running, started) = std::sync::mpsc::channel();
    let host = thread::spawn(move || {
        Game::new("join", 1, 1)
            .lockstep(host)
            .sim_system(move |ctx: &mut Ctx| {
                let _ = running.send(());
                if stop.load(Ordering::Relaxed) {
                    ctx.quit();
                }
                thread::sleep(Duration::from_millis(1));
            })
            .run_headless(u64::MAX);
    });
    // Who asks before the host's first tick starts with it and needs no state.
    started.recv().unwrap();
    assert_eq!(
        ticks(Lockstep::join(at).unwrap().join_state(Other), 20),
        0,
        "it can't play"
    );
    // There is one slot, and a silent player keeps it for ten seconds.
    assert_eq!(ticks(Lockstep::join(at).unwrap(), 20), 20);
    done.store(true, Ordering::Relaxed);
    host.join().unwrap();
}

#[test]
fn net_state_says_running_for_a_session_started_early() {
    let mut nets = Lockstep::loopback(3);
    let host = nets.remove(0).start_with(1);
    let world = Game::new("alone", 1, 1)
        .lockstep(host)
        .sim_system(play_along)
        .sim_system(|ctx: &mut Ctx| {
            assert_eq!(ctx.net.lockstep.state(), LockstepState::Running);
            assert!(ctx.net.lockstep.is_present(0) && !ctx.net.lockstep.is_present(1));
        })
        .run_headless(30);
    let _ = world;
}

/// What a join costs, in a release build:
/// `cargo test --release --test net_join -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement; run it in release"]
fn join_cost() {
    for rocks in [10_000, 1_000_000] {
        let hz = 60.0;
        let seen = run(60 * 20, 60 * 3, hz, rocks);
        assert_eq!(
            seen.hashes[0], seen.hashes[2],
            "{rocks}: the joiner ended with another world"
        );
        let host = seen.stats[0].expect("host stats");
        let joiner = seen.stats[2].expect("joiner stats");
        let tick = Duration::from_secs_f64(1.0 / hz);
        // Where the capture's game-thread time goes, on the same world.
        let mut world = World::new();
        world.reflect::<Rock>();
        world.spawn_batch((0..rocks).map(|i| {
            (Rock {
                at: vec2(i as f32, 0.0),
                kind: i as u32 % 5,
            },)
        }));
        let t = Instant::now();
        let _ = ponko::reflect::WorldHashParts::of(&world);
        let hash = t.elapsed();
        let t = Instant::now();
        let save = world.save().unwrap();
        let saved = t.elapsed();
        let t = Instant::now();
        let mut arrangement = Vec::new();
        world.save_arrangement(&mut arrangement);
        let arranged = t.elapsed();
        drop(save);
        println!(
            "{rocks} entities, capture parts: hash {hash:.2?}, world save {saved:.2?}, arrangement {arranged:.2?} ({} KiB)",
            arrangement.len() / 1024
        );
        println!(
            "{rocks} entities: state {} KiB; host capture {:.2?} (game thread), encode {:.2?} (job); \
             joiner download {:.2?}, load {:.2?}, catch-up {:.2?} for {} ticks; \
             longest tick gap before / during and after the join: host {:.2?} / {:.2?}, \
             guest {:.2?} / {:.2?} (a tick is {tick:.2?})",
            joiner.bytes / 1024,
            host.capture,
            host.encode,
            joiner.download,
            joiner.load,
            joiner.catch_up,
            joiner.catch_up_ticks,
            seen.longest_gap[0].0,
            seen.longest_gap[0].1,
            seen.longest_gap[1].0,
            seen.longest_gap[1].1,
        );
    }
}
