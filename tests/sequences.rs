//! Sequences: steps in a row and together, by name, held, stopped, skipped.

use ponko::hierarchy::EntityName;
use ponko::prelude::*;

/// What happened, and in which tick.
#[derive(Default)]
struct Log(Vec<(u64, String)>);

fn note(what: &str) -> impl Fn(&mut Ctx) + Send + Sync + 'static {
    let what = what.to_owned();
    move |ctx| {
        let tick = ctx.time.sim_tick();
        ctx.world.resource_mut::<Log>().0.push((tick, what.clone()));
    }
}

/// Writes down the events too.
fn listen(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    let mut heard: Vec<String> = Vec::new();
    heard.extend(
        ctx.events
            .read::<SequenceSignal>()
            .iter()
            .map(|s| format!("signal {}", s.name)),
    );
    heard.extend(
        ctx.events
            .read::<SequenceDone>()
            .iter()
            .map(|d| if d.skipped { "skipped".into() } else { "done".into() }),
    );
    ctx.world
        .resource_mut::<Log>()
        .0
        .extend(heard.into_iter().map(|h| (tick, h)));
}

fn game() -> Game {
    let mut game = Game::new("sequences", 1, 1).setup(|ctx| ctx.world.insert_resource(Log::default()));
    game.add_system(Phase::SimLast, listen);
    game
}

fn words(world: &World) -> Vec<&str> {
    world.resource::<Log>().0.iter().map(|(_, w)| w.as_str()).collect()
}

fn ticks(world: &World) -> Vec<(u64, &str)> {
    world
        .resource::<Log>()
        .0
        .iter()
        .map(|(t, w)| (*t, w.as_str()))
        .collect()
}

#[test]
fn steps_follow_each_other_on_time() {
    let world = game().run_headless_with(200, |ctx| {
        let door = ctx.world.spawn((d2::Transform::default(), EntityName::new("door")));
        let steps = Sequence::new()
            .call(note("start"))
            .wait(0.5)
            .call(note("half a second"))
            .tween("door", Tween::move_by(vec2(0.0, 10.0)).seconds(1.0))
            .call(note("open"))
            // Shorter than a tick, and still a tenth of a second together.
            .repeat(20, |s| s.wait(0.005))
            .call(note("later"));
        ctx.sequences.play("intro", &steps);
        ctx.world.insert_resource(door);
    });
    let wanted = [
        (0, "start"),
        (30, "half a second"),
        (90, "open"),
        (96, "later"),
        (96, "done"),
    ];
    assert_eq!(ticks(&world), wanted);
    let door = *world.resource::<Entity>();
    assert_eq!(world.get::<d2::Transform>(door).unwrap().position, vec2(0.0, 10.0));
}

#[test]
fn together_goes_on_when_the_last_one_is_over() {
    let world = game().run_headless_with(100, |ctx| {
        let steps = Sequence::new()
            .together(|s| {
                s.wait(0.2)
                    .then(Sequence::new().wait(0.1).call(note("a")).wait(0.5).call(note("b")))
                    .call(note("at once"))
            })
            .call(note("after"));
        ctx.sequences.play("x", &steps);
    });
    assert_eq!(
        ticks(&world),
        [(0, "at once"), (6, "a"), (36, "b"), (36, "after"), (36, "done")]
    );
}

struct Opened(u32);

#[test]
fn it_waits_for_conditions_actions_and_events() {
    let mut run = 0;
    let world = game()
        .sim_system(move |ctx: &mut Ctx| {
            run += 1;
            match run {
                5 => ctx.world.insert_resource(true),
                // Heard before it listened, and the wrong one.
                6 => ctx.events.send(Opened(2)),
                20 => ctx.events.send(Opened(1)),
                30 => ctx.events.send(Opened(2)),
                _ => {}
            }
        })
        .run_headless_with(60, |ctx| {
            let steps = Sequence::new()
                .until(|ctx| ctx.world.get_resource::<bool>().is_some())
                .call(note("true"))
                .wait(0.1)
                .until_event(|o: &Opened| o.0 == 2)
                .call(note("opened"));
            ctx.sequences.play("x", &steps);
        });
    assert_eq!(ticks(&world), [(5, "true"), (30, "opened"), (30, "done")]);
}

#[test]
fn a_loop_ends_by_its_condition_and_its_owner() {
    let world = game()
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 60 {
                let boss = *ctx.world.resource::<Entity>();
                ctx.world.despawn(boss);
            }
        })
        .run_headless_with(200, |ctx| {
            let boss = ctx.world.spawn((d2::Transform::default(),));
            ctx.world.insert_resource(boss);
            let shots = |ctx: &mut Ctx| words(&ctx.world).iter().filter(|w| **w == "shot").count();
            let fight = Sequence::new()
                .repeat_until(move |ctx| shots(ctx) >= 3, |s| s.call(note("shot")).wait(0.1))
                .call(note("second phase"))
                .repeat(0, |s| s.wait(0.5).call(note("charge")))
                .belongs_to(boss);
            ctx.sequences.play("fight", &fight);
        });
    let wanted = [
        (0, "shot"),
        (6, "shot"),
        (12, "shot"),
        (18, "second phase"),
        (48, "charge"),
    ];
    assert_eq!(ticks(&world), wanted);
}

#[test]
fn pausing_by_name_or_the_game_holds_it_and_what_it_moves() {
    let by_name = |ctx: &mut Ctx| match ctx.time.sim_tick() {
        10 => ctx.sequences.pause("x"),
        40 => ctx.sequences.resume("x"),
        _ => {}
    };
    let timers = |ctx: &mut Ctx| match ctx.time.sim_tick() {
        10 => ctx.hold_timers(true),
        40 => ctx.hold_timers(false),
        _ => {}
    };
    let play = |ctx: &mut Ctx| {
        let e = ctx.world.spawn((d2::Transform::default(),));
        ctx.world.insert_resource(e);
        let slide = Tween::move_by(vec2(60.0, 0.0)).seconds(1.0).ease(Ease::LINEAR);
        ctx.sequences
            .play("x", &Sequence::new().tween(e, slide).call(note("there")));
    };
    for hold in [by_name as fn(&mut Ctx), timers] {
        let at = |ticks| {
            let world = game().sim_system(hold).run_headless_with(ticks, play);
            let e = *world.resource::<Entity>();
            (world.get::<d2::Transform>(e).unwrap().position.x, words(&world).len())
        };
        assert_eq!(at(12), at(39), "it stands still");
        assert!((at(39).0 - 11.0).abs() < 1e-3);
        assert_eq!(at(89).1, 0);
        assert_eq!(at(93), (60.0, 2), "and goes on from there");
    }
}

#[test]
fn stopping_leaves_everything_where_it_is() {
    let world = game()
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 30 {
                ctx.sequences.stop("x");
                assert!(!ctx.sequences.is_playing("x"));
            }
        })
        .run_headless_with(90, |ctx| {
            let e = ctx.world.spawn((d2::Transform::default(),));
            ctx.world.insert_resource(e);
            let slide = Tween::move_by(vec2(60.0, 0.0)).seconds(1.0).ease(Ease::LINEAR);
            ctx.sequences
                .play("x", &Sequence::new().tween(e, slide).call(note("there")));
        });
    let e = *world.resource::<Entity>();
    assert!((world.get::<d2::Transform>(e).unwrap().position.x - 31.0).abs() < 1e-3);
    assert!(words(&world).is_empty());
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Screen {
    Playing,
    Paused,
    Title,
}

#[test]
fn it_ends_with_the_state_it_belongs_to() {
    let world = game()
        .state(Screen::Playing)
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            10 => ctx.push_state(Screen::Paused),
            20 => ctx.pop_state::<Screen>(),
            40 => ctx.set_state(Screen::Title),
            _ => {}
        })
        .run_headless_with(100, |ctx| {
            let tick = Sequence::new().repeat(0, |s| s.wait(0.5).call(note("tick")));
            ctx.sequences.play("x", &tick.while_in(Screen::Playing));
        });
    assert_eq!(ticks(&world), [(30, "tick")]);
}

#[cfg(feature = "physics")]
/// A scene with everything in it, skipped in tick `skip`.
fn scene(skip: u64) -> (Vec<Vec2>, Vec<String>, bool) {
    let world = game()
        .physics(vec2(0.0, 900.0))
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == skip {
                ctx.sequences.skip("scene");
            }
        })
        .run_headless_with(600, |ctx| {
            let floor = d2::Collider::rect(vec2(1000.0, 20.0));
            ctx.world.spawn((d2::Transform::at(vec2(0.0, 110.0)), floor));
            let body = d2::Collider::rect(vec2(10.0, 20.0));
            let hero = (d2::Transform::at(vec2(0.0, 89.0)), body, d2::Character::default());
            let hero = ctx.world.spawn(hero);
            let gate = ctx.world.spawn((d2::Transform::at(vec2(150.0, 0.0)),));
            let bird = ctx.world.spawn((d2::Transform::default(),));
            ctx.world.insert_resource(vec![hero, gate, bird]);
            let steps = Sequence::new()
                .call(note("start"))
                .wait(0.2)
                .walk_to(hero, vec2(100.0, 89.0), 100.0)
                .together(|s| {
                    s.tween(gate, Tween::move_by(vec2(0.0, -64.0)).seconds(1.0))
                        .then(Sequence::new().walk_to(bird, vec2(30.0, 40.0), 50.0).signal("bird"))
                })
                .until(|_| false)
                .repeat(3, |s| s.call(note("knock")).wait(0.3))
                .repeat(0, |s| s.wait(1.0).call(note("never")))
                .call(note("end"));
            ctx.sequences.play("scene", &steps);
        });
    let places = world.resource::<Vec<Entity>>().iter();
    let places = places
        .map(|e| world.get::<d2::Transform>(*e).unwrap().position.round())
        .collect();
    let mut said: Vec<String> = words(&world).into_iter().map(str::to_owned).collect();
    let end = said.pop().is_some_and(|s| s == "skipped");
    said.sort(); // `signal bird` is noted when its event is read
    (places, said, end)
}

#[cfg(feature = "physics")]
#[test]
fn skipping_at_any_time_leaves_the_same_world() {
    let first = scene(0);
    assert_eq!(first.0[1..], [vec2(150.0, -64.0), vec2(30.0, 40.0)]);
    assert_eq!(first.0[0].x, 100.0);
    assert_eq!(first.1, ["end", "knock", "knock", "knock", "signal bird", "start"]);
    assert!(first.2);
    for skip in [1, 5, 13, 40, 74, 80, 100, 150, 300] {
        assert_eq!(scene(skip), first, "skipped in tick {skip}");
    }
}

#[cfg(feature = "physics")]
#[test]
fn who_is_held_up_is_put_there_after_a_second() {
    let world = game().physics(vec2(0.0, 0.0)).run_headless_with(200, |ctx| {
        let wall = d2::Collider::rect(vec2(20.0, 200.0));
        ctx.world.spawn((d2::Transform::at(vec2(50.0, 0.0)), wall));
        let body = d2::Collider::rect(vec2(10.0, 10.0));
        let hero = ctx
            .world
            .spawn((d2::Transform::default(), body, d2::Character::default()));
        ctx.world.insert_resource(hero);
        ctx.sequences.play(
            "x",
            &Sequence::new()
                .walk_to(hero, vec2(100.0, 0.0), 100.0)
                .call(note("there")),
        );
    });
    let (tick, what) = ticks(&world)[0];
    assert!(what == "there" && (75..100).contains(&tick), "{tick}");
    let hero = *world.resource::<Entity>();
    assert_eq!(
        world.get::<d2::Transform>(hero).unwrap().position.round(),
        vec2(100.0, 0.0)
    );
}

#[test]
fn its_own_steps_may_stop_it_or_play_it_again() {
    let world = game().run_headless_with(30, |ctx| {
        let again = Sequence::new().call(note("again")).wait(10.0);
        let steps = Sequence::new()
            .call(move |ctx| ctx.sequences.play("x", &again))
            .call(note("never"));
        ctx.sequences.play("x", &steps);
        // Takes no time and never ends: a round a tick.
        ctx.sequences.play("y", &Sequence::new().repeat(0, |s| s));
    });
    assert_eq!(words(&world), ["again"]);
}
