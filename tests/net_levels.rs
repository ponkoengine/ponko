//! Levels everybody plays: one call takes all players to the next one, and
//! what a level's file marks as shared is the same for all of them, those who
//! join later included.

use ponko::assets::MemorySource;
use ponko::attach::Attached;
use ponko::d2::Transform;
use ponko::net::{
    HostOptions, LevelStart, LevelStarted, NetMessages, NetStatus, PeerId, PlayerLeft, Replica, Replicate, Replicated,
    Replication, SpawnPlayer,
};
use ponko::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Door {
    open: bool,
}
/// Scenery: every machine's own.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Palm {
    height: f32,
}
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Crab(u8);

const LEVELS: [&str; 3] = ["levels/one.json", "levels/two.json", "levels/three.json"];

/// Level `n`: a palm, and `n + 2` shared doors.
fn level(n: usize) -> String {
    let mut entities = vec![r#"{ "entity": 7, "components": { "Palm": { "height": 3.0 } } }"#.to_string()];
    for door in 0..n + 2 {
        let id = 20 + door;
        entities.push(format!(
            r#"{{ "entity": {id}, "components": {{ "Shared": {{}}, "Door": {{ "open": false }} }} }}"#
        ));
    }
    format!(
        r#"{{ "format": "ponko-world", "version": 1, "entities": [{}] }}"#,
        entities.join(",")
    )
}

fn game(levels: [String; 3]) -> Game {
    Game::new("levels", 1, 1)
        .replication(
            Replication::new()
                .component::<Door>()
                .component::<Crab>()
                .level_start(LevelStart::WhenAllReady(20.0)),
        )
        .setup(move |ctx: &mut Ctx| {
            ctx.world.reflect::<Door>();
            ctx.world.reflect::<Palm>();
            let mut files = MemorySource::new("test");
            for (path, text) in LEVELS.into_iter().zip(levels.clone()) {
                files = files.with(path, text);
            }
            ctx.assets.add_source(files);
        })
        .sim_system(|ctx: &mut Ctx| {
            for new in ctx.events.read::<SpawnPlayer>() {
                ctx.commands.spawn((Crab(1), Replicated::owned_by(new.player)));
            }
        })
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

fn levels() -> [String; 3] {
    [level(0), level(1), level(2)]
}

fn count<T: Component>(ctx: &mut Ctx) -> usize {
    ctx.world.query::<&T>().iter().count()
}

/// Whether each door is open, in the order of the file.
fn doors(ctx: &mut Ctx) -> Vec<bool> {
    let mut doors = Vec::new();
    ctx.world
        .query::<(Entity, &Door)>()
        .for_each(|(e, d)| doors.push((e.to_bits(), d.open)));
    doors.sort_unstable();
    doors.into_iter().map(|d| d.1).collect()
}

/// Goes through the levels as soon as `told` says so; in the last one the
/// second door is open and the first is gone.
fn host(players: usize, port: mpsc::Sender<u16>, told: mpsc::Receiver<()>) {
    let mut at = 0;
    game(levels())
        .setup(move |ctx: &mut Ctx| {
            ctx.net.host(HostOptions::new().port(0).players(players)).unwrap();
            ctx.load_shared_level(LEVELS[0]).unwrap();
            let addr = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
            port.send(addr.port()).unwrap();
        })
        .sim_system(move |ctx: &mut Ctx| match told.try_recv() {
            Ok(()) if at < 2 => {
                at += 1;
                ctx.load_shared_level(LEVELS[at]).unwrap();
                if at == 2 {
                    let all: Vec<Entity> = {
                        let mut all = Vec::new();
                        ctx.world.query::<(Entity, &Door)>().for_each(|(e, _)| all.push(e));
                        all.sort_unstable_by_key(|e| e.to_bits());
                        all
                    };
                    ctx.world.despawn(all[0]);
                    ctx.world.get_mut::<Door>(all[1]).unwrap().open = true;
                }
            }
            Ok(()) | Err(TryRecvError::Empty) => {
                assert_eq!(count::<Palm>(ctx), 1);
            }
            Err(TryRecvError::Disconnected) => ctx.quit(),
        })
        .run_headless(60_000);
}

/// Plays until `done` says the level is as it should be, and is asked again
/// every frame after a level began.
fn guest(to: String, name: &'static str, mut done: impl FnMut(&mut Ctx, &str) -> bool + Send + 'static) {
    let begun = Instant::now();
    let mut now = String::new();
    // Its own copy is ready before the round begins, and once.
    let ready = Rc::new(RefCell::new(Vec::new()));
    let gets_ready = ready.clone();
    game(levels())
        .on_level(move |_, level| {
            assert_eq!(level.why, LevelWhy::Loaded);
            gets_ready.borrow_mut().push(level.path.clone());
        })
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, name).unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "{name} in {now:?}: {:?}",
                ctx.net.status()
            );
            for level in ctx.events.read::<LevelStarted>() {
                now.clone_from(&level.path);
                let ready = ready.borrow();
                assert_eq!(ready.last(), Some(&now), "{name}: {ready:?}");
                assert_eq!(
                    ready.iter().filter(|path| **path == now).count(),
                    1,
                    "{name}: {ready:?}"
                );
            }
            // Everything of this level, once.
            if ctx.net.level_loading().is_none() && !now.is_empty() {
                assert_eq!(count::<Palm>(ctx), 1);
                if done(ctx, &now) {
                    ctx.quit();
                }
            }
        })
        .run_headless(60_000);
}

#[test]
fn players_go_through_three_levels_and_who_joins_late_sees_the_same_doors() {
    let (port, ports) = mpsc::channel();
    let (next, told) = mpsc::channel();
    let hosting = thread::spawn(move || host(4, port, told));
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let (last, in_last) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    let first = {
        let to = to.clone();
        let next = next.clone();
        let mut asked = 0;
        thread::spawn(move || {
            guest(to, "Jo", move |ctx, level| {
                let n = LEVELS.iter().position(|l| *l == level).unwrap();
                // A crab each, however often the level changed.
                if count::<Crab>(ctx) < 2 {
                    return false;
                }
                assert!(
                    ctx.world
                        .query::<(&Door, Option<&Replica>)>()
                        .iter()
                        .all(|(_, r)| r.is_some())
                );
                if n < 2 {
                    assert_eq!(doors(ctx), vec![false; n + 2]);
                    assert_eq!(count::<Crab>(ctx), 2);
                    if asked == n {
                        asked += 1;
                        next.send(()).unwrap();
                    }
                    return false;
                }
                if doors(ctx) == [true, false, false] {
                    let _ = last.send(());
                }
                finished.try_recv() == Err(TryRecvError::Disconnected)
            });
        })
    };
    in_last.recv_timeout(Duration::from_secs(60)).unwrap();
    guest(to, "Late", |ctx, level| {
        assert_eq!(level, LEVELS[2]);
        doors(ctx) == [true, false, false] && count::<Crab>(ctx) == 3
    });
    drop(finish);
    first.join().unwrap();
    drop(next);
    hosting.join().unwrap();
}

#[test]
fn a_player_with_another_version_of_the_level_is_told_so() {
    let (port, ports) = mpsc::channel();
    let (next, told) = mpsc::channel();
    let hosting = thread::spawn(move || host(2, port, told));
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    let mut mine = levels();
    mine[0] = level(5);
    game(mine)
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            if let NetStatus::Failed(why) = ctx.net.status() {
                assert_eq!(why, "The level levels/one.json is not the same as the host's.");
                ctx.quit();
            }
        })
        .run_headless(60_000);
    drop(next);
    hosting.join().unwrap();
}

#[test]
fn a_level_works_the_same_in_a_game_played_alone() {
    game(levels())
        .setup(|ctx: &mut Ctx| ctx.load_shared_level(LEVELS[0]).unwrap())
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            4 => {
                assert_eq!((count::<Crab>(ctx), doors(ctx)), (1, vec![false; 2]));
                ctx.load_shared_level(LEVELS[1]).unwrap();
                ctx.load_shared_level("levels/none.json").unwrap_err();
            }
            8 => assert_eq!((count::<Crab>(ctx), doors(ctx)), (1, vec![false; 3])),
            _ => {}
        })
        .run_headless(10);
}

/// A guest is handed one door for good and one for now, a crab of the host's,
/// and two crabs to carry; then they leave.
#[test]
fn a_level_asked_for_while_connecting_says_when_to_load_it() {
    game(levels())
        .setup(|ctx: &mut Ctx| {
            // Nobody answers there. A host who waits for a code is in the same state.
            ctx.net.join("127.0.0.1:9", "Jo").unwrap();
            assert_eq!(ctx.net.status(), NetStatus::Connecting);
            let e = ctx.load_shared_level(LEVELS[0]).unwrap_err().to_string();
            assert!(e.contains("still connecting"), "{e}");
        })
        .run_headless(1);
}

#[test]
fn what_a_player_was_handed_outlives_them() {
    const LAID_DOWN: u8 = 10;
    const CARRIED: u8 = 11;
    let (port, ports) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    let hosting = thread::spawn(move || {
        let mut guest = None;
        let mut left_at = None;
        game(levels())
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                ctx.load_shared_level(LEVELS[0]).unwrap();
                let addr = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(addr.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                let mut doors = Vec::new();
                ctx.world.query::<(Entity, &Door)>().for_each(|(e, _)| doors.push(e));
                doors.sort_unstable_by_key(|e| e.to_bits());
                let mut crabs = Vec::new();
                ctx.world
                    .query::<(Entity, &Crab, &Replicated)>()
                    .for_each(|(e, c, r)| crabs.push((e, c.0, r.owner())));
                let of = |who: PeerId| crabs.iter().find(|c| c.1 == 1 && c.2 == Some(who)).map(|c| c.0);
                let now = ctx.time.sim_tick();
                if let (None, [_, him]) = (guest, ctx.net.players())
                    && let him = him.id
                    && let (Some(hosts), Some(theirs)) = (of(PeerId::HOST), of(him))
                {
                    guest = Some(him);
                    for (e, stays) in [(doors[0], false), (doors[1], true), (hosts, false)] {
                        let mark = ctx.world.get_mut::<Replicated>(e).unwrap();
                        mark.set_owner(Some(him));
                        mark.set_stays(stays);
                    }
                    ctx.world.insert(theirs, Transform::default());
                    for what in [LAID_DOWN, CARRIED] {
                        let e = ctx.world.spawn((Crab(what), Replicated::new(), Transform::default()));
                        ctx.world.insert(e, Attached::to(theirs));
                    }
                    return;
                }
                if left_at.is_none() && !ctx.events.read::<PlayerLeft>().is_empty() {
                    assert!(of(guest.unwrap()).is_some(), "what was theirs is there to see");
                    let laid = crabs.iter().find(|c| c.1 == LAID_DOWN).unwrap().0;
                    assert!(ctx.world.remove_parent(laid));
                    left_at = Some(now);
                } else if left_at.is_some_and(|at| now == at + 1) {
                    assert_eq!(of(guest.unwrap()), None, "gone with them");
                } else if left_at.is_some_and(|at| now == at + 2) {
                    let owner = |e: Entity| ctx.world.get::<Replicated>(e).unwrap().owner();
                    assert_eq!([owner(doors[0]), owner(doors[1])], [None, guest]);
                    let mut left: Vec<_> = crabs.iter().map(|c| (c.1, c.2)).collect();
                    left.sort_unstable();
                    assert_eq!(left, [(1, Some(PeerId::HOST)), (LAID_DOWN, None)]);
                }
                if finished.try_recv() == Err(TryRecvError::Disconnected) {
                    assert!(left_at.is_some());
                    ctx.quit();
                }
            })
            .run_headless(60_000);
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    let mut left = None;
    let again = to.clone();
    game(levels())
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            let mut mine = Vec::new();
            ctx.world
                .query::<(Entity, &Door, &Replica)>()
                .for_each(|(e, _, r)| mine.push((e.to_bits(), r.is_mine())));
            mine.sort_unstable();
            let mine: Vec<bool> = mine.into_iter().map(|m| m.1).collect();
            let now = ctx.time.sim_tick();
            match left {
                None if mine == [true, true] && count::<Crab>(ctx) == 4 => {
                    ctx.net.leave();
                    left = Some(now);
                }
                Some(at) if now == at + 5 => ctx.net.join(&again, "Jo").unwrap(),
                Some(at) if now > at + 5 && mine == [false, true] => ctx.quit(),
                _ => {}
            }
        })
        .run_headless(60_000);
    drop(finish);
    hosting.join().unwrap();
}

/// Packets are numbered with 16 bits: a door that rested for longer than that
/// still opens.
#[test]
fn a_door_nobody_touched_for_twenty_minutes_opens() {
    const TICKS: u64 = 66_500;
    let nets = NetMessages::loopback(2).into_iter().map(NetMessages::game_clock);
    let turns = Arc::new(Barrier::new(2));
    let sides: Vec<_> = nets
        .enumerate()
        .map(|(side, net)| {
            let turns = turns.clone();
            thread::spawn(move || {
                let mut world = Game::new("rest", 1, 1)
                    .replication(Replication::new().component::<Door>().component::<Crab>())
                    .messages(net)
                    .sim_system(move |ctx: &mut Ctx| {
                        turns.wait();
                        let tick = ctx.time.sim_tick();
                        if side == 1 {
                            return;
                        }
                        if tick == 0 {
                            ctx.world.spawn((Door::default(), Replicated::new()));
                            ctx.world.spawn((Crab(0), Replicated::new()));
                        }
                        // The crab keeps the packets coming.
                        ctx.world.query::<&mut Crab>().for_each(|c| c.0 = tick as u8);
                        if tick == TICKS - 100 {
                            ctx.world.query::<&mut Door>().for_each(|d| d.open = true);
                        }
                    })
                    .run_headless(TICKS);
                world.query::<&Door>().iter().map(|d| d.open).collect::<Vec<_>>()
            })
        })
        .collect();
    for side in sides {
        assert_eq!(side.join().unwrap(), [true]);
    }
}
