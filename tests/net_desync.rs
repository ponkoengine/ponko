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

use ponko::net::{Desync, JoinState, Net, NetState, StateHash, StateSections};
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
    state: Option<NetState>,
    /// Its player number (endpoints join in any order).
    player: usize,
}

/// Runs a peer per session until tick `end`; peer `diverge.0` corrupts its
/// own field once, after `diverge.1` of its ticks.
fn play(nets: Vec<Net>, end: u64, diverge: Option<(usize, u64)>) -> Vec<Seen> {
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
                        let cell = (ctx.time.sim_tick() * 7 + ctx.net.player() as u64 * 5) % CELLS as u64;
                        ctx.net.set_input(&(cell as u16));
                    })
                    .sim_system(move |ctx: &mut Ctx| {
                        let tick = ctx.time.sim_tick();
                        let plants: Vec<(usize, u16)> = (0..ctx.net.players())
                            .filter_map(|p| ctx.net.input::<u16>(p).map(|c| (p, c)))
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
                        s.desyncs.extend(ctx.net.desyncs().iter().cloned());
                        s.resyncs = ctx.net.resync_count();
                        if s.resyncs > 0 {
                            s.resynced_from = ctx.net.join_stats().map(|j| j.tick);
                        }
                        s.state = Some(ctx.net.state());
                        s.player = ctx.net.player();
                        if tick == end {
                            ctx.quit();
                        }
                    })
                    .run_headless(end * 10, |ctx| {
                        ctx.world.insert_resource(Field::new(vec![0; CELLS]));
                    });
                Arc::try_unwrap(out).ok().unwrap().into_inner().unwrap()
            })
        })
        .collect();
    threads.into_iter().map(|t| t.join().unwrap()).collect()
}

/// Three loopback sessions with the field in their checks and joins.
fn sessions(resyncs: u32, reports: Option<&Path>) -> Vec<Net> {
    Net::loopback(3)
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
    assert!(seen.iter().all(|s| s.state == Some(NetState::Running)));
    let _ = std::fs::remove_dir_all(&dir);
}
