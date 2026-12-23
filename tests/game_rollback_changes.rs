//! Change detection in a `GameRollback`: a tick run again shows `Changed`
//! filters and `removed` exactly what they showed the first time, because a
//! restore keeps every change stamp and removal as old as it was at the
//! save, and so does what each simulation system has seen. A system that
//! counts what changed writes the counts into the world, so the world after
//! many rollbacks only matches an offline run if every re-simulated tick
//! saw the same changes.
//!
//! The same for what the engine keeps from one tick to the next: the
//! hierarchy's notes of links that went, and the game's state machines.

use std::sync::{Arc, Mutex};

use ponko::attach::Attached;
use ponko::d2::Transform;
use ponko::hierarchy::Children;
use ponko::net::{GameRollback, Rollback, RollbackGame};
use ponko::prelude::*;
use ponko::state::State;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Pad(i8);

#[derive(Component, Clone, Copy, PartialEq, Debug)]
struct Hp(i32);

/// What `watch` saw, tick by tick, folded into one number.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
struct Seen {
    changed: u64,
    removed: u64,
}

const DELAY: u32 = 2;
const ACTIVE: u64 = 90;
const TICKS: u64 = 160;
const CROWD: usize = 40;

/// Changes every 3 ticks, so the late remote input is often mispredicted;
/// nothing from `ACTIVE` on.
fn pad(p: usize, t: u64) -> Pad {
    if t >= ACTIVE {
        return Pad::default();
    }
    Pad(((t / 3 * 7 + p as u64 * 3) % 5) as i8)
}

fn inputs(ctx: &Ctx) -> [Pad; 2] {
    if let Some(i) = ctx.net.rollback_inputs::<Pad>() {
        return [i[0], i[1]];
    }
    let t = ctx.time.sim_tick();
    let at = |p| {
        t.checked_sub(u64::from(DELAY))
            .map_or(Pad::default(), |from| pad(p, from))
    };
    [at(0), at(1)]
}

/// Each player hurts the members of the crowd its input picks; player 1
/// sometimes removes one and a new one comes.
fn push(ctx: &mut Ctx) {
    let pads = inputs(ctx);
    let tick = ctx.time.sim_tick();
    let crowd: Vec<Entity> = ctx.world.query::<Entity>().filter::<With<Hp>>().iter().collect();
    for (p, pad) in pads.iter().enumerate() {
        if pad.0 == 0 {
            continue;
        }
        let target = crowd[(pad.0 as usize * 5 + p + tick as usize) % crowd.len()];
        ctx.world.get_mut::<Hp>(target).unwrap().0 -= i32::from(pad.0);
        if p == 1 && pad.0 == 4 {
            ctx.commands.despawn(target);
            ctx.commands.spawn((Hp(10),));
        }
    }
}

/// Counts the values changed and removed since it last ran.
fn watch(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick() + 1;
    let changed = ctx.world.query::<&Hp>().filter::<Changed<Hp>>().count() as u64;
    let removed = ctx.world.removed::<Hp>().len() as u64;
    ctx.world.query::<&mut Seen>().for_each(|s| {
        s.changed = s.changed.wrapping_mul(31).wrapping_add(changed * tick);
        s.removed = s.removed.wrapping_mul(31).wrapping_add(removed * tick);
    });
}

fn game() -> Game {
    Game::new("changes", 1, 1)
        .headless_frames(true)
        .sim_system(push)
        .sim_system(watch)
}

fn setup(ctx: &mut Ctx) {
    ctx.world.track_changes::<Hp>();
    ctx.world.spawn((Seen { changed: 0, removed: 0 },));
    for _ in 0..CROWD {
        ctx.world.spawn((Hp(10),));
    }
}

fn result(world: &mut World) -> (Seen, Vec<i32>) {
    let seen = *world.query::<&Seen>().iter().next().unwrap();
    let mut hp: Vec<i32> = world.query::<&Hp>().iter().map(|h| h.0).collect();
    hp.sort_unstable();
    (seen, hp)
}

/// The remote player: a bare session whose game does nothing.
struct Remote;

impl RollbackGame<Pad> for Remote {
    type State = ();
    fn save(&mut self, (): &mut ()) {}
    fn load(&mut self, (): &()) {}
    fn advance(&mut self, _: &[Pad]) {}
}

/// Plays `game` as player 0 of 2; player 1's inputs arrive 4 frames late,
/// so that many ticks run again. `check` runs last in every frame.
fn rolled_back(game: Game, setup: impl FnOnce(&mut Ctx) + 'static, mut check: impl FnMut(&mut Ctx) + 'static) -> World {
    let mut remote: Rollback<Pad, ()> = Rollback::new(2, 1).input_delay(DELAY).checksum_every(0);
    let mut in_flight: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut frame = 0u64;
    let rollbacks = Arc::new(Mutex::new(0));
    let out = Arc::clone(&rollbacks);
    let world = game
        .system(move |ctx: &mut Ctx| {
            let t = ctx.time.sim_tick();
            let local = ctx.net.rollback::<Pad>().expect("the session runs");
            local.set_input(pad(0, t));
            remote.receive(local.packet());
            while remote.frame() <= t && remote.advance(&mut Remote, pad(1, remote.frame())).ran() {}
            in_flight.push((frame + 4, remote.packet().to_vec()));
            in_flight.retain(|(due, bytes)| {
                if *due <= frame {
                    local.receive(bytes);
                }
                *due > frame
            });
            *out.lock().unwrap() = local.stats().rollbacks;
            frame += 1;
            check(ctx);
        })
        .run_headless_with(TICKS, |ctx| {
            setup(ctx);
            let mut session = GameRollback::<Pad>::new(2, 0).input_delay(DELAY).checksum_every(0);
            session.set_input(pad(0, 0));
            ctx.net.start_rollback(session);
        });
    assert!(*rollbacks.lock().unwrap() > 10, "the late input rolls back often");
    world
}

#[test]
fn ticks_run_again_see_the_changes_they_saw_the_first_time() {
    let mut offline = game().run_headless_with(TICKS, setup);
    let mut online = rolled_back(game(), setup, |_| {});
    let (offline, online) = (result(&mut offline), result(&mut online));
    assert!(offline.0.changed != 0 && offline.0.removed != 0, "values change and go");
    assert_eq!(
        online, offline,
        "every tick run again counted the changes and removals the offline run counted"
    );
}

/// A boss, by its number.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
struct Boss(usize);

/// Three parts that hang off a boss that never moves.
fn spawn_boss(ctx: &mut Ctx, number: usize) {
    let boss = ctx.world.spawn((Boss(number), Transform::default()));
    for part in 0..3 {
        let at = Attached::to(boss).offset(vec2(part as f32, 1.0));
        ctx.world.spawn((Transform::default(), at));
    }
}

/// After the parts followed their boss: a boss dies and another comes, or
/// a part breaks off, is dropped, or is taken off and put back on.
fn fight(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick() as usize;
    for (p, pad) in inputs(ctx).into_iter().enumerate() {
        let number = (tick / 3 + p * 2) % 4;
        let found = ctx
            .world
            .query::<(Entity, &Boss)>()
            .iter()
            .find(|(_, b)| b.0 == number)
            .map(|(e, _)| e);
        let Some(boss) = found else { continue };
        let Some(part) = ctx.world.children(boss).next() else {
            ctx.world.despawn(boss);
            spawn_boss(ctx, number);
            continue;
        };
        match pad.0 {
            1 => {
                ctx.world.despawn(boss);
                spawn_boss(ctx, number);
            }
            2 => {
                ctx.world.despawn(part);
            }
            3 => {
                ctx.world.remove::<Attached>(part);
            }
            4 => {
                let at = ctx.world.remove::<Attached>(part).unwrap();
                ctx.world.insert(part, at);
            }
            _ => {}
        }
    }
}

/// Every entity with a transform, and the parts each boss lists.
fn family(world: &mut World) -> (Vec<Entity>, Vec<(usize, Vec<Entity>, usize)>) {
    let mut all: Vec<Entity> = world.query::<Entity>().filter::<With<Transform>>().iter().collect();
    all.sort_unstable();
    let found: Vec<(Entity, Boss)> = world.query::<(Entity, &Boss)>().iter().map(|(e, b)| (e, *b)).collect();
    let mut bosses: Vec<_> = found
        .into_iter()
        .map(|(e, b)| {
            let listed = world.get::<Children>(e).map_or(0, Children::len);
            (b.0, world.children(e).collect(), listed)
        })
        .collect();
    bosses.sort_unstable();
    (all, bosses)
}

#[test]
fn what_hangs_off_something_goes_and_stays_as_without_a_rollback() {
    let game = || {
        Game::new("bosses", 1, 1)
            .headless_frames(true)
            .sim_system(ponko::systems::follow_attachments)
            .sim_system(fight)
    };
    let setup = |ctx: &mut Ctx| (0..4).for_each(|number| spawn_boss(ctx, number));
    // The hash of the world at the start of ticks no late input changes.
    let hashes = || Arc::new(Mutex::new(std::collections::BTreeMap::new()));
    let (expected, got) = (hashes(), hashes());
    let out = Arc::clone(&expected);
    let mut offline = game()
        .system(move |ctx: &mut Ctx| {
            let hash = ponko::reflect::world_hash(&ctx.world);
            out.lock().unwrap().insert(ctx.time.sim_tick(), hash);
        })
        .run_headless_with(TICKS, setup);
    let out = Arc::clone(&got);
    let mut online = rolled_back(game(), setup, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick > ACTIVE + 10 {
            out.lock().unwrap().insert(tick, ponko::reflect::world_hash(&ctx.world));
        }
    });
    assert_eq!(family(&mut online), family(&mut offline));
    let (expected, got) = (expected.lock().unwrap(), got.lock().unwrap());
    assert!(got.len() > 20, "{}", got.len());
    for (tick, hash) in got.iter() {
        assert_eq!(expected.get(tick), Some(hash), "tick {tick}");
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
enum Round {
    Ready,
    Fight,
    Over,
}

/// What on-enter work spawned, and in which tick.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
struct Banner(u64);

/// "Ready ... Fight!" and back by the clock of the state; a hit of player 1
/// ends the round.
fn referee(ctx: &mut Ctx) {
    let ticks = ctx.world.resource::<State<Round>>().ticks();
    let next = match ctx.state::<Round>() {
        Round::Ready if ticks >= 5 => Round::Fight,
        Round::Fight if inputs(ctx)[1].0 == 4 => Round::Over,
        Round::Over if ticks >= 7 => Round::Ready,
        _ => return,
    };
    ctx.set_state(next);
}

#[test]
fn a_rollback_brings_back_the_state_of_the_game() {
    let game = || {
        Game::new("rounds", 1, 1)
            .headless_frames(true)
            .state(Round::Ready)
            .on_enter(Round::Over, |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                ctx.commands.spawn((Banner(tick),));
            })
            .state_screen(Round::Over, ponko::ui::ScreenMode::Modal, |ctx| {
                ctx.ui.root().name("over").id()
            })
            .sim_system(referee)
    };
    let result = |world: &mut World| {
        let machine = world.resource::<State<Round>>();
        let (state, ticks) = (*machine.get(), machine.ticks());
        let mut banners: Vec<u64> = world.query::<&Banner>().iter().map(|b| b.0).collect();
        banners.sort_unstable();
        (state, ticks, banners, ponko::reflect::world_hash(world))
    };
    let mut offline = game().run_headless_with(TICKS, |_| {});
    let shown = Arc::new(Mutex::new((0, 0)));
    let out = Arc::clone(&shown);
    let mut online = rolled_back(
        game(),
        |_| {},
        move |ctx| {
            let over = *ctx.state::<Round>() == Round::Over;
            assert_eq!(
                ctx.ui.top_screen().is_some(),
                over,
                "tick {}: the screen is up in its state",
                ctx.time.sim_tick()
            );
            let mut shown = out.lock().unwrap();
            *(if over { &mut shown.0 } else { &mut shown.1 }) += 1;
        },
    );
    let (offline, online) = (result(&mut offline), result(&mut online));
    assert!(offline.2.len() > 1, "rounds end: {offline:?}");
    assert_eq!(online, offline);
    let shown = shown.lock().unwrap();
    assert!(shown.0 > 0 && shown.1 > 0, "{shown:?}");
}
