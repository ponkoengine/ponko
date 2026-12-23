//! Lockstep sessions where each peer has its own view: the simulation
//! lives in the game's own state (a resource, covered by its `StateHash`
//! and `JoinState`), and every peer's world holds entities of its own
//! (cameras, models, streamed tiles), which differ from peer to peer and
//! which a headless server doesn't have at all.
//!
//! Whole headless games over the in-memory link, one thread per peer.
#![cfg(feature = "3d")]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ponko::net::{Desync, JoinState, Lockstep, LockstepState, LoopbackLink, ServeOptions, StateHash, StateSections};
use ponko::prelude::*;
use ponko::render::Mesh;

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

/// A peer's own view: models where this peer's camera looks, different on
/// every peer.
#[derive(Clone, Copy)]
struct View {
    /// How many view entities this peer spawns in its setup.
    entities: usize,
    /// Where they stand (differs per peer).
    offset: f32,
}

/// How a peer is set up and what it does.
#[derive(Clone, Copy, Default)]
struct Peer {
    view: Option<View>,
    /// Corrupts its own field once, after this many of its ticks.
    corrupt_after: Option<u64>,
    /// Starts this long after the others (a classic session's late joiner).
    late: Option<Duration>,
}

/// What one peer saw.
#[derive(Default)]
struct Seen {
    /// The field's hash after each tick (a tick run again overwrites it).
    hashes: BTreeMap<u64, u64>,
    desyncs: Vec<Desync>,
    resyncs: u32,
    /// The tick the last resync or join's state was captured before.
    loaded_from: Option<u64>,
    state: Option<LockstepState>,
    player: usize,
    /// This peer's view entities alive at the end, and their positions.
    view_at_end: Vec<Vec3>,
    /// Every model in the world at the end.
    models_at_end: usize,
}

/// Runs a peer per session: clients to their tick `end`, a dedicated server
/// (when `server` is set, the first session) until every client stopped.
fn play(nets: Vec<Lockstep>, peers: Vec<Peer>, end: u64, server: bool) -> Vec<Seen> {
    let clients = if server { nets.len() - 1 } else { nets.len() };
    let done = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = nets
        .into_iter()
        .zip(peers)
        .enumerate()
        .map(|(i, (net, peer))| {
            let is_server = server && i == 0;
            let done = done.clone();
            thread::spawn(move || {
                if let Some(late) = peer.late {
                    thread::sleep(late);
                }
                let seen = Arc::new(Mutex::new(Seen::default()));
                let out = seen.clone();
                let mut ran = 0u64;
                let started = std::time::Instant::now();
                let all_done = done.clone();
                let view_entities: Arc<Mutex<Vec<Entity>>> = Arc::default();
                let views = view_entities.clone();
                let spawned = view_entities.clone();
                let mut world = Game::new("views", 1, 1)
                    .fixed_hz(120)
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
                        if Some(ran) == peer.corrupt_after {
                            field.set(3, field.cells[3] ^ 0x100);
                        }
                        let hash = field.hash;
                        let mut s = seen.lock().unwrap();
                        s.hashes.insert(tick, hash);
                        s.desyncs.extend(ctx.net.lockstep.desyncs().iter().cloned());
                        s.resyncs = ctx.net.lockstep.resync_count();
                        s.loaded_from = ctx.net.lockstep.join_stats().map(|j| j.tick).or(s.loaded_from);
                        s.state = Some(ctx.net.lockstep.state());
                        s.player = ctx.net.lockstep.player();
                        let finished = if is_server {
                            all_done.load(Ordering::SeqCst) >= clients || started.elapsed().as_secs() > 60
                        } else {
                            tick >= end
                        };
                        if finished {
                            ctx.quit();
                        }
                    })
                    // The view moves on this peer's own clock, not the
                    // simulation's.
                    .system(move |ctx: &mut Ctx| {
                        let ents = views.lock().unwrap().clone();
                        for e in ents {
                            if let Some(t) = ctx.world.get_mut::<d3::Transform>(e) {
                                t.position.y += 0.25;
                            }
                        }
                    })
                    .run_headless_with(u64::MAX, move |ctx| {
                        ctx.world.insert_resource(Field::new(vec![0; CELLS]));
                        if let Some(view) = peer.view {
                            let mut ents = spawned.lock().unwrap();
                            for k in 0..view.entities {
                                let at = vec3(view.offset + k as f32, 0.0, 0.0);
                                ents.push(ctx.world.spawn((d3::Transform::at(at), Model::new(Mesh::NONE))));
                            }
                        }
                    });
                if !is_server {
                    done.fetch_add(1, Ordering::SeqCst);
                }
                let mut s = Arc::try_unwrap(out).ok().unwrap().into_inner().unwrap();
                let ents = view_entities.lock().unwrap().clone();
                s.view_at_end = ents
                    .iter()
                    .filter_map(|&e| world.get::<d3::Transform>(e).map(|t| t.position))
                    .collect();
                s.models_at_end = world.query::<&Model>().count();
                s
            })
        })
        .collect();
    threads.into_iter().map(|t| t.join().unwrap()).collect()
}

fn link() -> LoopbackLink {
    LoopbackLink::new()
        .delay(Duration::from_millis(2))
        .jitter(Duration::from_millis(2))
}

/// A dedicated server without a view, and `views.len()` clients with theirs.
fn served(game_state_only: bool, resyncs: u32) -> Vec<Lockstep> {
    let options = ServeOptions::default().with_dedicated(true).with_max_players(4);
    Lockstep::serve_loopback(3, options, link())
        .into_iter()
        .map(|n| {
            let n = n
                .checksum_every(20)
                .state_hash(FieldHash)
                .join_state(FieldState)
                .resyncs(resyncs);
            if game_state_only { n.game_state_only() } else { n }
        })
        .collect()
}

/// Server first (no view), then three clients with views of their own.
fn served_peers() -> Vec<Peer> {
    let view = |entities, offset| Peer {
        view: Some(View { entities, offset }),
        ..Peer::default()
    };
    vec![Peer::default(), view(1, 10.0), view(3, 20.0), view(2, -5.0)]
}

#[test]
fn without_game_state_only_a_joiner_with_its_own_view_is_refused() {
    // Today's behaviour, kept by default: the world check covers every
    // reflected component, the clients' models and transforms too, which
    // the headless server doesn't have. Every client's join is refused
    // (the conformance test `a_joiner_with_its_own_view_is_refused_and_told_why`
    // pins the message).
    let seen = play(served(false, 0), served_peers(), 200, true);
    for (i, s) in seen.iter().enumerate().skip(1) {
        assert!(
            s.hashes.is_empty(),
            "client {i} ran ticks: {:?}",
            s.hashes.keys().last()
        );
    }
}

#[test]
fn with_game_state_only_every_peer_keeps_its_own_view_and_stays_in_step() {
    let seen = play(served(true, 0), served_peers(), 300, true);
    let server = &seen[0];
    assert_eq!(server.models_at_end, 0, "no client's view reached the server");
    for (i, s) in seen.iter().enumerate().skip(1) {
        assert!(s.desyncs.is_empty(), "client {i}: {:?}", s.desyncs);
        assert!(s.hashes.contains_key(&300), "client {i} ran to the end");
        for (tick, hash) in &s.hashes {
            if let Some(theirs) = server.hashes.get(tick) {
                assert_eq!(hash, theirs, "client {i}, tick {tick}");
            }
        }
        let view = served_peers()[i].view.unwrap();
        assert_eq!(
            s.view_at_end.len(),
            view.entities,
            "client {i}'s own view, alive after the join"
        );
        assert_eq!(s.models_at_end, view.entities, "client {i}: only its own models");
        assert_eq!(s.view_at_end[0].x, view.offset, "client {i}");
    }
}
