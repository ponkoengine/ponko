//! A game that is played together goes on from a save: everybody is back in
//! the level it was made in, with the character they had.

use ponko::assets::MemorySource;
use ponko::hierarchy::Disabled;
use ponko::net::{
    HostOptions, LevelStart, LevelStarted, PeerId, Replica, Replicate, Replicated, Replication, SpawnPlayer,
};
use ponko::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

const HERO: &str = "prefabs/hero.json";
const LEVEL: &str = "levels/reef.json";

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Hero {
    steps: u32,
}
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Door {
    open: bool,
}
#[derive(Replicate, Clone, Copy, Default)]
struct Stick {
    go: bool,
}
/// Who the server was asked to make a character for.
#[derive(Default)]
struct Asked(Vec<String>);

/// Everybody walks all the time.
fn game(saves: &Path) -> Game {
    Game::new("saves", 1, 1)
        .data_dir(saves)
        .replication(
            Replication::new()
                .component::<Door>()
                .input::<Stick>()
                .predicted::<Hero, Stick>(|hero, stick| hero.steps += u32::from(stick.go))
                .prefab(HERO)
                .level_start(LevelStart::WhenAllReady(20.0)),
        )
        .setup(|ctx: &mut Ctx| {
            ctx.world.reflect::<Hero>();
            ctx.world.reflect::<Door>();
            ctx.world.insert_resource(Asked::default());
            let hero = r#"{ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 0, "components": { "Transform2D": {}, "Hero": { "steps": 0 } } } ] }"#;
            let level = r#"{ "format": "ponko-world", "version": 1, "entities": [
                { "entity": 20, "components": { "Shared": {}, "Door": { "open": false } } },
                { "entity": 21, "components": { "Shared": {}, "Door": { "open": false } } } ] }"#;
            ctx.assets
                .add_source(MemorySource::new("test").with(HERO, hero).with(LEVEL, level));
        })
        .sim_system(|ctx: &mut Ctx| {
            ctx.net.replication.set_input(Stick { go: true });
            for new in ctx.events.read::<SpawnPlayer>().to_vec() {
                ctx.world.resource_mut::<Asked>().0.push(new.name);
                ctx.spawn_replicated(HERO, Vec2::ZERO, Replicated::owned_by(new.player))
                    .unwrap();
            }
        })
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

fn saves(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn doors(ctx: &mut Ctx) -> Vec<bool> {
    ctx.world.query::<&Door>().iter().map(|d| d.open).collect()
}

/// The server's heroes: whose, and how far they went.
fn heroes(ctx: &mut Ctx) -> Vec<(Option<PeerId>, u32)> {
    let mut heroes = Vec::new();
    ctx.world
        .query::<(&Hero, &Replicated)>()
        .for_each(|(h, r)| heroes.push((r.owner(), h.steps)));
    heroes.sort_unstable();
    heroes
}

/// A guest's own hero, and how many there are.
fn my_hero(ctx: &mut Ctx) -> (Option<u32>, usize) {
    let (mut mine, mut all) = (None, 0);
    ctx.world.query::<(&Hero, &Replica)>().for_each(|(h, r)| {
        all += 1;
        if r.is_mine() {
            mine = Some(h.steps);
        }
    });
    (mine, all)
}

#[test]
fn alone_the_saved_hero_is_there_once_and_walks_on() {
    let mut tick = 0;
    let mut saved = Vec::new();
    game(&saves("net_saves_alone"))
        .setup(|ctx: &mut Ctx| ctx.load_shared_level(LEVEL).unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            tick += 1;
            match tick {
                10 => {
                    ctx.save_world("a").unwrap();
                    saved = heroes(ctx);
                    assert_eq!((saved.len(), saved[0].0), (1, Some(PeerId::HOST)));
                    assert!(saved[0].1 > 0);
                }
                20 => {
                    assert!(heroes(ctx)[0].1 > saved[0].1);
                    ctx.load_world("a").unwrap();
                    assert_eq!((heroes(ctx), doors(ctx).len()), (saved.clone(), 2));
                }
                30 => {
                    let now = heroes(ctx);
                    assert_eq!((now.len(), now[0].0), (1, Some(PeerId::HOST)), "nobody else came");
                    assert!(now[0].1 > saved[0].1, "walks on");
                    assert_eq!(ctx.world.resource::<Asked>().0.len(), 1);
                }
                _ => {}
            }
        })
        .run_headless(35);
}

/// Jo plays with the host, who saves and loads; Mo joins afterwards. Then
/// the host goes on from the save in a new game. Somebody else comes to it
/// as "Jo", and Jo under another name: each is who they are.
#[test]
fn everybody_goes_on_from_the_hosts_save() {
    let dir = saves("net_saves_together");
    let (port, ports) = mpsc::channel();
    let (hold, held) = mpsc::channel::<()>();
    let hosting = {
        let dir = dir.clone();
        thread::spawn(move || {
            let (mut step, mut saved) = (0, Vec::new());
            game(&dir)
                .setup(move |ctx: &mut Ctx| {
                    ctx.net.host(HostOptions::new().port(0)).unwrap();
                    ctx.load_shared_level(LEVEL).unwrap();
                    let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                    port.send(at.port()).unwrap();
                })
                .sim_system(move |ctx: &mut Ctx| {
                    let now = heroes(ctx);
                    if step == 0 && now.len() == 2 && now.iter().all(|h| h.1 > 5) {
                        let mut doors = Vec::new();
                        ctx.world.query::<(Entity, &Door)>().for_each(|(e, _)| doors.push(e));
                        ctx.world.get_mut::<Door>(doors[0]).unwrap().open = true;
                        ctx.world.despawn(doors[1]);
                        ctx.save_world("a").unwrap();
                        saved = now;
                        step = 1;
                    } else if (1..30).contains(&step) {
                        step += 1;
                    } else if step == 30 {
                        ctx.world.query::<&mut Door>().for_each(|d| d.open = false);
                        ctx.world.resource_mut::<Asked>().0.clear();
                        ctx.load_world("a").unwrap();
                        assert_eq!((heroes(ctx), doors(ctx)), (saved.clone(), vec![true]));
                        step = 31;
                    }
                    if held.try_recv() == Err(TryRecvError::Disconnected) {
                        assert_eq!(ctx.world.resource::<Asked>().0, ["Mo"], "who had none");
                        ctx.quit();
                    }
                })
                .run_headless(60_000);
        })
    };
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let (walked, walks) = mpsc::channel::<()>();
    let (finish, finished) = mpsc::channel::<()>();
    // Each on a computer of their own.
    let jos = saves("net_saves_jo");
    let jo = {
        let (to, dir) = (to.clone(), jos.clone());
        thread::spawn(move || {
            let begun = Instant::now();
            let (mut levels, mut from) = (0, None);
            game(&dir)
                .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
                .sim_system(move |ctx: &mut Ctx| {
                    assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
                    levels += ctx.events.read::<LevelStarted>().len();
                    let (Some(steps), all) = my_hero(ctx) else { return };
                    if levels < 2 || ctx.net.level_loading().is_some() {
                        assert!(ctx.load_world("a").is_err(), "the server's to load");
                        return;
                    }
                    assert_eq!(doors(ctx), [true]);
                    let from = *from.get_or_insert(steps);
                    if all >= 2 && steps > from + 5 {
                        let _ = walked.send(());
                    }
                    if finished.try_recv() == Err(TryRecvError::Disconnected) {
                        ctx.quit();
                    }
                })
                .run_headless(60_000);
        })
    };
    walks.recv_timeout(Duration::from_secs(60)).unwrap();
    let begun = Instant::now();
    game(&saves("net_saves_mo"))
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Mo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            if doors(ctx) == [true] && matches!(my_hero(ctx), (Some(_), 3)) {
                ctx.quit();
            }
        })
        .run_headless(60_000);
    drop(finish);
    jo.join().unwrap();
    drop(hold);
    hosting.join().unwrap();

    // The next evening.
    let (port, ports) = mpsc::channel();
    let (walked, walks) = mpsc::channel::<()>();
    let (hold, held) = mpsc::channel::<()>();
    let hosting = {
        let dir = dir.clone();
        thread::spawn(move || {
            let (mut first, _hold) = (true, hold);
            game(&dir)
                .setup(move |ctx: &mut Ctx| {
                    ctx.net.host(HostOptions::new().port(0)).unwrap();
                    ctx.load_world("a").unwrap();
                    let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                    port.send(at.port()).unwrap();
                })
                .sim_system(move |ctx: &mut Ctx| {
                    if std::mem::take(&mut first) {
                        assert_eq!((heroes(ctx).len(), doors(ctx)), (1, vec![true]));
                        let asleep = ctx.world.query::<&Hero>();
                        let mut asleep = asleep.filter::<With<Disabled>>().include_disabled();
                        assert_eq!(asleep.iter().count(), 1, "Jo's waits for them");
                    }
                    if walks.try_recv().is_ok() {
                        assert_eq!(heroes(ctx).len(), 3);
                        assert_eq!(ctx.world.resource::<Asked>().0, ["Jo"], "the others had one");
                        ctx.quit();
                    }
                })
                .run_headless(60_000);
        })
    };
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let (stays, gone) = mpsc::channel::<()>();
    let (came, comes) = mpsc::channel();
    let somebody = {
        let to = to.clone();
        thread::spawn(move || {
            let begun = Instant::now();
            game(&saves("net_saves_somebody"))
                .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
                .sim_system(move |ctx: &mut Ctx| {
                    assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
                    if my_hero(ctx).0.is_some() {
                        let _ = came.send(());
                    }
                    if gone.try_recv() == Err(TryRecvError::Disconnected) {
                        ctx.quit();
                    }
                })
                .run_headless(60_000);
        })
    };
    comes.recv_timeout(Duration::from_secs(60)).unwrap();
    let begun = Instant::now();
    let (mut from, mut told) = (None, false);
    game(&jos)
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Captain").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            if held.try_recv() == Err(TryRecvError::Disconnected) {
                ctx.quit(); // the host has seen enough
            }
            let (Some(steps), 3) = my_hero(ctx) else { return };
            let from = *from.get_or_insert(steps);
            assert!(from > 5, "as far as they had come: {from}");
            if steps > from + 5 && !told {
                walked.send(()).unwrap();
                told = true;
            }
        })
        .run_headless(60_000);
    drop(stays);
    somebody.join().unwrap();
    hosting.join().unwrap();
}
