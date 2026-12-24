//! Playing together from a menu: `ctx.net.host`, `join`, `leave`, the list of
//! players and their events, between two games over UDP on this machine.

use ponko::net::{
    HostOptions, NetStatus, PeerId, PlayerJoined, PlayerLeft, Replica, Replicate, Replicated, Replication, SpawnPlayer,
};
use ponko::prelude::*;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Crab(u8);
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Hut(u8);

/// The names on this machine's list, and what the events said.
type Names = Vec<String>;

fn game() -> Game {
    Game::new("players", 1, 1)
        .replication(Replication::new().component::<Crab>().component::<Hut>())
        .sim_system(arrivals)
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

/// The server gives everyone a crab, and a hut that stays.
fn arrivals(ctx: &mut Ctx) {
    for joined in ctx.events.read::<SpawnPlayer>() {
        ctx.commands.spawn((Crab(1), Replicated::owned_by(joined.player)));
        ctx.commands
            .spawn((Hut(1), Replicated::owned_by(joined.player).stays()));
    }
}

fn names(ctx: &Ctx) -> Names {
    ctx.net.players().iter().map(|p| p.name.clone()).collect()
}

fn count<T: Component>(ctx: &mut Ctx) -> usize {
    ctx.world.query::<&T>().iter().count()
}

/// Hosts on a free port, says which, and plays until told to stop; returns
/// who came and went.
fn host(port: mpsc::Sender<u16>, stop: mpsc::Receiver<()>) -> (Names, Names) {
    #[derive(Default)]
    struct Seen(Names, Names);
    let world = game()
        .setup(move |ctx: &mut Ctx| {
            ctx.net.leave();
            ctx.net
                .host(HostOptions::new().name("Mara").players(3).port(0))
                .unwrap();
            assert_eq!(ctx.net.status(), NetStatus::Online { players: 1 });
            let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
            port.send(at.port()).unwrap();
            ctx.world.insert_resource(Seen::default());
        })
        .sim_system(move |ctx: &mut Ctx| {
            let joined: Names = ctx
                .events
                .read::<PlayerJoined>()
                .iter()
                .map(|j| j.name.clone())
                .collect();
            let left: Names = ctx.events.read::<PlayerLeft>().iter().map(|l| l.name.clone()).collect();
            let seen = ctx.world.resource_mut::<Seen>();
            seen.0.extend(joined);
            seen.1.extend(left);
            if stop.try_recv() != Err(mpsc::TryRecvError::Empty) {
                ctx.quit();
            }
        })
        .run_headless(60_000);
    let seen = world.get_resource::<Seen>().unwrap();
    (seen.0.clone(), seen.1.clone())
}

#[test]
fn a_guest_joins_leaves_and_comes_back_as_the_same_player() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Step {
        First,
        Left(u64),
        Again,
    }
    let (port, ports) = mpsc::channel();
    let (stop, stopped) = mpsc::channel();
    let host = thread::spawn(move || host(port, stopped));
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    let mut step = Step::First;
    let mut id = None;
    let again = to.clone();
    game()
        .setup(move |ctx: &mut Ctx| {
            ctx.net.join(&to, "  mara ").unwrap();
            assert_eq!(ctx.net.status(), NetStatus::Connecting);
        })
        .sim_system(move |ctx: &mut Ctx| {
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "{step:?} {:?}",
                ctx.net.status()
            );
            let tick = ctx.time.sim_tick();
            let mut mine = 0;
            ctx.world
                .query::<(&Crab, &Replica)>()
                .for_each(|(_, r)| mine += usize::from(r.is_mine()));
            match step {
                Step::First | Step::Again => {
                    let huts = if step == Step::First { 2 } else { 3 };
                    if ctx.net.players().len() < 2 || mine < 1 || count::<Hut>(ctx) < huts {
                        return;
                    }
                    assert!(!ctx.net.is_server());
                    assert_eq!(names(ctx), ["Mara", "mara 2"], "the host first, no two names alike");
                    assert_eq!(ctx.net.status(), NetStatus::Online { players: 2 });
                    assert_eq!(count::<Crab>(ctx), 2, "one crab each, none from last time");
                    let me = ctx.net.me().unwrap().clone();
                    assert_eq!((me.name.as_str(), me.is_host), ("mara 2", false));
                    if step == Step::Again {
                        assert_eq!(id, Some(me.id), "the same player as before");
                        ctx.quit();
                        return;
                    }
                    id = Some(me.id);
                    ctx.net.leave();
                    assert_eq!(ctx.net.status(), NetStatus::Offline);
                    step = Step::Left(tick);
                }
                Step::Left(since) => {
                    // Back in the menu: nothing of the game is left, and no
                    // server rules run.
                    if tick < since + 5 {
                        return;
                    }
                    assert_eq!((count::<Crab>(ctx), count::<Hut>(ctx)), (0, 0));
                    assert!(!ctx.net.is_server() && ctx.net.players().is_empty());
                    ctx.net.join(&again, "mara").unwrap();
                    step = Step::Again;
                }
            }
        })
        .run_headless(60_000);
    stop.send(()).unwrap();
    let (joined, left) = host.join().unwrap();
    assert_eq!(joined, ["Mara", "mara 2", "mara 2"]);
    assert_eq!(left.first().map(String::as_str), Some("mara 2"));
}

/// A dedicated server whose crabs wait for their players. The guest's game
/// crashes (nobody hears a goodbye) and is back at once; then it is closed
/// and started once more. Meanwhile a second window of it plays along.
#[test]
fn who_starts_the_game_again_has_their_crab_and_a_second_window_is_somebody_else() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("net_players_restart");
    let _ = std::fs::remove_dir_all(&dir);
    let (port, ports) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        #[derive(Default)]
        struct Asked(Vec<PeerId>);
        let world = Game::new("players", 1, 1)
            .replication(Replication::new().component::<Crab>())
            .setup(move |ctx: &mut Ctx| {
                ctx.net.set_dedicated(true);
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
                ctx.world.insert_resource(Asked::default());
            })
            .sim_system(move |ctx: &mut Ctx| {
                for new in ctx.events.read::<SpawnPlayer>().to_vec() {
                    let asked = &mut ctx.world.resource_mut::<Asked>().0;
                    asked.push(new.player);
                    let crab = Crab(asked.len() as u8);
                    ctx.world.spawn((crab, Replicated::owned_by(new.player).stays()));
                }
                assert!(count::<Crab>(ctx) <= 2, "a crab too many");
                thread::sleep(Duration::from_millis(1));
                if stopped.try_recv() != Err(mpsc::TryRecvError::Empty) {
                    ctx.quit();
                }
            })
            .run_headless(120_000);
        world.get_resource::<Asked>().unwrap().0.clone()
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    // One run of the game: who they are, and which crab is theirs.
    let run = |name: &str, crash: bool, meanwhile: Option<mpsc::Receiver<()>>| {
        let (seen, sees) = mpsc::channel();
        let (dir, to, name) = (dir.clone(), to.clone(), name.to_string());
        let playing = thread::spawn(move || {
            let begun = Instant::now();
            let mut told = false;
            Game::new("players", 1, 1)
                .data_dir(&dir)
                .replication(Replication::new().component::<Crab>())
                .setup(move |ctx: &mut Ctx| ctx.net.join(&to, &name).unwrap())
                .sim_system(move |ctx: &mut Ctx| {
                    assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
                    thread::sleep(Duration::from_millis(1));
                    let mut mine = Vec::new();
                    ctx.world
                        .query::<(&Crab, &Replica)>()
                        .for_each(|(c, r)| mine.extend(r.is_mine().then_some(c.0)));
                    let (&[crab], Some(me)) = (&mine[..], ctx.net.me().map(|p| p.id)) else {
                        assert!(mine.len() < 2, "one crab each");
                        return;
                    };
                    if !std::mem::replace(&mut told, true) {
                        seen.send((me, crab)).unwrap();
                    }
                    let wait = meanwhile.as_ref().map(mpsc::Receiver::try_recv);
                    if wait == Some(Err(mpsc::TryRecvError::Empty)) {
                        return;
                    }
                    if crash {
                        std::mem::forget(ctx.net.messages.take());
                    }
                    ctx.quit();
                })
                .run_headless(120_000);
        });
        (playing, sees)
    };
    let (go, wait) = mpsc::channel::<()>();
    let (first, sees) = run("Jo", true, Some(wait));
    let jo = sees.recv_timeout(Duration::from_secs(60)).unwrap();
    let (leave, stays) = mpsc::channel::<()>();
    let (window, sees) = run("Jo", false, Some(stays));
    let other = sees.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(jo.0 != other.0 && jo.1 != other.1, "{jo:?} {other:?}");
    drop(go);
    first.join().unwrap();
    for name in ["Jo", "Captain"] {
        let (again, sees) = run(name, false, None);
        assert_eq!(sees.recv_timeout(Duration::from_secs(60)).unwrap(), jo);
        again.join().unwrap();
    }
    drop(leave);
    window.join().unwrap();
    drop(stop);
    assert_eq!(server.join().unwrap(), [jo.0, other.0], "who had none");
}

#[test]
fn a_game_played_alone_has_its_player_and_can_open_to_others() {
    game()
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            3 => {
                assert_eq!(ctx.net.players().len(), 1);
                assert_eq!(ctx.net.me().map(|p| p.id), Some(PeerId::HOST));
                assert!(ctx.net.is_server());
                assert_eq!(count::<Crab>(ctx), 1);
                ctx.net.host(HostOptions::new().name("Mara").port(0)).unwrap();
            }
            6 => {
                assert_eq!(names(ctx), ["Mara"]);
                assert_eq!(count::<Crab>(ctx), 1, "the same game goes on");
                ctx.net.leave();
            }
            9 => {
                assert_eq!(count::<Crab>(ctx), 0);
                assert!(ctx.net.players().is_empty() && !ctx.net.is_server());
                ctx.net.play_offline();
            }
            12 => assert_eq!(count::<Crab>(ctx), 1, "a new game has a new crab"),
            _ => {}
        })
        .run_headless(15);
}

#[test]
fn a_menu_gets_a_sentence_for_what_went_wrong() {
    Game::new("menu", 1, 1).run_headless_with(1, |ctx| {
        let failed = |ctx: &Ctx| match ctx.net.status() {
            NetStatus::Failed(why) => why,
            other => panic!("{other:?}"),
        };
        ctx.net.join("", "Jo").unwrap_err();
        assert_eq!(failed(ctx), "Type the code or the address of a game.");
        ctx.net.join("K7QX", "Jo").unwrap_err();
        assert!(failed(ctx).contains("lobby"), "{}", failed(ctx));
        let first = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        let port = first.local_addr().unwrap().port();
        ctx.net.host(HostOptions::new().port(port)).unwrap_err();
        assert_eq!(
            failed(ctx),
            format!("Port {port} is in use: another copy of the game may be running.")
        );
        ctx.net.leave();
        assert_eq!(ctx.net.status(), NetStatus::Offline);
    });
}
