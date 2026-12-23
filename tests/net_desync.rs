//! Lockstep: desyncs in a game's own state (outside the ECS), their
//! reports, and resyncs that bring a player back in step.
//!
//! Whole headless games over the in-memory loopback, one thread per peer.
//! The protocol's corner cases (loss, limits, stale checks) are pinned with
//! a simulated clock in `src/net/desync_conformance.rs`.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use std::sync::atomic::{AtomicUsize, Ordering};

use ponko::net::{
    Desync, DropReason, JoinState, Lockstep, LockstepState, LoopbackLink, PlayerChange, ServeOptions, StateHash,
    StateSections,
};
use ponko::prelude::*;

/// The simulation, in a resource: cells with a hash kept up to date.
struct Field {
    cells: Vec<u32>,
    hash: u64,
}

const CELLS: usize = 64;

fn share(i: usize, v: u32) -> u64 {
    let mut z = (i as u64) << 32 | u64::from(v);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Field {
    fn new(cells: Vec<u32>) -> Field {
        let hash = cells
            .iter()
            .enumerate()
            .map(|(i, &v)| share(i, v))
            .fold(0, u64::wrapping_add);
        Field { cells, hash }
    }
    fn set(&mut self, i: usize, v: u32) {
        self.hash = self
            .hash
            .wrapping_sub(share(i, self.cells[i]))
            .wrapping_add(share(i, v));
        self.cells[i] = v;
    }
}

struct FieldHash;

impl StateHash for FieldHash {
    fn hash(&mut self, world: &World, sections: &mut StateSections) {
        sections.hash("field", world.resource::<Field>().hash);
    }
    fn dump(&mut self, world: &World, out: &mut Vec<u8>) {
        out.extend_from_slice(format!("{:?}\n", world.resource::<Field>().cells).as_bytes());
    }
}

struct FieldState;

impl JoinState for FieldState {
    fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
        for v in &world.resource::<Field>().cells {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), String> {
        let cells = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        world.insert_resource(Field::new(cells));
        Ok(())
    }
}

/// What one peer saw.
#[derive(Default)]
struct Seen {
    /// The field's hash after each tick (a tick run again overwrites it).
    hashes: BTreeMap<u64, u64>,
    desyncs: Vec<Desync>,
    resyncs: u32,
    /// The tick the last resync's state was captured before.
    resynced_from: Option<u64>,
    state: Option<LockstepState>,
    /// Its player number (endpoints join in any order).
    player: usize,
}

/// Runs a peer per session until tick `end`; peer `diverge.0` corrupts its
/// own field once, after `diverge.1` of its ticks.
fn play(nets: Vec<Lockstep>, end: u64, diverge: Option<(usize, u64)>) -> Vec<Seen> {
    let threads: Vec<_> = nets
        .into_iter()
        .enumerate()
        .map(|(i, net)| {
            thread::spawn(move || {
                let seen = Arc::new(Mutex::new(Seen::default()));
                let out = seen.clone();
                let mut ran = 0u64;
                let corrupt_at = diverge.filter(|d| d.0 == i).map(|d| d.1);
                Game::new("desync", 1, 1)
                    .lockstep(net)
                    .sim_system(|ctx: &mut Ctx| {
                        let cell = (ctx.time.sim_tick() * 7 + ctx.net.lockstep.player() as u64 * 5) % CELLS as u64;
                        ctx.net.lockstep.set_input(&(cell as u16));
                    })
                    .sim_system(move |ctx: &mut Ctx| {
                        let tick = ctx.time.sim_tick();
                        let plants: Vec<(usize, u16)> = (0..ctx.net.lockstep.players())
                            .filter_map(|p| ctx.net.lockstep.input::<u16>(p).map(|c| (p, c)))
                            .collect();
                        let field = ctx.world.resource_mut::<Field>();
                        for (p, c) in plants {
                            let c = usize::from(c) % CELLS;
                            field.set(c, field.cells[c].wrapping_add(1 + p as u32));
                        }
                        let k = tick as usize % CELLS;
                        let next = (k + 1) % CELLS;
                        field.set(next, field.cells[next].wrapping_add(field.cells[k] / 2));
                        ran += 1;
                        if Some(ran) == corrupt_at {
                            field.set(3, field.cells[3] ^ 0x100);
                        }
                        let hash = field.hash;
                        let mut s = seen.lock().unwrap();
                        s.hashes.insert(tick, hash);
                        s.desyncs.extend(ctx.net.lockstep.desyncs().iter().cloned());
                        s.resyncs = ctx.net.lockstep.resync_count();
                        if s.resyncs > 0 {
                            s.resynced_from = ctx.net.lockstep.join_stats().map(|j| j.tick);
                        }
                        s.state = Some(ctx.net.lockstep.state());
                        s.player = ctx.net.lockstep.player();
                        if tick == end {
                            ctx.quit();
                        }
                    })
                    .run_headless_with(end * 10, |ctx| {
                        ctx.world.insert_resource(Field::new(vec![0; CELLS]));
                    });
                Arc::try_unwrap(out).ok().unwrap().into_inner().unwrap()
            })
        })
        .collect();
    threads.into_iter().map(|t| t.join().unwrap()).collect()
}

/// Three loopback sessions with the field in their checks and joins.
fn sessions(resyncs: u32, reports: Option<&Path>) -> Vec<Lockstep> {
    Lockstep::loopback(3)
        .into_iter()
        .map(|n| {
            let n = n
                .checksum_every(20)
                .state_hash(FieldHash)
                .join_state(FieldState)
                .resyncs(resyncs);
            match reports {
                Some(dir) => n.desync_reports(dir),
                None => n,
            }
        })
        .collect()
}

fn report_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-net-desync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn identical_games_never_desync() {
    let dir = report_dir("identical");
    let seen = play(sessions(3, Some(&dir)), 600, None);
    for (i, s) in seen.iter().enumerate() {
        assert!(s.desyncs.is_empty(), "peer {i}: {:?}", s.desyncs);
        assert_eq!(s.resyncs, 0);
        assert_eq!(s.hashes[&600], seen[0].hashes[&600], "peer {i}");
    }
    assert!(!dir.exists(), "no reports");
}

#[test]
fn a_diverged_client_is_reported_resynced_and_back_in_step() {
    let dir = report_dir("resync");
    let seen = play(sessions(2, Some(&dir)), 600, Some((2, 150)));
    let (host, other, diverged) = (&seen[0], &seen[1], &seen[2]);
    // Found within the next check (every 20 ticks), naming the field.
    for (who, s, player) in [("host", host, diverged.player), ("the diverged player", diverged, 0)] {
        let d = s.desyncs.first().unwrap_or_else(|| panic!("{who} found nothing"));
        assert_eq!(d.player, player);
        assert_eq!(d.sections, ["field"], "{who}: {d}");
        assert!(!d.world, "{who}: the ECS world is the same");
        assert!(d.tick >= 150 && d.tick < 150 + 20 + 3, "{who}: found at {}", d.tick);
        let report = d.report.as_ref().expect("a report");
        let text = std::fs::read_to_string(report).unwrap();
        assert!(
            text.contains("game:field") && text.contains("dump of this peer"),
            "{text}"
        );
    }
    assert!(other.desyncs.is_empty(), "player 1 is in step: {:?}", other.desyncs);
    assert_eq!((diverged.resyncs, other.resyncs, host.resyncs), (1, 0, 0));
    let from = diverged.resynced_from.expect("resynced");
    // From the captured tick on, every tick has the host's field again.
    for tick in from..=600 {
        assert_eq!(diverged.hashes[&tick], host.hashes[&tick], "tick {tick}");
        assert_eq!(other.hashes[&tick], host.hashes[&tick], "tick {tick}");
    }
    assert!(seen.iter().all(|s| s.state == Some(LockstepState::Running)));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Server-ordered sessions (`Lockstep::serve`): the server is the reference.

/// What one peer of a server-ordered session saw.
#[derive(Default)]
struct Served {
    /// The field's hash after each tick (a tick run again overwrites it).
    hashes: BTreeMap<u64, u64>,
    /// Every tick whose `ctx.net.lockstep.desyncs()` wasn't empty, with them.
    desync_ticks: Vec<(u64, Vec<Desync>)>,
    resyncs: u32,
    /// The tick the last resync's state was captured before.
    resynced_from: Option<u64>,
    state: Option<LockstepState>,
    player: usize,
    players: usize,
    /// When each tick ran.
    times: Vec<(u64, std::time::Instant)>,
    /// Server: drops, with the tick; every peer: joins and leaves.
    drops: Vec<(u64, usize, DropReason)>,
    changes: Vec<(u64, PlayerChange)>,
    /// Server: per player, the resyncs it gave them, at the end.
    link_resyncs: BTreeMap<usize, u32>,
}

/// How a client of a served session misbehaves.
#[derive(Clone, Copy, Default)]
struct Fault {
    /// Corrupts its own field after this many of its ticks, and every
    /// `again` ticks after (0: once).
    corrupt_after: Option<u64>,
    again: u64,
}

const HZ: u32 = 120;

/// Runs a dedicated server and its clients (each client to its tick `end`,
/// the server until every client stopped); `faults[i]` is client `i`'s.
fn serve_play(resyncs: u32, reports: Option<&Path>, faults: &[Fault], end: u64) -> Vec<Served> {
    let clients = faults.len();
    let link = LoopbackLink::new()
        .delay(std::time::Duration::from_millis(3))
        .jitter(std::time::Duration::from_millis(3));
    let options = ServeOptions::default().with_dedicated(true).with_max_players(clients);
    let nets = Lockstep::serve_loopback(clients, options, link);
    let done = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = nets
        .into_iter()
        .enumerate()
        .map(|(i, net)| {
            let server = i == 0;
            let fault = if server { Fault::default() } else { faults[i - 1] };
            let mut net = net
                .checksum_every(20)
                .state_hash(FieldHash)
                .join_state(FieldState)
                .resyncs(resyncs);
            if let Some(dir) = reports {
                net = net.desync_reports(dir);
            }
            let done = done.clone();
            thread::spawn(move || {
                let seen = Arc::new(Mutex::new(Served::default()));
                let out = seen.clone();
                let mut ran = 0u64;
                let started = std::time::Instant::now();
                let all_done = done.clone();
                Game::new("served-desync", 1, 1)
                    .fixed_hz(HZ)
                    .lockstep(net)
                    .sim_system(|ctx: &mut Ctx| {
                        if ctx.net.lockstep.has_player() {
                            let cell = (ctx.time.sim_tick() * 7 + ctx.net.lockstep.player() as u64 * 5) % CELLS as u64;
                            ctx.net.lockstep.set_input(&(cell as u16));
                        }
                    })
                    .sim_system(move |ctx: &mut Ctx| {
                        let tick = ctx.time.sim_tick();
                        let plants: Vec<(usize, u16)> = (0..ctx.net.lockstep.players())
                            .filter_map(|p| ctx.net.lockstep.input::<u16>(p).map(|c| (p, c)))
                            .collect();
                        let field = ctx.world.resource_mut::<Field>();
                        for (p, c) in plants {
                            let c = usize::from(c) % CELLS;
                            field.set(c, field.cells[c].wrapping_add(1 + p as u32));
                        }
                        let k = tick as usize % CELLS;
                        let next = (k + 1) % CELLS;
                        field.set(next, field.cells[next].wrapping_add(field.cells[k] / 2));
                        ran += 1;
                        if let Some(at) = fault.corrupt_after
                            && (ran == at || (fault.again > 0 && ran > at && (ran - at).is_multiple_of(fault.again)))
                        {
                            field.set(3, field.cells[3] ^ 0x100);
                        }
                        let hash = field.hash;
                        let mut s = seen.lock().unwrap();
                        s.hashes.insert(tick, hash);
                        s.times.push((tick, std::time::Instant::now()));
                        if !ctx.net.lockstep.desyncs().is_empty() {
                            s.desync_ticks.push((tick, ctx.net.lockstep.desyncs().to_vec()));
                        }
                        for d in ctx.net.lockstep.drops() {
                            s.drops.push((tick, d.player, d.reason));
                        }
                        for &c in ctx.net.lockstep.player_changes() {
                            s.changes.push((tick, c));
                        }
                        s.resyncs = ctx.net.lockstep.resync_count();
                        if s.resyncs > 0 {
                            s.resynced_from = ctx.net.lockstep.join_stats().map(|j| j.tick);
                        }
                        s.state = Some(ctx.net.lockstep.state());
                        s.player = ctx.net.lockstep.player();
                        s.players = ctx.net.lockstep.players();
                        if server {
                            for p in 0..ctx.net.lockstep.players() {
                                if let Some(link) = ctx.net.lockstep.player_link(p) {
                                    s.link_resyncs.insert(p, link.resyncs);
                                }
                            }
                        }
                        let finished = if server {
                            all_done.load(Ordering::SeqCst) >= clients || started.elapsed().as_secs() > 60
                        } else {
                            tick >= end
                        };
                        if finished {
                            ctx.quit();
                        }
                    })
                    .run_headless_with(u64::MAX, |ctx| {
                        ctx.world.insert_resource(Field::new(vec![0; CELLS]));
                    });
                if !server {
                    done.fetch_add(1, Ordering::SeqCst);
                }
                Arc::try_unwrap(out).ok().unwrap().into_inner().unwrap()
            })
        })
        .collect();
    threads.into_iter().map(|t| t.join().unwrap()).collect()
}

/// How long `seen` waited between two ticks at most, while `during`.
fn longest_gap(seen: &Served, during: std::ops::RangeInclusive<std::time::Instant>) -> std::time::Duration {
    seen.times
        .windows(2)
        .filter(|w| during.contains(&w[1].1))
        .map(|w| w[1].1 - w[0].1)
        .max()
        .unwrap_or_default()
}

#[test]
fn a_served_client_that_diverges_resyncs_while_the_others_go_on() {
    let dir = report_dir("served-resync");
    let faults = [
        Fault::default(),
        Fault {
            // Past the time the joins' capture is shared: a capture of its own.
            corrupt_after: Some(330),
            ..Fault::default()
        },
        Fault::default(),
    ];
    let seen = serve_play(2, Some(&dir), &faults, 600);
    let (server, diverged) = (&seen[0], &seen[2]);
    let others = [&seen[1], &seen[3]];
    // Found on both sides within a check, naming the field and each other.
    let named = |s: &Served, player: usize| {
        assert_eq!(s.desync_ticks.len(), 1, "one tick reports it: {:?}", s.desync_ticks);
        let d = &s.desync_ticks[0].1[0];
        assert_eq!(
            (d.player, d.sections.as_slice(), d.world),
            (player, &["field".to_string()][..], false)
        );
        assert!(d.report.as_ref().is_some_and(|r| r.exists()), "{d}");
        d.tick
    };
    let at_server = named(server, diverged.player);
    let at_client = named(diverged, server.player);
    assert_eq!(at_server, at_client);
    assert!(
        diverged.players == server.player,
        "a dedicated server is past every slot"
    );
    for o in others {
        assert!(o.desync_ticks.is_empty(), "{:?}", o.desync_ticks);
        assert_eq!(o.resyncs, 0);
    }
    // It resynced once and has the server's field on every tick from the
    // capture on; its slot never went vacant.
    assert_eq!(diverged.resyncs, 1);
    assert_eq!(server.link_resyncs.get(&diverged.player), Some(&1));
    let from = diverged.resynced_from.expect("resynced");
    assert!(from > at_server, "captured after the desync");
    for (tick, hash) in diverged.hashes.range(from..) {
        if let Some(theirs) = server.hashes.get(tick) {
            assert_eq!(hash, theirs, "tick {tick}");
        }
    }
    // Its slot never went vacant. (Clients leave once they ran their last
    // tick.)
    let vacated = server
        .changes
        .iter()
        .any(|&(t, c)| t < 600 && c == PlayerChange::Left(diverged.player));
    assert!(!vacated, "{:?}", server.changes);
    // Nobody waited for it: the longest gap between two ticks while it
    // resynced, on the server and on the others.
    // From the desync until it ran its first tick from the server's state.
    let began = server.times.iter().find(|(t, _)| *t == at_server).unwrap().1;
    let back = diverged
        .times
        .iter()
        .find(|(t, at)| *t == from && *at > began)
        .map(|w| w.1)
        .unwrap();
    let gaps: Vec<_> = [server, others[0], others[1]]
        .iter()
        .map(|s| longest_gap(s, began..=back))
        .collect();
    println!("resync from tick {from}: longest gaps between ticks meanwhile (server, others): {gaps:?}");
    for gap in gaps {
        assert!(gap < std::time::Duration::from_millis(250), "{gap:?}");
    }
    assert!(seen.iter().all(|s| s.state == Some(LockstepState::Running)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_served_client_that_keeps_diverging_is_dropped_after_its_resyncs() {
    let faults = [
        Fault::default(),
        Fault {
            corrupt_after: Some(100),
            again: 100,
        },
    ];
    let seen = serve_play(1, None, &faults, 700);
    let (server, other, bad) = (&seen[0], &seen[1], &seen[2]);
    assert_eq!(bad.resyncs, 1, "one resync, then dropped");
    let drops: Vec<_> = server.drops.iter().filter(|d| d.1 == bad.player).collect();
    assert_eq!(drops.len(), 1, "{:?}", server.drops);
    let (tick, _, reason) = *drops[0];
    assert_eq!(reason, DropReason::Desynced { resyncs: 1 });
    // Everyone still in saw it leave in that tick, and went on in step.
    assert!(server.changes.contains(&(tick, PlayerChange::Left(bad.player))));
    assert!(other.changes.contains(&(tick, PlayerChange::Left(bad.player))));
    assert!(bad.hashes.keys().last() < Some(&700), "the dropped client stopped");
    for (tick, hash) in &other.hashes {
        if let Some(theirs) = server.hashes.get(tick) {
            assert_eq!(hash, theirs, "tick {tick}");
        }
    }
    assert!(other.desync_ticks.is_empty());
}
