//! Predicted characters in a level: they walk, jump, slide along walls and
//! ride platforms at once, 100 ms from the server and with lost packets, and
//! the server never has to correct them.
#![cfg(all(feature = "physics", feature = "physics3d"))]
// A default and then the fields that differ: what reads best here.
#![allow(clippy::field_reassign_with_default)]

use ponko::d2;
use ponko::d3;
use ponko::net::{
    ClientStats, LevelView, LinkQuality, Mover2D, Mover3D, NetMessages, Replica, Replicate, Replicated, Replication,
    SpawnPlayer,
};
use ponko::prelude::*;
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Ticks in a run: 36 seconds of play.
const TICKS: u64 = 1800;
/// Joining, and the first input told, take less.
const WARM: u64 = 120;

/// One side plays a whole frame, then the other, so a run is the same every
/// time.
#[derive(Default)]
struct Turns(Mutex<usize>, Condvar);

impl Turns {
    fn wait(&self, me: usize) {
        let mut turn = self.0.lock().unwrap();
        while *turn != me {
            let (next, waited) = self.1.wait_timeout(turn, Duration::from_secs(60)).unwrap();
            turn = next;
            assert!(!waited.timed_out() || *turn == me, "the other side stopped");
        }
    }
    fn pass(&self, me: usize) {
        *self.0.lock().unwrap() = 1 - me;
        self.1.notify_all();
    }
}

fn take_turns(game: Game, turns: Arc<Turns>, me: usize) -> World {
    let after = turns.clone();
    game.headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            after.pass(me);
            // The server leaves last: a game ends for all when its host goes.
            if ctx.time.sim_tick() < TICKS || me == 0 {
                after.wait(me);
            }
        })
        .run_headless_with(TICKS, move |_| turns.wait(me))
}

/// The game `game` on a server and on a client 50 ms away each way, on a line
/// that loses 2%; the client's world.
fn play(game: fn() -> Game, client: fn(Game) -> Game) -> World {
    let mut nets: Vec<NetMessages> = NetMessages::loopback(2)
        .into_iter()
        .map(NetMessages::game_clock)
        .collect();
    let (near, far) = (nets.remove(0), nets.remove(0));
    let turns = Arc::new(Turns::default());
    let theirs = turns.clone();
    let line = LinkQuality::new().delay_ms(50.0).loss(0.02);
    let player = std::thread::spawn(move || {
        let game = client(game()).messages(far);
        take_turns(
            game.setup(move |ctx: &mut Ctx| ctx.net.simulate_link(Some(line))),
            theirs,
            1,
        )
    });
    take_turns(
        game().messages(near).setup(|ctx: &mut Ctx| ctx.net.set_dedicated(true)),
        turns,
        0,
    );
    player.join().expect("the client panicked")
}

/// What the client's own character did, and what it was corrected.
#[derive(Default)]
struct Seen {
    did: BTreeSet<&'static str>,
    warm: ClientStats,
    stats: ClientStats,
}

impl Seen {
    fn note(&mut self, what: &'static str, yes: bool) {
        if yes {
            self.did.insert(what);
        }
    }

    fn check(&self, all: &[&str]) {
        for what in all {
            assert!(self.did.contains(what), "never {what}: {:?}", self.did);
        }
        assert!(self.stats.confirmed > self.warm.confirmed + 500, "{:?}", self.stats);
        assert_eq!(self.stats.corrections, self.warm.corrections, "{:?}", self.stats);
    }
}

fn stats(ctx: &mut Ctx) {
    let stats = ctx.net.replication.client_stats();
    let tick = ctx.time.sim_tick();
    let seen = ctx.world.resource_mut::<Seen>();
    seen.stats = stats;
    if tick <= WARM {
        seen.warm = stats;
    }
}

// The 2D level: 16 pixel tiles, `#` solid, `=` planks to jump through.
const MAP: [&str; 11] = [
    "#..............................#",
    "#..............................#",
    "#..............................#",
    "#..............................#",
    "#..............................#",
    "#...........#..................#",
    "#...=====..###.............#...#",
    "#.........#####...........##...#",
    "################........########",
    "################........########",
    "################################",
];
const TILE: f32 = 16.0;

#[derive(Replicate, Clone, Copy, Default, PartialEq)]
struct Pad {
    #[replicate(bits = 2)]
    run: i8,
    #[replicate(bits = 2)]
    side: i8,
    jump: bool,
    down: bool,
}

fn hero_shape() -> d2::Collider {
    d2::Collider::rect(vec2(10.0, 14.0))
}

fn run_2d(hero: &mut Mover2D, pad: &Pad, level: &LevelView<'_>) {
    hero.velocity.x = f32::from(pad.run) * 110.0;
    if pad.down {
        hero.drop_through();
    }
    if pad.jump {
        hero.jump(260.0);
    }
    level.move_2d(hero, &hero_shape(), &d2::Character::default());
}

fn platformer() -> Game {
    Game::new("walk", 1, 1)
        .physics(vec2(0.0, 900.0))
        .replication(Replication::new().predicted_in_level::<Mover2D, Pad>(run_2d))
        .setup(|ctx: &mut Ctx| {
            for (y, row) in MAP.iter().enumerate() {
                for (x, tile) in row.bytes().enumerate() {
                    let at = d2::Transform::at((vec2(x as f32, y as f32) + 0.5) * TILE);
                    let block = d2::Collider::rect(Vec2::splat(TILE));
                    let fixed = d2::RigidBody::fixed();
                    match tile {
                        b'#' => ctx.world.spawn((at, fixed, block)),
                        b'=' => ctx.world.spawn((at, fixed, block.one_way(Vec2::NEG_Y))),
                        _ => continue,
                    };
                }
            }
            // Over the gap in the floor, to jump through from below.
            let way = MovingPlatform::new([vec3(290.0, 136.0, 0.0), vec3(350.0, 128.0, 0.0)], 30.0);
            let shape = d2::Collider::rect(vec2(48.0, 8.0)).one_way(Vec2::NEG_Y);
            let body = d2::RigidBody::kinematic();
            ctx.world
                .spawn((way, d2::Transform::default(), body, d2::Velocity::default(), shape));
        })
        .sim_system(|ctx: &mut Ctx| {
            for new in ctx.events.read::<SpawnPlayer>() {
                ctx.commands
                    .spawn((Mover2D::at(vec2(40.0, 120.0)), Replicated::owned_by(new.player)));
            }
        })
}

fn my_2d(ctx: &mut Ctx) -> Option<Mover2D> {
    let mut mine = None;
    ctx.world
        .query::<(&Mover2D, &Replica)>()
        .for_each(|(m, r)| mine = r.is_mine().then_some(*m).or(mine));
    mine
}

#[test]
fn a_platformer_with_100_ms_of_delay_has_no_corrections() {
    let world = play(platformer, |game| {
        game.setup(|ctx: &mut Ctx| ctx.world.insert_resource(Seen::default()))
            .sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                // To the right and back, with jumps, and down the planks.
                let mut pad = Pad {
                    run: if (tick / 400).is_multiple_of(2) { 1 } else { -1 },
                    side: 0,
                    jump: tick % 47 < 2 && tick % 400 > 60,
                    down: tick % 90 < 3,
                };
                if tick % 400 > 370 {
                    pad.run = 0;
                }
                ctx.net.replication.set_input(pad);
            })
            .system(move |ctx: &mut Ctx| {
                let Some(hero) = my_2d(ctx) else { return };
                let seen = ctx.world.resource_mut::<Seen>();
                seen.note("walks", hero.grounded && hero.velocity.x != 0.0);
                seen.note("jumps", hero.jumped);
                seen.note("lands", hero.landed);
                seen.note("pushes a wall", hero.wall != 0);
                seen.note("rides", hero.grounded && hero.ground_velocity.x != 0.0);
                seen.note(
                    "stands on a plank",
                    hero.grounded && (85.0..93.0).contains(&hero.position.y) && hero.position.x < 150.0,
                );
                stats(ctx);
            })
    });
    world
        .resource::<Seen>()
        .check(&["walks", "jumps", "lands", "pushes a wall", "rides", "stands on a plank"]);
}

/// The first tick a direction is pressed is the first tick it moves there.
#[test]
fn it_answers_in_the_same_tick() {
    let world = play(platformer, |game| {
        let pressed = Arc::new(Mutex::new((0i8, Vec2::ZERO)));
        let shown = pressed.clone();
        game.setup(|ctx: &mut Ctx| ctx.world.insert_resource((0u32, 0u32)))
            .sim_system(move |ctx: &mut Ctx| {
                let Some(hero) = my_2d(ctx) else { return };
                let run = [0, 1, 0, -1][(ctx.time.sim_tick() / 30 % 4) as usize];
                ctx.net.replication.set_input(Pad { run, ..Pad::default() });
                *pressed.lock().unwrap() = (run, hero.position);
            })
            .system(move |ctx: &mut Ctx| {
                let Some(hero) = my_2d(ctx) else { return };
                let (run, from) = *shown.lock().unwrap();
                let moved = hero.position.x - from.x;
                let (asked, answered) = ctx.world.resource_mut::<(u32, u32)>();
                *asked += u32::from(run != 0);
                *answered += u32::from(run != 0 && moved * f32::from(run) > 1.0);
            })
    });
    let (asked, answered) = *world.resource::<(u32, u32)>();
    // The tick it appears in has no input yet.
    assert!(asked > 700 && asked - answered <= 1, "{answered} of {asked}");
}

fn run_3d(hero: &mut Mover3D, pad: &Pad, level: &LevelView<'_>) {
    hero.velocity.x = f32::from(pad.run) * 4.0;
    hero.velocity.z = f32::from(pad.side) * 4.0;
    if pad.jump && hero.grounded {
        hero.velocity.y = 5.0;
    }
    level.move_3d(hero, &d3::Character::new(1.8, 0.3));
}

fn rooms() -> Game {
    Game::new("rooms", 1, 1)
        .physics3d(vec3(0.0, -9.81, 0.0))
        .replication(Replication::new().predicted_in_level::<Mover3D, Pad>(run_3d))
        .setup(|ctx: &mut Ctx| {
            let mut block = |at: Vec3, size: Vec3, turn: Quat| {
                let mut place = d3::Transform::at(at);
                place.rotation = turn;
                ctx.world
                    .spawn((place, d3::RigidBody::fixed(), d3::Collider::cuboid(size)));
            };
            let straight = Quat::IDENTITY;
            block(vec3(0.0, -0.5, 0.0), vec3(20.0, 1.0, 20.0), straight);
            for (x, z, wide, deep) in [
                (-8.0, 0.0, 1.0, 17.0),
                (8.0, 0.0, 1.0, 17.0),
                (0.0, -8.0, 17.0, 1.0),
                (0.0, 8.0, 17.0, 1.0),
            ] {
                block(vec3(x, 1.5, z), vec3(wide, 3.0, deep), straight);
            }
            block(vec3(3.0, 0.4, 0.0), vec3(4.0, 0.3, 3.0), Quat::from_rotation_z(0.35));
            for step in 0..4 {
                let high = 0.25 * (step + 1) as f32;
                block(
                    vec3(-3.0 - 0.6 * step as f32, high * 0.5, 0.0),
                    vec3(0.6, high, 3.0),
                    straight,
                );
            }
            // A turned wall, to slide along.
            block(vec3(0.0, 1.5, 5.0), vec3(5.0, 3.0, 0.4), Quat::from_rotation_y(0.6));
            let way = MovingPlatform::new([vec3(0.0, 0.1, -4.0), vec3(0.0, 0.1, -2.0), vec3(1.5, 0.6, -2.0)], 1.0);
            ctx.world.spawn((
                way,
                d3::Transform::default(),
                d3::RigidBody::kinematic(),
                d3::Velocity::default(),
                d3::Collider::cuboid(vec3(4.0, 0.2, 4.0)),
            ));
        })
        .sim_system(|ctx: &mut Ctx| {
            for new in ctx.events.read::<SpawnPlayer>() {
                ctx.commands
                    .spawn((Mover3D::at(vec3(0.0, 0.1, 1.5)), Replicated::owned_by(new.player)));
            }
        })
}

#[test]
fn a_3d_level_with_100_ms_of_delay_has_no_corrections() {
    let world = play(rooms, |game| {
        let mut before = Vec3::ZERO;
        game.setup(|ctx: &mut Ctx| ctx.world.insert_resource(Seen::default()))
            .sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                // Into every corner, with a rest now and then.
                let part = tick / 75;
                let mut pad = Pad::default();
                pad.run = [1, 1, 0, -1, -1, -1, 0, 1, 0, 0, 0][(part % 11) as usize];
                pad.side = [0, 1, 1, 1, 0, -1, -1, -1, -1, 0, 0][(part % 11) as usize];
                if part % 11 == 9 && tick % 75 < 33 {
                    // Onto the platform, to ride it.
                    (pad.run, pad.side) = (i8::from(tick % 75 < 15), 1);
                }
                pad.jump = tick.is_multiple_of(61);
                ctx.net.replication.set_input(pad);
            })
            .system(move |ctx: &mut Ctx| {
                let mut mine = None;
                ctx.world
                    .query::<(&Mover3D, &Replica)>()
                    .for_each(|(m, r)| mine = r.is_mine().then_some(*m).or(mine));
                let Some(hero) = mine else { return };
                let moved = hero.position - before;
                before = hero.position;
                let seen = ctx.world.resource_mut::<Seen>();
                let still = hero.velocity.x == 0.0 && hero.velocity.z == 0.0;
                seen.note("walks", hero.grounded && !still);
                seen.note("jumps", hero.velocity.y > 1.0);
                seen.note("climbs", hero.grounded && hero.position.y > 0.4);
                seen.note(
                    "meets a wall",
                    hero.position.x.abs() > 7.1 || hero.position.z.abs() > 7.1,
                );
                seen.note(
                    "rides",
                    hero.grounded && still && moved.length() > 0.01 && moved.length() < 0.03,
                );
                stats(ctx);
            })
    });
    world
        .resource::<Seen>()
        .check(&["walks", "jumps", "climbs", "meets a wall", "rides"]);
}

/// Prints what predicted steps cost in both levels: a client replays about
/// ten at a correction, a server runs one a tick for each player.
#[test]
#[ignore = "a measurement; run it with --ignored --nocapture"]
fn what_a_step_costs() {
    fn time<S: Copy>(what: &str, start: S, mut step: impl FnMut(&mut S, i8)) {
        const TIMES: u32 = 2_000;
        for (players, steps) in [(1, 10), (16, 1), (16, 10)] {
            // Each walks to and fro, turning at another moment.
            let mut walkers = vec![(start, 0); players];
            for (n, walker) in walkers.iter_mut().enumerate() {
                walker.1 = 11 * n;
            }
            let begun = Instant::now();
            for _ in 0..TIMES {
                for (walker, n) in &mut walkers {
                    for _ in 0..steps {
                        *n += 1;
                        step(walker, if *n % 200 < 100 { 1 } else { -1 });
                    }
                }
            }
            let took = begun.elapsed().as_secs_f64() * 1e6 / f64::from(TIMES);
            println!("{what}: {players} players, {steps} steps each: {took:.1} µs");
        }
    }
    // Once, a second in: the character stands.
    let now = |level: &LevelView<'_>| (0.99..1.01).contains(&level.time);
    let flat = move |hero: &mut Mover2D, _: &Pad, level: &LevelView<'_>| {
        run_2d(hero, &Pad::default(), level);
        if now(level) {
            let tiles = MAP.concat().bytes().filter(|t| *t != b'.').count();
            time(&format!("2D, {tiles} tiles"), *hero, |walker, run| {
                run_2d(walker, &Pad { run, ..Pad::default() }, level);
            });
        }
    };
    platformer()
        .replication(Replication::new().predicted_in_level::<Mover2D, Pad>(flat))
        .run_headless(90);
    let solid = move |hero: &mut Mover3D, _: &Pad, level: &LevelView<'_>| {
        run_3d(hero, &Pad::default(), level);
        if now(level) {
            time("3D, 12 boxes", *hero, |walker, run| {
                run_3d(walker, &Pad { run, ..Pad::default() }, level);
            });
        }
    };
    rooms()
        .replication(Replication::new().predicted_in_level::<Mover3D, Pad>(solid))
        .run_headless(90);
}
