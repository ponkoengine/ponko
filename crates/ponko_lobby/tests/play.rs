//! Playing together with a code: `ctx.net.host` with `HostOptions::code` and
//! `ctx.net.join`, through a lobby server on this machine.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ponko::net::{HostOptions, NetMessages, NetStatus, PeerId, Replicate, Replicated, Replication, SpawnPlayer};
use ponko::prelude::*;
use ponko_lobby::{LobbyLimits, LobbyServer};

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Crab {
    age: u32,
}

fn game(lobby: &str) -> Game {
    let begun = Instant::now();
    Game::new("play", 1, 1)
        .lobby(lobby)
        .replication(Replication::new().component::<Crab>())
        .sim_system(|ctx: &mut Ctx| {
            for new in ctx.events.read::<SpawnPlayer>() {
                ctx.commands.spawn((Crab { age: 0 }, Replicated::owned_by(new.player)));
            }
            if ctx.net.is_server() {
                ctx.world.query::<&mut Crab>().for_each(|crab| crab.age += 1);
            }
        })
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            thread::sleep(Duration::from_millis(1));
        })
}

fn oldest(ctx: &mut Ctx) -> u32 {
    let mut age = 0;
    ctx.world.query::<&Crab>().for_each(|crab| age = age.max(crab.age));
    age
}

#[test]
fn a_game_played_alone_opens_with_a_code_and_a_friend_joins_it() {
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

    let (code, codes) = mpsc::channel();
    let host = thread::spawn({
        let lobby = lobby.clone();
        move || {
            let mut told = false;
            game(&lobby)
                .sim_system(move |ctx: &mut Ctx| {
                    let tick = ctx.time.sim_tick();
                    if tick == 20 {
                        ctx.net.host(HostOptions::new().name("Mara").code()).unwrap();
                        assert_eq!(ctx.net.status(), NetStatus::Connecting);
                    }
                    if tick >= 20 {
                        assert!(ctx.net.is_server());
                        assert!(oldest(ctx) >= 19, "the game goes on while the room opens");
                    }
                    if let (false, Some(room)) = (told, ctx.net.code()) {
                        code.send(room.to_string()).unwrap();
                        told = true;
                    }
                    // Until the friend was here and left.
                    if told && ctx.net.players().len() == 2 {
                        ctx.world.insert_resource(Met);
                    } else if ctx.world.get_resource::<Met>().is_some() {
                        ctx.quit();
                    }
                })
                .run_headless(60_000);
        }
    });

    let room = codes.recv().unwrap();
    // Typed the way people type it.
    let typed = format!(" {} ", room.to_lowercase());
    let mut wrong = true;
    game(&lobby)
        .setup(|ctx: &mut Ctx| ctx.net.join("ZZZZZZ", "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(!ctx.net.is_server());
            match ctx.net.status() {
                NetStatus::Failed(why) => {
                    assert!(wrong, "{why}");
                    assert_eq!(why, "There is no game with the code ZZZZZZ.");
                    ctx.net.join(&typed, "Jo").unwrap();
                    wrong = false;
                }
                NetStatus::Online { players: 2 } if oldest(ctx) > 0 => {
                    let names: Vec<_> = ctx.net.players().iter().map(|p| p.name.as_str()).collect();
                    assert_eq!(names, ["Mara", "Jo"]);
                    assert_ne!(ctx.net.me().unwrap().id, PeerId::HOST);
                    ctx.net.leave();
                    ctx.quit();
                }
                _ => {}
            }
        })
        .run_headless(60_000);
    host.join().unwrap();
    over.store(true, Ordering::Relaxed);
    server.join().unwrap();
}

/// The friend was in the host's game.
struct Met;
