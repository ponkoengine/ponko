//! Joining a running lockstep game with physics: the new player has the same
//! bodies as the others from the first tick on, in 2D and in 3D.
#![cfg(all(feature = "physics", feature = "physics3d"))]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ponko::net::{Lockstep, LockstepState};
use ponko::prelude::*;
use ponko::{d2, d3};

const END: u64 = 500;

/// Platforms on their way, a character and a pile of crates that tumbles while
/// the player joins; in both worlds.
fn build(ctx: &mut Ctx) {
    let way = |y: f32, by: f32| MovingPlatform::new([vec3(-by, y, 0.0), vec3(by * 0.77, y * 1.3, 0.0)], by * 0.37);
    ctx.world.spawn((
        d2::Transform::at(vec2(0.0, 200.0)),
        d2::RigidBody::fixed(),
        d2::Collider::rect(vec2(900.0, 20.0)),
    ));
    ctx.world.spawn((
        way(140.0, 160.0),
        d2::Transform::default(),
        d2::RigidBody::kinematic(),
        d2::Collider::rect(vec2(90.0, 12.0)),
    ));
    ctx.world.spawn((
        d3::Transform::at(vec3(0.0, -0.5, 0.0)),
        d3::RigidBody::fixed(),
        d3::Collider::cuboid(vec3(40.0, 1.0, 40.0)),
    ));
    ctx.world.spawn((
        way(1.5, 6.0),
        d3::Transform::default(),
        d3::RigidBody::kinematic(),
        d3::Collider::cuboid(vec3(3.0, 0.3, 3.0)),
    ));
    ctx.world.spawn((
        d3::Transform::at(vec3(4.0, 1.0, 4.0)),
        d3::Character::new(1.8, 0.4),
        Walker,
    ));
    for i in 0..24 {
        crate_at(ctx, i);
    }
}

#[derive(Component, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Walker;

fn crate_at(ctx: &mut Ctx, i: u64) {
    let n = i as f32;
    ctx.world.spawn((
        d2::Transform {
            rotation: n * 0.31,
            ..d2::Transform::at(vec2((n * 7.3) % 60.0 - 30.0, -n * 14.0))
        },
        d2::RigidBody::dynamic(),
        d2::Collider::rect(vec2(11.0, 9.0)),
        d2::Velocity::default(),
    ));
    ctx.world.spawn((
        d3::Transform::at(vec3((n * 0.73) % 3.0 - 1.5, 3.0 + n * 0.9, (n * 0.41) % 2.0 - 1.0)),
        d3::RigidBody::dynamic(),
        d3::Collider::cuboid(vec3(0.8, 0.6, 0.7)),
        d3::Velocity::default(),
    ));
}

fn play(ctx: &mut Ctx) {
    let t = ctx.time.sim_tick();
    // Something falls on the heap all the time, so nothing is ever at rest.
    if t % 40 == 7 {
        crate_at(ctx, t / 40);
    }
    let walk = vec3((t as f32 * 0.021).sin(), 0.0, (t as f32 * 0.013).cos()) * 3.0;
    ctx.world
        .query::<(&Walker, &mut d3::Character)>()
        .for_each(|(_, c)| c.velocity = vec3(walk.x, c.velocity.y, walk.z));
}

/// One player's whole game; returns what it said was wrong, and the world's
/// hash after the last tick.
fn peer(net: Lockstep, at: Arc<AtomicU64>, mine: usize) -> (Option<String>, Option<u64>) {
    let out = Arc::new(Mutex::new((None, None)));
    let seen = out.clone();
    let begun = Instant::now();
    Game::new("join", 1, 1)
        .fixed_hz(60)
        .physics(vec2(0.0, 600.0))
        .physics3d(vec3(0.0, -9.81, 0.0))
        .lockstep(net.checksum_every(5))
        .setup(|ctx: &mut Ctx| {
            ctx.world.reflect::<Walker>();
            build(ctx);
        })
        .add(Phase::BeforePhysics, play)
        .add(Phase::AfterPhysics, move |ctx: &mut Ctx| {
            let t = ctx.time.sim_tick();
            assert!(begun.elapsed() < Duration::from_secs(90), "stuck at {t}");
            if mine == 0 {
                at.store(t, Ordering::Relaxed);
            }
            let net = &ctx.net.lockstep;
            let wrong = match net.state() {
                LockstepState::Lost => Some(format!("{:?}", net.error())),
                _ => net.desync().map(|d| d.to_string()),
            };
            if wrong.is_some() || t + 1 == END {
                *seen.lock().unwrap() = (wrong, Some(ponko::reflect::world_hash(&ctx.world)));
                ctx.quit();
            }
            thread::sleep(Duration::from_millis(2));
        })
        .run_headless(u64::MAX);
    let out = out.lock().unwrap();
    out.clone()
}

/// Two play; another joins at tick `join`.
fn joins_at(join: u64, nets: Vec<Lockstep>) {
    let at = Arc::new(AtomicU64::new(0));
    let mut runs = Vec::new();
    for (i, net) in nets.into_iter().enumerate() {
        let begun = Instant::now();
        while i == 2 && at.load(Ordering::Relaxed) < join {
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "the game never got to tick {join}"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let at = at.clone();
        runs.push(thread::spawn(move || peer(net, at, i)));
    }
    let ends: Vec<_> = runs.into_iter().map(|r| r.join().expect("a game panicked")).collect();
    println!("joined at {join}: {ends:?}");
    for (i, (wrong, hash)) in ends.iter().enumerate() {
        assert!(wrong.is_none(), "joined at {join}, player {i}: {wrong:?}");
        assert!(
            hash.is_some() && *hash == ends[0].1,
            "joined at {join}, player {i}: another world"
        );
    }
}

#[test]
fn a_player_who_joins_has_the_platforms_the_character_and_the_crates_where_the_others_have_them() {
    for join in [60, 97, 141, 190, 233] {
        let mut nets = Lockstep::loopback(3);
        let host = nets.remove(0).start_with(2);
        nets.insert(0, host);
        joins_at(join, nets);
    }
}

#[test]
fn the_same_holds_with_a_server_that_orders_the_ticks() {
    let host = Lockstep::serve("127.0.0.1:0", ponko::net::ServeOptions::new()).unwrap();
    let to = host.local_addr().unwrap();
    let nets = vec![host, Lockstep::join(to).unwrap(), Lockstep::join(to).unwrap()];
    joins_at(120, nets);
}
