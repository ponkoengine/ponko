//! Two Crabs, played by two bots over the network.

#[path = "../examples/two_crabs.rs"]
#[allow(dead_code)]
mod two_crabs;

use ponko::d2::Transform;
use ponko::net::{HostOptions, Replica};
use ponko::prelude::*;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use two_crabs::{Haul, Stick, game};

/// Walks this machine's crab to the coin on its side.
fn bot(ctx: &mut Ctx, side: f32) {
    let Some(crab) = ctx.net.my_player() else { return };
    let from = ctx.world.get::<Transform>(crab).unwrap().position;
    let mut coin = None;
    ctx.world.query::<&Transform>().for_each(|t| {
        // The crabs aren't coins: one is mine, the other on its own side.
        if t.position.x * side > 100.0 && t.position != from {
            coin = Some(t.position);
        }
    });
    let stick = coin.map_or(Vec2::ZERO, |to| ((to - from) * 0.1).clamp_length_max(1.0));
    ctx.net.replication.set_input(Stick(stick));
}

#[test]
fn two_crabs_pick_up_coins_together_and_see_the_same_haul() {
    let (port, ports) = mpsc::channel();
    let (done, finished) = mpsc::channel::<()>();
    let host = thread::spawn(move || {
        game()
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().players(2).port(0)).unwrap();
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                bot(ctx, -1.0);
                thread::sleep(Duration::from_millis(2));
                if finished.try_recv().is_ok() {
                    ctx.quit();
                }
            })
            .run_headless(60_000)
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    game()
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            bot(ctx, 1.0);
            thread::sleep(Duration::from_millis(2));
            let haul = *ctx.world.resource::<Haul>();
            if haul.pairs >= 3 {
                assert!(haul.seconds_left > 0.0);
                assert_eq!(
                    ctx.world.query::<(&Sprite, &Replica)>().iter().count(),
                    4,
                    "two crabs, two coins"
                );
                done.send(()).unwrap();
                ctx.quit();
            }
        })
        .run_headless(60_000);
    assert!(host.join().unwrap().resource::<Haul>().pairs >= 3);
}
