//! What belongs to the whole game: shared resources and states, the server's
//! rules, and which thing is mine.

use ponko::net::{HostOptions, NetStatus, Replicate, Replicated, Replication, SpawnPlayer, on_server};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Purse {
    coins: u16,
    slips: [Slip; 2],
}

#[derive(Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Slip {
    soup: Soup,
    #[replicate(min = 0.0, max = 1.0, step = 0.25)]
    patience: f32,
}

#[derive(Replicate, Clone, Copy, Default, PartialEq, Debug)]
enum Soup {
    #[default]
    None,
    Fish,
    Tomato,
}

fn slips() -> [Slip; 2] {
    let slip = |soup, patience| Slip { soup, patience };
    [slip(Soup::Tomato, 0.75), slip(Soup::Fish, 0.5)]
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
enum Screen {
    Lobby,
    Playing(u8),
    Over,
    Paused,
}

#[derive(Component, Replicate, Clone, Copy, Default)]
struct Crab(u8);

/// How often each side entered the round, and how often a rule ran.
#[derive(Default)]
struct Counts {
    entered: u32,
    rules: u32,
}

fn game() -> Game {
    Game::new("globals", 1, 1)
        .state(Screen::Lobby)
        .replication(
            Replication::new()
                .component::<Crab>()
                .resource::<Purse>()
                .state::<Screen>(),
        )
        .setup(|ctx: &mut Ctx| {
            assert_eq!(ctx.world.resource::<Purse>().coins, 0, "it is there before setup");
            ctx.world.insert_resource(Purse {
                coins: 3,
                ..Purse::default()
            });
            ctx.world.insert_resource(Counts::default());
        })
        .on_enter(Screen::Playing(2), |ctx: &mut Ctx| {
            ctx.world.resource_mut::<Counts>().entered += 1;
        })
        .add(
            Phase::AfterPhysics,
            (|ctx: &mut Ctx| ctx.world.resource_mut::<Counts>().rules += 1).run_if(on_server),
        )
        .add(
            Phase::AfterPhysics,
            (|ctx: &mut Ctx| {
                for spawn in ctx.events.read::<SpawnPlayer>() {
                    ctx.commands.spawn((Crab(1), Replicated::owned_by(spawn.player)));
                }
            })
            .run_if(on_server),
        )
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

fn coins(ctx: &Ctx) -> u16 {
    ctx.world.resource::<Purse>().coins
}

#[test]
fn everyone_has_the_servers_resources_and_states() {
    let (port, ports) = mpsc::channel();
    let (say, told) = mpsc::channel::<()>();
    let host = thread::spawn(move || {
        let mut step = 0;
        game()
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                // The round runs before anyone joins.
                ctx.set_state(Screen::Playing(2));
                ctx.world.insert_resource(Purse {
                    coins: 50,
                    slips: slips(),
                });
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                match told.try_recv() {
                    Ok(()) => step += 1,
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => return ctx.quit(),
                }
                match step {
                    1 => ctx.world.resource_mut::<Purse>().coins = 60,
                    2 => {
                        ctx.set_state(Screen::Over);
                        let me = ctx.net.my_player().expect("the host's own crab");
                        assert!(ctx.net.is_mine(me));
                        let crabs: Vec<Entity> = ctx.world.query::<(Entity, &Crab)>().iter().map(|(e, _)| e).collect();
                        assert_eq!(crabs.len(), 2);
                        assert_eq!(crabs.iter().filter(|&&e| ctx.net.is_mine(e)).count(), 1);
                    }
                    _ => {}
                }
            })
            .run_headless(60_000);
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    let (mut step, mut rules) = (0, 0);
    game()
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "step {step}: {:?}",
                ctx.net.status()
            );
            let screen = ctx.state::<Screen>().clone();
            let next = match step {
                // In the round that runs, entered once.
                0 => screen == Screen::Playing(2) && coins(ctx) == 50 && ctx.net.my_player().is_some(),
                // A client's own value doesn't last, and a pause is its own.
                1 => coins(ctx) == 50 && screen == Screen::Paused,
                2 => coins(ctx) == 60 && screen == Screen::Paused,
                3 => screen == Screen::Over,
                // Between games: as in the beginning, and no rules run.
                4 => screen == Screen::Lobby && coins(ctx) == 3,
                _ => true,
            };
            let counts = ctx.world.resource::<Counts>();
            if step > 0 {
                assert_eq!(counts.rules, rules, "no rules on a client or in the menu");
                assert_eq!(counts.entered, 1, "it entered the round once");
            }
            if !next {
                return;
            }
            match step {
                0 => {
                    rules = counts.rules;
                    let me = ctx.net.my_player().unwrap();
                    assert!(ctx.net.is_mine(me) && ctx.world.get::<Crab>(me).is_some());
                    assert_eq!(ctx.world.resource::<Purse>().slips, slips());
                    ctx.world.resource_mut::<Purse>().coins = 9;
                    ctx.push_state(Screen::Paused);
                }
                1 | 2 => say.send(()).unwrap(),
                3 => {
                    ctx.net.leave();
                    assert!(matches!(ctx.net.status(), NetStatus::Offline));
                }
                _ => ctx.quit(),
            }
            step += 1;
        })
        .run_headless(60_000);
    host.join().unwrap();
}

#[test]
fn who_hosts_after_a_lost_game_sets_the_round_right_away() {
    let (port, ports) = mpsc::channel();
    let (say, told) = mpsc::channel::<()>();
    let host = thread::spawn(move || {
        game()
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                ctx.world.insert_resource(Purse {
                    coins: 50,
                    slips: slips(),
                });
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                if told.try_recv().is_ok() {
                    ctx.quit();
                }
            })
            .run_headless(60_000);
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let mut hosts_since = None;
    let mut asked = false;
    game()
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            assert!(tick < 50_000, "{:?}", ctx.net.status());
            if let Some(since) = hosts_since {
                assert_eq!(coins(ctx), 77, "tick {} of the new game", tick - since);
                if tick > since + 3 {
                    assert_eq!(*ctx.state::<Screen>(), Screen::Playing(5));
                    ctx.quit();
                }
            } else if coins(ctx) == 50 && !asked {
                asked = true;
                say.send(()).unwrap();
            } else if matches!(ctx.net.status(), NetStatus::Failed(_)) {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                ctx.world.insert_resource(Purse {
                    coins: 77,
                    ..Purse::default()
                });
                ctx.set_state(Screen::Playing(5));
                hosts_since = Some(tick);
            }
        })
        .run_headless(60_000);
    host.join().unwrap();
}

#[test]
fn a_game_played_alone_needs_nothing_else() {
    let world = game()
        .add(
            Phase::AfterPhysics,
            (|ctx: &mut Ctx| {
                assert_eq!(coins(ctx), 3);
                assert!(ctx.net.my_player().is_some_and(|e| ctx.net.is_mine(e)));
            })
            .run_if(|ctx: &Ctx| ctx.time.sim_tick() > 3),
        )
        .run_headless(10);
    assert_eq!(world.resource::<Counts>().rules, 10);
}

#[test]
#[should_panic(expected = "add `.state(Screen::..)` to the Game")]
fn a_shared_state_the_game_does_not_have_is_named() {
    Game::new("t", 1, 1)
        .replication(Replication::new().state::<Screen>())
        .run_headless(2);
}
