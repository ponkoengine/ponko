//! A dedicated lockstep server and headless clients for a tiny
//! deterministic game whose whole simulation lives in a resource, outside
//! the ECS: a ring of cells that players plant in and that spreads.
//!
//! The server checks the game's own state with the peers ([`StateHash`]),
//! sends it to players who join ([`JoinState`]), and resyncs a player whose
//! game went its own way, up to three times. One client can be made to
//! diverge on purpose:
//!
//!   `cargo run --example lockstep_server -- server 7777`
//!   `cargo run --example lockstep_server -- client 127.0.0.1:7777`
//!   `cargo run --example lockstep_server -- client 127.0.0.1:7777 --diverge-after 120`
//!
//! The diverging client corrupts its own field once, after 120 of its
//! ticks: the next check finds it (both sides print the desync and write a
//! report into `desync-reports/`), the server resyncs it and it plays on in
//! step. `client ... --ticks 600` stops after 600 ticks (default: never).
//!
//! `cargo run --example lockstep_server -- demo` runs all of it in one
//! process (the server and two clients over UDP on localhost, one of them
//! diverging), then checks that every client ended in step with the server.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use ponko::net::{JoinState, Lockstep, StateHash, StateSections};
use ponko::prelude::*;
use ponko::server::ServerConfig;

// ANCHOR: field
/// The simulation: cells in a ring, kept in a resource the engine doesn't
/// reflect. `hash` is kept up to date as cells change, so the lockstep
/// check costs a lookup.
struct Field {
    cells: Vec<u32>,
    hash: u64,
}

const CELLS: usize = 256;

/// One cell's share of the field's hash: the sum of all shares doesn't
/// depend on the order cells changed in.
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

/// The field in the lockstep check, and in desync reports.
struct FieldHash;

impl StateHash for FieldHash {
    fn hash(&mut self, world: &World, sections: &mut StateSections) {
        sections.hash("field", world.resource::<Field>().hash);
    }
    fn dump(&mut self, world: &World, out: &mut Vec<u8>) {
        for row in world.resource::<Field>().cells.chunks(16) {
            let _ = writeln!(out, "{row:?}");
        }
    }
}

/// The field for players who join, or resync.
struct FieldState;

impl JoinState for FieldState {
    fn capture(&mut self, world: &World, out: &mut Vec<u8>) {
        for v in &world.resource::<Field>().cells {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn restore(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), String> {
        let (cells, rest) = bytes.as_chunks::<4>();
        if cells.len() != CELLS || !rest.is_empty() {
            return Err(format!("expected {CELLS} cells, got {} bytes", bytes.len()));
        }
        world.insert_resource(Field::new(cells.iter().map(|c| u32::from_le_bytes(*c)).collect()));
        Ok(())
    }
}
// ANCHOR_END: field

/// One tick: every player's input plants in a cell, then one cell spreads
/// into the next.
fn grow(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    let plants: Vec<(usize, u16)> = (0..ctx.net.lockstep.players())
        .filter_map(|p| ctx.net.lockstep.input::<u16>(p).map(|c| (p, c)))
        .collect();
    let field = ctx.world.resource_mut::<Field>();
    for (p, cell) in plants {
        let i = usize::from(cell) % CELLS;
        field.set(i, field.cells[i].wrapping_add(1 + p as u32));
    }
    let k = (tick as usize) % CELLS;
    let next = (k + 1) % CELLS;
    field.set(next, field.cells[next].wrapping_add(field.cells[k] / 2));
}

// ANCHOR: session
/// The settings every peer shares: the game's own state in the checks and
/// in joins, a check every 30 ticks, and a report of every desync.
fn with_field(net: Lockstep) -> Lockstep {
    net.state_hash(FieldHash)
        .join_state(FieldState)
        .checksum_every(30)
        .desync_reports("desync-reports")
}

fn server(port: u16, max_ticks: Option<u64>) -> std::io::Result<()> {
    // Runs on its own from the start; up to seven players drop in. A player
    // whose game differs is resynced, three times at most, then dropped.
    let net = with_field(Lockstep::host(("0.0.0.0", port), 8)?.start_with(1).resyncs(3));
    let mut config = ServerConfig::new();
    if let Some(ticks) = max_ticks {
        config = config.max_ticks(ticks).signals(false);
    }
    game("server", None, None).lockstep(net).setup(setup).run_server(config);
    Ok(())
}
// ANCHOR_END: session

fn setup(ctx: &mut Ctx) {
    ctx.world.insert_resource(Field::new(vec![0; CELLS]));
}

/// Each peer's field hash by tick (the last run of each tick wins), for the
/// demo's check.
type Record = Arc<Mutex<BTreeMap<u64, u64>>>;

/// The game every peer runs: `diverge_after` corrupts this peer's field
/// once, after that many of its own ticks.
fn game(name: &'static str, diverge_after: Option<u64>, record: Option<Record>) -> Game {
    let mut ran = 0u64;
    Game::new(name, 1, 1)
        .fixed_hz(60)
        .sim_system(grow)
        .sim_system(move |ctx: &mut Ctx| {
            ran += 1;
            if Some(ran) == diverge_after {
                println!("{name}: corrupting my own field at tick {}", ctx.time.sim_tick());
                let field = ctx.world.resource_mut::<Field>();
                field.set(0, field.cells[0].wrapping_add(1000));
            }
        })
        .sim_system(move |ctx: &mut Ctx| {
            for d in ctx.net.lockstep.desyncs() {
                println!("{name}: {d}");
                if let Some(report) = &d.report {
                    println!("{name}: report in {}", report.display());
                }
            }
            if let Some(record) = &record {
                let hash = ctx.world.resource::<Field>().hash;
                record.lock().unwrap().insert(ctx.time.sim_tick(), hash);
            }
        })
}

fn client(host: &str, diverge_after: Option<u64>, ticks: u64, record: Option<Record>) -> std::io::Result<u32> {
    let name = if diverge_after.is_some() {
        "diverging client"
    } else {
        "client"
    };
    let net = with_field(Lockstep::join(host)?);
    let resyncs = Arc::new(AtomicU32::new(0));
    let seen = resyncs.clone();
    game(name, diverge_after, record)
        .lockstep(net)
        // A bot at the keys: plants somewhere every tick (a simulation
        // system, as a headless run has no frames).
        .sim_system(move |ctx: &mut Ctx| {
            let cell = (ctx.time.sim_tick() * 7 + ctx.net.lockstep.player() as u64 * 31) % CELLS as u64;
            ctx.net.lockstep.set_input(&(cell as u16));
            let n = ctx.net.lockstep.resync_count();
            if seen.swap(n, Ordering::Relaxed) != n {
                let from = ctx.net.lockstep.join_stats().map_or(0, |s| s.tick);
                println!("{name}: resynced from the server's state at tick {from} ({n} so far)");
            }
        })
        .run_headless_with(ticks, setup);
    Ok(resyncs.load(Ordering::Relaxed))
}

/// The server and two clients in one process, one diverging.
fn demo() -> std::io::Result<()> {
    let port = std::net::UdpSocket::bind("127.0.0.1:0")?.local_addr()?.port();
    let records: Vec<Record> = (0..3).map(|_| Record::default()).collect();
    let r = records[0].clone();
    let server = std::thread::spawn(move || {
        let net = with_field(Lockstep::host(("127.0.0.1", port), 8).unwrap().start_with(1).resyncs(3));
        let config = ServerConfig::new().max_ticks(600).signals(false);
        game("server", None, Some(r))
            .lockstep(net)
            .setup(setup)
            .run_server(config);
    });
    let host = format!("127.0.0.1:{port}");
    let clients: Vec<_> = [(None, 1), (Some(120), 2)]
        .into_iter()
        .map(|(diverge, i)| {
            let (host, r) = (host.clone(), records[i].clone());
            std::thread::spawn(move || client(&host, diverge, 400, Some(r)).unwrap())
        })
        .collect();
    let resyncs: Vec<u32> = clients.into_iter().map(|c| c.join().unwrap()).collect();
    server.join().unwrap();
    let server_hashes = records[0].lock().unwrap();
    for (i, r) in records.iter().enumerate().skip(1) {
        let r = r.lock().unwrap();
        let (&last, &hash) = r.last_key_value().expect("ran");
        let same = server_hashes.get(&last) == Some(&hash);
        println!(
            "client {i}: {} resyncs, at tick {last} {} the server",
            resyncs[i - 1],
            if same { "in step with" } else { "DIFFERENT from" }
        );
        assert!(same, "client {i} ended out of step");
    }
    assert_eq!(resyncs, [0, 1], "only the diverging client resynced, once");
    println!("demo passed");
    Ok(())
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    match args.first().map(String::as_str) {
        Some("server") => server(
            args.get(1).and_then(|p| p.parse().ok()).unwrap_or(7777),
            flag("--ticks"),
        ),
        Some("client") => {
            let host = args.get(1).map_or("127.0.0.1:7777", String::as_str);
            client(host, flag("--diverge-after"), flag("--ticks").unwrap_or(u64::MAX), None).map(|_| ())
        }
        Some("demo") => demo(),
        _ => {
            eprintln!(
                "usage: lockstep_server server [port] [--ticks n]\n       \
                 lockstep_server client [host:port] [--diverge-after n] [--ticks n]\n       \
                 lockstep_server demo"
            );
            Ok(())
        }
    }
}
