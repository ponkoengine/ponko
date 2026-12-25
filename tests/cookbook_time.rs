//! Cookbook, "Time": delays, repeating timers, tweens, a day and night cycle
//! and slow motion. Every recipe between `ANCHOR` lines is what
//! `book/src/cookbook/time.md` shows, and each test runs it headless for a few
//! ticks and checks that it did its job.
#![allow(clippy::type_complexity)]

use ponko::actions::InputEvent;
use ponko::d2::*;
use ponko::flow::NavGrid;
use ponko::prelude::*;
use ponko::scenario::InputScenario;

fn count<T: Component>(world: &mut World) -> usize {
    world.query::<&T>().count()
}

// ANCHOR: fuse
/// Goes off when its time is over: `Fuse(Repeat::new(2.0))` is a two second fuse.
#[derive(Component)]
struct Fuse(Repeat);

struct Exploded(Vec2);

fn burn_fuses(ctx: &mut Ctx) {
    ctx.world
        .query::<(Entity, &mut Fuse, &Transform)>()
        .for_each(|(e, fuse, t)| {
            if fuse.0.due(&ctx.time) > 0 {
                ctx.events.send(Exploded(t.position));
                ctx.commands.despawn(e);
            }
        });
}
// ANCHOR_END: fuse

#[test]
fn a_two_second_fuse_goes_off_once_after_two_seconds() {
    #[derive(Default)]
    struct Booms(Vec<(u64, Vec2)>);
    let world = Game::new("fuse", 640, 480)
        .setup(|ctx| {
            ctx.world.insert_resource(Booms::default());
            ctx.world
                .spawn((Fuse(Repeat::new(2.0)), Transform::at(vec2(30.0, 40.0))));
        })
        .sim_system(burn_fuses)
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let seen: Vec<_> = ctx.events.read::<Exploded>().iter().map(|e| (tick, e.0)).collect();
            ctx.world.resource_mut::<Booms>().0.extend(seen);
        })
        .run_headless(200);
    let booms = &world.resource::<Booms>().0;
    assert_eq!(booms.len(), 1, "once");
    assert!(
        (119..=121).contains(&booms[0].0),
        "after 120 ticks: tick {}",
        booms[0].0
    );
    assert_eq!(booms[0].1, vec2(30.0, 40.0));
}

// ANCHOR: repeat
#[derive(Component)]
struct Spawner {
    every: Repeat,
}

#[derive(Component)]
struct Critter;

fn spawn_on_a_timer(ctx: &mut Ctx) {
    ctx.world
        .query::<(&mut Spawner, &Transform)>()
        .for_each(|(spawner, t)| {
            // Usually 0 times, sometimes 1; more if ticks are longer than the period.
            for _ in 0..spawner.every.due(&ctx.time) {
                ctx.commands.spawn((Critter, Transform::at(t.position)));
            }
        });
}
// ANCHOR_END: repeat

#[test]
fn a_spawner_with_a_two_second_period_makes_five_critters_in_ten_seconds() {
    let mut world = Game::new("spawner", 640, 480)
        .setup(|ctx| {
            ctx.world.spawn((
                Spawner {
                    every: Repeat::new(2.0),
                },
                Transform::at(Vec2::ZERO),
            ));
        })
        .sim_system(spawn_on_a_timer)
        .run_headless(601);
    assert_eq!(count::<Critter>(&mut world), 5);
}

// ANCHOR: tween
/// Slides a crate to `place`, slowing down as it arrives, and settles it.
fn slide(ctx: &mut Ctx, it: Entity, place: Vec2) {
    let there = Tween::move_to(place).seconds(1.0).ease(Ease::CUBIC_OUT);
    let settle = Tween::scale(1.0).from(vec2(1.2, 0.8)).seconds(0.3).ease(Ease::BACK_OUT);
    ctx.world.tween(it, there.then(settle));
}
// ANCHOR_END: tween

#[test]
fn a_slide_eases_out_and_ends_exactly_on_the_target() {
    let run = |ticks| {
        let mut world = Game::new("slide", 640, 480)
            .setup(|ctx| {
                let it = ctx.world.spawn((Transform::at(Vec2::ZERO),));
                slide(ctx, it, vec2(100.0, 0.0));
            })
            .run_headless(ticks);
        world.query::<&Transform>().iter().next().unwrap().position.x
    };
    assert!(run(30) > 85.0, "half the time takes it most of the way: {}", run(30));
    assert!(run(30) < 100.0);
    assert_eq!(run(120), 100.0, "and then it stays put");
}

// ANCHOR: cutscene
#[derive(Component)]
struct Hero;

/// What the camera looks at: the hero, or in a scene where it is led.
#[derive(Component)]
struct Eye;

/// The controls are locked while this is there.
struct InScene;

/// The line of text on the screen.
struct Line(&'static str);

fn play_gate_scene(ctx: &mut Ctx, hero: Entity, eye: Entity, gate: Entity) {
    let scene = Sequence::new()
        .call(|ctx| ctx.world.insert_resource(InScene))
        .walk_to(hero, vec2(320.0, 180.0), 80.0)
        .tween(eye, Tween::move_to(vec2(600.0, 180.0)).seconds(1.0).ease(Ease::IN_OUT))
        .together(|s| {
            s.sound("gate.ogg")
                .tween(gate, Tween::move_by(vec2(0.0, -64.0)).seconds(1.5))
        })
        .call(|ctx| ctx.world.insert_resource(Line("The gate is open!")))
        .until(|ctx| ctx.input.key_pressed(Key::Enter))
        .call(|ctx| {
            ctx.world.remove_resource::<Line>();
            ctx.world.remove_resource::<InScene>();
        });
    ctx.sequences.play("gate", &scene);
}

/// Escape does the rest at once.
fn skip_scene(ctx: &mut Ctx) {
    if ctx.input.key_pressed(Key::Escape) {
        ctx.sequences.skip("gate");
    }
}

/// Frame system: the camera and the line of text.
fn show_scene(ctx: &mut Ctx) {
    let in_scene = ctx.world.get_resource::<InScene>().is_some();
    let hero = ctx
        .world
        .query::<(&Transform, &Hero)>()
        .iter()
        .next()
        .map(|(t, _)| t.position);
    for (at, _) in ctx.world.query::<(&mut Transform, &Eye)>().iter() {
        if !in_scene && let Some(hero) = hero {
            at.position = hero;
        }
        ctx.camera.position = at.position;
    }
    if let Some(line) = ctx.world.get_resource::<Line>() {
        let foot = vec2(24.0, ctx.window_size().y - 48.0);
        ctx.gfx.draw_text(line.0, foot, 24.0, Color::WHITE);
    }
}
// ANCHOR_END: cutscene

#[test]
fn the_gate_scene_ends_the_same_way_whenever_it_is_skipped() {
    let play = |skip: Option<u64>| {
        let mut keys = InputScenario::new();
        for (key, tick) in [(Key::Escape, skip), (Key::Enter, Some(500))] {
            if let Some(tick) = tick {
                let (down, up) = (InputEvent::Key(key, true), InputEvent::Key(key, false));
                keys = keys.at(tick, down).at(tick + 1, up);
            }
        }
        let game = Game::new("scene", 640, 360).sim_system(skip_scene).system(show_scene);
        let world = game.input_scenario(keys).run_headless_with(600, |ctx| {
            let hero = ctx.world.spawn((Transform::at(vec2(100.0, 180.0)), Hero));
            let eye = ctx.world.spawn((Transform::at(vec2(100.0, 180.0)), Eye));
            let gate = ctx.world.spawn((Transform::at(vec2(600.0, 180.0)),));
            play_gate_scene(ctx, hero, eye, gate);
            ctx.world.insert_resource([hero, eye, gate]);
        });
        assert!(world.get_resource::<InScene>().is_none() && world.get_resource::<Line>().is_none());
        world
            .resource::<[Entity; 3]>()
            .map(|e| world.get::<Transform>(e).unwrap().position)
    };
    let played = play(None);
    assert_eq!(played, [vec2(320.0, 180.0), vec2(600.0, 180.0), vec2(600.0, 116.0)]);
    for skip in [2, 60, 200, 250, 400] {
        assert_eq!(play(Some(skip)), played, "skipped in tick {skip}");
    }
}

// ANCHOR: timetable
/// Where somebody is from which hour on, and which place that is.
#[derive(Component)]
struct Timetable {
    from: Vec<(f64, &'static str)>,
    /// When it was looked at last, in hours since the start.
    seen: Option<f64>,
}

/// The places of the village by name. All rooms are on one map, side by side.
struct Places(Vec<(&'static str, Vec2)>);

impl Places {
    fn at(&self, name: &str) -> Vec2 {
        let place = self.0.iter().find(|(place, _)| *place == name);
        place.unwrap_or_else(|| panic!("no place {name:?} in the village")).1
    }
}

impl Timetable {
    /// The last entry before `hour`; before the first one it is still
    /// yesterday's last.
    fn place(&self, hour: f64) -> &'static str {
        let now = self.from.iter().rev().find(|(from, _)| *from <= hour);
        now.or(self.from.last()).expect("a timetable with an entry").1
    }
}

/// A simulation system. The agents find the way and the doors themselves.
fn live_by_the_clock(ctx: &mut Ctx) {
    let clock = *ctx.world.resource::<DayClock>();
    let now = f64::from(clock.day) * 24.0 + clock.hour;
    let villagers = ctx.world.query::<(&mut Transform, &mut NavAgent, &mut Timetable)>();
    villagers
        .with_resources::<&Places>()
        .for_each(|(t, agent, table), places| {
            let to = places.at(table.place(clock.hour));
            agent.destination = Some(to);
            // New here, or the night was slept through: they are where they
            // should be by now, and nobody sees them walk there.
            if table.seen.is_none_or(|seen| now - seen > 0.5) {
                t.position = to;
            }
            table.seen = Some(now);
        });
}

fn the_village(ctx: &mut Ctx) {
    // One grid over the square, the inn and the room above it, with walls
    // between them: `NavGrid::bake_level` makes one from a level.
    let mut nav = NavGrid::new(60, 10, 16.0);
    for y in 0..10 {
        nav.set_cost(20, y, NavGrid::WALL);
        nav.set_cost(40, y, NavGrid::WALL);
    }
    ctx.world.insert_resource(nav);
    // The door of the inn, and the stairs up to the room.
    ctx.world.spawn((NavLink::door(vec2(160.0, 8.0), vec2(480.0, 152.0)),));
    ctx.world.spawn((NavLink::door(vec2(600.0, 40.0), vec2(700.0, 40.0)),));

    ctx.world.insert_resource(DayClock::default()); // 6:00
    ctx.world.insert_resource(Places(vec![
        ("bench", vec2(60.0, 120.0)),
        ("counter", vec2(500.0, 60.0)),
        ("bed", vec2(900.0, 120.0)),
    ]));
    let ida = Timetable {
        from: vec![(6.0, "counter"), (14.0, "bench"), (18.0, "counter"), (22.0, "bed")],
        seen: None,
    };
    ctx.world.spawn((Transform::default(), NavAgent::default(), ida));
}
// ANCHOR_END: timetable

#[test]
fn a_villager_lives_by_the_clock_and_goes_through_two_doors() {
    use std::sync::{Arc, Mutex};
    let places = Arc::new(Mutex::new(Vec::new()));
    let out = places.clone();
    Game::new("village", 640, 480)
        .setup(the_village)
        .sim_system(|ctx: &mut Ctx| {
            let clock = ctx.world.resource_mut::<DayClock>();
            match ctx.time.sim_tick() {
                2 => clock.skip_to(14.0 - 0.01),
                // To the bench at once; from there up to bed, on foot.
                20 => clock.hour = 21.99,
                21 => clock.minutes_per_second = 1.0,
                _ => {}
            }
        })
        .sim_system(live_by_the_clock)
        .sim_system(move |ctx: &mut Ctx| {
            let at = ctx
                .world
                .query::<(&Transform, &NavAgent)>()
                .iter()
                .next()
                .unwrap()
                .0
                .position;
            out.lock().unwrap().push(at);
        })
        .run_headless(1500);
    let places = places.lock().unwrap();
    assert_eq!(places[0], vec2(500.0, 60.0), "at the counter when the game starts");
    let last = *places.last().unwrap();
    assert!(last.distance(vec2(900.0, 120.0)) < 1.0, "in bed: {last}");
}

// ANCHOR: day_night
/// How much light there is, 0 (midnight) to 1 (noon). A day lasts `DAY` seconds.
const DAY: f64 = 120.0;

fn daylight(clock: f64) -> f32 {
    let time_of_day = (clock % DAY) / DAY; // 0 is midnight, 0.5 is noon
    (0.5 - 0.5 * (time_of_day * std::f64::consts::TAU).cos()) as f32
}

/// The colour to tint the world with: deep blue at night, white at noon.
#[derive(Default)]
struct Tint(Color);

fn day_and_night(ctx: &mut Ctx) {
    let light = daylight(ctx.time.sim_time());
    let (night, day) = (Color::rgb(0.1, 0.1, 0.3), Color::WHITE);
    let mix = |a: f32, b: f32| a + (b - a) * light;
    ctx.world.resource_mut::<Tint>().0 = Color::rgb(mix(night.r, day.r), mix(night.g, day.g), mix(night.b, day.b));
}
// ANCHOR_END: day_night

#[test]
fn it_is_dark_at_midnight_bright_at_noon_and_the_day_repeats() {
    assert_eq!(daylight(0.0), 0.0);
    assert!((daylight(60.0) - 1.0).abs() < 1e-6, "noon");
    assert!((daylight(DAY + 60.0) - 1.0).abs() < 1e-6, "the next noon");
    let at = |ticks: u64| {
        let world = Game::new("day", 640, 480)
            .setup(|ctx| ctx.world.insert_resource(Tint::default()))
            .sim_system(day_and_night)
            .run_headless(ticks);
        world.resource::<Tint>().0
    };
    let midnight = at(1);
    let noon = at(3601); // 60 seconds in
    assert!(midnight.b > midnight.r, "night is blue: {midnight:?}");
    assert!(
        noon.r > 0.99 && noon.g > 0.99 && noon.b > 0.99,
        "noon is white: {noon:?}"
    );
}

// ANCHOR: slow_motion
fn slow_motion_while_held(ctx: &mut Ctx) {
    // A quarter speed runs a quarter as many ticks a second; each tick is as
    // long as ever, so the simulation gives the same results, only later.
    let speed = if ctx.input.key_down(Key::Tab) { 0.25 } else { 1.0 };
    ctx.time.set_speed(speed);
}
// ANCHOR_END: slow_motion

#[test]
fn holding_tab_drops_the_speed_to_a_quarter_and_letting_go_restores_it() {
    #[derive(Default)]
    struct Speeds(Vec<f32>);
    let world = Game::new("slow", 640, 480)
        .setup(|ctx| ctx.world.insert_resource(Speeds::default()))
        .sim_system(slow_motion_while_held)
        .sim_system(|ctx: &mut Ctx| {
            let speed = ctx.time.speed();
            ctx.world.resource_mut::<Speeds>().0.push(speed);
        })
        .input_scenario(
            InputScenario::new()
                .at(2, InputEvent::Key(Key::Tab, true))
                .at(4, InputEvent::Key(Key::Tab, false)),
        )
        .run_headless(6);
    assert_eq!(world.resource::<Speeds>().0, [1.0, 1.0, 0.25, 0.25, 1.0, 1.0]);
}
