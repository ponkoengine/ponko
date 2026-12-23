//! The `net_arena` reference game, played with no window: a dedicated
//! server and two bots, each a whole game on its own thread, over an
//! in-memory network that loses every 11th datagram and delivers the rest
//! newest first. The sides take turns, a whole frame each, always in the same
//! order, and the endpoints count game time, so a run is the same every time
//! and nothing waits on the wall clock.
//!
//! Then the same game on a phone's connection, and `ctx.net.simulate_link` in
//! games connected over UDP on this machine.

#[path = "../examples/net_arena/game.rs"]
#[allow(dead_code)]
mod game;

use game::*;
use ponko::net::{
    ClientStats, HostOptions, LinkQuality, Lockstep, NetEvent, NetId, NetMessages, NetStatus, Replica, Replicated,
};
use ponko::prelude::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// Ticks in a run: 15 seconds of play.
const TICKS: u64 = 900;
/// The bots stop this many ticks before the end, so everything settles.
const SETTLE: u64 = 120;

/// Takes turns: one side plays a whole frame (receives, ticks, sends),
/// then the next. Threads, but one at a time and always in the same order.
struct Turns {
    turn: Mutex<usize>,
    changed: Condvar,
    sides: usize,
}

impl Turns {
    fn new(sides: usize) -> Arc<Self> {
        Arc::new(Self {
            turn: Mutex::new(0),
            changed: Condvar::new(),
            sides,
        })
    }

    fn wait(&self, me: usize) {
        let mut turn = self.turn.lock().unwrap();
        while *turn != me {
            let (next, waited) = self.changed.wait_timeout(turn, Duration::from_secs(60)).unwrap();
            turn = next;
            assert!(
                !waited.timed_out() || *turn == me,
                "another side stopped (did it panic?)"
            );
        }
    }

    fn pass(&self, me: usize) {
        *self.turn.lock().unwrap() = (me + 1) % self.sides;
        self.changed.notify_all();
    }
}

// ANCHOR: take_turns
/// Runs `game` as side `me`: its frames interleave with the other sides'.
fn take_turns(game: Game, turns: Arc<Turns>, me: usize) -> World {
    let after = turns.clone();
    game.headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            after.pass(me);
            // The server leaves last: a game ends for all when its host goes.
            if ctx.time.sim_tick() < TICKS || me == 0 {
                after.wait(me);
            }
        })
        .run_headless_with(TICKS, move |_| turns.wait(me))
}
// ANCHOR_END: take_turns

/// What a bot saw.
#[derive(Default)]
struct Seen {
    collected: Vec<Collected>,
    waved: Vec<NetId>,
    stats: ClientStats,
    joined_at: Option<u64>,
    waved_once: bool,
    /// The last tick it saw every orb once.
    all_orbs_at: u64,
}

/// A bot client: plays until `SETTLE` ticks before the end, waves once.
fn client(net: NetMessages, link: Option<LinkQuality>) -> Game {
    build("bot")
        .messages(net)
        .setup(move |ctx: &mut Ctx| ctx.net.simulate_link(link))
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() < TICKS - SETTLE {
                bot(ctx);
            } else {
                ctx.net.replication.set_input(Controls::default());
            }
        })
        .system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let mut seen = ctx.world.remove_resource::<Seen>().unwrap_or_default();
            if ctx.net.replication.is_joined() && seen.joined_at.is_none() {
                seen.joined_at = Some(tick);
            }
            // Wave once, as soon as this bot's player shows up.
            if ctx.net.my_player().is_some() && !seen.waved_once {
                seen.waved_once = true;
                ctx.net.replication.to_server(&Wave);
            }
            seen.collected
                .extend(ctx.events.read::<NetEvent<Collected>>().iter().map(|c| c.event.clone()));
            seen.waved
                .extend(ctx.events.read::<NetEvent<Waved>>().iter().map(|w| w.event.by));
            seen.stats = ctx.net.replication.client_stats();
            if ctx.world.query::<(&Orb, &Replica)>().iter().count() == ORBS {
                seen.all_orbs_at = tick;
            }
            ctx.world.insert_resource(seen);
        })
}

/// The players and their scores, by net id.
fn players(world: &mut World) -> BTreeMap<u32, (Player, u16)> {
    let mut out = BTreeMap::new();
    world
        .query::<(&Player, &Score, Option<&Replica>, Option<&Replicated>)>()
        .for_each(|(p, s, replica, original)| {
            let id = replica
                .map(Replica::id)
                .or_else(|| original.and_then(Replicated::net_id));
            out.insert(id.expect("a replicated player").index(), (*p, s.0));
        });
    out
}

// ANCHOR: play
/// One run: the server's world and each bot's.
fn play(nets: Vec<NetMessages>, link: Option<LinkQuality>) -> (World, Vec<World>) {
    // On the game's clock: resends and timeouts count ticks, not the
    // (much shorter) wall time a headless run takes.
    let mut nets: Vec<NetMessages> = nets.into_iter().map(NetMessages::game_clock).collect();
    let host = nets.remove(0);
    let turns = Turns::new(3);
    let bots: Vec<_> = nets
        .into_iter()
        .enumerate()
        .map(|(n, net)| {
            let turns = turns.clone();
            std::thread::spawn(move || take_turns(client(net, link), turns, n + 1))
        })
        .collect();
    let server = take_turns(
        build("server")
            .messages(host)
            .setup(|ctx: &mut Ctx| ctx.net.set_dedicated(true)),
        turns,
        0,
    );
    let bots = bots.into_iter().map(|b| b.join().expect("a bot panicked")).collect();
    (server, bots)
}
// ANCHOR_END: play

/// Over a network that loses packets by the clock. The loss is periodic, so
/// its period must not divide the resend time (100 ms, 7 frames here): with
/// every 7th datagram lost, one resent message would be lost every time.
fn play_lossy() -> (World, Vec<World>) {
    play(NetMessages::loopback_lossy(3, 11), None)
}

#[test]
fn bots_join_a_dedicated_server_play_and_see_the_same_arena() {
    let (mut server, mut bots) = play_lossy();

    // The server made one player per bot and owns the scores.
    let truth = players(&mut server);
    assert_eq!(truth.len(), 2, "one player per bot: {truth:?}");
    let total: u32 = truth.values().map(|(_, s)| u32::from(*s)).sum();
    assert!(total >= 4, "the bots collect orbs: {truth:?}");
    let mut orbs = 0;
    server.query::<&Orb>().for_each(|_| orbs += 1);
    assert_eq!(orbs, ORBS, "a collected orb comes back");

    let mut collected = 0;
    for bot in &mut bots {
        let seen = bot.remove_resource::<Seen>().expect("the bot ran");
        assert!(
            seen.joined_at.is_some_and(|t| t < 60),
            "joined within a second: {:?}",
            seen.joined_at
        );
        // Once settled, every bot sees both players exactly where the server
        // has them, with the same scores.
        assert_eq!(players(bot), truth, "a bot's view of the players");
        // Its own player is predicted, the other one isn't.
        let mut mine = 0;
        bot.query::<(&Player, &Replica)>()
            .for_each(|(_, r)| mine += usize::from(r.is_mine()));
        assert_eq!(mine, 1, "one player is mine");
        // Prediction agreed with the server: the step and the controls are
        // quantized the same on both sides. Only a dash into the other
        // player, which the server decides, is corrected.
        assert!(seen.stats.confirmed > 100, "inputs were confirmed: {:?}", seen.stats);
        assert!(
            seen.stats.corrections * 20 < seen.stats.confirmed,
            "predictions were rarely wrong: {:?}",
            seen.stats
        );
        // The round is the server's, to the step it travels in.
        let left = |w: &World| w.resource::<Round>().seconds_left;
        assert!((left(bot) - left(&server)).abs() <= 0.11, "the time left");
        // Every orb is near enough to replicate (the far ring covers the arena).
        // One may drift into a player at the very end, and be on its way out.
        assert!(seen.all_orbs_at + 30 > TICKS, "{}", seen.all_orbs_at);
        // Events: every collection reached every bot once, in order, and
        // both waves came back.
        let mut scores: BTreeMap<u32, u16> = BTreeMap::new();
        for c in &seen.collected {
            let last = scores.entry(c.by.index()).or_default();
            assert_eq!(c.score, *last + 1, "collections arrive once and in order");
            *last = c.score;
        }
        let expected: BTreeMap<u32, u16> = truth
            .iter()
            .map(|(id, (_, s))| (*id, *s))
            .filter(|(_, s)| *s > 0)
            .collect();
        assert_eq!(scores, expected, "a bot heard of every collection");
        collected += seen.collected.len();
        let mut waved = seen.waved.clone();
        waved.sort_by_key(|id| id.index());
        let ids: Vec<NetId> = truth.keys().map(|&i| NetId::from_index(i)).collect();
        assert_eq!(waved, ids, "both bots waved and everyone heard");
    }
    assert_eq!(collected, 2 * total as usize);
}

#[test]
fn the_arena_plays_the_same_every_time() {
    let (mut a, _) = play_lossy();
    let (mut b, _) = play_lossy();
    assert_eq!(players(&mut a), players(&mut b));
}

/// Everybody on a phone: 50 to 80 ms each way, 1 packet in 50 lost.
#[test]
fn the_arena_stays_playable_on_a_phones_connection() {
    let (mut server, mut bots) = play(NetMessages::loopback(3), Some(LinkQuality::MOBILE));
    let truth = players(&mut server);
    let total: u32 = truth.values().map(|(_, s)| u32::from(*s)).sum();
    assert!(truth.len() == 2 && total >= 4, "the bots collect orbs: {truth:?}");
    for bot in &mut bots {
        let seen = bot.remove_resource::<Seen>().expect("the bot ran");
        assert!(seen.joined_at.is_some_and(|t| t < 120), "{:?}", seen.joined_at);
        assert_eq!(players(bot), truth, "a bot's view of the players, once settled");
        let (right, wrong) = (seen.stats.confirmed, seen.stats.corrections);
        assert!(
            right > 100 && wrong * 20 < right,
            "{right} predictions right, {wrong} wrong"
        );
        let mut last = BTreeMap::new();
        for c in &seen.collected {
            let last = last.entry(c.by.index()).or_insert(0);
            assert_eq!(c.score, *last + 1, "collections arrive once and in order");
            *last = c.score;
        }
        assert_eq!(seen.waved.len(), 2, "both bots waved and everyone heard");
    }
}

fn paced(_: &mut Ctx) {
    thread::sleep(Duration::from_millis(1));
}

#[test]
fn a_connected_game_can_make_its_line_bad_and_good_again() {
    let (port, ports) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let host = thread::spawn(move || {
        build("host")
            .sim_system(paced)
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                if stopped.try_recv() != Err(mpsc::TryRecvError::Empty) {
                    ctx.quit();
                }
            })
            .run_headless(120_000);
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    let (mut asked, mut slow) = (false, false);
    let bad = LinkQuality::new().delay_ms(60.0).jitter_ms(20.0).loss(0.1);
    build("guest")
        .sim_system(paced)
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.feel());
            if !asked {
                ctx.net.simulate_link(Some(bad));
                ctx.net.join(&to, "Jo").unwrap();
                asked = true;
                return;
            }
            if ctx.net.status() != (NetStatus::Online { players: 2 }) {
                return;
            }
            let ping = ctx.net.feel().ping_ms;
            if !slow {
                // There and back over the slow line, and all of it arrives.
                if ping >= 120 && ctx.world.query::<&Player>().iter().count() == 2 {
                    assert_eq!(ctx.net.simulated_link(), Some(bad));
                    ctx.net.simulate_link(None);
                    slow = true;
                }
            } else if ping < 40 {
                ctx.quit();
            }
        })
        .run_headless(120_000);
    drop(stop);
    host.join().unwrap();
}

#[test]
fn lockstep_plays_the_same_game_over_a_bad_line() {
    fn play(net: Lockstep, link: Option<LinkQuality>) -> (u64, Duration) {
        let begun = Instant::now();
        let world = Game::new("link", 1, 1)
            .lockstep(net)
            .setup(move |ctx: &mut Ctx| {
                ctx.net.simulate_link(link);
                ctx.world.insert_resource(0u64);
            })
            .sim_system(|ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let me = ctx.net.lockstep.player() as u64;
                ctx.net.lockstep.set_input(&(tick * 3 + me));
                for player in 0..ctx.net.lockstep.players() {
                    let given = ctx.net.lockstep.input::<u64>(player).unwrap_or(0);
                    let sum = ctx.world.resource_mut::<u64>();
                    *sum = sum.wrapping_mul(31).wrapping_add(given);
                }
            })
            .run_headless(40);
        (*world.resource::<u64>(), begun.elapsed())
    }
    let host = Lockstep::host("127.0.0.1:0", 2).unwrap();
    let to = host.local_addr().unwrap();
    let friend = thread::spawn(move || play(Lockstep::join(to).unwrap(), None));
    let bad = LinkQuality::new().delay_ms(20.0).jitter_ms(10.0).loss(0.1);
    let (mine, took) = play(host, Some(bad));
    assert_eq!(mine, friend.join().unwrap().0);
    assert_ne!(mine, 0);
    assert!(took >= Duration::from_millis(100), "the line was slow: {took:?}");
}

/// Prints how fast a lockstep game of two runs on a phone's connection, for
/// each input delay: the guide's numbers.
#[test]
#[ignore = "a measurement; run it with --ignored --nocapture"]
fn how_fast_lockstep_runs_on_a_phones_connection() {
    const TICKS: u64 = 300;
    fn play(net: Lockstep, link: Option<LinkQuality>) -> f64 {
        let begun = Arc::new(Mutex::new(None));
        let first = begun.clone();
        Game::new("link", 1, 1)
            .lockstep(net)
            .setup(move |ctx: &mut Ctx| ctx.net.simulate_link(link))
            .sim_system(move |ctx: &mut Ctx| {
                let begun = *first.lock().unwrap().get_or_insert_with(Instant::now);
                ctx.net.lockstep.set_input(&0u8);
                // Not faster than 60 ticks a second.
                let due = Duration::from_secs_f64(ctx.time.sim_tick() as f64 / 60.0);
                thread::sleep(due.saturating_sub(begun.elapsed()));
            })
            .run_headless(TICKS);
        let took = begun.lock().unwrap().unwrap().elapsed();
        TICKS as f64 / 60.0 / took.as_secs_f64()
    }
    for (name, link) in LinkQuality::PRESETS {
        for delay in [3, 5, 8, 12] {
            let host = Lockstep::host("127.0.0.1:0", 2).unwrap().input_delay(delay);
            let to = host.local_addr().unwrap();
            let friend = thread::spawn(move || play(Lockstep::join(to).unwrap(), None));
            let speed = play(host, Some(link));
            friend.join().unwrap();
            println!("{name}, input delay {delay}: {:.0}% of full speed", speed * 100.0);
        }
    }
}
