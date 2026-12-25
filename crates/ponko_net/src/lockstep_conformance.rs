//! Transport conformance tests for the lockstep protocol ([`Lockstep`]).
//!
//! Lockstep sits on the private `Transport` trait in `net.rs`: UDP, the
//! in-memory loopback, the Steam relay or the lobby server's relay
//! (feature `lobby`; the tests marked with `EVERY_VIA` run through an
//! in-memory relay server too). These tests drive that seam with
//! the scripted network in `net/scripted.rs` and a simulated clock
//! (`Lockstep::ready_at`), so they need no sockets, no threads, no Steam
//! installation and no renderer, and they pin what the protocol does when
//! the transport delays, loses, duplicates, reorders, refuses or fails
//! packets. `net/message_conformance.rs` is the same for [`NetMessages`](crate::NetMessages).
//!
//! # Transport contract (lockstep)
//!
//! What a lockstep transport must do, and what each existing one does.
//! "Scripted" is the test transport; it does each of these on request.
//!
//! | Contract | UDP | Loopback (`loopback_lossy`) | Steam relay | Lobby relay | Scripted |
//! |---|---|---|---|---|---|
//! | `recv` never blocks; `None` means no packet for this poll | `WouldBlock` → `None` | yes | drains Steam's queue into an inbox | polls the lobby once per drain, then reads its inbox | yes |
//! | Receive errors are not reported; the protocol only sees silence | skipped, at most 64 in a row per poll | never errors | messages without a Steam id, or from outside the lobby, are skipped | lobby failures come from `error()` instead | skipped (one-shot injection) |
//! | `send` is fire-and-forget: no result, a packet that can't go out is lost | result ignored (a full buffer is a lost packet) | unknown address or closed peer: dropped | result ignored; dropped until the lobby owner is known | out of the room or a full lane: dropped | refusal and failure both drop |
//! | A failure the transport finds on its own comes from `error()`, once, and ends the session | never | never | lobby could not be created or joined | the lobby connection failed or closed, or the client left the room | on request |
//! | Deliver whole packets; the protocol sends at most 1400 bytes | OS-dependent | truncates to the 64 KiB receive buffer | drops > 1500 | whole relay frames; refused at creation if the server relays less than 1504 bytes | drops > 1500 |
//! | May reorder / lose / duplicate | yes / yes / yes | no / about one in n / no | per Steam | per the lobby's links; its unreliable lane drops stale and duplicate frames | each on request |
//! | Address identity: one stable address per peer for the session | socket address | `127.0.0.1:(i + 1)` | synthetic IPv6 per Steam id; the lobby owner is one fixed address | synthetic IPv6 per member id; a client only hears its host | synthetic |
//! | Clock | none: every timer is measured against the `now` passed to the session | same | same | the lobby follows the session's `now` (`flush`) | same |
//! | Disconnect | none; protocol `BYE` and the silence timeout | same | same (leaving the lobby frees the player's slot; the host leaving it ends the session) | same (leaving the room frees the player's slot; the host leaving it ends the session) | link cut on request |
//! | `local_addr()` | the bound socket | synthetic | synthetic | synthetic | synthetic |
//! | Covered on CI by | `tests/net.rs` (localhost) | `tests/net.rs` | `steam_transport.rs` with a fake Steam; no live relay run | this module (`Via::Relay`) and `ponko_lobby`'s `tests/relay_sessions.rs` (the real server) | this module |
//!
//! Protocol guarantees pinned here, given any transport that keeps the
//! contract above:
//!
//! | Guarantee | Test |
//! |---|---|
//! | Every peer runs every tick with the same inputs, `input_delay` ticks after they were set, through latency | `every_peer_sees_the_same_inputs_through_latency` |
//! | Loss, duplication and reordering cost time, never inputs | `loss_duplication_and_reordering_cost_only_time` |
//! | A refused or failed send is a lost packet and is recovered by resends | `refused_and_failed_sends_are_loss_and_recover` |
//! | Receive errors are skipped and keep the session | `receive_errors_are_skipped_and_keep_the_session` |
//! | A transport failure ends the session with its message | `a_transport_failure_ends_the_session_with_its_message` |
//! | A silent client is dropped by the host after the configured timeout, in simulated time, and loses the session itself | `a_silent_peer_is_lost_after_the_timeout_in_simulated_time` |
//! | Joining gives up after the timeout when nobody answers | `joining_gives_up_after_the_timeout_when_nobody_answers` |
//! | A host gives up after the timeout and says how many players joined | `a_host_gives_up_after_the_timeout_and_says_who_joined` |
//! | Short, foreign, wrong-version and forged packets are ignored; nobody can send another player's inputs | `malformed_foreign_and_forged_packets_are_ignored` |
//! | Datagrams over the transport's limit never arrive and change nothing | `oversized_datagrams_never_arrive` |
//! | Packets fit 1400 bytes with the largest inputs from every player, and every stream still advances | `packets_fit_the_limit_with_the_largest_inputs` |
//! | A full host and a different seed refuse the joiner with a reason | `a_full_host_and_a_different_seed_refuse_the_joiner` |
//! | Worlds that differ are reported on both sides with the component | `different_worlds_are_reported_on_both_sides` |
//! | A peer that stops keeps resending until the others have its inputs, then says goodbye | `a_leaving_peer_resends_until_the_others_have_its_inputs` |
//! | A leaving peer doesn't wait for a peer that went quiet | `a_leaving_peer_gives_up_on_a_quiet_peer` |
//! | The same script gives the same traffic | `the_same_script_gives_the_same_traffic` |
//! | Through the relay, the host leaving the lobby room ends the session at once with that reason; a client leaving frees its slot | `through_the_relay_a_host_leaving_ends_at_once_and_a_client_frees_its_slot` |
//! | A session can start with fewer players than slots and run alone | `a_session_starts_with_fewer_players_and_runs_on_its_own` |
//! | A player joining a running session loads the host's state, runs the ticks since and from then on has the host's inputs and world hash every tick; everyone sees the join in the same tick | `a_third_player_joins_a_running_session_and_runs_the_same_world` |
//! | Loss, duplication, reordering and jitter during a join cost only time | `a_join_under_loss_duplication_and_reordering_costs_only_time` |
//! | Two joins at once both complete into different slots | `two_players_join_at_once` |
//! | A leaving player frees its slot from one tick on, the same on every peer, and the others don't wait | `a_leaving_player_frees_the_slot_and_the_session_goes_on` |
//! | A player whose game crashed joins again from the same address (over Steam it is the player's id) without the host missing the old connection first | `a_player_whose_game_crashed_comes_back_from_the_same_address` |
//! | A dropped player rejoins its own slot with its token, from another address | `a_dropped_player_rejoins_its_slot_with_the_token` |
//! | A state damaged in transit fails the join with a reason, and the others never wait | `a_damaged_state_fails_the_join_and_leaves_the_others_running` |
//! | A joiner whose loaded world differs from the host's fails the join | `a_joiner_whose_world_loads_differently_reports_the_desync` |
//! | A game's own state (`JoinState`) reaches the joiner in place of the engine's | `a_games_own_state_joins_through_its_hook` |
//! | Desyncs in the game's own state (`StateHash`), their reports and resyncs | `desync_conformance.rs` |
//! | The same in server-ordered sessions (`Lockstep::serve`): desyncs named on the server and the client, resyncs from the server's state, the drop past the resyncs allowed, a joiner whose state differs, and captures shared by joiners and resyncs | `served_conformance.rs` |
//!
//! # What the two protocols share, and what stays different
//!
//! Shared: the packet model (unconnected datagrams between socket-shaped
//! addresses, with synthetic addresses for transports that have none), the
//! polling model (the game thread calls in, nothing blocks, no thread or
//! async runtime), protocol-owned reliability and liveness (resends,
//! `BYE`, a silence timeout; the transport reports a disconnect only when
//! it knows of one, as the lobby relay and Steam do when a member leaves),
//! caller-owned time, and this scripted network, which implements both
//! transport traits on one `Port`.
//!
//! Different on purpose:
//!
//! | | Lockstep (`Transport`) | Messages (`PacketTransport`) | Why |
//! |---|---|---|---|
//! | `send` result | none | `Ok(false)` = not submitted, `Err` returned from `poll` | Lockstep resends everything unacknowledged in every packet, so a failed send needs no handling. Messages count what was sent and surface socket errors to the game, which owns the endpoint. |
//! | Receive errors | skipped | returned from `poll` | A lockstep tick can't act on an error: it either has every input or waits, and the timeout decides. A message endpoint is polled by game code that can log or reconnect. |
//! | Out-of-band failure | `Transport::error()` ends the session | an `Err` from `poll`; the session continues | A lockstep peer can't tell which inputs it lost, so it stops; the host frees a lost player's slot through the protocol (`BYE`, the timeout, a departure). A message host can lose one client and go on. |
//! | Largest packet | 1400 bytes, built by the protocol | 1500 bytes, enforced by the transport | Lockstep packs inputs itself; renet fragments messages to its own size. |
//! | Clock | an `Instant` per call (`ready_at`) | elapsed time per call (`poll_elapsed`) | Lockstep is driven by the game loop's ticks, which already read the clock; messages keep their own running time for renet. |
//! | Backpressure | none: a peer more than 256 ticks behind is a lost session | `WouldBlock` from `send` and `poll` | Lockstep stops the simulation instead of queueing. |
//!
//! The two traits therefore stay separate. Both are internal; a public
//! adapter constructor waits for an external transport that needs one.

use std::net::SocketAddr;
use std::time::Duration;

use super::conformance::{EVERY_VIA, Via};
use super::lockstep::{GONE, INPUTS, MAGIC, PACKET, VERSION};
use super::scripted::{Datagram, Network, Shared, addr, port};
use super::test_world::{TestEngine, TestWorld, plain};
use super::{JoinState, Lockstep, LockstepState, MAX_INPUT_BYTES, PlayerChange};
use ponko_base::clock::Instant;
use ponko_ecs::World;

/// One scripted step: the network advances one tick, the clock 10 ms, then
/// every peer tries to run its next simulation tick.
const STEP: Duration = Duration::from_millis(10);
const SEED: u64 = 7;

/// A host (`nets[0]`, `addr(0)`) and guests (`addr(1)`, ...), each trying
/// one simulation tick per step. Through a relay, the server is `addr(0)`
/// and the host and guests `addr(1)`, ...
struct Session {
    net: Shared,
    /// The relay server, polled at every step, for sessions through one.
    #[cfg(feature = "lobby")]
    relay: Option<super::lobby::relay::testing::RelayServer>,
    nets: Vec<Lockstep>,
    start: Instant,
    now: Duration,
    /// Per peer: the next simulation tick to run.
    ticks: Vec<u64>,
    /// Per peer, per tick it ran: every player's input.
    seen: Vec<Vec<Vec<Vec<u8>>>>,
    /// Bytes of input each player sets per tick.
    input_len: usize,
    /// Per peer: a world to check after each tick, if any.
    worlds: Vec<Option<World>>,
    /// Per peer: the first tick it ran (a joiner's is the captured tick).
    first: Vec<u64>,
    /// Run [`sim`] on the worlds every tick.
    simulate: bool,
    /// Per peer, per tick it ran: its world's hash after it (and the
    /// state outside it), when simulating.
    hashes: Vec<Vec<u64>>,
    /// Per peer: the players who joined or left, by tick.
    changes: Vec<Vec<(u64, PlayerChange)>>,
    /// Per peer: a simulation state outside the world, if any.
    outside: Vec<Option<Outside>>,
    /// Per peer: the most steps in a row it couldn't run a tick, and how
    /// many it is at now.
    stalls: Vec<(usize, usize)>,
    /// Per peer: every tick it ran whose `desyncs()` weren't empty, with
    /// how many.
    events: Vec<Vec<(u64, usize)>>,
}

/// What endpoint `i` sets while its next tick is `tick`: used `delay` ticks
/// later. (Endpoints, not players: a joiner learns its player number late.)
fn input(i: usize, tick: u64, len: usize) -> Vec<u8> {
    let mut bytes = format!("e{i}t{tick}").into_bytes();
    bytes.resize(len.max(bytes.len()), b'.');
    bytes
}

impl Session {
    fn new(players: usize, tune: impl Fn(Lockstep) -> Lockstep, script: impl FnOnce(&mut Network)) -> Self {
        Self::with_seeds(players, &vec![SEED; players], tune, script)
    }
    /// [`new`](Self::new), with the peers reaching each other `via` that.
    fn via(via: Via, players: usize, tune: impl Fn(Lockstep) -> Lockstep, script: impl FnOnce(&mut Network)) -> Self {
        match via {
            Via::Direct => Self::new(players, tune, script),
            #[cfg(feature = "lobby")]
            Via::Relay => Self::relayed(players, tune, script),
            #[cfg(feature = "steam")]
            Via::SteamMessages | Via::SteamSockets => unreachable!("Steam carriers are message-protocol only"),
        }
    }
    /// `players` peers through a relay server: the room forms first (on
    /// the scripted network, already shaped by `script`), then the room's
    /// host hosts the session and the others join it.
    #[cfg(feature = "lobby")]
    fn relayed(players: usize, tune: impl Fn(Lockstep) -> Lockstep, script: impl FnOnce(&mut Network)) -> Self {
        let net: Shared = Default::default();
        script(&mut net.lock().unwrap());
        let (server, lobbies) = super::lobby::relay::testing::scripted_room(&net, players, STEP);
        let nets: Vec<Lockstep> = lobbies
            .into_iter()
            .enumerate()
            .map(|(i, lobby)| {
                let n = if i == 0 {
                    Lockstep::host_relay(lobby, players)
                } else {
                    Lockstep::join_relay(lobby)
                };
                let mut n = tune(n.expect("in the room"));
                n.begin(SEED, &TestEngine);
                n
            })
            .collect();
        Self {
            net,
            relay: Some(server),
            start: Instant::now(),
            now: Duration::ZERO,
            ticks: vec![0; nets.len()],
            seen: vec![Vec::new(); nets.len()],
            input_len: 0,
            worlds: nets.iter().map(|_| None).collect(),
            first: vec![0; nets.len()],
            simulate: false,
            hashes: vec![Vec::new(); nets.len()],
            changes: vec![Vec::new(); nets.len()],
            outside: vec![None; nets.len()],
            stalls: vec![(0, 0); nets.len()],
            events: vec![Vec::new(); nets.len()],
            nets,
        }
    }
    /// One endpoint per seed; the host expects `players` (so more seeds than
    /// players is one joiner too many).
    fn with_seeds(
        players: usize,
        seeds: &[u64],
        tune: impl Fn(Lockstep) -> Lockstep,
        script: impl FnOnce(&mut Network),
    ) -> Self {
        Self::build(players, players, seeds, tune, script)
    }
    /// A host of `players` slots that starts with `start` endpoints
    /// ([`Lockstep::start_with`]); the others join later ([`add_joiner`](Self::add_joiner)).
    fn started_with(
        players: usize,
        start: usize,
        tune: impl Fn(Lockstep) -> Lockstep,
        script: impl FnOnce(&mut Network),
    ) -> Self {
        Self::build(players, start, &vec![SEED; start], tune, script)
    }
    fn build(
        players: usize,
        start: usize,
        seeds: &[u64],
        tune: impl Fn(Lockstep) -> Lockstep,
        script: impl FnOnce(&mut Network),
    ) -> Self {
        let net: Shared = Default::default();
        script(&mut net.lock().unwrap());
        let nets: Vec<Lockstep> = seeds
            .iter()
            .enumerate()
            .map(|(i, &seed)| {
                let host = (i != 0).then(|| addr(0));
                let mut n = Lockstep::transported(port(&net, i), host, if i == 0 { players } else { 0 });
                if i == 0 && start != players {
                    n = n.start_with(start);
                }
                let mut n = tune(n);
                n.begin(seed, &TestEngine);
                n
            })
            .collect();
        Self {
            net,
            #[cfg(feature = "lobby")]
            relay: None,
            start: Instant::now(),
            now: Duration::ZERO,
            ticks: vec![0; nets.len()],
            seen: vec![Vec::new(); nets.len()],
            input_len: 0,
            worlds: nets.iter().map(|_| None).collect(),
            first: vec![0; nets.len()],
            simulate: false,
            hashes: vec![Vec::new(); nets.len()],
            changes: vec![Vec::new(); nets.len()],
            outside: vec![None; nets.len()],
            stalls: vec![(0, 0); nets.len()],
            events: vec![Vec::new(); nets.len()],
            nets,
        }
    }
    /// Every peer runs [`sim`] on a world of its own, all made alike.
    fn simulated(mut self) -> Self {
        self.simulate = true;
        self.worlds = self.nets.iter().map(|_| Some(sim_world())).collect();
        self
    }
    /// A new endpoint that joins (with `tune`), at the next free address;
    /// returns its index.
    fn add_joiner(&mut self, tune: impl Fn(Lockstep) -> Lockstep) -> usize {
        let i = self.nets.len();
        let mut n = tune(Lockstep::transported(port(&self.net, i), Some(addr(0)), 0));
        n.begin(SEED, &TestEngine);
        self.nets.push(n);
        self.ticks.push(0);
        self.seen.push(Vec::new());
        self.worlds.push(self.simulate.then(sim_world));
        self.first.push(0);
        self.hashes.push(Vec::new());
        self.changes.push(Vec::new());
        self.outside.push(None);
        self.stalls.push((0, 0));
        self.events.push(Vec::new());
        i
    }
    /// Endpoint `i`'s game crashed, and the player starts it again (with
    /// `tune`) and joins from the same address, before anyone missed it.
    fn start_over(&mut self, i: usize, tune: impl Fn(Lockstep) -> Lockstep) {
        let mut n = tune(Lockstep::transported(port(&self.net, i), Some(addr(0)), 0));
        n.begin(SEED, &TestEngine);
        // Every start of a game has its own.
        let session = n.session.as_mut().expect("joining");
        session.nonce = self.nets[i].session_nonce().wrapping_add(1 << 32);
        std::mem::forget(std::mem::replace(&mut self.nets[i], n)); // no goodbye
        self.ticks[i] = 0;
        self.seen[i].clear();
        self.worlds[i] = self.simulate.then(sim_world);
        self.hashes[i].clear();
        self.changes[i].clear();
        self.events[i].clear();
    }
    fn script(&self, f: impl FnOnce(&mut Network)) {
        f(&mut self.net.lock().unwrap());
    }
    fn at(&self) -> Instant {
        self.start + self.now
    }
    fn tick_clock(&mut self) {
        self.net.lock().unwrap().tick += 1;
        self.now += STEP;
        #[cfg(feature = "lobby")]
        if let Some(relay) = &mut self.relay {
            relay.poll(STEP);
        }
    }
    /// Peer `i` tries its next tick. True if it ran. A joiner first loads
    /// the state it downloaded, as the game loop does.
    fn advance(&mut self, i: usize) -> bool {
        let len = self.input_len;
        self.advance_with_input(i, |net, tick| net.set_input_bytes(&input(i, tick, len)))
    }

    fn advance_with_input(&mut self, i: usize, submit: impl FnOnce(&mut Lockstep, u64)) -> bool {
        if let Some((arrival, mut state)) = self.nets[i].take_arrival() {
            let world = self.worlds[i].get_or_insert_with(sim_world);
            let loaded = super::test_world::load(world, &arrival, state.as_deref_mut());
            if self.seen[i].is_empty() {
                self.first[i] = arrival.tick;
            } else {
                // A resync: the ticks from the capture on run again.
                let kept = arrival.tick.saturating_sub(self.first[i]) as usize;
                self.seen[i].truncate(kept);
                self.hashes[i].truncate(kept);
                self.changes[i].retain(|&(t, _)| t < arrival.tick);
            }
            self.ticks[i] = arrival.tick;
            self.nets[i].arrived(world, &arrival, state, loaded, Duration::ZERO);
        }
        let tick = self.ticks[i];
        submit(&mut self.nets[i], tick);
        if !self.nets[i].ready_at(tick, self.start + self.now) {
            return false;
        }
        let inputs: Vec<Vec<u8>> = (0..self.nets[i].players())
            .map(|p| self.nets[i].input_bytes(p).to_vec())
            .collect();
        if self.simulate
            && let Some(world) = &mut self.worlds[i]
        {
            sim(world, tick, &inputs);
            let outside = self.outside[i].as_ref().map_or(0, |o| {
                let mut x = o.lock().unwrap();
                *x = x
                    .wrapping_mul(31)
                    .wrapping_add(inputs.iter().flatten().map(|&b| i64::from(b)).sum::<i64>());
                *x as u64
            });
            self.hashes[i].push(world.hash() ^ outside);
        }
        self.changes[i].extend(self.nets[i].player_changes().iter().map(|&c| (tick, c)));
        if !self.nets[i].desyncs().is_empty() {
            self.events[i].push((tick, self.nets[i].desyncs().len()));
        }
        self.seen[i].push(inputs);
        if let Some(world) = &self.worlds[i] {
            self.nets[i].end_tick(world, tick);
        }
        self.ticks[i] += 1;
        true
    }
    fn step(&mut self, steps: usize) {
        for _ in 0..steps {
            self.tick_clock();
            for i in 0..self.nets.len() {
                let ran = self.advance(i);
                // A joiner catches up several ticks a frame, as the game
                // loop has it do.
                let mut extra = 0;
                while ran && extra < 20 && self.nets[i].catching_up() && self.advance(i) {
                    extra += 1;
                }
                let (most, now) = &mut self.stalls[i];
                *now = if ran { 0 } else { *now + 1 };
                *most = (*most).max(*now);
            }
        }
    }
    /// Steps until every peer ran `tick` ticks; returns the steps it took.
    fn run_to(&mut self, tick: u64) -> usize {
        for steps in 0..5000 {
            if self.ticks.iter().all(|&t| t >= tick) {
                return steps;
            }
            self.step(1);
        }
        panic!("stuck at ticks {:?}, states {:?}", self.ticks, self.states());
    }
    /// Every peer that ran a tick saw the same inputs in it as the host.
    fn assert_agree(&self) {
        for (i, seen) in self.seen.iter().enumerate().skip(1) {
            for (k, inputs) in seen.iter().enumerate() {
                let tick = self.first[i] + k as u64;
                // A client may run up to `input_delay` ticks ahead of the host.
                if tick >= self.ticks[0] {
                    break;
                }
                assert_eq!(
                    inputs, &self.seen[0][tick as usize],
                    "endpoint {i}, tick {tick}: other inputs than the host's"
                );
                if self.simulate {
                    assert_eq!(
                        self.hashes[i][k], self.hashes[0][tick as usize],
                        "endpoint {i}, tick {tick}: another world than the host's"
                    );
                }
            }
            let host: Vec<_> = self.changes[0]
                .iter()
                .filter(|(t, _)| *t >= self.first[i] && *t < self.ticks[i])
                .copied()
                .collect();
            let mine: Vec<_> = self.changes[i]
                .iter()
                .filter(|(t, _)| *t > self.first[i])
                .copied()
                .collect();
            let host_after: Vec<_> = host.into_iter().filter(|(t, _)| *t > self.first[i]).collect();
            assert_eq!(
                mine, host_after,
                "endpoint {i}: other players joined and left than on the host"
            );
        }
    }
    /// Steps until endpoint `i` ran `tick` ticks.
    fn run_peer_to(&mut self, i: usize, tick: u64) -> usize {
        for steps in 0..20_000 {
            if self.ticks[i] >= tick {
                return steps;
            }
            self.step(1);
        }
        panic!(
            "endpoint {i} stuck at tick {}, states {:?}, errors {:?}",
            self.ticks[i],
            self.states(),
            self.errors()
        );
    }
    fn errors(&self) -> Vec<Option<String>> {
        self.nets.iter().map(|n| n.error().map(str::to_string)).collect()
    }
    fn states(&self) -> Vec<LockstepState> {
        self.nets.iter().map(Lockstep::state).collect()
    }
    /// Every peer saw, for every tick it ran, exactly what each player set
    /// `delay` ticks before (nothing for the first `delay` ticks).
    fn assert_inputs(&self, delay: u64) {
        // Player number → endpoint (join order depends on packet order).
        let mut endpoints = vec![0; self.nets.len()];
        for (i, net) in self.nets.iter().enumerate() {
            endpoints[net.player()] = i;
        }
        for (peer, ticks) in self.seen.iter().enumerate() {
            for (tick, inputs) in ticks.iter().enumerate() {
                let tick = tick as u64;
                let expected: Vec<Vec<u8>> = endpoints
                    .iter()
                    .map(|&e| {
                        if tick < delay {
                            Vec::new()
                        } else {
                            input(e, tick - delay, self.input_len)
                        }
                    })
                    .collect();
                assert!(inputs == &expected, "peer {peer}, tick {tick}: wrong inputs");
            }
        }
    }
}

fn header(kind: u8) -> Vec<u8> {
    let mut p = MAGIC.to_vec();
    p.extend([VERSION, kind]);
    p
}

/// A hello from an address that never answers its challenge, or nothing but
/// the wrong nonce for other kinds.
fn unproven(kind: u8, nonce: u64) -> Vec<u8> {
    let mut p = header(kind);
    if kind == super::lockstep::HELLO {
        super::gate::Hello::write(&mut p, SEED, 0, nonce, &[0xAB; super::messages::COOKIE]);
    } else {
        p.extend_from_slice(&nonce.to_le_bytes());
        p.push(3);
    }
    p
}

/// Players join and stay, whatever comes from addresses that don't prove
/// themselves or without a session's nonce.
fn only_proven_addresses_count(mut s: Session) {
    const STRANGERS: std::ops::Range<usize> = 10..18;
    s.script(|n| {
        n.unproven = true;
        for i in STRANGERS {
            n.inject(addr(i), addr(0), unproven(super::lockstep::HELLO, i as u64));
        }
    });
    s.run_to(40);
    let hello = unproven(super::lockstep::HELLO, 1).len();
    let answers: Vec<Vec<u8>> = {
        let net = s.net.lock().unwrap();
        let to = |a: SocketAddr| STRANGERS.clone().any(|i| addr(i) == a);
        net.log.iter().filter(|d| to(d.to)).map(|d| d.bytes.clone()).collect()
    };
    assert!(!answers.is_empty(), "a hello is answered");
    for answer in &answers {
        assert_eq!(answer[5], super::lockstep::CHALLENGE, "no slot, no welcome");
        assert!(answer.len() <= hello, "an answer is no larger than the hello");
    }
    s.script(|n| {
        for i in 1..3 {
            for kind in [super::lockstep::BYE, super::lockstep::REJECT] {
                n.inject(addr(i), addr(0), unproven(kind, 5));
                n.inject(addr(0), addr(i), unproven(kind, 5));
            }
        }
    });
    let at = s.ticks[0];
    s.run_to(at + 40);
    assert!(
        s.states().iter().all(|&state| state == LockstepState::Running),
        "{:?}",
        s.errors()
    );
    let guests = [1, 2].map(|i| s.nets[i].player());
    assert!(
        guests.iter().all(|&p| s.nets[0].is_present(p)),
        "both guests still play"
    );
}

#[test]
fn an_address_proves_itself_before_it_gets_a_slot() {
    only_proven_addresses_count(Session::new(3, |n| n, |_| {}));
}

/// An INPUTS packet carrying one tick of `stream`, acknowledging nothing.
fn forged_inputs(players: usize, stream: u8, tick: u64, data: &[u8]) -> Vec<u8> {
    let mut p = header(INPUTS);
    p.push(players as u8);
    for _ in 0..players {
        p.extend(0u64.to_le_bytes());
    }
    p.push(1);
    p.push(stream);
    p.extend(tick.to_le_bytes());
    p.push(1);
    p.extend((data.len() as u16).to_le_bytes());
    p.extend(data);
    p
}

#[test]
fn every_peer_sees_the_same_inputs_through_latency() {
    for via in EVERY_VIA {
        let instant = Session::via(via, 3, |n| n, |_| {}).run_to(40);
        let mut s = Session::via(via, 3, |n| n, |n| n.delay = 4);
        let delayed = s.run_to(40);
        assert!(
            delayed > instant,
            "{via:?}: latency costs steps: {delayed} vs {instant}"
        );
        s.assert_inputs(3);
        assert_eq!(s.states(), [LockstepState::Running; 3]);
        let mut players = [s.nets[1].player(), s.nets[2].player()];
        players.sort_unstable();
        assert_eq!(players, [1, 2], "{via:?}");
        assert_eq!(s.nets[2].players(), 3, "the host decides the player count");

        // The host's settings reach the joiners.
        let mut s = Session::via(via, 2, |n| n.input_delay(6), |_| {});
        s.run_to(20);
        s.assert_inputs(6);
    }
}

#[test]
fn loss_duplication_and_reordering_cost_only_time() {
    for via in EVERY_VIA {
        let mut s = Session::via(
            via,
            3,
            |n| n,
            |n| {
                n.delay = 2;
                via.drop_one_in(n, 3);
                n.duplicate = true;
                n.newest_first = true;
            },
        );
        s.run_to(200);
        s.assert_inputs(3);
        assert_eq!(s.states(), [LockstepState::Running; 3], "{via:?}");
    }
}

#[test]
fn random_loss_and_jitter_cost_only_time() {
    for via in EVERY_VIA {
        let mut s = Session::via(
            via,
            4,
            |n| n,
            |n| {
                n.delay = 3;
                n.jitter = 5;
                n.loss_per_mille = 100;
            },
        );
        s.run_to(150);
        s.assert_inputs(3);
        assert_eq!(s.states(), [LockstepState::Running; 4], "{via:?}");
    }
}

#[test]
fn refused_and_failed_sends_are_loss_and_recover() {
    let mut s = Session::new(2, |n| n, |_| {});
    s.run_to(10);
    s.script(|n| {
        n.refuse.insert(addr(1), 25);
        n.fail_send.insert(addr(0), std::io::ErrorKind::ConnectionReset);
    });
    let before = s.ticks.clone();
    s.step(5);
    assert!(
        s.ticks[0] < before[0] + 5,
        "the host waits for inputs the guest could not send"
    );
    s.run_to(60);
    s.assert_inputs(3);
    assert_eq!(s.net.lock().unwrap().refused, 25);
    assert_eq!(s.states(), [LockstepState::Running; 2]);
}

#[test]
fn receive_errors_are_skipped_and_keep_the_session() {
    let mut s = Session::new(2, |n| n, |_| {});
    s.run_to(10);
    for _ in 0..20 {
        s.script(|n| {
            n.fail_recv.insert(addr(0), std::io::ErrorKind::ConnectionReset);
            n.fail_recv.insert(addr(1), std::io::ErrorKind::Other);
        });
        s.step(1);
    }
    assert!(s.net.lock().unwrap().fail_recv.is_empty(), "every error was hit");
    s.run_to(60);
    s.assert_inputs(3);
    assert!(s.nets.iter().all(|n| n.error().is_none()));
}

#[test]
fn a_transport_failure_ends_the_session_with_its_message() {
    let mut s = Session::new(2, |n| n, |_| {});
    s.run_to(10);
    s.script(|n| {
        n.fail_transport.insert(addr(1), "the lobby is gone".into());
    });
    s.step(1);
    assert_eq!(s.nets[1].state(), LockstepState::Lost);
    assert_eq!(s.nets[1].error(), Some("the lobby is gone"));
    let stopped = s.ticks[1];
    s.step(10);
    assert_eq!(s.ticks[1], stopped, "a lost session runs no more ticks");
}

#[test]
fn a_silent_peer_is_lost_after_the_timeout_in_simulated_time() {
    for via in EVERY_VIA {
        let timeout = Duration::from_millis(500);
        let mut s = Session::via(via, 2, |n| n.timeout(timeout), |_| {});
        s.run_to(10);
        s.script(|n| n.cut = true);
        let cut_at = s.now;
        // Silence shorter than the timeout only stalls.
        while s.now - cut_at + STEP <= timeout {
            s.step(1);
            assert_eq!(
                s.states(),
                [LockstepState::Running; 2],
                "{via:?} after {:?}",
                s.now - cut_at
            );
        }
        s.step(3);
        // The host drops the silent client and plays on; the client,
        // which can't go on without the host, loses the session.
        assert_eq!(s.states(), [LockstepState::Running, LockstepState::Lost], "{via:?}");
        assert_eq!(s.nets[1].error(), Some("player 0 stopped answering"));
        assert!(!s.nets[0].is_present(1), "{via:?}: the slot is vacant");
        // The link coming back doesn't revive the client.
        s.script(|n| n.cut = false);
        let stopped = s.ticks[1];
        s.step(20);
        assert_eq!(s.ticks[1], stopped);
        assert!(s.ticks[0] > stopped + 10, "{via:?}: the host goes on");
    }
}

#[test]
fn joining_gives_up_after_the_timeout_when_nobody_answers() {
    let timeout = Duration::from_millis(300);
    let net: Shared = Default::default();
    let mut guest = Lockstep::transported(port(&net, 1), Some(addr(0)), 0).timeout(timeout);
    guest.begin(SEED, &TestEngine);
    let start = Instant::now();
    let mut now = Duration::ZERO;
    while now <= timeout {
        assert!(!guest.ready_at(0, start + now));
        assert!(guest.waited(start + now), "still trying after {now:?}");
        assert_eq!(guest.state(), LockstepState::Connecting);
        now += STEP;
    }
    assert!(!guest.waited(start + now));
    assert_eq!(guest.state(), LockstepState::Lost);
    // The reason names the causes, a host of another engine version among
    // them: its hellos are ignored, never answered (STABILITY.md).
    let error = guest.error().expect("a reason");
    assert!(error.starts_with("nobody answered at "), "{error}");
    assert!(error.contains("another Ponko version"), "{error}");
    // It kept saying hello, to the host only.
    let n = net.lock().unwrap();
    assert!(n.log.len() >= 3, "{} hellos", n.log.len());
    assert!(n.log.iter().all(|d| d.to == addr(0)));
}

/// A host whose players don't all join in time says how many came, and
/// what may keep the others out.
#[test]
fn a_host_gives_up_after_the_timeout_and_says_who_joined() {
    let timeout = Duration::from_millis(300);
    let mut s = Session::with_seeds(3, &[SEED, SEED], |n| n.timeout(timeout), |_| {});
    s.step(10);
    assert_eq!(s.nets[0].state(), LockstepState::Connecting);
    let start = s.at();
    let mut now = Duration::ZERO;
    while s.nets[0].waited(start + now) {
        s.step(1);
        now += STEP;
        assert!(now < timeout * 3, "the host gave up");
    }
    let error = s.nets[0].error().expect("a reason");
    assert!(error.starts_with("2 of 3 players joined within"), "{error}");
    assert!(error.contains("another Ponko version"), "{error}");
}

#[test]
fn malformed_foreign_and_forged_packets_are_ignored() {
    let mut s = Session::new(3, |n| n, |_| {});
    s.run_to(10);
    let stranger = addr(9);
    let everyone: Vec<SocketAddr> = (0..3).map(addr).collect();
    for round in 0..30u64 {
        let far = s.ticks.iter().max().unwrap() + 3;
        s.script(|n| {
            for &to in &everyone {
                // Noise: too short, not ours, another protocol version, an
                // unknown kind, a cut-off packet.
                n.inject(stranger, to, vec![]);
                n.inject(stranger, to, b"CR".to_vec());
                n.inject(stranger, to, b"HTTP/1.1 200 OK\r\n\r\n".to_vec());
                let mut other_version = MAGIC.to_vec();
                other_version.extend([VERSION + 1, INPUTS, 3]);
                n.inject(addr(0), to, other_version);
                n.inject(addr(0), to, header(99));
                let cut_off = forged_inputs(3, 1, far, b"evil");
                n.inject(addr(1), to, cut_off[..cut_off.len() - 5].to_vec());
                // A stranger can't send inputs, say goodbye or welcome anyone.
                n.inject(stranger, to, forged_inputs(3, 1, far, b"evil"));
                n.inject(stranger, to, header(super::lockstep::BYE));
                n.inject(stranger, to, header(super::lockstep::START));
            }
            // Guests can't send the host's or each other's inputs to the host...
            n.inject(addr(1), addr(0), forged_inputs(3, 0, far, b"evil"));
            n.inject(addr(1), addr(0), forged_inputs(3, 2, far, b"evil"));
            n.inject(addr(2), addr(0), forged_inputs(3, 7, far, b"evil"));
            // ...a guest doesn't take inputs from another guest, and nobody
            // can replace a guest's own inputs.
            n.inject(addr(2), addr(1), forged_inputs(3, 0, far, b"evil"));
            n.inject(addr(0), addr(1), forged_inputs(3, 1, far + round, b"evil"));
        });
        s.step(1);
    }
    s.run_to(80);
    s.assert_inputs(3);
    assert_eq!(s.states(), [LockstepState::Running; 3]);
}

#[test]
fn oversized_datagrams_never_arrive() {
    let mut s = Session::new(2, |n| n, |_| {});
    s.run_to(10);
    let far = s.ticks[0] + 3;
    s.script(|n| {
        let big = forged_inputs(2, 1, far, &vec![b'x'; 1600]);
        n.inject(addr(1), addr(0), big);
    });
    s.run_to(60);
    s.assert_inputs(3);
}

#[test]
fn packets_fit_the_limit_with_the_largest_inputs() {
    for players in [2, 8] {
        let mut s = Session::new(players, |n| n, |n| n.drop_every = 5);
        s.input_len = MAX_INPUT_BYTES;
        s.run_to(40);
        s.assert_inputs(3);
        let largest = s.net.lock().unwrap().largest;
        assert!(
            largest > MAX_INPUT_BYTES && largest <= PACKET,
            "{players} players: largest packet {largest}"
        );
    }
}

/// Through the relay, the largest lockstep packets travel inside the lobby
/// protocol's datagrams, which stay within the transport's MTU.
#[cfg(feature = "lobby")]
#[test]
fn relayed_packets_with_the_largest_inputs_fit_the_mtu() {
    for players in [2, 8] {
        let mut s = Session::relayed(players, |n| n, |n| Via::Relay.drop_one_in(n, 5));
        s.input_len = MAX_INPUT_BYTES;
        s.run_to(40);
        s.assert_inputs(3);
        assert_eq!(s.states(), vec![LockstepState::Running; players]);
        let largest = s.net.lock().unwrap().largest;
        assert!(
            largest > MAX_INPUT_BYTES && largest <= super::scripted::MTU,
            "{players} players: largest datagram {largest}"
        );
    }
}

#[test]
fn a_full_host_and_a_different_seed_refuse_the_joiner() {
    // Three endpoints, a host for two: the second joiner is one too many.
    let mut s = Session::with_seeds(2, &[SEED; 3], |n| n, |_| {});
    s.step(30);
    assert_eq!(s.states()[..2], [LockstepState::Running; 2]);
    assert_eq!(s.nets[2].state(), LockstepState::Lost);
    assert_eq!(s.nets[2].error(), Some("the session is full"));
    assert!(s.ticks[0] > 10 && s.ticks[2] == 0, "the session went on without it");

    let mut s = Session::with_seeds(2, &[SEED, SEED + 1], |n| n, |_| {});
    s.step(30);
    assert_eq!(s.nets[1].state(), LockstepState::Lost);
    assert_eq!(s.nets[1].error(), Some("the host uses a different Game::seed"));
    assert_eq!(s.nets[0].state(), LockstepState::Connecting, "the host keeps waiting");
}

#[test]
fn different_worlds_are_reported_on_both_sides() {
    let world = |x: f32| {
        let mut w = World::new();
        w.count::<Place>();
        w.spawn((Place(x),));
        Some(w)
    };
    let mut same = Session::new(2, |n| n.checksum_every(4), |n| n.delay = 2);
    same.worlds = vec![world(1.0), world(1.0)];
    same.run_to(40);
    assert!(same.nets.iter().all(|n| n.desync().is_none()));

    for via in EVERY_VIA {
        let mut s = Session::via(via, 2, |n| n.checksum_every(4), |n| n.delay = 2);
        s.worlds = vec![world(1.0), world(2.0)];
        s.run_to(40);
        for (i, net) in s.nets.iter().enumerate() {
            let d = net
                .desync()
                .unwrap_or_else(|| panic!("{via:?}: peer {i} noticed nothing"));
            assert_eq!(
                (d.tick, d.player),
                (3, 1 - i),
                "the first checked tick, the other player"
            );
            assert_eq!(d.components, ["Place"]);
        }
        assert_eq!(
            s.states(),
            [LockstepState::Running; 2],
            "a desync is reported, not fatal"
        );
    }
}

#[test]
fn a_leaving_peer_resends_until_the_others_have_its_inputs() {
    let mut s = Session::new(2, |n| n, |_| {});
    s.run_to(20);
    // The guest's last packets are lost: it ran ticks the host has no
    // inputs for yet, then stops.
    s.script(|n| {
        n.refuse.insert(addr(1), 3);
    });
    s.tick_clock();
    assert!(s.advance(1), "the guest runs one more tick");
    let last = s.ticks[1];
    let needed = last + 3; // its inputs reach `input_delay` ticks ahead
    let end = s.at() + Duration::from_secs(1);
    let mut steps = 0;
    loop {
        s.tick_clock();
        steps += 1;
        assert!(steps < 100, "the goodbye never finished");
        let now = s.at();
        let done = s.nets[1].linger_step(now, end);
        // (Once the goodbye arrives the slot is vacant and the host could
        // run on for ever.)
        while s.ticks[0] < needed && s.advance(0) {}
        if done {
            break;
        }
    }
    assert!(steps > 1, "it had to resend first");
    assert_eq!(s.ticks[0], needed, "the host ran every tick the guest had inputs for");
    assert!(s.at() < end, "settled, not timed out");
    s.assert_inputs(3);
    // The goodbye arrived: the host freed the guest's slot.
    s.tick_clock();
    s.advance(0);
    let host = s.nets[0].session.as_ref().unwrap();
    assert!(host.peers.is_empty());
}

#[test]
fn a_leaving_peer_gives_up_on_a_quiet_peer() {
    let mut s = Session::new(2, |n| n, |_| {});
    s.run_to(20);
    s.script(|n| n.cut = true);
    s.tick_clock();
    assert!(s.advance(1));
    let left_at = s.now;
    let end = s.at() + Duration::from_secs(1);
    loop {
        let now = s.at();
        if s.nets[1].linger_step(now, end) {
            break;
        }
        s.tick_clock();
        assert!(s.now - left_at < Duration::from_secs(1), "waited for the deadline");
    }
    let waited = s.now - left_at;
    assert!(waited > GONE - 3 * STEP && waited <= GONE + 3 * STEP, "{waited:?}");
}

#[test]
fn the_same_script_gives_the_same_traffic() {
    for via in EVERY_VIA {
        same_traffic(via);
    }
}

/// Two runs of one script send the same datagrams. Through the relay, the
/// lobby connections start with random nonces, so the datagrams compare
/// by sender, receiver, size and due tick.
fn same_traffic(via: Via) {
    let run = || -> Vec<Datagram> {
        let mut s = Session::via(
            via,
            3,
            |n| n,
            |n| {
                n.delay = 1;
                via.drop_one_in(n, 4);
                n.duplicate = true;
            },
        );
        s.run_to(60);
        std::mem::take(&mut s.net.lock().unwrap().log)
    };
    let (a, b) = (run(), run());
    assert!(a.len() > 100);
    if via == Via::Direct {
        assert_eq!(a, b);
    } else {
        let shape = |log: &[Datagram]| -> Vec<_> { log.iter().map(|d| (d.from, d.to, d.bytes.len(), d.due)).collect() };
        assert_eq!(shape(&a), shape(&b), "{via:?}");
    }
}

/// The lobby server tells the room at once when a member leaves it: a
/// relay session doesn't wait out the silence timeout for a player who is
/// gone. The room's host leaving ends every client's session; a client
/// leaving frees its slot and the others play on.
#[cfg(feature = "lobby")]
#[test]
fn through_the_relay_a_host_leaving_ends_at_once_and_a_client_frees_its_slot() {
    for leaver in [0, 2] {
        let mut s = Session::relayed(3, |n| n, |_| {});
        s.run_to(20);
        assert_eq!(s.states(), vec![LockstepState::Running; 3]);
        let player = s.nets[leaver].player();
        s.nets[leaver]
            .relay_lobby()
            .expect("a relay session")
            .leave_room()
            .unwrap();
        // Well within the 10 s timeout: a few relay round trips.
        s.step(20);
        assert_eq!(s.nets[leaver].state(), LockstepState::Lost);
        if leaver == 0 {
            for i in [1, 2] {
                assert_eq!(
                    s.nets[i].state(),
                    LockstepState::Lost,
                    "endpoint {i} after the host left"
                );
                assert_eq!(s.nets[i].error(), Some("the host left the lobby room"), "endpoint {i}");
            }
        } else {
            let at = s.ticks[0];
            s.run_peer_to(0, at + 20);
            s.run_peer_to(1, at + 20);
            for i in [0, 1] {
                assert_eq!(
                    s.nets[i].state(),
                    LockstepState::Running,
                    "endpoint {i} after a client left"
                );
                assert!(!s.nets[i].is_present(player), "endpoint {i}");
            }
        }
    }
}

/// A unit of the test simulation: its owner and a position that every
/// tick changes in query order (so a world visited in another order goes
/// another way).
#[derive(Clone, Copy, Debug, ponko_ecs::Component)]
struct Unit {
    owner: u8,
    x: i64,
}

/// Units carrying this move between archetypes now and then.
#[derive(Clone, Copy, Debug, ponko_ecs::Component)]
struct Marked(u32);

/// Bulk that makes the state take many chunks.
#[derive(Clone, Copy, Debug, ponko_ecs::Component)]
struct Filler(u64, u64);

/// A running sum over every unit, in the order the query visits them.
#[derive(Clone, Copy, Debug, Default)]
struct Total(i64);

plain!(Unit, |u| [u.owner.into(), u.x as u64], |[owner, x]| Unit {
    owner: owner as u8,
    x: x as i64
});
plain!(Marked, |m| [m.0.into(), 0], |[m, _]| Marked(m as u32));
plain!(Filler, |f| [f.0, f.1], |[a, b]| Filler(a, b));
plain!(Total, |t| [t.0 as u64, 0], |[t, _]| Total(t as i64));

/// Where something is.
#[derive(Clone, Copy, Debug, ponko_ecs::Component)]
struct Place(f32);
plain!(Place, |p| [p.0.to_bits().into(), 0], |[x, _]| Place(f32::from_bits(
    x as u32
)));

/// A simulation state outside the world, shared with a [`JoinState`].
type Outside = std::sync::Arc<std::sync::Mutex<i64>>;

/// The world every simulated peer starts with.
fn sim_world() -> World {
    let mut w = World::new();
    w.count::<Unit>();
    w.count::<Marked>();
    w.count::<Filler>();
    w.count_resource::<Total>();
    w.insert_resource(Total(0));
    w.spawn_batch((0..2000u64).map(|i| (Filler(i, i.wrapping_mul(0x9E37_79B9_7F4A_7C15)),)));
    w
}

/// One tick of the test simulation: every player's input spawns a unit,
/// units move by the running sum (order matters), every fourth tick the
/// first unit visited goes and every third a unit changes archetype.
fn sim(world: &mut World, tick: u64, inputs: &[Vec<u8>]) {
    for (p, input) in inputs.iter().enumerate() {
        if let Some(&b) = input.first() {
            world.spawn((Unit {
                owner: p as u8,
                x: i64::from(b),
            },));
        }
    }
    let mut total = world.resource::<Total>().0;
    let mut first = None;
    let mut flip = None;
    for (e, unit) in world.query::<(ponko_ecs::Entity, &mut Unit)>().iter() {
        total = total.wrapping_mul(31).wrapping_add(unit.x);
        unit.x = unit.x.wrapping_add(total & 7);
        first.get_or_insert(e);
        if (total as u64).is_multiple_of(5) {
            flip = Some(e);
        }
    }
    world.resource_mut::<Total>().0 = total;
    if tick.is_multiple_of(4)
        && let Some(e) = first
    {
        world.despawn(e);
    }
    if tick.is_multiple_of(3)
        && let Some(e) = flip.filter(|&e| Some(e) != first || !tick.is_multiple_of(4))
    {
        if world.get::<Marked>(e).is_some() {
            world.remove::<Marked>(e);
        } else {
            world.insert(e, Marked(tick as u32));
        }
    }
}

/// The game's own state for the join: the outside counter, then the
/// engine's world as the engine would send it.
struct WithOutside(Outside);

impl JoinState for WithOutside {
    fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0.lock().unwrap().to_le_bytes());
        let save = world.save();
        out.extend_from_slice(&(save.len() as u64).to_le_bytes());
        out.extend_from_slice(&save);
        world.save_arrangement(out);
    }
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), ponko_base::error::Error> {
        let short = || "short".to_string();
        let (counter, rest) = bytes.split_first_chunk::<8>().ok_or_else(short)?;
        let (len, rest) = rest.split_first_chunk::<8>().ok_or_else(short)?;
        let (save, arrangement) = rest
            .split_at_checked(u64::from_le_bytes(*len) as usize)
            .ok_or_else(short)?;
        world.load(save)?;
        world.restore_arrangement(arrangement).map_err(|e| e.to_string())?;
        *self.0.lock().unwrap() = i64::from_le_bytes(*counter);
        Ok(())
    }
}

/// A two-player session that a third player joins after `ticks`, on
/// a network shaped by `script`. Runs until the joiner ran `after` ticks
/// past the host's tick when it joined, then checks every tick agrees.
fn third_joins(ticks: u64, after: u64, script: impl FnOnce(&mut Network)) -> Session {
    let mut s = Session::started_with(3, 2, |n| n.checksum_every(4), script).simulated();
    s.input_len = 4;
    s.run_to(ticks);
    let j = s.add_joiner(|n| n);
    let target = s.ticks[0] + after;
    s.run_peer_to(j, target);
    s.assert_agree();
    assert_eq!(s.states(), [LockstepState::Running; 3], "errors {:?}", s.errors());
    assert!(s.nets.iter().all(|n| n.desync().is_none()), "a desync after the join");
    assert_eq!(s.nets[j].player(), 2);
    s
}

#[test]
fn a_third_player_joins_a_running_session_and_runs_the_same_world() {
    let s = third_joins(30, 60, |n| n.delay = 2);
    let j = 2;
    // The joiner loaded the state before a tick past the 30th, and ran
    // every tick from it with the host's inputs and the host's world.
    assert!(s.first[j] >= 30, "joined at {}", s.first[j]);
    assert!(s.hashes[j].len() >= 40);
    // Everyone saw the join in the same tick: the first with its inputs.
    let joined: Vec<u64> = s.changes[..2]
        .iter()
        .map(|c| c.iter().find(|(_, c)| *c == PlayerChange::Joined(2)).expect("a join").0)
        .collect();
    assert_eq!(joined[0], joined[1]);
    assert!(s.nets.iter().all(|n| n.is_present(2)));
    let from = joined[0] as usize;
    assert!(
        s.seen[0][from..].iter().any(|i| i[2].starts_with(b"e2")),
        "its inputs count from then"
    );
    assert!(s.seen[0][..from].iter().all(|i| i[2].is_empty()), "and not before");
    let stats = s.nets[j].join_stats().expect("joiner stats");
    assert_eq!(stats.tick, s.first[j]);
    assert!(
        stats.bytes > 10 * super::lockstep::CHUNK as u64,
        "{} bytes: many chunks",
        stats.bytes
    );
    let host = s.nets[0].join_stats().expect("host stats");
    assert_eq!(host.tick, stats.tick);
    assert_eq!(host.bytes, stats.bytes);
}

/// The first `input_delay` ticks have no inputs to send. Players who come
/// in them (everybody presses Join at once) start after them; they waited
/// for those inputs, and the whole session for them.
#[test]
fn a_player_joins_in_the_first_ticks_of_a_session() {
    let mut s = Session::started_with(3, 1, |n| n.checksum_every(4).input_delay(8), |n| n.delay = 0).simulated();
    s.input_len = 4;
    s.run_to(1);
    let joiners = [s.add_joiner(|n| n), s.add_joiner(|n| n)];
    for j in joiners {
        s.run_peer_to(j, 40);
        assert_eq!(s.first[j], 8, "from the first tick with inputs");
    }
    s.assert_agree();
}

#[test]
fn a_join_under_loss_duplication_and_reordering_costs_only_time() {
    third_joins(20, 60, |n| {
        n.delay = 2;
        n.drop_every = 3;
        n.duplicate = true;
        n.newest_first = true;
    });
    third_joins(20, 60, |n| {
        n.delay = 3;
        n.jitter = 5;
        n.loss_per_mille = 150;
    });
}

#[test]
fn two_players_join_at_once() {
    let mut s = Session::started_with(4, 2, |n| n.checksum_every(4), |n| n.delay = 2).simulated();
    s.input_len = 4;
    s.run_to(20);
    let a = s.add_joiner(|n| n);
    s.step(3);
    let b = s.add_joiner(|n| n);
    let target = s.ticks[0] + 80;
    s.run_peer_to(a, target);
    s.run_peer_to(b, target);
    s.assert_agree();
    assert_eq!(s.states(), [LockstepState::Running; 4], "errors {:?}", s.errors());
    let mut players = [s.nets[a].player(), s.nets[b].player()];
    players.sort_unstable();
    assert_eq!(players, [2, 3]);
    assert!(s.nets.iter().all(|n| (0..4).all(|p| n.is_present(p))));
}

#[test]
fn a_session_starts_with_fewer_players_and_runs_on_its_own() {
    let mut s = Session::started_with(4, 1, |n| n, |_| {}).simulated();
    s.run_to(50);
    assert_eq!(s.states(), [LockstepState::Running]);
    assert!(s.nets[0].is_present(0));
    assert!(!s.nets[0].is_present(1), "vacant slots have nobody");
    assert!(
        s.seen[0]
            .iter()
            .all(|inputs| inputs.len() == 4 && inputs[1..].iter().all(Vec::is_empty))
    );
}

#[test]
fn a_leaving_player_frees_the_slot_and_the_session_goes_on() {
    let mut s = Session::new(3, |n| n, |n| n.delay = 2).simulated();
    s.input_len = 4;
    s.run_to(20);
    let leaver = 2;
    let player = s.nets[leaver].player();
    let end = s.at() + Duration::from_secs(1);
    loop {
        s.tick_clock();
        let now = s.at();
        let done = s.nets[leaver].linger_step(now, end);
        s.advance(0);
        s.advance(1);
        if done {
            break;
        }
    }
    // Gone: nothing it sends arrives any more.
    s.script(|n| {
        n.cut_off.insert(addr(leaver));
    });
    s.step(2);
    let left_at = s.ticks[0];
    // Not a stall: the others go on at once, without the leaver.
    let steps = s.run_peer_to(0, left_at + 30) + s.run_peer_to(1, left_at + 30);
    assert!(steps <= 40, "{steps} steps for 30 ticks");
    for i in [0, 1] {
        assert_eq!(s.nets[i].state(), LockstepState::Running);
        assert!(!s.nets[i].is_present(player));
        let left: Vec<u64> = s.changes[i]
            .iter()
            .filter(|(_, c)| *c == PlayerChange::Left(player))
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(left.len(), 1, "endpoint {i}: {:?}", s.changes[i]);
    }
    assert_eq!(s.changes[0].last(), s.changes[1].last(), "the same tick on both");
    // Both ran the same ticks with the same worlds.
    let common = s.ticks[0].min(s.ticks[1]) as usize;
    assert_eq!(s.hashes[0][..common], s.hashes[1][..common]);
    assert_eq!(s.seen[0][..common], s.seen[1][..common]);
}

#[test]
fn a_dropped_player_rejoins_its_slot_with_the_token() {
    let timeout = Duration::from_millis(400);
    let mut s = Session::new(3, |n| n.timeout(timeout).checksum_every(4), |n| n.delay = 2).simulated();
    s.input_len = 4;
    s.run_to(20);
    let gone = 2;
    let player = s.nets[gone].player();
    let token = s.nets[gone].token().expect("a token once welcomed");
    assert_ne!(Some(token), s.nets[1].token(), "a token per slot");
    // Its link goes: the host drops it after the timeout, the others go on.
    s.script(|n| {
        n.cut_off.insert(addr(gone));
    });
    let cut = s.ticks[0];
    s.run_peer_to(0, cut + 20);
    assert_eq!(s.nets[gone].state(), LockstepState::Lost);
    assert_eq!(s.nets[0].state(), LockstepState::Running);
    assert!(!s.nets[0].is_present(player));
    let stalled = s.stalls[0].0 as u32;
    assert!(STEP * stalled <= timeout + 4 * STEP, "the host stalled {stalled} steps");
    // With the token, from a new address, the player gets its slot back.
    let back = s.add_joiner(|n| n.rejoin(token));
    let target = s.ticks[0] + 50;
    s.run_peer_to(back, target);
    assert_eq!(s.nets[back].player(), player, "its old slot");
    s.assert_agree();
    for i in [0, 1, back] {
        assert_eq!(
            s.nets[i].state(),
            LockstepState::Running,
            "endpoint {i}: {:?}",
            s.errors()
        );
        assert!(s.nets[i].is_present(player));
    }
    let changes = |i: usize| -> Vec<PlayerChange> { s.changes[i].iter().map(|&(_, c)| c).collect() };
    assert_eq!(changes(0), [PlayerChange::Left(player), PlayerChange::Joined(player)]);
    assert_eq!(s.changes[0], s.changes[1]);
    assert!(s.nets.iter().all(|n| n.desync().is_none()));
    assert_eq!(s.nets[back].token(), Some(token), "the same slot, the same token");
}

#[test]
fn a_player_whose_game_crashed_comes_back_from_the_same_address() {
    // Over Steam a player's address is their Steam id: the same one again.
    let mut s = Session::new(3, |n| n, |n| n.delay = 2).simulated();
    s.input_len = 4;
    s.run_to(20);
    let player = s.nets[2].player();
    let token = s.nets[2].token().unwrap();
    s.stalls = vec![(0, 0); 3];
    s.start_over(2, |n| n);
    let target = s.ticks[0] + 50;
    let steps = s.run_peer_to(2, target);
    assert!(steps < 150, "{steps} steps");
    assert_eq!(s.nets[2].player(), player, "the only free slot");
    assert_ne!(s.nets[2].token(), Some(token), "who it is, only the token would say");
    s.assert_agree();
    for i in 0..3 {
        assert_eq!(s.nets[i].state(), LockstepState::Running, "{i}: {:?}", s.errors());
        assert!(s.nets[i].is_present(player));
    }
    for i in [0, 1] {
        assert!(s.stalls[i].0 < 20, "endpoint {i} waited {} steps", s.stalls[i].0);
        let changes: Vec<PlayerChange> = s.changes[i].iter().map(|&(_, c)| c).collect();
        assert_eq!(changes, [PlayerChange::Left(player), PlayerChange::Joined(player)]);
    }
    // And in the middle of the download, with its token.
    let token = s.nets[2].token().unwrap();
    s.start_over(2, |n| n.rejoin(token));
    s.step(8);
    s.start_over(2, |n| n.rejoin(token));
    let target = s.ticks[0] + 50;
    s.run_peer_to(2, target);
    assert_eq!((s.nets[2].player(), s.nets[2].token()), (player, Some(token)));
    s.assert_agree();
}

#[test]
fn a_damaged_state_fails_the_join_and_leaves_the_others_running() {
    let mut s = Session::started_with(3, 2, |n| n, |n| n.delay = 2).simulated();
    s.run_to(20);
    // Flip a byte in the middle of every state chunk, after its header.
    s.script(|n| {
        n.mangle = Some(Box::new(|bytes: &mut Vec<u8>| {
            if bytes.len() > 200 && bytes[5] == super::lockstep::SNAP {
                bytes[150] ^= 0x40;
            }
        }));
    });
    let j = s.add_joiner(|n| n);
    s.step(300);
    assert_eq!(s.nets[j].state(), LockstepState::Lost);
    let error = s.nets[j].error().expect("a reason");
    assert!(error.contains("arrived damaged"), "{error}");
    assert_eq!(s.ticks[j], 0, "it ran nothing");
    assert_eq!(&s.states()[..2], [LockstepState::Running; 2]);
    assert!(s.ticks[0] > 200, "the others never waited for it");
    assert!(!s.nets[0].is_present(2));
}

#[test]
fn a_joiner_whose_world_loads_differently_reports_the_desync() {
    let mut s = Session::started_with(3, 2, |n| n, |n| n.delay = 2).simulated();
    s.run_to(20);
    let j = s.add_joiner(|n| n);
    // The joiner doesn't know `Filler`: its loaded world lacks it.
    let mut w = World::new();
    w.count::<Unit>();
    w.count::<Marked>();
    w.count_resource::<Total>();
    s.worlds[j] = Some(w);
    s.step(300);
    assert_eq!(s.nets[j].state(), LockstepState::Lost);
    let error = s.nets[j].error().expect("a reason");
    assert!(error.starts_with("joining at tick "), "{error}");
    assert_eq!(&s.states()[..2], [LockstepState::Running; 2]);
}

#[test]
fn a_games_own_state_joins_through_its_hook() {
    let counters: Vec<Outside> = (0..3).map(|_| Outside::default()).collect();
    let mut s = Session::started_with(3, 2, |n| n, |n| n.delay = 2).simulated();
    // Each peer's own handle on its own outside state.
    for (i, net) in s.nets.iter_mut().enumerate() {
        let n = std::mem::take(net);
        *net = n.join_state(WithOutside(counters[i].clone()));
        s.outside[i] = Some(counters[i].clone());
    }
    s.input_len = 4;
    s.run_to(25);
    let j = s.add_joiner(|n| n.join_state(WithOutside(counters[2].clone())));
    s.outside[j] = Some(counters[2].clone());
    let target = s.ticks[0] + 40;
    s.run_peer_to(j, target);
    // The hashes include the outside counter: had it not arrived, the
    // joiner's would differ from its first tick on.
    s.assert_agree();
    assert_ne!(*counters[2].lock().unwrap(), 0);
    assert_eq!(s.states(), [LockstepState::Running; 3]);
}

#[path = "served_conformance.rs"]
mod served;

#[path = "desync_conformance.rs"]
mod desync;
