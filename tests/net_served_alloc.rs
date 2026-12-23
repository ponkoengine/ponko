//! A server-ordered lockstep session (`Lockstep::serve`) allocates nothing per
//! tick once warm, on the server and on a client, with every player giving
//! an input every tick: tick bodies, queued inputs and pending inputs reuse
//! their buffers. Over UDP on localhost, whose sockets don't allocate (the
//! in-memory link copies every packet). (Its own test binary.)
//!
//! The counting allocator counts only while profiling is on, on the thread
//! that runs each game. World checks are off: hashing the world allocates
//! by design, every `checksum_every` ticks.

use std::sync::{Arc, Mutex};
use std::thread;

use ponko::net::{Lockstep, ServeOptions};
use ponko::perf::{CountingAllocator, thread_alloc_counts};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Order {
    n: u32,
}

#[derive(Component, Clone, Copy)]
struct Total(u64);

const PROFILE_FROM: u64 = 100;
const WARM: u64 = 250;
const END: u64 = 700;

/// Runs a peer to `END`, giving an order every tick; returns the
/// allocations of each tick from `WARM` on, on its game thread.
fn play(net: Lockstep) -> Vec<u64> {
    let measured = Arc::new(Mutex::new(Vec::new()));
    let out = measured.clone();
    // Counted into room made beforehand, on the game thread: the shared
    // copy is written once, at the end (locking it allocates the first time).
    let mut counts = Vec::with_capacity(END as usize);
    let mut last = None;
    let world = Game::new("alloc", 1, 1)
        .fixed_hz(240)
        .lockstep(net)
        .sim_system(|ctx: &mut Ctx| {
            let mut sum = 0;
            for p in 0..ctx.net.lockstep.players() {
                if let Some(Order { n }) = ctx.net.lockstep.input::<Order>(p) {
                    sum += u64::from(n);
                }
            }
            ctx.world.query::<&mut Total>().for_each(|t| t.0 += sum);
            let n = ctx.time.sim_tick() as u32;
            ctx.net.lockstep.set_input(&Order { n });
        })
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            if tick == PROFILE_FROM {
                ctx.perf.set_profiling(true);
            }
            let now = thread_alloc_counts().count;
            if tick >= WARM
                && let Some(before) = last
            {
                counts.push(now - before);
            }
            last = Some(now);
            if tick + 1 == END {
                *out.lock().unwrap() = std::mem::take(&mut counts);
                ctx.quit();
            }
        })
        .run_headless_with(u64::MAX, |ctx| {
            ctx.world.spawn((Total(0),));
        });
    let _ = world;
    Arc::try_unwrap(measured).unwrap().into_inner().unwrap()
}

#[test]
fn a_warm_server_and_client_allocate_nothing_per_tick() {
    let server = Lockstep::serve("127.0.0.1:0", ServeOptions::default().with_max_players(4))
        .unwrap()
        .checksum_every(0);
    let addr = server.local_addr().unwrap();
    let client = thread::spawn(move || play(Lockstep::join(addr).unwrap()));
    let server = play(server);
    let client = client.join().unwrap();
    // A client joins at tick 1 or 2 and so runs to END as well.
    for (who, ticks) in [("server", server), ("client", client)] {
        assert!(ticks.len() > 400, "{who} measured {} ticks", ticks.len());
        let total: u64 = ticks.iter().sum();
        assert_eq!(
            total,
            0,
            "{who} allocated {total} times in {} warm ticks: {ticks:?}",
            ticks.len()
        );
    }
}
