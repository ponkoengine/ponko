//! Many clients joining a server-ordered session (`Lockstep::serve`) at about
//! the same time, with a large game state kept outside the ECS: one capture
//! serves them all, the server's memory doesn't grow with them, and the
//! players already in don't wait. (Its own test binary: it installs an
//! allocator that tells the server's memory from the clients'.)
//!
//! The measurement with a 50 MB state and 32 joiners is
//! `cargo test --release -p ponko --test net_served_joins -- --ignored --nocapture`.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ponko::net::{JoinState, JoinStats, Lockstep, LoopbackLink, ServeOptions, StateHash, StateSections};
use ponko::prelude::*;

// ---------------------------------------------------------------------------
// Memory by side: every allocation carries the side of the thread that made
// it (client threads say so), so the server's live bytes are known exactly,
// whichever thread frees them.

thread_local! {
    static CLIENT: Cell<bool> = const { Cell::new(false) };
}

/// Live bytes of the server's side (everything but client threads), and
/// the most since the last reset.
static SERVER_LIVE: AtomicI64 = AtomicI64::new(0);
static SERVER_PEAK: AtomicI64 = AtomicI64::new(0);

struct BySide;

/// Room in front of every allocation for its side.
fn prefix(layout: Layout) -> usize {
    layout.align().max(16)
}

fn widen(layout: Layout) -> Option<Layout> {
    Layout::from_size_align(layout.size() + prefix(layout), layout.align().max(16)).ok()
}

fn count(client: bool, bytes: i64) {
    if !client {
        let now = SERVER_LIVE.fetch_add(bytes, Ordering::Relaxed) + bytes;
        SERVER_PEAK.fetch_max(now, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for BySide {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(wide) = widen(layout) else {
            return std::ptr::null_mut();
        };
        // SAFETY: `wide` has a non-zero size (the prefix).
        let base = unsafe { System.alloc(wide) };
        if base.is_null() {
            return base;
        }
        let client = CLIENT.try_with(Cell::get).unwrap_or(false);
        // SAFETY: the prefix is at least 16 bytes of the allocation.
        unsafe {
            let ptr = base.add(prefix(layout));
            ptr.sub(1).write(u8::from(client));
            count(client, layout.size() as i64);
            ptr
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `alloc` with this layout.
        unsafe {
            let client = ptr.sub(1).read() != 0;
            count(client, -(layout.size() as i64));
            let base = ptr.sub(prefix(layout));
            System.dealloc(base, widen(layout).unwrap_unchecked());
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `ptr` came from `alloc` with this layout; the side stays.
        unsafe {
            let client = ptr.sub(1).read() != 0;
            let base = ptr.sub(prefix(layout));
            let wide = widen(layout).unwrap_unchecked();
            let grown = System.realloc(base, wide, new_size + prefix(layout));
            if grown.is_null() {
                return grown;
            }
            count(client, new_size as i64 - layout.size() as i64);
            grown.add(prefix(layout))
        }
    }
}

#[global_allocator]
static ALLOCATOR: BySide = BySide;

// ---------------------------------------------------------------------------
// The game: a large state in a resource, which inputs poke.

/// The simulation's state, kept outside the ECS: bulk bytes, with a hash
/// of every change kept up to date.
struct Big {
    data: Vec<u8>,
    hash: u64,
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Big {
    fn new(bytes: usize) -> Big {
        let mut data = Vec::with_capacity(bytes);
        let mut s = 0x1234_5678u64;
        while data.len() < bytes {
            s = mix(s);
            data.extend_from_slice(&s.to_le_bytes()[..8.min(bytes - data.len())]);
        }
        Big { data, hash: 1 }
    }
    fn poke(&mut self, at: u64, v: u8) {
        if self.data.is_empty() {
            return;
        }
        let at = (at % self.data.len() as u64) as usize;
        self.data[at] ^= v;
        self.hash = mix(self.hash ^ (at as u64) << 8 ^ u64::from(self.data[at]));
    }
}

/// The game's own check: the hash of every change.
struct BigHash;

impl StateHash for BigHash {
    fn hash(&mut self, world: &World, sections: &mut StateSections) {
        sections.hash("big", world.resource::<Big>().hash);
    }
}

/// The game's state for joiners; counts the server's captures.
struct BigState {
    captures: Arc<AtomicUsize>,
    capture_time: Arc<Mutex<Duration>>,
}

impl JoinState for BigState {
    fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
        let started = Instant::now();
        let big = world.resource::<Big>();
        out.reserve(8 + big.data.len());
        out.extend_from_slice(&big.hash.to_le_bytes());
        out.extend_from_slice(&big.data);
        self.captures.fetch_add(1, Ordering::SeqCst);
        *self.capture_time.lock().unwrap() += started.elapsed();
    }
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), String> {
        let (hash, data) = bytes.split_first_chunk::<8>().ok_or("too short")?;
        world.insert_resource(Big {
            data: data.to_vec(),
            hash: u64::from_le_bytes(*hash),
        });
        Ok(())
    }
}

fn simulate(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    let inputs: Vec<(usize, u8)> = (0..ctx.net.lockstep.players())
        .filter_map(|p| ctx.net.lockstep.input::<u8>(p).map(|v| (p, v)))
        .collect();
    let big = ctx.world.resource_mut::<Big>();
    big.poke(tick.wrapping_mul(1_000_003), 1);
    for (p, v) in inputs {
        big.poke(tick.wrapping_mul(7919) ^ (p as u64) << 20, v | 1);
    }
}

// ---------------------------------------------------------------------------
// Peers.

/// What one peer saw.
#[derive(Default)]
struct Seen {
    /// When each tick ran.
    times: Vec<(u64, Instant)>,
    /// `Big::hash` after each tick.
    hashes: BTreeMap<u64, u64>,
    /// When it had caught up after joining.
    caught_up: Option<Instant>,
    join_stats: Option<JoinStats>,
    error: Option<String>,
    /// Server: (when, bytes sent so far), every tick.
    sent: Vec<(Instant, u64)>,
}

struct Shared {
    stop: AtomicBool,
    /// Joiners that caught up and ran their ticks after.
    done: AtomicUsize,
}

/// Runs a peer until `shared.stop` (a joiner: until it caught up and ran
/// `after` more ticks).
fn peer(
    net: Lockstep,
    server: bool,
    state_bytes: usize,
    after: Option<u64>,
    shared: Arc<Shared>,
    captures: Arc<AtomicUsize>,
    capture_time: Arc<Mutex<Duration>>,
) -> thread::JoinHandle<Seen> {
    thread::spawn(move || {
        CLIENT.with(|c| c.set(!server));
        let seen = Arc::new(Mutex::new(Seen::default()));
        let record = seen.clone();
        let mut since_caught_up = 0u64;
        let net = net
            .checksum_every(60)
            .state_hash(BigHash)
            .join_state(BigState { captures, capture_time });
        let world = Game::new("joins", 1, 1)
            .fixed_hz(60)
            .lockstep(net)
            .sim_system(|ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                if ctx.net.lockstep.has_player() && tick.is_multiple_of(4) {
                    ctx.net
                        .lockstep
                        .set_input(&((tick as u8) ^ (ctx.net.lockstep.player() as u8)));
                }
            })
            .sim_system(simulate)
            .sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let now = Instant::now();
                let mut s = record.lock().unwrap();
                s.times.push((tick, now));
                s.hashes.insert(tick, ctx.world.resource::<Big>().hash);
                if server {
                    s.sent.push((now, ctx.net.lockstep.stats().bytes_sent));
                    s.join_stats = ctx.net.lockstep.join_stats();
                }
                if !server && s.caught_up.is_none() && ctx.net.lockstep.join_progress().is_none() {
                    s.caught_up = Some(now);
                    s.join_stats = ctx.net.lockstep.join_stats();
                }
                if s.caught_up.is_some() {
                    since_caught_up += 1;
                }
                let finished = match after {
                    Some(after) => since_caught_up >= after,
                    None => shared.stop.load(Ordering::SeqCst),
                };
                if finished {
                    if after.is_some() {
                        shared.done.fetch_add(1, Ordering::SeqCst);
                    }
                    ctx.quit();
                }
            })
            .run_headless_with(u64::MAX, move |ctx| {
                // Only the server starts with the state; clients load it.
                ctx.world
                    .insert_resource(Big::new(if server { state_bytes } else { 0 }));
            });
        drop(world);
        let mut s = std::mem::take(&mut *seen.lock().unwrap());
        if s.caught_up.is_none() && !server {
            s.error = Some("never caught up".into());
        }
        s
    })
}

/// How long `seen` waited between two ticks at most, over ticks run in
/// `from..to`.
fn longest_gap(seen: &Seen, from: Instant, to: Instant) -> Duration {
    seen.times
        .windows(2)
        .filter(|w| w[1].1 >= from && w[1].1 <= to)
        .map(|w| w[1].1 - w[0].1)
        .max()
        .unwrap_or_default()
}

/// What a burst of joins cost.
struct Burst {
    captures: usize,
    capture_time: Duration,
    server_stats: Option<JoinStats>,
    /// The server's live bytes when the burst began, and at most during it.
    memory_before: i64,
    memory_peak: i64,
    /// Bytes the server sent from the burst's start until every joiner
    /// caught up, and how long that took.
    bytes: u64,
    took: Duration,
    /// Per joiner: from its start until it caught up.
    join_times: Vec<Duration>,
    server_gap: Duration,
    present_gap: Duration,
    /// The longest gap before the burst, for comparison.
    quiet_gap: Duration,
}

/// A dedicated server with `present` clients playing; once they're in,
/// `joiners` more start within `spread`, each joining. Every peer ends with
/// the server's state.
fn burst(state_bytes: usize, present: usize, joiners: usize, spread: Duration, link: Option<LoopbackLink>) -> Burst {
    let players = present + joiners;
    let options = ServeOptions::default().with_dedicated(true).with_max_players(players);
    // In memory over `link`, or over UDP on localhost: a joiner's session
    // is made when it starts.
    let (mut nets, mut later): (Vec<Lockstep>, Vec<Option<Lockstep>>) = match link {
        Some(link) => {
            let mut nets = Lockstep::serve_loopback(players, options, link);
            let later = nets.split_off(1 + present).into_iter().map(Some).collect();
            (nets, later)
        }
        None => {
            let server = Lockstep::serve("127.0.0.1:0", options).unwrap();
            let addr = server.local_addr().unwrap();
            let mut nets = vec![server];
            nets.extend((0..present).map(|_| Lockstep::join(addr).unwrap()));
            (nets, (0..joiners).map(|_| None).collect())
        }
    };
    let addr = nets[0].local_addr();
    let shared = Arc::new(Shared {
        stop: AtomicBool::new(false),
        done: AtomicUsize::new(0),
    });
    let captures = Arc::new(AtomicUsize::new(0));
    let capture_time = Arc::new(Mutex::new(Duration::ZERO));
    let spawn = |net: Lockstep, server: bool, after: Option<u64>| {
        peer(
            net,
            server,
            state_bytes,
            after,
            shared.clone(),
            captures.clone(),
            capture_time.clone(),
        )
    };
    let mut nets = std::mem::take(&mut nets).into_iter();
    let server = spawn(nets.next().unwrap(), true, None);
    let present: Vec<_> = nets.map(|n| spawn(n, false, None)).collect();
    // Let the first ones join and play a while.
    thread::sleep(Duration::from_secs(3) + Duration::from_millis(state_bytes as u64 / 200_000));
    let quiet_from = Instant::now() - Duration::from_secs(1);
    let captures_before = captures.load(Ordering::SeqCst);
    let capture_time_before = *capture_time.lock().unwrap();
    let memory_before = SERVER_LIVE.load(Ordering::SeqCst);
    SERVER_PEAK.store(memory_before, Ordering::SeqCst);
    let began = Instant::now();
    let step = spread / u32::try_from(joiners.max(1)).unwrap();
    let mut joining = Vec::new();
    let mut starts = Vec::new();
    for net in later.iter_mut() {
        let net = net.take().unwrap_or_else(|| Lockstep::join(addr.unwrap()).unwrap());
        starts.push(Instant::now());
        joining.push(spawn(net, false, Some(120)));
        thread::sleep(step);
    }
    let deadline = Instant::now() + Duration::from_secs(300);
    while shared.done.load(Ordering::SeqCst) < joiners && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let memory_peak = SERVER_PEAK.load(Ordering::SeqCst);
    let joined: Vec<Seen> = joining.into_iter().map(|j| j.join().unwrap()).collect();
    thread::sleep(Duration::from_millis(500));
    shared.stop.store(true, Ordering::SeqCst);
    let server = server.join().unwrap();
    let present: Vec<Seen> = present.into_iter().map(|p| p.join().unwrap()).collect();

    // Every peer has the server's state on every tick it ran after joining.
    for (who, s) in present
        .iter()
        .map(|s| ("a present client", s))
        .chain(joined.iter().map(|s| ("a joiner", s)))
    {
        assert!(s.error.is_none(), "{who}: {:?}", s.error);
        assert!(!s.hashes.is_empty(), "{who} ran no tick");
        for (tick, hash) in &s.hashes {
            if let Some(theirs) = server.hashes.get(tick) {
                assert_eq!(hash, theirs, "{who} differs from the server at tick {tick}");
            }
        }
    }
    let all_in = joined.iter().filter_map(|s| s.caught_up).max().unwrap_or(began);
    let sent_at = |t: Instant| {
        server
            .sent
            .iter()
            .take_while(|(at, _)| *at <= t)
            .last()
            .map_or(0, |(_, b)| *b)
    };
    Burst {
        captures: captures.load(Ordering::SeqCst) - captures_before,
        capture_time: *capture_time.lock().unwrap() - capture_time_before,
        server_stats: server.join_stats,
        memory_before,
        memory_peak,
        bytes: sent_at(all_in) - sent_at(began),
        took: all_in - began,
        join_times: joined
            .iter()
            .zip(&starts)
            .map(|(s, &start)| s.caught_up.map_or(Duration::MAX, |c| c - start))
            .collect(),
        server_gap: longest_gap(&server, began, all_in),
        present_gap: present
            .iter()
            .map(|p| longest_gap(p, began, all_in))
            .max()
            .unwrap_or_default(),
        quiet_gap: present
            .iter()
            .chain([&server])
            .map(|p| longest_gap(p, quiet_from, began))
            .max()
            .unwrap_or_default(),
    }
}

fn mib(bytes: i64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn print(state_bytes: usize, joiners: usize, b: &Burst) {
    let mut times = b.join_times.clone();
    times.sort_unstable();
    let stats = b.server_stats.unwrap_or_default();
    println!(
        "{joiners} joiners, {:.0} MiB state: {} capture(s), {:?} in JoinState::capture, last capture held the \
         game thread {:?} and encoded in {:?}; server memory {:.0} MiB before, {:.0} MiB at most (+{:.0} MiB); \
         sent {:.0} MiB in {:?} ({:.0} MiB/s); joins took {:?} to {:?} (median {:?}); longest tick gap: server \
         {:?}, present clients {:?} (before the burst {:?})",
        mib(state_bytes as i64),
        b.captures,
        b.capture_time,
        stats.capture,
        stats.encode,
        mib(b.memory_before),
        mib(b.memory_peak),
        mib(b.memory_peak - b.memory_before),
        mib(b.bytes as i64),
        b.took,
        mib(b.bytes as i64) / b.took.as_secs_f64().max(1e-9),
        times.first().copied().unwrap_or_default(),
        times.last().copied().unwrap_or_default(),
        times.get(times.len() / 2).copied().unwrap_or_default(),
        b.server_gap,
        b.present_gap,
        b.quiet_gap,
    );
}

#[test]
#[ignore = "a measurement; run it in release with --nocapture"]
fn many_joins_cost() {
    let state_bytes = std::env::var("JOINS_STATE_MB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(50)
        << 20;
    let joiners = std::env::var("JOINS_CLIENTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(32);
    // In memory with 2 ms each way, or over UDP on localhost.
    let link = match std::env::var("JOINS_UDP") {
        Ok(_) => None,
        Err(_) => Some(LoopbackLink::new().delay(Duration::from_millis(2))),
    };
    for n in [1, joiners] {
        let b = burst(state_bytes, 4, n, Duration::from_secs(1), link);
        print(state_bytes, n, &b);
    }
}

#[test]
fn joiners_close_together_share_one_capture_and_its_memory() {
    let state_bytes = 1 << 20;
    let joiners = 8;
    let link = LoopbackLink::new().delay(Duration::from_millis(2));
    let b = burst(state_bytes, 2, joiners, Duration::from_millis(200), Some(link));
    print(state_bytes, joiners, &b);
    assert_eq!(b.captures, 1, "one capture for every joiner");
    assert!(
        b.join_times.iter().all(|&t| t < Duration::from_secs(60)),
        "{:?}",
        b.join_times
    );
    // The state, its copy for the capture and the blob, but not one per
    // joiner: per joiner, bookkeeping only.
    let grew = b.memory_peak - b.memory_before;
    let bound = 3 * state_bytes as i64 + (1 << 20);
    assert!(
        grew < bound,
        "the server grew by {:.1} MiB for {joiners} joiners of a {:.0} MiB state",
        mib(grew),
        mib(state_bytes as i64)
    );
}
