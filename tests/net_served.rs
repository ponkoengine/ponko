//! Server-ordered lockstep (`Lockstep::serve`): the server decides what goes
//! into every tick and never waits for a client. Every test runs each peer
//! in its own thread over the in-memory link (`Lockstep::serve_loopback`), with
//! injected latency, jitter and loss where it says so, and checks that every
//! peer ends with the same world.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ponko::net::{DropReason, Lockstep, LockstepState, LoopbackLink, MAX_INPUT_BYTES, PlayerChange, ServeOptions};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

/// A player's order: the `n`th this player gave.
#[derive(Serialize, Deserialize, Clone, Copy)]
struct Order {
    n: u32,
}

/// What an order builds: every peer builds the same from the same orders.
#[derive(Serialize, Deserialize, Clone, Copy, Component)]
struct Site {
    owner: u32,
    n: u32,
    placed: u64,
}

/// Wanders with seeded randomness, pulled by the sites, so any difference
/// in the orders or their ticks spreads through the world.
#[derive(Serialize, Deserialize, Clone, Copy, Component)]
struct Walker {
    x: f32,
    y: f32,
}

/// How one peer plays.
#[derive(Clone, Copy)]
struct Plan {
    hz: u32,
    /// The tick a client stops before (the server goes on until every
    /// client stopped).
    end: u64,
    /// A client gives an order every this many ticks (0: never).
    order_every: u64,
    /// At this tick the peer's game thread sleeps this long.
    stall: Option<(u64, Duration)>,
}

/// What a peer saw.
#[derive(Clone, Debug, Default)]
struct Seen {
    hash: Option<u64>,
    /// (tick, change) from the peer's first tick on.
    changes: Vec<(u64, PlayerChange)>,
    /// When each tick ran.
    times: Vec<(u64, Instant)>,
    first_tick: Option<u64>,
    player: usize,
    token: Option<u64>,
    error: Option<String>,
    /// Orders given.
    sent: u32,
    /// (owner, n, placed) of every site, at the end.
    sites: Vec<(u32, u32, u64)>,
    max_backlog: u64,
    /// The client's input delay, every 30 ticks.
    delays: Vec<u32>,
    /// Pending inputs seen in a tick, and how many of them were scheduled.
    pending_seen: usize,
    pending_scheduled: usize,
    /// A pending input whose tick was before the one running.
    pending_in_past: bool,
    /// Server: drops it made, with the tick.
    drops: Vec<(u64, usize, DropReason)>,
    /// Server: per player, (input delay, rtt, late inputs) at the end.
    links: Vec<(usize, u32, Duration, u64)>,
    stats_bytes: u64,
    busy: Duration,
    ticks_run: u64,
    /// Ticks run when the stats were taken, at the end.
    stats_ticks: u64,
}

fn setup(ctx: &mut Ctx) {
    ctx.world.reflect::<Site>();
    ctx.world.reflect::<Walker>();
    let mut rng = ctx.random().stream(11);
    for _ in 0..200 {
        ctx.world.spawn((Walker {
            x: rng.range(0.0, 100.0),
            y: rng.range(0.0, 100.0),
        },));
    }
}

/// Builds a site for every order in the tick, then walks.
fn simulate(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    for p in 0..ctx.net.lockstep.players() {
        if let Some(Order { n }) = ctx.net.lockstep.input::<Order>(p) {
            ctx.world.spawn((Site {
                owner: p as u32,
                n,
                placed: tick,
            },));
        }
    }
    let pull = ctx
        .world
        .query::<&Site>()
        .iter()
        .fold(0.0f32, |a, s| a + s.n as f32 * 0.001 + s.owner as f32 * 0.01);
    let random = ctx.random();
    ctx.world.query::<(Entity, &mut Walker)>().for_each(|(e, w)| {
        w.x += random.of(e).range(-1.0, 1.0) + pull.sin() * 0.1;
        w.y += random.of(e).range(-1.0, 1.0);
    });
}

/// Runs one peer until its plan's end (a server: until `done` reaches
/// `clients`), recording what it saw.
fn peer(net: Lockstep, plan: Plan, server: bool, done: Arc<AtomicUsize>, clients: usize) -> thread::JoinHandle<Seen> {
    thread::spawn(move || {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let record = seen.clone();
        let all_done = done.clone();
        let started = Instant::now();
        let world = Game::new("served", 1, 1)
            .fixed_hz(plan.hz)
            .lockstep(net)
            .sim_system(simulate)
            .sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let mut s = record.lock().unwrap();
                s.first_tick.get_or_insert(tick);
                s.player = ctx.net.lockstep.player();
                s.token = s.token.or(ctx.net.lockstep.token());
                s.times.push((tick, Instant::now()));
                s.max_backlog = s.max_backlog.max(ctx.net.lockstep.backlog());
                s.ticks_run += 1;
                for &c in ctx.net.lockstep.player_changes() {
                    s.changes.push((tick, c));
                }
                for d in ctx.net.lockstep.drops() {
                    s.drops.push((tick, d.player, d.reason));
                }
                if tick.is_multiple_of(30) {
                    let delay = ctx.net.lockstep.current_input_delay();
                    s.delays.push(delay);
                }
                let pending = ctx.net.lockstep.pending_inputs();
                s.pending_seen += pending.len();
                s.pending_scheduled += pending.iter().filter(|p| p.scheduled()).count();
                s.pending_in_past |= pending.iter().any(|p| p.scheduled() && p.tick() < tick);
                if plan.order_every > 0 && ctx.net.lockstep.has_player() && tick.is_multiple_of(plan.order_every) {
                    let n = s.sent;
                    ctx.net.lockstep.set_input(&Order { n });
                    s.sent += 1;
                }
                let at_end = tick + 1 == plan.end;
                if at_end {
                    s.hash = Some(ponko::reflect::world_hash(&ctx.world));
                    let mut sites: Vec<_> = ctx
                        .world
                        .query::<&Site>()
                        .iter()
                        .map(|s| (s.owner, s.n, s.placed))
                        .collect();
                    sites.sort_unstable();
                    s.sites = sites;
                    s.stats_bytes = ctx.net.lockstep.stats().bytes_sent;
                    s.busy = ctx.net.lockstep.stats().busy;
                    s.stats_ticks = s.ticks_run;
                    if server {
                        s.links = (0..ctx.net.lockstep.players())
                            .filter_map(|p| {
                                ctx.net
                                    .lockstep
                                    .player_link(p)
                                    .map(|l| (p, l.input_delay, l.rtt, l.late_inputs))
                            })
                            .collect();
                    }
                }
                let stall = plan.stall.filter(|&(at, _)| at == tick);
                drop(s);
                if let Some((_, pause)) = stall {
                    thread::sleep(pause);
                }
                let finished = if server {
                    (tick + 1 >= plan.end && all_done.load(Ordering::SeqCst) >= clients)
                        || started.elapsed() > Duration::from_secs(90)
                } else {
                    tick + 1 >= plan.end
                };
                if finished {
                    ctx.quit();
                }
            })
            .run_headless_with(u64::MAX, setup);
        let _ = world;
        let mut s = seen.lock().unwrap().clone();
        if s.hash.is_none() && s.error.is_none() {
            s.error = Some("never got to the end".into());
        }
        if !server {
            done.fetch_add(1, Ordering::SeqCst);
        }
        s
    })
}

/// Runs a server and its clients with one plan each; returns what each saw
/// (the server first).
fn run(nets: Vec<Lockstep>, plans: Vec<Plan>) -> Vec<Seen> {
    let clients = nets.len() - 1;
    let done = Arc::new(AtomicUsize::new(0));
    let runs: Vec<_> = nets
        .into_iter()
        .zip(plans)
        .enumerate()
        .map(|(i, (net, plan))| peer(net, plan, i == 0, done.clone(), clients))
        .collect();
    runs.into_iter().map(|r| r.join().unwrap()).collect()
}

fn plan(hz: u32, end: u64, order_every: u64) -> Plan {
    Plan {
        hz,
        end,
        order_every,
        stall: None,
    }
}

/// Every peer ended with the server's world, and saw the same joins and
/// leaves in the same ticks from its first tick on.
fn assert_same_worlds(seen: &[Seen]) {
    let server = seen[0].hash.expect("the server got to the end");
    for (i, s) in seen.iter().enumerate().skip(1) {
        assert_eq!(
            s.hash,
            Some(server),
            "client {i} ended with another world: {:?}",
            s.error
        );
        let first = s.first_tick.expect("ran a tick");
        let theirs: Vec<_> = seen[0]
            .changes
            .iter()
            .filter(|(t, _)| *t >= first && *t < s.times.last().unwrap().0 + 1)
            .copied()
            .collect();
        assert_eq!(s.changes, theirs, "client {i} saw other joins and leaves");
    }
}

/// Every player's orders ran in order, each exactly once: none dropped,
/// none twice. Orders still in flight at the end may be missing.
fn assert_orders_ran_once(seen: &[Seen]) {
    let sites = &seen[0].sites;
    for s in seen.iter().filter(|s| s.sent > 0) {
        let owner = s.player as u32;
        let ns: Vec<u32> = sites.iter().filter(|x| x.0 == owner).map(|x| x.1).collect();
        let expected: Vec<u32> = (0..ns.len() as u32).collect();
        assert_eq!(
            ns, expected,
            "player {owner}'s orders ran out of order, twice or not at all"
        );
        assert!(
            ns.len() as u32 + 64 >= s.sent && !ns.is_empty(),
            "player {owner} gave {} orders, {} ran",
            s.sent,
            ns.len()
        );
    }
}

#[test]
fn every_peer_runs_the_same_world_through_latency_jitter_and_loss() {
    let link = LoopbackLink::new()
        .delay(Duration::from_millis(15))
        .jitter(Duration::from_millis(25))
        .loss(0.05)
        .seed(3);
    let nets = Lockstep::serve_loopback(3, ServeOptions::default().with_max_players(8), link);
    let seen = run(nets, vec![plan(60, 300, 2); 4]);
    assert_same_worlds(&seen);
    assert_orders_ran_once(&seen);
    // The server plays too: its own orders ran.
    assert!(seen[0].sent > 0 && seen[0].sites.iter().any(|s| s.0 == 0));
    // Every client joined, and each sees itself join once, in its first
    // tick or soon after: clients that ask about the same time share one
    // capture, so a later one starts from an earlier tick and is present
    // from the tick after it joined. A capture is shared for two seconds:
    // 120 ticks at this test's 60 Hz.
    for s in &seen[1..] {
        let first = s.first_tick.unwrap();
        let own: Vec<u64> = s
            .changes
            .iter()
            .filter(|(_, c)| *c == PlayerChange::Joined(s.player))
            .map(|(tick, _)| *tick)
            .collect();
        assert!(
            own.len() == 1 && (first..=first + 120).contains(&own[0]),
            "first tick {first}: {:?}",
            s.changes
        );
    }
}

/// How long `seen` waited between two ticks at most, over ticks in `range`.
fn longest_gap(seen: &Seen, range: std::ops::Range<Instant>) -> Duration {
    seen.times
        .windows(2)
        .filter(|w| range.contains(&w[1].1))
        .map(|w| w[1].1 - w[0].1)
        .max()
        .unwrap_or_default()
}

#[test]
fn a_stalled_client_does_not_hold_the_others_up() {
    let link = LoopbackLink::new()
        .delay(Duration::from_millis(5))
        .jitter(Duration::from_millis(5));
    let nets = Lockstep::serve_loopback(3, ServeOptions::default().with_dedicated(true), link);
    let stall = Duration::from_millis(1500);
    let mut plans = vec![plan(60, 360, 3); 4];
    // The third client's game thread stops for 1.5 s at its tick 120.
    plans[3].stall = Some((120, stall));
    let seen = run(nets, plans);
    assert_same_worlds(&seen);
    assert_orders_ran_once(&seen);
    // While it was stalled, the server and the other clients went on at the
    // tick rate. Measured: the longest wait between two ticks while one
    // client stalls for 1.5 s, against 1/60 s per tick.
    let stalled = &seen[3];
    let (at, began) = stalled.times.iter().find(|(t, _)| *t == 120).copied().unwrap();
    let woke = stalled.times.iter().find(|(t, _)| *t == at + 1).unwrap().1;
    assert!(woke - began >= stall);
    let server_gap = longest_gap(&seen[0], began..woke);
    let client_gap = longest_gap(&seen[1], began..woke);
    println!(
        "stall of {stall:?}: longest wait between ticks while it lasted: server {server_gap:?}, \
         another client {client_gap:?}; the stalled client caught up a backlog of {} ticks",
        stalled.max_backlog
    );
    assert!(
        server_gap < Duration::from_millis(250),
        "the server waited {server_gap:?}"
    );
    assert!(
        client_gap < Duration::from_millis(250),
        "a client waited {client_gap:?}"
    );
    // Server ticks during the stall: about stall * 60.
    let during = seen[0].times.iter().filter(|(_, t)| (began..woke).contains(t)).count();
    assert!(during >= 60, "the server ran {during} ticks in a 1.5 s stall");
    // The stalled client caught up by running ticks back to back.
    assert!(stalled.max_backlog >= 30, "backlog {}", stalled.max_backlog);
}

#[test]
fn late_inputs_run_in_a_later_tick_and_are_never_dropped() {
    // A 70 ms round trip at 60 Hz needs about 5 ticks of delay; the server
    // may give only 1, so most inputs arrive after the tick they asked for.
    let link = LoopbackLink::new()
        .delay(Duration::from_millis(35))
        .jitter(Duration::from_millis(10))
        .loss(0.02);
    let options = ServeOptions::default().with_max_players(4).with_input_delay(1, 1);
    let nets = Lockstep::serve_loopback(2, options, link);
    let seen = run(nets, vec![plan(60, 300, 1); 3]);
    assert_same_worlds(&seen);
    assert_orders_ran_once(&seen);
    let late: u64 = seen[0].links.iter().map(|l| l.3).sum();
    assert!(late > 50, "late inputs: {:?}", seen[0].links);
    // A client sees its inputs as pending, with the tick they run in.
    let c = &seen[1];
    assert!(c.pending_seen > 0 && c.pending_scheduled > 0, "{c:?}");
    assert!(!c.pending_in_past, "an input that already ran was still pending");
}

#[test]
fn the_input_delay_follows_the_measured_round_trip() {
    let delay_with = |one_way: u64| {
        let link = LoopbackLink::new().delay(Duration::from_millis(one_way));
        let nets = Lockstep::serve_loopback(1, ServeOptions::default().with_dedicated(true), link);
        let seen = run(nets, vec![plan(60, 180, 2); 2]);
        assert_same_worlds(&seen);
        let (_, delay, rtt, _) = seen[0].links[0];
        assert_eq!(
            seen[1].delays.last(),
            Some(&delay),
            "the client uses the server's choice"
        );
        (delay, rtt)
    };
    let (near, near_rtt) = delay_with(0);
    let (far, far_rtt) = delay_with(60);
    println!("input delay: {near} ticks at {near_rtt:?}, {far} ticks at {far_rtt:?}");
    assert!(near <= 3, "{near} ticks at {near_rtt:?}");
    assert!(far_rtt >= Duration::from_millis(110), "{far_rtt:?}");
    assert!(far >= 8 && far > near, "{far} ticks at {far_rtt:?}");
}

#[test]
fn a_client_too_far_behind_is_dropped_and_rejoins_its_slot() {
    let options = ServeOptions::default().with_dedicated(true).with_max_behind(30);
    // Two clients play; a third endpoint rejoins later.
    let mut nets = Lockstep::serve_loopback(3, options, LoopbackLink::new().delay(Duration::from_millis(2)));
    let spare = nets.pop().unwrap();
    let done = Arc::new(AtomicUsize::new(0));
    let end = 420;
    let mut plans = vec![plan(60, end, 4); 3];
    plans[2].stall = Some((90, Duration::from_millis(1200)));
    let clients = 3;
    let mut runs: Vec<_> = nets
        .into_iter()
        .zip(plans)
        .enumerate()
        .map(|(i, (net, plan))| peer(net, plan, i == 0, done.clone(), clients))
        .collect();
    let dropped = runs.pop().unwrap().join().unwrap();
    assert!(dropped.hash.is_none(), "the dropped client never got to the end");
    let token = dropped.token.expect("a rejoin token");
    let rejoin = peer(spare.rejoin(token), plan(60, end, 4), false, done.clone(), clients);
    let rejoined = rejoin.join().unwrap();
    let mut seen: Vec<Seen> = runs.into_iter().map(|r| r.join().unwrap()).collect();
    let server = &seen[0];
    let slot = dropped.player;
    assert_eq!(server.drops.len(), 1, "{:?}", server.drops);
    let (drop_tick, player, reason) = server.drops[0];
    assert_eq!(player, slot);
    assert!(
        matches!(reason, DropReason::FellBehind { behind, limit: 30 } if behind > 30),
        "{reason:?}"
    );
    println!("dropped at tick {drop_tick}: {reason:?}");
    // Everyone still in saw it leave in the same tick.
    assert!(server.changes.contains(&(drop_tick, PlayerChange::Left(slot))));
    assert!(seen[1].changes.contains(&(drop_tick, PlayerChange::Left(slot))));
    // It came back into its own slot and ended with the same world.
    assert_eq!(rejoined.player, slot);
    assert_eq!(rejoined.changes.first().map(|c| c.1), Some(PlayerChange::Joined(slot)));
    seen.push(rejoined);
    assert_same_worlds(&seen);
}

#[test]
fn sixty_four_players_stay_in_step() {
    players_stay_in_step(64, 300, 5);
}

/// More players than 64, half the most a server takes.
#[test]
fn a_hundred_and_twenty_eight_players_stay_in_step() {
    players_stay_in_step(128, 240, 8);
}

fn players_stay_in_step(players: usize, end: u64, order_every: u64) {
    let options = ServeOptions::default().with_dedicated(true).with_max_players(players);
    let link = LoopbackLink::new()
        .delay(Duration::from_millis(5))
        .jitter(Duration::from_millis(5));
    let nets = Lockstep::serve_loopback(players, options, link);
    let seen = run(nets, vec![plan(60, end, order_every); players + 1]);
    assert_same_worlds(&seen);
    assert_orders_ran_once(&seen);
    let mut slots: Vec<usize> = seen[1..].iter().map(|s| s.player).collect();
    slots.sort_unstable();
    assert_eq!(slots, (0..players).collect::<Vec<_>>(), "every slot had its own client");
    let owners: std::collections::BTreeSet<u32> = seen[0].sites.iter().map(|s| s.0).collect();
    assert_eq!(owners.len(), players, "every player's orders ran");
}

#[test]
fn a_dedicated_server_runs_headless_under_run_server() {
    use ponko::server::{ServerConfig, ServerStatus};
    let options = ServeOptions::default().with_dedicated(true).with_max_players(4);
    let mut nets = Lockstep::serve_loopback(2, options, LoopbackLink::new());
    let server = nets.remove(0);
    let done = Arc::new(AtomicUsize::new(0));
    let clients: Vec<_> = nets
        .into_iter()
        .map(|net| peer(net, plan(60, 90, 3), false, done.clone(), 2))
        .collect();
    let hashes = Arc::new(Mutex::new(Vec::new()));
    let record = hashes.clone();
    let world = Game::new("dedicated", 1, 1)
        .fixed_hz(60)
        .lockstep(server)
        .sim_system(simulate)
        .sim_system(move |ctx: &mut Ctx| {
            assert!(!ctx.net.lockstep.has_player());
            if ctx.time.sim_tick() + 1 == 90 {
                record.lock().unwrap().push(ponko::reflect::world_hash(&ctx.world));
            }
        })
        .setup(setup)
        .run_server(
            ServerConfig::new()
                .max_ticks(150)
                .signals(false)
                .log_format(ponko::server::LogFormat::Off),
        );
    assert_eq!(world.resource::<ServerStatus>().tick, 150);
    let server_hash = hashes.lock().unwrap()[0];
    for c in clients {
        let s = c.join().unwrap();
        assert_eq!(s.hash, Some(server_hash), "{:?}", s.error);
        assert!(s.sent > 0);
    }
}

/// A large command as a peer ran it: (tick, player, length, checksum).
type Command = (u64, usize, usize, u64);

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
fn commands_larger_than_a_packet_run_whole_in_the_same_tick_on_every_peer() {
    const LIMIT: usize = 32 * 1024;
    let sizes = [1, MAX_INPUT_BYTES, MAX_INPUT_BYTES + 1, LIMIT];
    let link = LoopbackLink::new()
        .delay(Duration::from_millis(10))
        .jitter(Duration::from_millis(20))
        .loss(0.05)
        .seed(7);
    let options = ServeOptions::default().with_max_players(4).with_max_input_bytes(LIMIT);
    let nets = Lockstep::serve_loopback(2, options, link);
    let done = Arc::new(AtomicUsize::new(0));
    let runs: Vec<_> = nets
        .into_iter()
        .enumerate()
        .map(|(i, net)| {
            let done = done.clone();
            thread::spawn(move || {
                let ran = Arc::new(Mutex::new((Vec::<Command>::new(), None::<String>)));
                let record = ran.clone();
                let all_done = done.clone();
                let started = Instant::now();
                let mut next = 0;
                Game::new("served", 1, 1)
                    .fixed_hz(60)
                    .lockstep(net)
                    .sim_system(move |ctx: &mut Ctx| {
                        let tick = ctx.time.sim_tick();
                        let mut r = record.lock().unwrap();
                        for p in 0..ctx.net.lockstep.players() {
                            let bytes = ctx.net.lockstep.input_bytes(p);
                            if bytes.first() == Some(&b'C') {
                                r.0.push((tick, p, bytes.len(), checksum(bytes)));
                            }
                        }
                        // The first client sends the commands, one at a time;
                        // the second keeps sending small inputs meanwhile.
                        if i == 1 && ctx.net.lockstep.has_player() && next < sizes.len() {
                            assert_eq!(ctx.net.lockstep.input_limit(), LIMIT);
                            let refused = ctx
                                .net
                                .lockstep
                                .try_set_input_bytes(&vec![b'C'; LIMIT + 1])
                                .unwrap_err();
                            assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
                            assert!(refused.to_string().contains("32769 bytes"), "{refused}");
                            let mut command: Vec<u8> = (0..sizes[next]).map(|k| (k * 7 + next) as u8).collect();
                            command[0] = b'C';
                            if ctx.net.lockstep.try_set_input_bytes(&command).is_ok() {
                                next += 1;
                            }
                        }
                        if i == 2 && tick.is_multiple_of(2) {
                            ctx.net.lockstep.set_input_bytes(b"x");
                        }
                        let finished = if i == 0 {
                            all_done.load(Ordering::SeqCst) == 2
                        } else {
                            r.0.len() == sizes.len() && r.0.last().is_some_and(|c| tick > c.0 + 20)
                        };
                        if finished || started.elapsed() > Duration::from_secs(60) {
                            if !finished {
                                r.1 = Some(format!("peer {i} never finished: {:?}", ctx.net.lockstep.error()));
                            }
                            ctx.quit();
                        }
                    })
                    .run_headless(u64::MAX);
                if i > 0 {
                    done.fetch_add(1, Ordering::SeqCst);
                }
                let r = ran.lock().unwrap();
                r.clone()
            })
        })
        .collect();
    let ran: Vec<_> = runs.into_iter().map(|r| r.join().unwrap()).collect();
    for (i, (_, error)) in ran.iter().enumerate() {
        assert_eq!(error, &None, "peer {i}");
    }
    let server = &ran[0].0;
    assert_eq!(
        server.iter().map(|c| c.2).collect::<Vec<_>>(),
        sizes,
        "every command ran once, in order"
    );
    for (i, (commands, _)) in ran.iter().enumerate().skip(1) {
        assert_eq!(commands, server, "client {i} ran other commands or in other ticks");
    }
}

#[test]
fn a_client_joins_a_server_over_udp() {
    let server = Lockstep::serve("127.0.0.1:0", ServeOptions::default().with_max_players(4)).unwrap();
    let addr = server.local_addr().unwrap();
    let client = Lockstep::join(addr).unwrap();
    assert_eq!(client.state(), LockstepState::Connecting);
    let seen = run(vec![server, client], vec![plan(60, 120, 2); 2]);
    assert_same_worlds(&seen);
    assert_orders_ran_once(&seen);
}

/// What a server-ordered session costs, in a release build:
/// `cargo test --release --test net_served -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement; run it in release"]
fn served_cost() {
    for players in [8, 64] {
        for (what, every) in [("an order every tick", 1), ("an order every 30 ticks", 30)] {
            let options = ServeOptions::default().with_dedicated(true).with_max_players(players);
            let nets = Lockstep::serve_loopback(players, options, LoopbackLink::new());
            let ticks = 600;
            let seen = run(nets, vec![plan(60, ticks, every); players + 1]);
            assert_same_worlds(&seen);
            let server = &seen[0];
            let run_ticks = server.stats_ticks as f64;
            let down = server.stats_bytes as f64 / run_ticks / players as f64;
            let up: f64 = seen[1..]
                .iter()
                .map(|s| s.stats_bytes as f64 / s.stats_ticks as f64)
                .sum::<f64>()
                / players as f64;
            let busy = server.busy.as_secs_f64() * 1e6 / run_ticks;
            println!(
                "{players} players, {what}: server to each client {down:.0} B/tick, each client to the server \
                 {up:.0} B/tick; the server's session work {busy:.1} µs/tick"
            );
        }
    }
}
