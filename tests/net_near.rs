//! What a player pushes and throws ([`Replication::predicted_near`]): it moves
//! at once on their screen, and ends where the server has it. One server and
//! two players, on a line of 0, 100 and 250 ms there and back that loses 2%.
#![cfg(feature = "physics3d")]

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ponko::d3::{self, Collider, RigidBody, Transform, Velocity};
use ponko::net::{
    Fields, LevelView, LinkQuality, Mover3D, NetId, NetMessages, Quantize, Replicate, Replicated, Replication,
    SpawnPlayer, on_server,
};
use ponko::prelude::*;

/// The barrel lies 2 m from the first cook, who starts at 0.
const BARREL: Vec3 = Vec3::new(2.0, 0.5, 0.0);
const START: u64 = 150;
const TICKS: usize = 560;

#[derive(Replicate, Clone, Copy, Default)]
struct Pad {
    #[replicate(bits = 2)]
    run: i8,
    throw: bool,
}

#[derive(Component, Clone, Copy, Default, PartialEq)]
struct Cook {
    mover: Mover3D,
    throws: u8,
    pressed: bool,
}
impl Replicate for Cook {
    fn fields(&mut self, f: &mut Fields<'_>) {
        self.mover.fields(f);
        f.u8("throws", &mut self.throws, Quantize::Exact);
        f.bool("pressed", &mut self.pressed);
    }
}
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
struct Loot;
#[derive(Component, Replicate, Clone, Copy, Default, PartialEq)]
struct Held {
    by: NetId,
}
/// How many throws were done.
#[derive(Component, Clone, Copy, Default)]
struct Thrown(u8);

fn walk(cook: &mut Cook, pad: &Pad, level: &LevelView<'_>) {
    cook.mover.velocity.x = f32::from(pad.run) * 4.4;
    cook.throws = cook.throws.wrapping_add(u8::from(pad.throw && !cook.pressed));
    cook.pressed = pad.throw;
    level.move_3d(&mut cook.mover, &d3::Character::new(1.3, 0.32));
}

/// On every machine: a cook is solid, so what they walk into gets out of the
/// way.
fn bodies(ctx: &mut Ctx) {
    let dt = ctx.time.fixed_dt();
    ctx.world
        .query::<(&Cook, &mut Transform, &mut Velocity)>()
        .for_each(|(cook, at, velocity)| {
            let to = cook.mover.position + Vec3::Y * 0.65;
            if at.position.distance(to) > 1.0 {
                at.position = to;
            }
            velocity.linear = (to - at.position) / dt;
        });
}

/// On the server for everybody, and on each machine for its own cook.
fn throw(ctx: &mut Ctx) {
    let cooks: Vec<(Entity, Cook, Thrown)> = (ctx.world.query::<(Entity, &Cook, &Thrown)>().iter())
        .map(|(e, cook, thrown)| (e, *cook, *thrown))
        .collect();
    for (e, cook, thrown) in cooks {
        if cook.throws == thrown.0 || !(ctx.net.is_server() || ctx.net.is_mine(e)) {
            continue;
        }
        ctx.world.insert(e, Thrown(cook.throws));
        let mine = |h: &Held| ctx.net.replication.entity(h.by) == Some(e);
        let held = ctx
            .world
            .query::<(Entity, &Held)>()
            .iter()
            .find(|(_, h)| mine(h))
            .map(|h| h.0);
        if let Some(loot) = held {
            ctx.world.remove::<Held>(loot);
            let from = cook.mover.position + vec3(0.6, 1.2, 0.0);
            ctx.world.insert(loot, Transform::at(from));
            let linear = vec3(5.0, 3.0, 0.0);
            ctx.world.insert(
                loot,
                Velocity {
                    linear,
                    ..Velocity::default()
                },
            );
        }
    }
}

/// On every machine: what nobody holds has a body.
fn solid(ctx: &mut Ctx) {
    let all: Vec<Entity> = ctx.world.query::<(Entity, &Loot)>().iter().map(|(e, _)| e).collect();
    for e in all {
        let held = ctx.world.has::<Held>(e);
        if held && ctx.world.has::<RigidBody>(e) {
            ctx.world.remove::<RigidBody>(e);
        } else if !held && !ctx.world.has::<RigidBody>(e) {
            ctx.world.insert(e, RigidBody::dynamic());
            ctx.world
                .insert(e, Collider::cuboid(Vec3::splat(0.8)).density(60.0).friction(0.4));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scene {
    Push,
    Throw,
    Both,
}

fn game(near: bool, scene: Scene) -> Game {
    let mut replication = Replication::new()
        .input::<Pad>()
        .interpolated::<Cook>()
        .predicted_in_level::<Cook, Pad>(walk)
        .component::<Loot>()
        .component::<Held>()
        .interpolated::<Transform>()
        .on_spawn::<Cook>(|ctx, e| {
            ctx.world.insert(e, Transform::default());
            ctx.world.insert(e, Velocity::default());
            ctx.world.insert(e, RigidBody::kinematic());
            ctx.world.insert(e, Collider::capsule(1.3, 0.32));
            ctx.world.insert(e, Thrown::default());
        });
    if near {
        replication = replication.predicted_near::<Loot>(1.5);
    }
    let mut cooks = 0;
    let second = if scene == Scene::Both { 4.0 } else { 9.0 };
    Game::new("push and throw", 1, 1)
        .physics3d(Vec3::Y * -9.81)
        .replication(replication)
        .setup(|ctx: &mut Ctx| {
            ctx.world.spawn((
                Transform::at(vec3(0.0, -0.5, 0.0)),
                RigidBody::fixed(),
                Collider::cuboid(vec3(60.0, 1.0, 20.0)),
            ));
        })
        .add(Phase::BeforePhysics, bodies)
        .add(Phase::AfterPhysics, throw)
        .add(Phase::AfterPhysics, solid)
        .add(
            Phase::AfterPhysics,
            (move |ctx: &mut Ctx| {
                for new in ctx.events.read::<SpawnPlayer>().to_vec() {
                    let at = Vec3::X * [0.0, second][cooks % 2];
                    let mover = Mover3D::at(at);
                    let cook = Cook {
                        mover,
                        ..Cook::default()
                    };
                    let cook = ctx.world.spawn((cook, Replicated::owned_by(new.player)));
                    if cooks == 0 {
                        let loot = ctx.world.spawn((Loot, Transform::at(BARREL), Replicated::new()));
                        if scene == Scene::Throw {
                            ctx.world.insert(
                                loot,
                                Held {
                                    by: NetId::from_index(0),
                                },
                            );
                        }
                        ctx.world.insert_resource((cook, loot));
                    }
                    cooks += 1;
                }
                // The first cook has an id by now.
                if let Some(&(cook, loot)) = ctx.world.get_resource::<(Entity, Entity)>()
                    && ctx.world.has::<Held>(loot)
                    && let Some(by) = ctx.world.get::<Replicated>(cook).and_then(Replicated::net_id)
                    && ctx.world.get::<Held>(loot) != Some(&Held { by })
                {
                    ctx.world.insert(loot, Held { by });
                }
            })
            .run_if(on_server),
        )
}

/// What one machine showed in a tick: the loot, whether it is held, and its
/// player's own cook.
#[derive(Clone, Copy, Default, Debug)]
struct Shown {
    loot: Vec3,
    held: bool,
    me: f32,
}

/// Each side plays a whole frame, in turn, so a run is the same every time.
struct Turns(Mutex<usize>, Condvar, usize);
impl Turns {
    fn wait(&self, me: usize) {
        let turn = self.0.lock().unwrap();
        let (turn, waited) = self
            .1
            .wait_timeout_while(turn, Duration::from_secs(60), |t| *t != me)
            .unwrap();
        assert!(!waited.timed_out(), "side {me} waited for side {}", *turn);
    }
    fn pass(&self) {
        let mut turn = self.0.lock().unwrap();
        *turn = (*turn + 1) % self.2;
        self.1.notify_all();
    }
}

fn play(ping: f32, near: bool, scene: Scene) -> Vec<Vec<Shown>> {
    let line = LinkQuality::new()
        .delay_ms(ping / 2.0)
        .jitter_ms(ping * 0.05)
        .loss(if ping > 0.0 { 0.02 } else { 0.0 });
    let turns = Arc::new(Turns(Mutex::new(0), Condvar::new(), 3));
    let sides: Vec<_> = NetMessages::loopback_link(3, line)
        .into_iter()
        .map(NetMessages::game_clock)
        .enumerate()
        .map(|(me, net)| {
            let turns = turns.clone();
            std::thread::spawn(move || {
                let seen = Arc::new(Mutex::new(Vec::new()));
                let (out, after) = (seen.clone(), turns.clone());
                let mut ran = 0;
                let mut first = None;
                game(near, scene)
                    .messages(net)
                    .headless_frames(true)
                    .setup(move |ctx: &mut Ctx| ctx.net.set_dedicated(me == 0))
                    .sim_system(move |ctx: &mut Ctx| {
                        let t = ctx.time.sim_tick();
                        let on = |from: u64, to: u64| t >= START + from && t < START + to;
                        let mine = ctx.net.my_player().and_then(|e| ctx.world.get::<Cook>(e));
                        first = first.or(mine.map(|c| c.mover.position.x < 1.0));
                        let first = first == Some(true);
                        let run = match scene {
                            Scene::Push if first => i8::from(on(0, 60)),
                            Scene::Both if first => i8::from(on(0, 30)),
                            Scene::Both => -i8::from(on(0, 30)),
                            _ => 0,
                        };
                        let throw = scene == Scene::Throw && first && on(0, 5);
                        ctx.net.replication.set_input(Pad { run, throw });
                    })
                    .system(move |ctx: &mut Ctx| {
                        let loot = ctx
                            .world
                            .query::<(Entity, &Loot, &Transform)>()
                            .iter()
                            .next()
                            .map(|(e, _, t)| (e, t.position));
                        let mine = ctx.net.my_player().and_then(|e| ctx.world.get::<Cook>(e));
                        let x = mine.map_or(0.0, |c| c.mover.position.x);
                        let held = loot.is_some_and(|(e, _)| ctx.world.has::<Held>(e));
                        out.lock().unwrap().push(Shown {
                            loot: loot.map_or(Vec3::ZERO, |l| l.1),
                            held,
                            me: x,
                        });
                        ran += 1;
                        after.pass();
                        if ran < TICKS {
                            after.wait(me);
                        }
                    })
                    .run_headless_with(TICKS as u64, move |_| turns.wait(me));
                Arc::try_unwrap(seen).map_or_else(|s| s.lock().unwrap().clone(), |s| s.into_inner().unwrap())
            })
        })
        .collect();
    let mut shown: Vec<Vec<Shown>> = sides.into_iter().map(|s| s.join().expect("a side panicked")).collect();
    if shown[1][START as usize].me > 1.0 {
        shown.swap(1, 2); // the one who came first is the first cook
    }
    shown
}

fn far(a: Shown, b: Shown) -> f32 {
    a.loot.distance(b.loot)
}

/// Ticks from when `player` does something until the loot moves for them.
fn answers_after(shown: &[Shown], begins: usize) -> usize {
    let still = shown[begins].loot;
    let moved = |s: &Shown| s.loot.distance(still) > 0.01;
    shown[begins..].iter().position(moved).unwrap_or(usize::MAX)
}

/// How much farther something went in one tick than in the tick before, at
/// most.
fn jump_of(shown: &[Shown], at: impl Fn(&Shown) -> Vec3) -> f32 {
    let went: Vec<f32> = shown.windows(2).map(|w| at(&w[0]).distance(at(&w[1]))).collect();
    went.windows(2).map(|w| w[1] - w[0]).fold(0.0, f32::max)
}
fn jump(shown: &[Shown]) -> f32 {
    jump_of(shown, |s| s.loot)
}

struct Pushed {
    /// How far the cook was in the barrel at most.
    inside: f32,
    late: usize,
    jump: f32,
    /// The same on the server, whose cook catches up after a lost packet and
    /// kicks the barrel, and of the player's own cook.
    kick: f32,
    own: f32,
    end: f32,
    way: f32,
    /// What both sides showed around the jump.
    around: String,
}

fn push(ping: f32, near: bool) -> Pushed {
    let sides = play(ping, near, Scene::Push);
    let player = &sides[1];
    let begins = START as usize;
    // A cook of 0.32 touches a barrel of 0.4 at 0.72.
    let gap = |s: &Shown| 0.72 - (s.loot.x - s.me);
    let touch = (begins..TICKS)
        .find(|&t| gap(&player[t]) >= 0.0)
        .expect("it was reached");
    let last = TICKS - 20;
    let went = |s: &[Shown], t: usize| s[t].loot.distance(s[t - 1].loot);
    let more = |t: usize| went(player, t) - went(player, t - 1);
    let at = (touch + 4..last).max_by(|&a, &b| more(a).total_cmp(&more(b))).unwrap();
    let line = |t: usize| {
        let (p, s) = (&player[t], &sides[0][t]);
        let (here, there) = (went(player, t), went(&sides[0], t));
        format!(
            "  {:>3}: cook {:.3}, barrel {:.3} {:.3} (+{here:.3}); on the server {:.3} (+{there:.3})\n",
            t as i64 - touch as i64,
            p.me,
            p.loot.x,
            p.loot.y,
            s.loot.x,
        )
    };
    let around = (at - 14..at + 4).map(line).collect();
    let kicked = begins + answers_after(&sides[0], begins) + 2;
    Pushed {
        kick: jump(&sides[0][kicked..last]),
        own: jump_of(&player[touch + 2..last], |s| Vec3::X * s.me),
        inside: player[touch..last].iter().map(gap).fold(0.0, f32::max),
        late: answers_after(player, touch - 1),
        jump: jump(&player[touch + 2..last]),
        end: far(sides[0][last], player[last]),
        around,
        way: player[last].loot.x - BARREL.x,
    }
}

#[test]
fn a_barrel_a_player_walks_into_moves_at_once_and_ends_where_the_server_has_it() {
    let mut bad = Vec::new();
    for ping in [0.0, 100.0, 250.0] {
        let [then, now] = [false, true].map(|near| push(ping, near));
        for (what, p) in [("without", &then), ("near", &now)] {
            println!(
                "push, {ping:>3} ms, {what:>7}: moves after {:>2} ticks, cook inside {:.2} m, jump {:.3} m (server {:.3}, cook {:.3}), went {:.2} m, end {:.4} m",
                p.late, p.inside, p.jump, p.kick, p.own, p.way, p.end
            );
        }
        if now.jump > 0.08 {
            println!("{}", now.around);
        }
        if now.way < 1.0
            || now.late > 3
            || now.inside > 0.15
            || now.end > 0.01
            || now.jump > now.kick.max(now.own).max(0.06) + 0.02
        {
            bad.push(ping);
        }
    }
    assert!(bad.is_empty(), "with a ping of {bad:?} ms");
}

#[test]
fn a_box_a_player_throws_leaves_the_hand_at_once() {
    let mut bad = Vec::new();
    for ping in [0.0, 100.0, 250.0] {
        for near in [false, true] {
            let sides = play(ping, near, Scene::Throw);
            let (begins, last) = (START as usize, TICKS - 20);
            let leaves = sides[1][begins..]
                .iter()
                .position(|s| !s.held && s.loot.y > 0.9)
                .unwrap();
            let end = far(sides[0][last], sides[1][last]);
            let jump = jump(&sides[1][begins + leaves + 1..last]);
            println!(
                "throw, {ping:>3} ms, near {near}: leaves after {leaves} ticks, jump {jump:.3} m, went {:.2} m, end {end:.4} m",
                sides[1][last].loot.x
            );
            if near && (leaves > 3 || end > 0.01 || jump > 0.12) {
                bad.push(ping);
            }
        }
    }
    assert!(bad.is_empty(), "with a ping of {bad:?} ms");
}

#[test]
fn two_players_who_push_one_barrel_see_it_rest_in_the_same_place() {
    let mut bad = Vec::new();
    for ping in [0.0, 100.0, 250.0] {
        let sides = play(ping, true, Scene::Both);
        let last = TICKS - 20;
        let ends = [1, 2].map(|n| far(sides[0][last], sides[n][last]));
        println!(
            "both, {ping:>3} ms: rests at {:.3}, off by {ends:?} m",
            sides[0][last].loot
        );
        if ends.iter().any(|&e| e > 0.01) {
            bad.push(ping);
        }
    }
    assert!(bad.is_empty(), "with a ping of {bad:?} ms");
}
