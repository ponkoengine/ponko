//! Replicated prefabs: one call on the server, and every machine has the
//! same thing with its look and its parts.

use ponko::assets::MemorySource;
use ponko::attach::Attached;
use ponko::d2::Transform;
use ponko::net::{HostOptions, Replica, Replicate, Replicated, Replication};
use ponko::prelude::*;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const CART: &str = "carts/moody.json";
const LOST: &str = "prefabs/lost.json";

#[derive(Component, Replicate, Clone, Copy, Default, PartialEq, Debug)]
struct Cargo(u8);
/// In the file, and for the server only.
#[derive(Component, serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
struct Mood {
    anger: f32,
}
/// `on_spawn` ran for this entity.
#[derive(Component)]
struct Seen;

fn game() -> Game {
    Game::new("prefabs", 1, 1)
        .replication(
            Replication::new()
                .interpolated::<Transform>()
                .component::<Cargo>()
                .prefab(CART)
                .prefab(LOST)
                .server_only::<Mood>()
                .on_spawn::<Cargo>(|ctx, e| {
                    assert!(ctx.world.get::<Seen>(e).is_none(), "once for each");
                    ctx.world.insert(e, Seen);
                }),
        )
        .setup(|ctx: &mut Ctx| {
            ctx.world.reflect::<Mood>();
            // A cart with a wheel, and something to think with.
            let file = r#"{ "format": "ponko-prefab", "version": 2, "entities": [
                { "entity": 0, "components": {
                    "Transform2D": {}, "Sprite": { "texture": "crab.png" }, "Mood": { "anger": 1.0 } } },
                { "entity": 1, "prefab": "prefabs/wheel.json", "components": {
                    "Attached": { "to": 0, "offset": [-24.0, 20.0], "rotation": 0.0 } } } ] }"#;
            ctx.assets.add_source(MemorySource::new("test").with(CART, file));
        })
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

/// A cart with cargo at `x`, for everyone.
fn cart(ctx: &mut Ctx, x: f32) -> Entity {
    let e = ctx.spawn_replicated(CART, vec2(x, 5.0), Replicated::new()).unwrap();
    ctx.world.insert(e, Cargo(7));
    e
}

fn sprites(ctx: &mut Ctx) -> usize {
    ctx.world.query::<&Sprite>().iter().count()
}

#[test]
fn a_prefab_spawned_by_the_server_arrives_whole_and_leaves_whole() {
    let (port, ports) = mpsc::channel();
    let (say, told) = mpsc::channel::<()>();
    let host = thread::spawn(move || {
        let mut carts = Vec::new();
        game()
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 2 {
                    carts = vec![cart(ctx, 100.0), cart(ctx, 200.0)];
                }
                match told.try_recv() {
                    // The guest saw both: one goes.
                    Ok(()) if carts.len() == 2 => {
                        ctx.despawn_prefab(carts.remove(0));
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    _ => ctx.quit(),
                }
            })
            .run_headless(60_000);
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let begun = Instant::now();
    let mut whole = None;
    game()
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "{:?}", ctx.net.status());
            let mut carts = Vec::new();
            ctx.world
                .query::<(Entity, &Replica, &Cargo, &Transform)>()
                .for_each(|(e, _, c, t)| carts.push((e, *c, t.position)));
            match whole {
                None if carts.len() == 2 => {
                    for &(e, cargo, at) in &carts {
                        assert_eq!(cargo, Cargo(7));
                        assert!(at == vec2(100.0, 5.0) || at == vec2(200.0, 5.0), "{at}");
                        assert!(ctx.world.get::<Sprite>(e).is_some() && ctx.world.get::<Seen>(e).is_some());
                        assert!(ctx.world.get::<Mood>(e).is_none(), "the server's only");
                        let wheels = ctx.world.query::<&Attached>().iter().filter(|a| a.to == e).count();
                        assert_eq!(wheels, 1, "its part came too");
                    }
                    assert!(ctx.spawn_replicated(CART, Vec2::ZERO, Replicated::new()).is_err());
                    whole = Some(sprites(ctx));
                    say.send(()).unwrap();
                }
                Some(all) if carts.len() == 1 => {
                    assert_eq!(sprites(ctx) * 2, all, "the wheels went with the cart");
                    say.send(()).unwrap();
                    ctx.quit();
                }
                _ => {}
            }
        })
        .run_headless(60_000);
    host.join().unwrap();
}

#[test]
fn the_same_call_works_in_a_game_played_alone() {
    game().run_headless_with(3, |ctx| {
        let e = cart(ctx, 1.0);
        assert!(ctx.world.get::<Sprite>(e).is_some() && ctx.world.get::<Mood>(e).is_some());
        let undeclared = ctx.spawn_replicated("prefabs/wheel.json", Vec2::ZERO, Replicated::new());
        assert!(
            undeclared
                .unwrap_err()
                .message()
                .contains(".prefab(\"prefabs/wheel.json\")")
        );
        ctx.spawn_replicated(LOST, Vec2::ZERO, Replicated::new()).unwrap_err();
    });
}
