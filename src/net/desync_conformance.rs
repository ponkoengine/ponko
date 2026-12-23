//! Desyncs in the game's own state ([`StateHash`]), the reports they
//! leave and the resyncs that end them, on the scripted network of
//! `lockstep_conformance.rs` and its simulated clock.
//!
//! | Guarantee | Test |
//! |---|---|
//! | Identical peers with the game's sections never report a desync, write no report and never resync | `identical_peers_never_report` |
//! | A desync in the game's own state is found within one check interval, on the host and the player, and names that section only | `a_diverged_outside_state_is_caught_within_the_interval_and_named` |
//! | Both peers write a report with the tick, both hashes and their own dump | `both_peers_write_a_report_with_their_dump` |
//! | A resync brings the player back in step through its `JoinState`, from the captured tick on, without leaving | `a_resync_brings_the_outside_state_back_in_step` |
//! | A resync of an engine-only game goes through the world save, and a loss-ridden network costs only time | `a_world_only_game_resyncs_through_the_world_save_under_loss` |
//! | A player who desyncs again after its resyncs is dropped with a reason; the others go on | `a_player_desyncing_past_the_limit_is_dropped` |

use std::io::Write as _;

use super::*;
use crate::net::{StateHash, StateSections};

/// Checks every this many ticks.
const EVERY: u64 = 8;

/// The test's outside state as sections: one that never changes and the
/// counter.
struct OutsideHash(Outside);

impl StateHash for OutsideHash {
    fn hash(&mut self, _world: &World, sections: &mut StateSections) {
        sections
            .hash("rules", 42)
            .hash("counter", *self.0.lock().unwrap() as u64);
    }
    fn dump(&mut self, _world: &World, out: &mut Vec<u8>) {
        let _ = writeln!(out, "counter = {}", self.0.lock().unwrap());
    }
}

/// `players` simulated peers with the outside counter as their own state
/// (joined with [`WithOutside`], checked with [`OutsideHash`]); the host
/// resyncs up to `resyncs` times. Returns the counters.
fn with_outside(players: usize, resyncs: u32, reports: Option<&std::path::Path>) -> (Session, Vec<Outside>) {
    let counters: Vec<Outside> = (0..players).map(|_| Outside::default()).collect();
    let mut s = Session::new(players, |n| n.checksum_every(EVERY as u32), |n| n.delay = 2).simulated();
    for (i, net) in s.nets.iter_mut().enumerate() {
        let mut n = std::mem::take(net)
            .join_state(WithOutside(counters[i].clone()))
            .state_hash(OutsideHash(counters[i].clone()));
        if i == 0 {
            n = n.resyncs(resyncs);
        }
        if let Some(dir) = reports {
            n = n.desync_reports(dir);
        }
        *net = n;
        s.outside[i] = Some(counters[i].clone());
    }
    s.input_len = 4;
    (s, counters)
}

/// The first tick checked after endpoint `i`'s next one.
fn next_check(s: &Session, i: usize) -> u64 {
    (s.ticks[i] + 1).next_multiple_of(EVERY) - 1
}

/// Every tick from `from` on that both ran, endpoint `i` had the host's
/// world and outside state.
fn assert_in_step_from(s: &Session, i: usize, from: u64) {
    let end = s.ticks[0].min(s.ticks[i]);
    assert!(end > from + 2 * EVERY, "too few ticks to tell: {from}..{end}");
    for tick in from..end {
        let k = (tick - s.first[i]) as usize;
        assert_eq!(
            s.hashes[i][k], s.hashes[0][tick as usize],
            "endpoint {i}, tick {tick}: another state than the host's"
        );
    }
}

/// A fresh, empty directory for reports.
fn report_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-desync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn identical_peers_never_report() {
    let dir = report_dir("identical");
    let (mut s, counters) = with_outside(3, 3, Some(&dir));
    s.run_to(300);
    assert!(s.nets.iter().all(|n| n.desync().is_none() && n.resync_count() == 0));
    assert_eq!(s.states(), [LockstepState::Running; 3]);
    assert!(!dir.exists(), "no report");
    assert_ne!(*counters[1].lock().unwrap(), 0, "the counter ran");
}

#[test]
fn a_diverged_outside_state_is_caught_within_the_interval_and_named() {
    let (mut s, counters) = with_outside(3, 0, None);
    s.run_to(40);
    let expected = next_check(&s, 1);
    *counters[1].lock().unwrap() += 1;
    s.run_to(expected + 1 + EVERY);
    for (i, other) in [(0, 1), (1, 0)] {
        let d = s.nets[i]
            .desync()
            .unwrap_or_else(|| panic!("endpoint {i} noticed nothing"));
        assert_eq!(
            (d.tick, d.player),
            (expected, other),
            "endpoint {i}: the first check after"
        );
        assert_eq!(d.sections, ["counter"], "only the section that differs");
        assert!(d.components.is_empty() && !d.world, "the world is the same: {d}");
        assert_ne!(d.ours, d.theirs);
        assert!(d.to_string().contains("section counter"), "{d}");
    }
    assert!(s.nets[2].desync().is_none(), "the third player is in step");
    assert_eq!(
        s.states(),
        [LockstepState::Running; 3],
        "reported, not fatal, without resyncs"
    );
}

#[test]
fn both_peers_write_a_report_with_their_dump() {
    let dir = report_dir("reports");
    let (mut s, counters) = with_outside(2, 0, Some(&dir));
    s.run_to(40);
    let expected = next_check(&s, 1);
    *counters[1].lock().unwrap() += 1;
    s.run_to(expected + 1 + EVERY);
    let mut texts = Vec::new();
    for (me, other) in [(0, 1), (1, 0)] {
        let d = s.nets[me].desync().expect("found");
        let path = d.report.clone().expect("a report");
        assert_eq!(path, dir.join(format!("desync-t{expected}-p{me}-vs-p{other}.txt")));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(&format!("tick: {expected}")), "{text}");
        assert!(text.contains(&format!("{:016x}", d.ours)), "our hash: {text}");
        assert!(text.contains(&format!("{:016x}", d.theirs)), "theirs: {text}");
        assert!(text.contains("game:counter") && text.contains("<- differs"), "{text}");
        let dump = text.split_once("bytes):\n").expect("a dump").1;
        assert!(dump.starts_with("counter = "), "{dump}");
        texts.push(dump.to_string());
    }
    assert_ne!(texts[0], texts[1], "the dumps show the difference");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_resync_brings_the_outside_state_back_in_step() {
    let (mut s, counters) = with_outside(3, 2, None);
    s.run_to(40);
    *counters[1].lock().unwrap() += 1;
    let player = s.nets[1].player();
    for _ in 0..2000 {
        if s.nets[1].resync_count() == 1 && !s.nets[1].catching_up() {
            break;
        }
        s.step(1);
    }
    assert_eq!(
        s.nets[1].resync_count(),
        1,
        "states {:?}, errors {:?}",
        s.states(),
        s.errors()
    );
    let from = s.nets[1].join_stats().expect("the resync's").tick;
    s.run_to(s.ticks[0] + 6 * EVERY);
    assert_in_step_from(&s, 1, from);
    assert_eq!(s.states(), [LockstepState::Running; 3], "nobody left");
    assert_eq!(s.nets[1].player(), player, "the same slot");
    assert!(
        s.nets.iter().all(|n| n.desync().is_none()),
        "back in step: {:?}",
        s.nets[0].desync()
    );
    assert_eq!(s.nets[2].resync_count(), 0);
}

#[test]
fn a_world_only_game_resyncs_through_the_world_save_under_loss() {
    let mut s = Session::new(
        2,
        |n| n.checksum_every(EVERY as u32).resyncs(1),
        |n| {
            n.delay = 2;
            n.jitter = 3;
            n.loss_per_mille = 100;
        },
    )
    .simulated();
    s.input_len = 4;
    s.run_to(40);
    s.worlds[1].as_mut().unwrap().resource_mut::<Total>().0 += 1;
    let mut seen = None;
    for _ in 0..4000 {
        if seen.is_none() {
            seen = s.nets[1].desync().cloned().or_else(|| s.nets[0].desync().cloned());
        }
        if s.nets[1].resync_count() == 1 && !s.nets[1].catching_up() {
            break;
        }
        s.step(1);
    }
    let d = seen.expect("found");
    assert!(d.components.iter().any(|c| c == "resource:Total"), "{d}");
    assert!(d.world && d.sections.is_empty());
    assert_eq!(s.nets[1].resync_count(), 1, "errors {:?}", s.errors());
    let from = s.nets[1].join_stats().expect("the resync's").tick;
    s.run_to(s.ticks[0] + 6 * EVERY);
    assert_in_step_from(&s, 1, from);
    assert_eq!(s.states(), [LockstepState::Running; 2]);
}

#[test]
fn a_player_desyncing_past_the_limit_is_dropped() {
    let (mut s, counters) = with_outside(3, 1, None);
    s.run_to(40);
    *counters[1].lock().unwrap() += 1;
    for _ in 0..2000 {
        if s.nets[1].resync_count() == 1 && !s.nets[1].catching_up() {
            break;
        }
        s.step(1);
    }
    assert_eq!(s.nets[1].resync_count(), 1);
    s.run_to(s.ticks[0] + 2 * EVERY);
    // Again: one resync is all it gets.
    *counters[1].lock().unwrap() += 1;
    for _ in 0..2000 {
        if s.nets[1].state() == LockstepState::Lost {
            break;
        }
        s.step(1);
    }
    assert_eq!(s.nets[1].state(), LockstepState::Lost);
    let error = s.nets[1].error().expect("a reason");
    assert!(error.contains("desynced again"), "{error}");
    let before = s.ticks[0];
    s.step(100);
    assert!(s.ticks[0] > before + 50, "the host goes on");
    assert_eq!(s.nets[2].state(), LockstepState::Running);
    assert!(!s.nets[0].is_present(1), "the slot is vacant");
    assert!(s.nets[2].desync().is_none());
}
