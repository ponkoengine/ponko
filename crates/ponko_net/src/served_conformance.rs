//! Desyncs, reports, resyncs and shared captures in server-ordered
//! sessions ([`Lockstep::serve`]), on the scripted network of
//! `lockstep_conformance.rs` and its simulated clock. The server is the
//! reference: endpoint 0, a dedicated server (its player number is past
//! every slot), with clients from endpoint 1 on.
//!
//! | Guarantee | Test |
//! |---|---|
//! | Identical peers with the game's sections never report and never resync | `identical_served_peers_never_report` |
//! | A client whose game differs is found within one check on the server and the client, each naming the other, the tick and the section; it is in `desyncs()` for exactly one tick; both write a report | `a_diverged_client_is_named_on_both_sides_for_one_tick` |
//! | With resyncs, the client takes the server's state again, keeps its slot and is in step from the capture on, under loss; the server compares with it again | `a_diverged_client_resyncs_and_keeps_its_slot_under_loss` |
//! | After the resyncs allowed, the next desync drops the client with a reason; the others see it leave | `a_client_desyncing_past_its_resyncs_is_dropped_with_the_reason` |
//! | A joiner whose loaded state differs from the server's is refused like in a classic session, and its slot goes vacant | `a_joiner_whose_loaded_state_differs_is_refused` |
//! | A server that has a new tick whenever it sends (60 frames a second at 60 ticks) still sends lost ticks again: clients and joiners go on | `a_server_with_a_tick_in_every_frame_sends_lost_ones_again` |
//! | Joiners and a resync that come close together share one capture | `joiners_and_a_resync_close_together_share_one_capture` |
//! | Without `Lockstep::game_state_only`, a joiner whose world holds entities of its own view is refused, and the error names the components and points to the setting | `a_joiner_with_its_own_view_is_refused_and_told_why` |
//! | With it, joiners keep their own view entities, get the server's game state and stay in step; nothing of their view reaches the server | `with_game_state_only_joiners_keep_their_own_view_and_stay_in_step` |
//! | With it, a difference in the game's state is still found and named, and a resync restores it without touching the client's view | `with_game_state_only_a_real_difference_is_named_and_resynced_around_the_view` |
//! | It needs the game's `StateHash` and `JoinState`: without one, the session is lost at the start, naming what is missing | `game_state_only_without_the_games_hooks_loses_the_session_and_says_which` |

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{MAX_SERVED_INPUT_BYTES, ServeOptions, StateHash, StateSections};

/// Checks every this many ticks.
const EVERY: u64 = 8;

/// The outside counter as a section of the check.
struct CounterHash(Outside);

impl StateHash for CounterHash {
    fn hash(&mut self, _world: &World, sections: &mut StateSections) {
        sections
            .hash("rules", 42)
            .hash("counter", *self.0.lock().unwrap() as u64);
    }
    fn dump(&mut self, _world: &World, out: &mut Vec<u8>) {
        out.extend_from_slice(format!("counter = {}\n", self.0.lock().unwrap()).as_bytes());
    }
}

/// [`WithOutside`], counting captures, and changing the counter when it
/// loads if `bad`.
struct Counted {
    inner: WithOutside,
    captures: std::sync::Arc<AtomicUsize>,
    bad: bool,
}

impl JoinState for Counted {
    fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
        self.captures.fetch_add(1, Ordering::SeqCst);
        self.inner.capture(world, out);
    }
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), ponko_base::error::Error> {
        self.inner.restore(world, bytes)?;
        if self.bad {
            *self.inner.0.lock().unwrap() += 1;
        }
        Ok(())
    }
}

/// A served session on the scripted network.
struct Served {
    s: Session,
    counters: Vec<Outside>,
    /// The server's captures.
    captures: std::sync::Arc<AtomicUsize>,
}

/// A dedicated server for `slots` players and `clients` clients, with the
/// outside counter checked and joined; the server resyncs up to
/// `resyncs` times. `bad` clients load a state that differs.
fn served(slots: usize, clients: usize, resyncs: u32, reports: Option<&std::path::Path>, bad: &[usize]) -> Served {
    let options = ServeOptions::default().with_dedicated(true).with_max_players(slots);
    served_with_options(options, clients, resyncs, reports, bad)
}

fn served_with_options(
    options: ServeOptions,
    clients: usize,
    resyncs: u32,
    reports: Option<&std::path::Path>,
    bad: &[usize],
) -> Served {
    let net: Shared = Default::default();
    let captures = std::sync::Arc::new(AtomicUsize::new(0));
    let nets: Vec<Lockstep> = (0..=clients)
        .map(|i| {
            let mut n = if i == 0 {
                Lockstep::served_with(port(&net, 0), options)
            } else {
                Lockstep::transported(port(&net, i), Some(addr(0)), 0)
            };
            n.linger = false;
            n.begin(SEED, &TestEngine);
            n
        })
        .collect();
    let mut s = Session {
        net,
        #[cfg(feature = "lobby")]
        relay: None,
        start: Instant::now(),
        now: Duration::ZERO,
        ticks: vec![0; nets.len()],
        seen: vec![Vec::new(); nets.len()],
        input_len: 4,
        worlds: nets.iter().map(|_| Some(sim_world())).collect(),
        first: vec![0; nets.len()],
        simulate: true,
        hashes: vec![Vec::new(); nets.len()],
        changes: vec![Vec::new(); nets.len()],
        outside: vec![None; nets.len()],
        stalls: vec![(0, 0); nets.len()],
        events: vec![Vec::new(); nets.len()],
        nets,
    };
    let counters: Vec<Outside> = (0..=clients).map(|_| Outside::default()).collect();
    for i in 0..=clients {
        let mut n = tune(
            std::mem::take(&mut s.nets[i]),
            &counters[i],
            &captures,
            bad.contains(&i),
        )
        .resyncs(resyncs);
        if let Some(dir) = reports {
            n = n.desync_reports(dir);
        }
        s.nets[i] = n;
        s.outside[i] = Some(counters[i].clone());
    }
    Served { s, counters, captures }
}

#[test]
fn a_server_checks_the_addresses_of_joiners() {
    only_proven_addresses_count(served(3, 2, 0, None, &[]).s);
}

#[test]
fn large_commands_arrive_atomically_under_loss_during_a_join() {
    let limit = MAX_SERVED_INPUT_BYTES;
    let options = ServeOptions::default()
        .with_dedicated(true)
        .with_max_players(4)
        .with_max_input_bytes(limit);
    let mut v = served_with_options(options, 2, 0, None, &[]);
    v.s.run_to(30);
    v.s.script(|n| {
        n.delay = 2;
        n.jitter = 5;
        n.loss_per_mille = 170;
        n.duplicate = true;
        n.newest_first = true;
    });
    let player = v.s.nets[1].player();
    assert_eq!(v.s.nets[1].input_limit(), limit);
    let error = v.s.nets[1].try_set_input_bytes(&vec![0; limit + 1]).unwrap_err();
    assert_eq!(error.kind(), ponko_base::error::ErrorKind::Invalid);
    assert!(error.to_string().contains(&format!("{limit}")));

    let sizes = [1, MAX_INPUT_BYTES, MAX_INPUT_BYTES + 1, limit];
    // Commands start with a byte the session's ordinary inputs ("e1t..") never do.
    let payloads = sizes.map(|size| {
        let mut bytes: Vec<u8> = (0..size).map(|k| (k % 251) as u8).collect();
        bytes[0] = b'C';
        bytes
    });
    let first = v.s.ticks[1];
    let before = v.s.ticks[0];
    let mut late = None;
    let mut sent = [false; 4];
    for _ in 0..2500 {
        v.s.tick_clock();
        for i in 0..v.s.nets.len() {
            v.s.advance_with_input(i, |n, tick| {
                if i == 1
                    && let Some(k) = tick.checked_sub(first).and_then(|k| usize::try_from(k).ok())
                    && let Some(bytes) = payloads.get(k)
                    && !sent[k]
                {
                    n.try_set_input_bytes(bytes).unwrap();
                    sent[k] = true;
                }
                if i == 2 && tick.is_multiple_of(3) {
                    n.set_input_bytes(b"x");
                }
            });
        }
        if late.is_none() && v.s.nets[1].pending_inputs().iter().any(|p| p.bytes().len() == limit) {
            assert!(
                v.s.seen[0].iter().all(|tick| tick[player].len() != limit),
                "upload still in flight"
            );
            late = Some(v.join());
        }
        if v.s.ticks.iter().all(|&t| t > before + 85) {
            break;
        }
    }
    let late = late.expect("joined during the maximum-sized upload");
    let seen: Vec<_> = v.s.seen[0][before as usize..]
        .iter()
        .enumerate()
        .filter_map(|(k, tick)| (!tick[player].is_empty()).then_some((before + k as u64, &tick[player])))
        .collect();
    // The session was already sending its ordinary test inputs.
    let ordered: Vec<_> = seen.iter().filter(|(_, bytes)| bytes[0] == b'C').collect();
    assert_eq!(ordered.iter().map(|(_, bytes)| bytes.len()).collect::<Vec<_>>(), sizes);
    for ((_, actual), expected) in ordered.iter().zip(&payloads) {
        assert_eq!(*actual, expected);
    }
    let large_tick = ordered.last().unwrap().0;
    assert!(v.s.first[late] <= large_tick && large_tick < v.s.ticks[late]);
    let other = v.s.nets[2].player();
    assert!(
        v.s.seen[0][before as usize..large_tick as usize]
            .iter()
            .any(|tick| tick[other] == b"x")
    );
    assert!(
        v.s.nets
            .iter()
            .all(|net| net.state() == LockstepState::Running && net.desync().is_none())
    );
    assert!(v.s.net.lock().unwrap().largest <= crate::lockstep::PACKET);
    v.s.assert_agree();
}

#[test]
fn a_player_cut_off_mid_upload_rejoins_and_sends_a_large_command_again() {
    let limit = 64 * 1024;
    let options = ServeOptions::default()
        .with_dedicated(true)
        .with_max_players(4)
        .with_max_input_bytes(limit);
    let mut v = served_with_options(options, 2, 0, None, &[]);
    v.s.nets[0] = std::mem::take(&mut v.s.nets[0]).timeout(Duration::from_millis(400));
    v.s.run_to(20);
    v.s.script(|n| {
        n.delay = 2;
        n.jitter = 3;
        n.loss_per_mille = 100;
    });
    let gone = 1;
    let player = v.s.nets[gone].player();
    let token = v.s.nets[gone].token().expect("a token once welcomed");
    let command = |mark: u8| {
        let mut bytes: Vec<u8> = (0..limit).map(|k| (k % 253) as u8).collect();
        bytes[0] = mark;
        bytes
    };
    // Steps every endpoint, with `send` choosing endpoint `i`'s input.
    let step = |v: &mut Served, send: &mut dyn FnMut(usize, &mut Lockstep)| {
        v.s.tick_clock();
        for i in 0..v.s.nets.len() {
            v.s.advance_with_input(i, |n, _| send(i, n));
        }
    };
    let old = command(b'O');
    let mut sent = false;
    let parts = |v: &Served| {
        let log = &v.s.net.lock().unwrap().log;
        log.iter()
            .filter(|d| d.from == addr(gone) && d.bytes.len() > 1200)
            .count()
    };
    // Its link goes while the server holds part of a large command.
    for _ in 0..200 {
        step(&mut v, &mut |i, n| {
            if i == gone && !sent && n.try_set_input_bytes(&old).is_ok() {
                sent = true;
            }
        });
        if parts(&v) >= 4 {
            break;
        }
    }
    assert!(parts(&v) >= 4, "the upload started");
    v.s.script(|n| {
        n.cut_off.insert(addr(gone));
    });
    let cut = v.s.ticks[0];
    v.s.run_peer_to(0, cut + 40);
    assert!(!v.s.nets[0].is_present(player), "the server dropped the silent player");

    // With the token, from a new address, it gets its slot back and sends
    // a large command again.
    let counter = Outside::default();
    let captures = v.captures.clone();
    let c = counter.clone();
    let back = v.s.add_joiner(move |n| tune(n, &c, &captures, false).rejoin(token));
    v.s.outside[back] = Some(counter.clone());
    v.counters.push(counter);
    let new = command(b'N');
    let mut sent = false;
    let target = v.s.ticks[0] + 120;
    for _ in 0..3000 {
        step(&mut v, &mut |i, n| {
            if i == back && n.state() == LockstepState::Running && !sent && n.try_set_input_bytes(&new).is_ok() {
                sent = true;
            }
        });
        if v.s.ticks[0] >= target && v.s.ticks[back] >= target {
            break;
        }
    }
    assert_eq!(v.s.nets[back].player(), player, "its old slot");
    let commands: Vec<_> = v.s.seen[0].iter().filter(|tick| tick[player].len() == limit).collect();
    assert_eq!(commands.len(), 1, "only the new command ran");
    assert_eq!(commands[0][player], new);
    for i in [0, 2, back] {
        assert_eq!(
            v.s.nets[i].state(),
            LockstepState::Running,
            "endpoint {i}: {:?}",
            v.s.errors()
        );
        assert!(v.s.nets[i].desync().is_none());
    }
    v.s.assert_agree();
}

fn tune(net: Lockstep, counter: &Outside, captures: &std::sync::Arc<AtomicUsize>, bad: bool) -> Lockstep {
    net.checksum_every(EVERY as u32)
        .state_hash(CounterHash(counter.clone()))
        .join_state(Counted {
            inner: WithOutside(counter.clone()),
            captures: captures.clone(),
            bad,
        })
}

impl Served {
    /// Adds a client that joins now; its endpoint.
    fn join(&mut self) -> usize {
        let counter = Outside::default();
        let captures = self.captures.clone();
        let c = counter.clone();
        let i = self.s.add_joiner(move |n| tune(n, &c, &captures, false));
        self.s.outside[i] = Some(counter.clone());
        self.counters.push(counter);
        i
    }
    /// The server's player number: past every slot.
    fn server(&self) -> usize {
        self.s.nets[0].player()
    }
    /// The first tick client `i` checks after its next one.
    fn next_check(&self, i: usize) -> u64 {
        (self.s.ticks[i] + 1).next_multiple_of(EVERY) - 1
    }
    /// Every tick from `from` on that both ran, endpoint `i` had the
    /// server's world and outside state.
    fn assert_in_step_from(&self, i: usize, from: u64) {
        let s = &self.s;
        let end = s.ticks[0].min(s.ticks[i]);
        assert!(end > from + 2 * EVERY, "too few ticks to tell: {from}..{end}");
        for tick in from..end {
            let k = (tick - s.first[i]) as usize;
            assert_eq!(
                s.hashes[i][k], s.hashes[0][tick as usize],
                "endpoint {i}, tick {tick}: another state than the server's"
            );
        }
    }
}

fn report_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-served-desync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn identical_served_peers_never_report() {
    let dir = report_dir("identical");
    let mut v = served(4, 3, 2, Some(&dir), &[]);
    v.s.run_to(300);
    assert!(v.s.nets.iter().all(|n| n.desync().is_none() && n.resync_count() == 0));
    assert!(v.s.events.iter().all(Vec::is_empty));
    assert_eq!(v.s.states(), [LockstepState::Running; 4]);
    assert!(!dir.exists(), "no report");
    v.s.assert_agree();
    assert_ne!(*v.counters[1].lock().unwrap(), 0, "the counter ran");
}

#[test]
fn a_diverged_client_is_named_on_both_sides_for_one_tick() {
    let dir = report_dir("named");
    let mut v = served(4, 3, 0, Some(&dir), &[]);
    v.s.run_to(40);
    let expected = v.next_check(2);
    *v.counters[2].lock().unwrap() += 1;
    v.s.run_to(expected + 1 + 2 * EVERY);
    let (server, client) = (v.server(), v.s.nets[2].player());
    assert_eq!(server, 4, "a dedicated server is past every slot");
    for (i, other, me) in [(0, client, server), (2, server, client)] {
        let d = v.s.nets[i]
            .desync()
            .unwrap_or_else(|| panic!("endpoint {i} noticed nothing"));
        assert_eq!((d.tick, d.player), (expected, other), "endpoint {i}: {d}");
        assert_eq!(d.sections, ["counter"], "only the section that differs");
        assert!(d.components.is_empty() && !d.world, "the world is the same: {d}");
        assert!(d.to_string().contains("section counter"), "{d}");
        // In `desyncs()` for exactly one tick, once.
        assert_eq!(v.s.events[i].len(), 1, "endpoint {i}: {:?}", v.s.events[i]);
        assert_eq!(v.s.events[i][0].1, 1);
        // Its report, named after both.
        let path = d.report.clone().expect("a report");
        assert_eq!(path, dir.join(format!("desync-t{expected}-p{me}-vs-p{other}.txt")));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("game:counter") && text.contains("<- differs"), "{text}");
        assert!(text.contains("counter = "), "the dump: {text}");
    }
    for i in [1, 3] {
        assert!(
            v.s.nets[i].desync().is_none() && v.s.events[i].is_empty(),
            "endpoint {i}"
        );
    }
    assert_eq!(
        v.s.states(),
        [LockstepState::Running; 4],
        "reported, not fatal, without resyncs"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_diverged_client_resyncs_and_keeps_its_slot_under_loss() {
    let mut v = served(4, 3, 2, None, &[]);
    v.s.script(|n| {
        n.loss_per_mille = 50;
        n.jitter = 2;
    });
    // Past the time the joins' capture is shared (2 s): a capture of its own.
    v.s.run_to(160);
    let expected = v.next_check(1);
    *v.counters[1].lock().unwrap() += 1;
    let slot = v.s.nets[1].player();
    let target = v.s.ticks[0] + 200;
    v.s.run_peer_to(1, target);
    assert_eq!(v.s.nets[1].resync_count(), 1);
    assert_eq!(v.s.nets[0].player_link(slot).map(|l| l.resyncs), Some(1));
    let from = v.s.nets[1].join_stats().expect("resynced").tick;
    assert!(from > expected, "captured after the desync at {expected}: {from}");
    v.assert_in_step_from(1, from);
    // Its slot never went vacant, and the others never noticed.
    assert!(v.s.changes[0].iter().all(|&(_, c)| c != PlayerChange::Left(slot)));
    for i in [2, 3] {
        assert!(v.s.nets[i].desync().is_none() && v.s.nets[i].resync_count() == 0);
    }
    // Both sides forgot it: the server compares with it again.
    assert!(v.s.nets[0].desync().is_none() && v.s.nets[1].desync().is_none());
    let again = v.next_check(1);
    *v.counters[1].lock().unwrap() += 1;
    let target = v.s.ticks[0] + 200;
    v.s.run_peer_to(1, target);
    assert_eq!(v.s.nets[1].resync_count(), 2, "found again after {again}");
    assert_eq!(v.s.states(), [LockstepState::Running; 4]);
}

#[test]
fn a_server_with_a_tick_in_every_frame_sends_lost_ones_again() {
    let mut v = served(4, 2, 0, None, &[]);
    v.s.script(|n| n.loss_per_mille = 100);
    v.s.run_to(4);
    let frames = |v: &mut Served, n: usize| {
        for _ in 0..n {
            v.s.now += Duration::from_millis(17).saturating_sub(STEP);
            v.s.step(1);
        }
    };
    frames(&mut v, 200);
    let joiner = v.join();
    frames(&mut v, 300);
    let at = v.s.ticks[0];
    for i in [1, 2, joiner] {
        assert!(v.s.ticks[i] + 60 > at, "endpoint {i} hangs at {:?}", v.s.ticks);
        v.assert_in_step_from(i, v.s.first[i]);
    }
}

#[test]
fn a_client_desyncing_past_its_resyncs_is_dropped_with_the_reason() {
    let mut v = served(3, 2, 1, None, &[]);
    v.s.run_to(160);
    let slot = v.s.nets[1].player();
    *v.counters[1].lock().unwrap() += 1;
    let target = v.s.ticks[0] + 150;
    v.s.run_peer_to(1, target);
    assert_eq!(v.s.nets[1].resync_count(), 1);
    *v.counters[1].lock().unwrap() += 1;
    let end = v.s.ticks[0] + 150;
    while v.s.ticks[0] < end {
        v.s.step(1);
    }
    assert_eq!(v.s.nets[1].state(), LockstepState::Lost);
    let error = v.s.nets[1].error().unwrap();
    assert!(
        error.contains("desynced again after 1 resyncs") && error.contains("Lockstep::rejoin"),
        "{error}"
    );
    // The slot went vacant on every peer still in, in the same tick.
    let left = |i: usize| {
        v.s.changes[i]
            .iter()
            .find(|&&(_, c)| c == PlayerChange::Left(slot))
            .map(|c| c.0)
    };
    assert!(left(0).is_some());
    assert_eq!(left(0), left(2));
    assert!(v.s.nets[0].player_link(slot).is_none());
    assert_eq!(v.s.nets[2].state(), LockstepState::Running);
    v.assert_in_step_from(2, 100);
}

#[test]
fn a_player_whose_game_crashed_comes_back_from_the_same_address() {
    let mut v = served(3, 2, 2, None, &[]);
    v.s.run_to(30);
    let player = v.s.nets[2].player();
    let token = v.s.nets[2].token().unwrap();
    let counter = Outside::default();
    let (c, captures) = (counter.clone(), v.captures.clone());
    v.s.start_over(2, move |n| tune(n, &c, &captures, false).rejoin(token));
    v.s.outside[2] = Some(counter.clone());
    v.counters[2] = counter;
    let target = v.s.ticks[0] + 50;
    v.s.run_peer_to(2, target);
    assert_eq!((v.s.nets[2].player(), v.s.nets[2].token()), (player, Some(token)));
    v.s.assert_agree();
    for i in 0..3 {
        assert_eq!(v.s.nets[i].state(), LockstepState::Running, "{i}: {:?}", v.s.errors());
        assert!(v.s.nets[i].is_present(player) && v.s.nets[i].desync().is_none());
    }
}

#[test]
fn a_joiner_whose_loaded_state_differs_is_refused() {
    let mut v = served(3, 2, 2, None, &[2]);
    v.s.run_peer_to(1, 60);
    assert_eq!(v.s.nets[2].state(), LockstepState::Lost);
    let error = v.s.nets[2].error().unwrap().to_string();
    let d = v.s.nets[2].desync().expect("the desync of the load");
    let server = v.server();
    assert_eq!(
        (d.player, d.sections.as_slice()),
        (server, &["counter".to_string()][..])
    );
    assert!(
        error.starts_with(&format!(
            "joining at tick {} failed: the loaded state differs from the server's",
            d.tick
        )) && error.contains(&format!(
            "desync with player {server} at tick {}: section counter differ",
            d.tick
        )),
        "{error}"
    );
    assert_eq!(v.s.nets[1].state(), LockstepState::Running);
    assert!(v.s.nets[0].desync().is_none(), "nothing for the server to report");
    // Dropping it says goodbye: its slot goes vacant at once.
    let slot = v.s.nets[2].player();
    v.s.nets[2] = Lockstep::default();
    let at = v.s.ticks[0];
    v.s.step(10);
    let left = v.s.changes[0].iter().find(|&&(_, c)| c == PlayerChange::Left(slot));
    assert!(left.is_some_and(|&(t, _)| t <= at + 10), "{:?}", v.s.changes[0]);
    v.s.run_peer_to(1, 160);
    v.assert_in_step_from(1, 20);
}

#[test]
fn joiners_and_a_resync_close_together_share_one_capture() {
    let mut v = served(6, 2, 2, None, &[]);
    v.s.run_to(30);
    assert_eq!(v.captures.load(Ordering::SeqCst), 1, "the first two clients");
    // Within the 2 s a capture is shared: two joiners and a resync.
    let a = v.join();
    v.s.step(20);
    let b = v.join();
    *v.counters[1].lock().unwrap() += 1;
    let target = v.s.ticks[0] + 80;
    for i in [a, b, 1] {
        v.s.run_peer_to(i, target);
    }
    assert_eq!(v.s.nets[1].resync_count(), 1);
    assert_eq!(v.captures.load(Ordering::SeqCst), 1, "one capture for all of them");
    v.s.run_to(target);
    v.s.assert_agree();
    // Later, a joiner gets a capture of its own.
    v.s.run_to(target + 150);
    let c = v.join();
    let target = v.s.ticks[0] + 40;
    v.s.run_peer_to(c, target);
    assert_eq!(v.captures.load(Ordering::SeqCst), 2);
    v.s.assert_agree();
}

// ---------------------------------------------------------------------------
// Each peer's own view (`Lockstep::game_state_only`).

/// A component of a peer's own view (a camera, a model it draws): in every
/// client's world, never in the server's.
#[derive(Clone, Copy, Debug, PartialEq, ponko_ecs::Component)]
struct ViewOnly(f32);
plain!(ViewOnly, |v| [v.0.to_bits().into(), 0], |[x, _]| ViewOnly(
    f32::from_bits(x as u32)
));

/// The outside counter as the game's whole join state: the world stays the
/// peer's own.
struct CounterOnly(Outside);

impl JoinState for CounterOnly {
    fn capture(&mut self, _world: &World, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0.lock().unwrap().to_le_bytes());
    }
    fn restore(&mut self, _world: &mut World, bytes: &[u8]) -> Result<(), ponko_base::error::Error> {
        let counter = bytes.first_chunk::<8>().ok_or("short")?;
        *self.0.lock().unwrap() = i64::from_le_bytes(*counter);
        Ok(())
    }
}

/// A dedicated server without a view and two clients with views of their
/// own, the counter checked and joined on its own; `game_only` on every
/// peer or none.
fn with_views(game_only: bool, resyncs: u32) -> Served {
    let mut v = served(3, 2, resyncs, None, &[]);
    // The worlds hold the views only; the game's state is the counter.
    v.s.simulate = false;
    for i in 0..v.s.nets.len() {
        let mut n = std::mem::take(&mut v.s.nets[i]).join_state(CounterOnly(v.counters[i].clone()));
        if game_only {
            n = n.game_state_only();
        }
        v.s.nets[i] = n;
        if i > 0 {
            let world = v.s.worlds[i].as_mut().expect("a world");
            world.count::<ViewOnly>();
            world.spawn_batch((0..i).map(|k| (ViewOnly(k as f32 + i as f32 * 10.0),)));
        }
    }
    v
}

/// Client `i`'s own view entities, as it spawned them.
fn view_of(v: &mut Served, i: usize) -> Vec<f32> {
    let world = v.s.worlds[i].as_mut().expect("a world");
    let mut view: Vec<f32> = world.query::<&ViewOnly>().iter().map(|c| c.0).collect();
    view.sort_by(f32::total_cmp);
    view
}

#[test]
fn a_joiner_with_its_own_view_is_refused_and_told_why() {
    let mut v = with_views(false, 0);
    v.s.run_peer_to(0, 40);
    for i in [1, 2] {
        assert_eq!(v.s.nets[i].state(), LockstepState::Lost, "client {i}");
        let error = v.s.nets[i].error().unwrap().to_string();
        let d = v.s.nets[i].desync().expect("the desync of the load");
        assert_eq!(d.components, ["ViewOnly"], "{error}");
        assert!(d.sections.is_empty() && d.world, "{d}");
        assert!(
            error.contains("the loaded state differs from the server's")
                && error.contains("ViewOnly differ")
                && error.contains("Lockstep::game_state_only"),
            "{error}"
        );
    }
}

#[test]
fn with_game_state_only_joiners_keep_their_own_view_and_stay_in_step() {
    let mut v = with_views(true, 0);
    v.s.run_to(120);
    for i in 0..v.s.nets.len() {
        assert_eq!(
            v.s.nets[i].state(),
            LockstepState::Running,
            "endpoint {i}: {:?}",
            v.s.errors()
        );
        assert!(
            v.s.nets[i].desync().is_none(),
            "endpoint {i}: {:?}",
            v.s.nets[i].desync()
        );
    }
    v.s.assert_agree();
    assert_eq!(view_of(&mut v, 1), [10.0], "client 1's view, untouched by the join");
    assert_eq!(view_of(&mut v, 2), [20.0, 21.0]);
    let server = v.s.worlds[0].as_mut().expect("a world");
    assert_eq!(
        server.query::<&ViewOnly>().iter().count(),
        0,
        "no client's view reached the server"
    );
}

#[test]
fn with_game_state_only_a_real_difference_is_named_and_resynced_around_the_view() {
    let mut v = with_views(true, 1);
    v.s.run_to(40);
    // Client 2's game state goes wrong; its view has nothing to do with it.
    *v.counters[2].lock().unwrap() += 1;
    let target = v.s.ticks[0] + 80;
    let mut found = Vec::new();
    while v.s.ticks[2] < target || v.s.nets[2].resync_count() == 0 {
        assert!(v.s.ticks[0] < target + 400, "no resync: {:?}", v.s.errors());
        v.s.step(1);
        found.extend(v.s.nets[0].desyncs().iter().cloned());
    }
    assert_eq!(v.s.nets[2].resync_count(), 1, "{:?}", v.s.errors());
    assert_eq!(found.len(), 1, "the server found it once: {found:?}");
    let d = &found[0];
    assert_eq!(
        (d.sections.as_slice(), d.components.is_empty(), d.world),
        (&["counter".to_string()][..], true, false),
        "the game's section, nothing of the views: {d}"
    );
    assert_eq!(
        *v.counters[2].lock().unwrap(),
        *v.counters[0].lock().unwrap(),
        "the server's state again"
    );
    assert_eq!(view_of(&mut v, 2), [20.0, 21.0], "its view survived the resync");
    assert_eq!(v.s.nets[2].state(), LockstepState::Running);
}

#[test]
fn game_state_only_without_the_games_hooks_loses_the_session_and_says_which() {
    let mut nets = Lockstep::loopback(2);
    let mut net = nets
        .swap_remove(0)
        .join_state(CounterOnly(Outside::default()))
        .game_state_only();
    net.begin(SEED, &TestEngine);
    assert_eq!(net.state(), LockstepState::Lost);
    let error = net.error().unwrap();
    assert!(
        error.contains("Lockstep::game_state_only")
            && error.contains("Lockstep::state_hash")
            && !error.contains("join_state"),
        "{error}"
    );
    // Offline, the setting has nothing to check.
    let mut offline = Lockstep::default().game_state_only();
    offline.begin(SEED, &TestEngine);
    assert_eq!(offline.state(), LockstepState::Offline);
}
