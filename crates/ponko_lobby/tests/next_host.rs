//! The game goes on without its host: three play, the one who hosts goes, and
//! the other two are in the same world.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ponko::assets::MemorySource;
use ponko::net::{
    HostChanged, HostLeft, HostOptions, NetMessages, NetStatus, PeerId, PlayerLeft, Replica, Replicate, Replicated,
    Replication, SpawnPlayer,
};
use ponko::prelude::*;
use ponko_lobby::{LobbyLimits, LobbyServer};

const LEVEL: &str = "levels/reef.json";
const CRAB: &str = "prefabs/crab.json";

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Crab {
    number: u8,
}
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Door {
    open: bool,
}
/// Only the server has it.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Hunger {
    crumbs: f32,
}
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Pearl(u8);
#[derive(Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Score(u32);
#[derive(Default)]
struct Asked(Vec<PeerId>);

fn game(player: &str, lobby: &str) -> Game {
    let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(player);
    let _ = std::fs::remove_dir_all(&dir);
    let begun = Instant::now();
    Game::new("next host", 1, 1)
        .data_dir(&dir)
        .lobby(lobby)
        .replication(
            Replication::new()
                .component::<Crab>()
                .component::<Door>()
                .component::<Pearl>()
                .resource::<Score>()
                .prefab(CRAB)
                .server_only::<Hunger>()
                .when_the_host_leaves(HostLeft::NextPlayerHosts),
        )
        .setup(|ctx: &mut Ctx| {
            ctx.world.reflect::<Crab>();
            ctx.world.reflect::<Door>();
            ctx.world.reflect::<Hunger>();
            ctx.world.insert_resource(Asked::default());
            let crab = r#"{ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 0, "components": { "Transform2D": {}, "Crab": { "number": 0 }, "Hunger": { "crumbs": 3.0 } } } ] }"#;
            let level = r#"{ "format": "ponko-world", "version": 1, "entities": [
                { "entity": 20, "components": { "Shared": {}, "Door": { "open": false } } },
                { "entity": 21, "components": { "Shared": {}, "Door": { "open": false } } },
                { "entity": 22, "components": { "Shared": {}, "Door": { "open": false } } } ] }"#;
            ctx.assets
                .add_source(MemorySource::new("test").with(CRAB, crab).with(LEVEL, level));
        })
        .sim_system(|ctx: &mut Ctx| {
            for new in ctx.events.read::<SpawnPlayer>().to_vec() {
                let asked = &mut ctx.world.resource_mut::<Asked>().0;
                asked.push(new.player);
                let number = asked.len() as u8;
                let crab = ctx
                    .spawn_replicated(CRAB, Vec2::ZERO, Replicated::owned_by(new.player))
                    .unwrap();
                ctx.world.insert(crab, Crab { number });
            }
        })
        .sim_system(move |ctx: &mut Ctx| {
            if begun.elapsed() > Duration::from_secs(60) {
                panic!("{:?}, sees {:?}", ctx.net.status(), sees(ctx));
            }
            thread::sleep(Duration::from_millis(1));
        })
}

/// What a player sees: the doors, the crabs, whose is theirs, the pearls and
/// the score.
fn sees(ctx: &mut Ctx) -> (Vec<bool>, Vec<u8>, Option<u8>, Vec<u8>, u32) {
    let doors = ctx.world.query::<&Door>().iter().map(|d| d.open).collect();
    let mut crabs: Vec<u8> = ctx.world.query::<&Crab>().iter().map(|c| c.number).collect();
    crabs.sort_unstable();
    let mine = ctx
        .net
        .my_player()
        .and_then(|e| ctx.world.get::<Crab>(e))
        .map(|c| c.number);
    let pearls = ctx.world.query::<&Pearl>().iter().map(|p| p.0).collect();
    (doors, crabs, mine, pearls, ctx.world.resource::<Score>().0)
}

/// How `Mara` goes: with a goodbye, or as a machine that is switched off.
#[derive(Clone, Copy, PartialEq)]
enum Goes {
    Leaves,
    Dies,
}

fn play(name: &'static str, goes: Goes, lobby: Option<String>) {
    let by_code = lobby.is_some();
    let lobby = lobby.unwrap_or_default();
    let (address, addresses) = mpsc::channel();
    // The host goes once both have seen the game as it is; and when that was.
    let ready = Arc::new(AtomicUsize::new(0));
    let left = Arc::new(Mutex::new(Instant::now()));
    let host = thread::spawn({
        let (lobby, ready, left) = (lobby.clone(), ready.clone(), left.clone());
        move || {
            let mut told = false;
            game(&format!("{name}_mara"), &lobby)
                .setup(move |ctx: &mut Ctx| {
                    let options = HostOptions::new().name("Mara").players(4).port(0);
                    ctx.net.host(if by_code { options.code() } else { options }).unwrap();
                })
                .sim_system(move |ctx: &mut Ctx| {
                    if told || !matches!(ctx.net.status(), NetStatus::Online { .. }) {
                        if ready.load(Ordering::SeqCst) < 2 {
                            return;
                        }
                        *left.lock().unwrap() = Instant::now();
                        if goes == Goes::Dies {
                            std::mem::forget(ctx.net.messages.take());
                        }
                        ctx.quit();
                        return;
                    }
                    ctx.load_shared_level(LEVEL).unwrap();
                    // Mara's crab of before went with the world it was in.
                    ctx.world.resource_mut::<Asked>().0.clear();
                    ctx.world.resource_mut::<Score>().0 = 7;
                    let doors: Vec<Entity> = ctx.world.query::<(Entity, &Door)>().iter().map(|d| d.0).collect();
                    ctx.world.get_mut::<Door>(doors[0]).unwrap().open = true;
                    ctx.world.despawn(doors[2]);
                    ctx.world.spawn((Pearl(5), Replicated::new()));
                    let at = match ctx.net.code() {
                        Some(code) => code.to_string(),
                        None => ctx
                            .net
                            .messages
                            .as_ref()
                            .unwrap()
                            .local_addr()
                            .unwrap()
                            .port()
                            .to_string(),
                    };
                    address.send(at).unwrap();
                    told = true;
                })
                .run_headless(120_000);
        }
    });
    let at = addresses.recv().unwrap();
    let to = if by_code { at } else { format!("127.0.0.1:{at}") };
    let (over, ends) = mpsc::channel::<()>();
    let ends = Arc::new(Mutex::new(ends));
    let guest = |guest: &'static str| {
        let (lobby, to, over) = (lobby.clone(), to.clone(), over.clone());
        let (ready, left, ends) = (ready.clone(), left.clone(), ends.clone());
        thread::spawn(move || {
            let mut before = None;
            let (mut changed, mut gone, mut hosts) = (None, Vec::new(), false);
            game(&format!("{name}_{guest}"), &lobby)
                .setup(move |ctx: &mut Ctx| ctx.net.join(&to, guest).unwrap())
                .sim_system(move |ctx: &mut Ctx| {
                    for change in ctx.events.read::<HostChanged>() {
                        assert!(changed.replace(change.clone()).is_none());
                    }
                    gone.extend(ctx.events.read::<PlayerLeft>().iter().map(|l| l.name.clone()));
                    let now = sees(ctx);
                    let Some((mine, id)) = before else {
                        let all = (vec![true, false], vec![1, 2, 3], now.2, vec![5], 7);
                        if now == all && now.2.is_some() && ctx.net.players().len() == 3 {
                            before = Some((now.2, ctx.net.me().unwrap().id));
                            ready.fetch_add(1, Ordering::SeqCst);
                        }
                        return;
                    };
                    let Some(change) = &changed else {
                        let link = ctx.net.messages.as_ref();
                        let there = link.is_some_and(|m| m.is_connected(PeerId::HOST));
                        if !there {
                            assert_eq!(ctx.net.status(), NetStatus::Connecting);
                            assert_eq!(now.1.len(), 3, "all stays on the screen meanwhile");
                        }
                        return;
                    };
                    if hosts && ends.lock().unwrap().try_recv().is_ok() {
                        assert_eq!(gone[0], "Mara");
                        ctx.quit();
                        return;
                    }
                    let score = if hosts { 8 } else { now.4 };
                    let crabs = vec![2, 3];
                    if now != (vec![true, now.0.get(1) == Some(&true)], crabs, mine, vec![5], score) {
                        return;
                    }
                    if ctx.net.is_server() && !hosts {
                        hosts = true;
                        println!(
                            "{name}: {guest} hosts after {:.1} s",
                            left.lock().unwrap().elapsed().as_secs_f32()
                        );
                        assert_eq!((change.was, change.name.as_str()), (id, guest));
                        assert_eq!(ctx.world.resource::<Asked>().0, [], "everybody has a crab");
                        let hungry = ctx.world.query::<(&Crab, &Hunger)>().iter().count();
                        assert_eq!(hungry, 2, "what only the server has is back from the file");
                        ctx.world.query::<&mut Door>().for_each(|d| d.open = true);
                        ctx.world.resource_mut::<Score>().0 = 8;
                    } else if !ctx.net.is_server() && now.0 == [true, true] && now.4 == 8 {
                        println!(
                            "{name}: {guest} is back after {:.1} s",
                            left.lock().unwrap().elapsed().as_secs_f32()
                        );
                        assert_eq!(ctx.net.me().unwrap().id, id, "the others keep their ids");
                        let mut others = 0;
                        ctx.world
                            .query::<(&Crab, &Replica)>()
                            .for_each(|(_, r)| others += usize::from(r.owner() == Some(PeerId::HOST)));
                        assert_eq!(others, 1, "the new host's crab");
                        assert_eq!(gone, ["Mara"]);
                        assert_eq!(ctx.net.status(), NetStatus::Online { players: 2 });
                        over.send(()).unwrap();
                        ctx.quit();
                    }
                })
                .run_headless(120_000);
        })
    };
    let guests = [guest("Jo"), guest("Mo")];
    host.join().unwrap();
    for guest in guests {
        guest.join().unwrap();
    }
}

#[test]
fn by_address_the_others_play_on_when_the_host_leaves() {
    play("address", Goes::Leaves, None);
}

#[test]
fn by_address_the_others_play_on_when_the_host_is_lost() {
    play("address_lost", Goes::Dies, None);
}

#[test]
fn by_code_the_others_play_on_when_the_host_leaves() {
    let endpoint = NetMessages::host("127.0.0.1:0", 8).unwrap();
    let lobby = endpoint.local_addr().unwrap().to_string();
    let over = Arc::new(AtomicBool::new(false));
    let server = thread::spawn({
        let over = over.clone();
        move || {
            let mut server = LobbyServer::new(LobbyLimits::default());
            server.listen(endpoint);
            while !over.load(Ordering::Relaxed) {
                server.poll();
                thread::sleep(Duration::from_millis(1));
            }
        }
    });
    play("code", Goes::Leaves, Some(lobby));
    over.store(true, Ordering::Relaxed);
    server.join().unwrap();
}
