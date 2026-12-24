//! A list of the games on the local network: a host on this machine is found,
//! named and joined, one that says no isn't, and one that left is gone.

use ponko::net::{HostOptions, NearbyGame, NetStatus, Replicate, Replication};
use ponko::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Crab(u8);
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Hat(u8);

/// Nobody else's game has this name, also not a second run of this test.
fn title() -> String {
    format!("nearby {}", std::process::id())
}

fn game(replication: Replication) -> Game {
    Game::new(title(), 1, 1)
        .replication(replication)
        .setup(|ctx: &mut Ctx| ctx.net.leave())
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

/// Hosts until told to stop, and says when it does.
fn host(name: &'static str, replication: Replication, found: bool, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    let (ready, is_ready) = mpsc::channel();
    let host = thread::spawn(move || {
        game(replication)
            .setup(move |ctx: &mut Ctx| {
                let options = HostOptions::new().name(name).players(3).port(0);
                ctx.net
                    .host(if found { options } else { options.nearby(false) })
                    .unwrap();
                ready.send(()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                if stop.load(Ordering::Relaxed) {
                    ctx.quit();
                }
            })
            .run_headless(60_000);
    });
    is_ready.recv().unwrap();
    host
}

#[test]
fn a_game_next_door_is_found_joined_and_gone_when_it_ends() {
    let stop = Arc::new(AtomicBool::new(false));
    let crabs = || Replication::new().component::<Crab>();
    let hosts = [
        host("Mara", crabs(), true, stop.clone()),
        host("Otto", crabs().component::<Hat>(), true, stop.clone()),
        host("Shy", crabs(), false, stop.clone()),
    ];
    let mut hosts = Some(hosts);
    let begun = Instant::now();
    let mut found = None;
    let mut joined = false;
    let mut ended: Option<Instant> = None;
    game(crabs())
        .setup(|ctx: &mut Ctx| ctx.net.look_for_games(true).unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            let games: Vec<NearbyGame> = ctx.net.games_nearby().to_vec();
            assert!(
                begun.elapsed() < Duration::from_secs(40),
                "{games:?} {:?}",
                ctx.net.status()
            );
            assert!(games.iter().all(|g| g.name != "Shy"), "it didn't want to be found");
            let one = |name: &str| games.iter().find(|g| g.name == name).cloned();
            if found.is_none() {
                let (Some(mara), Some(otto)) = (one("Mara"), one("Otto")) else {
                    return;
                };
                println!("found after {:?}: {games:?}", begun.elapsed());
                assert!(begun.elapsed() < Duration::from_secs(2));
                assert!(
                    mara.can_join() && (mara.players, mara.max_players) == (1, 3),
                    "{mara:?}"
                );
                assert!(!otto.same_version && !otto.can_join(), "{otto:?}");
                assert_eq!(games.len(), 2);
                // Looking goes on, to see the numbers change.
                ctx.net.join(&mara.address, "Jo").unwrap();
                found = Some(mara);
            } else if !joined {
                joined =
                    ctx.net.status() == NetStatus::Online { players: 2 } && one("Mara").is_some_and(|m| m.players == 2);
            } else if let Some(hosts) = hosts.take() {
                stop.store(true, Ordering::Relaxed);
                hosts.into_iter().for_each(|h| h.join().unwrap());
                ended = Some(Instant::now());
            } else if games.is_empty() {
                let after = ended.unwrap().elapsed();
                println!("gone after {after:?}");
                assert!(after < Duration::from_secs(5));
                ctx.quit();
            }
        })
        .run_headless(120_000);
}
