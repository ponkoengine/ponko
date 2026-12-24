//! One side's simulation stands still for ten minutes: a player in a pause
//! menu who went for a coffee, or the host. Everybody stays in the game, and
//! what is shown afterwards is what is there now.
//!
//! A run without a window goes on in a pause (nobody is there to end it), so
//! the game is slowed down until ten minutes have no tick.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ponko::net::{NetEvent, NetMessages, NetStatus, Replica, Replicate, Replicated, Replication, on_server};
use ponko::prelude::*;
use ponko::state::in_state;

const FPS: u64 = 60;
/// Frames before the pause, in it, and after it.
const BEFORE: u64 = 120;
const PAUSE: u64 = 600 * FPS;
const AFTER: u64 = 120;

/// Counts the server's ticks, on every screen.
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
struct Count {
    ticks: u32,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
struct Said(u32);
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
enum Round {
    Runs,
    Paused,
}

/// Both sides play a frame in turn, so a run is the same every time.
#[derive(Default)]
struct Turns(Mutex<usize>, Condvar);
impl Turns {
    fn wait(&self, me: usize) {
        let turn = self.0.lock().unwrap();
        let long = Duration::from_secs(60);
        let (_turn, waited) = self.1.wait_timeout_while(turn, long, |t| *t != me).unwrap();
        assert!(!waited.timed_out(), "side {me} waited for the other");
    }
    fn pass(&self) {
        let mut turn = self.0.lock().unwrap();
        *turn = 1 - *turn;
        self.1.notify_all();
    }
}

/// What a side had at the end of a frame.
#[derive(Clone, Debug, Default)]
struct Seen {
    online: bool,
    count: u32,
    /// Numbers of the events that came since the last frame.
    said: Vec<u32>,
    round: Option<Round>,
}

/// The server and one client; `pauses` is the side that stands still.
fn play(pauses: usize) -> [Vec<Seen>; 2] {
    let turns = Arc::new(Turns::default());
    let sides: Vec<_> = NetMessages::loopback(2)
        .into_iter()
        .map(NetMessages::game_clock)
        .enumerate()
        .map(|(me, net)| {
            let turns = turns.clone();
            std::thread::spawn(move || side(me, pauses, net, &turns))
        })
        .collect();
    let mut seen = sides.into_iter().map(|s| s.join().expect("a side panicked"));
    [seen.next().unwrap(), seen.next().unwrap()]
}

fn side(me: usize, pauses: usize, net: NetMessages, turns: &Arc<Turns>) -> Vec<Seen> {
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let (out, came) = (seen.clone(), Arc::new(Mutex::new(Vec::new())));
    let (heard, turns) = (came.clone(), turns.clone());
    let mut frame = 0;
    let mut said = 0;
    turns.wait(me);
    let replication = Replication::new().component::<Count>().event::<Said>().state::<Round>();
    Game::new("coffee", 1, 1)
        .fixed_hz(FPS as u32)
        .headless_frame_rate(FPS as f64)
        .state(Round::Runs)
        .messages(net)
        .replication(replication)
        .setup(|ctx: &mut Ctx| {
            if ctx.net.is_server() {
                ctx.world.spawn((Count::default(), Replicated::new()));
            }
        })
        .sim_system(
            (|ctx: &mut Ctx| {
                let mut counts = ctx.world.query::<(&mut Count, &Replicated)>();
                counts.for_each(|(c, _)| c.ticks += 1);
            })
            .run_if(on_server)
            .run_if(in_state(Round::Runs).or(in_state(Round::Paused))),
        )
        .sim_system(move |ctx: &mut Ctx| {
            let all = ctx.events.read::<NetEvent<Said>>();
            heard.lock().unwrap().extend(all.iter().map(|e| e.event.0));
        })
        .system(move |ctx: &mut Ctx| {
            frame += 1;
            if me == 0 && pauses == 0 && frame == BEFORE - 5 {
                ctx.set_state(Round::Paused);
            }
            if me == pauses && frame == BEFORE {
                ctx.time.set_speed(1e-6);
            } else if frame == BEFORE + PAUSE {
                ctx.time.set_speed(1.0);
            }
            // The other side goes on talking, every tick.
            if me != pauses && frame > BEFORE / 2 {
                said += 1;
                match me {
                    0 => ctx.net.replication.to_clients(&Said(said)),
                    _ => ctx.net.replication.to_server(&Said(said)),
                }
            }
            let mut count = 0;
            let mut look = |c: &Count| count = c.ticks;
            ctx.world.query::<(&Count, &Replica)>().for_each(|(c, _)| look(c));
            ctx.world.query::<(&Count, &Replicated)>().for_each(|(c, _)| look(c));
            seen.lock().unwrap().push(Seen {
                online: matches!(ctx.net.status(), NetStatus::Online { players: 2 }),
                count,
                said: std::mem::take(&mut *came.lock().unwrap()),
                round: Some(*ctx.state::<Round>()),
            });
            if frame == BEFORE + PAUSE + AFTER {
                ctx.quit();
            }
            turns.pass();
            if frame < BEFORE + PAUSE + AFTER {
                turns.wait(me);
            }
        })
        .run_headless(u64::MAX);
    std::mem::take(&mut out.lock().unwrap())
}

fn everybody_stayed(sides: &[Vec<Seen>; 2]) {
    for (side, seen) in sides.iter().enumerate() {
        // Not the last frame: the first to quit is gone in it.
        let frames = &seen[BEFORE as usize..seen.len() - 1];
        let gone = frames.iter().position(|s| !s.online);
        assert_eq!(gone, None, "side {side} was alone, that many frames into the pause");
    }
}

#[test]
fn a_client_that_pauses_for_ten_minutes_sees_what_is_there_now() {
    let sides = play(1);
    everybody_stayed(&sides);
    let [server, client] = sides;
    let end = (BEFORE + PAUSE) as usize;
    for frame in [end - 1000, end + 2] {
        let (theirs, mine) = (server[frame].count, client[frame].count);
        assert!(mine > 30_000 && theirs - mine < 5, "frame {frame}: {mine} of {theirs}");
    }
    // The newest events waited for the next tick; none came in the pause.
    let paused = &client[BEFORE as usize + 10..end];
    assert!(paused.iter().all(|s| s.said.is_empty()), "a tick ran in the pause");
    let after: Vec<u32> = client[end..].iter().flat_map(|s| s.said.clone()).collect();
    assert!(after.windows(2).all(|w| w[1] == w[0] + 1), "in order, without a gap");
    assert!(after.len() > 4000 && after.len() < 4500, "{} events", after.len());
}

#[test]
fn a_host_that_pauses_for_ten_minutes_keeps_its_guests() {
    let sides = play(0);
    everybody_stayed(&sides);
    let [server, client] = sides;
    let end = (BEFORE + PAUSE) as usize;
    assert_eq!(server[end - 1000].count, server[end - 1].count, "it stood still");
    assert_eq!(client[end - 1].round, Some(Round::Paused), "the others hear of it");
    let after: Vec<u32> = server[end..].iter().flat_map(|s| s.said.clone()).collect();
    assert!(after.windows(2).all(|w| w[1] == w[0] + 1), "in order, without a gap");
    assert!(after.len() > 4000 && after.len() < 4500, "{} events", after.len());
    let last = (server.last().unwrap().count, client.last().unwrap().count);
    assert!(
        last.0 > server[end].count && last.0 - last.1 < 5,
        "it goes on: {last:?}"
    );
}
