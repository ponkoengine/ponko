//! Levels everybody plays: one call takes all players to the next one, and
//! what a level's file marks as shared is the same for all of them, those who
//! join later included.

use ponko::assets::MemorySource;
use ponko::net::{
    HostOptions, LevelStart, LevelStarted, NetMessages, NetStatus, Replica, Replicate, Replicated, Replication,
    SpawnPlayer,
};
use ponko::prelude::*;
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
    game(levels())
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, name).unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "{name} in {now:?}: {:?}",
                ctx.net.status()
            );
            for level in ctx.events.read::<LevelStarted>() {
                now.clone_from(&level.path);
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
