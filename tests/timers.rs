//! `Cooldown`, `Repeat`, `Recent` and `Lifetime`: they hold in a pause,
//! survive a save and go away with their entity.

use ponko::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Component, Serialize, Deserialize)]
struct Gun {
    ready: Cooldown,
}

/// What `left` was in each tick.
#[derive(Default)]
struct Left(Vec<f32>);

fn watch(ctx: &mut Ctx) {
    let left = ctx.world.query::<&Gun>().iter().next().map(|g| g.ready.left(&ctx.time));
    ctx.world.resource_mut::<Left>().0.extend(left);
}

fn spawn_used_gun(ctx: &mut Ctx) {
    let mut ready = Cooldown::new(1.0);
    assert!(ready.try_use(&ctx.time) && !ready.ready(&ctx.time));
    ctx.world.spawn((Gun { ready },));
    ctx.world.insert_resource(Left::default());
}

#[test]
fn a_cooldown_ends_on_its_tick_and_keeps_the_time_passed_when_its_length_changes() {
    let world = Game::new("t", 1, 1)
        .sim_system(watch)
        .run_headless_with(70, spawn_used_gun);
    let left = &world.resource::<Left>().0;
    assert_eq!((left[0], left[30], left[60]), (1.0, 0.5, 0.0));
    assert!(left[59] > 0.0);

    Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 24 {
                let mut guns = ctx.world.query::<&mut Gun>();
                let gun = guns.iter().next().unwrap();
                gun.ready.set_seconds(0.5);
                assert!((gun.ready.left(&ctx.time) - 0.1).abs() < 1e-3);
                assert!((gun.ready.fraction(&ctx.time) - 0.8).abs() < 1e-2);
                gun.ready.reset();
                assert!(gun.ready.ready(&ctx.time));
            }
        })
        .run_headless_with(25, spawn_used_gun);
}

/// One run at `speed` with a pause menu in the middle: what was left in each tick.
fn run_at(speed: f32) -> Vec<f32> {
    let mut world = Game::new("t", 1, 1)
        .headless_frames(true)
        .sim_system(watch)
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            10 => ctx.hold_timers(true),
            20 => ctx.hold_timers(false),
            _ => {}
        })
        .run_headless_with(90, move |ctx| {
            ctx.time.set_speed(speed);
            spawn_used_gun(ctx);
        });
    std::mem::take(&mut world.resource_mut::<Left>().0)
}

#[test]
fn slow_motion_and_a_second_run_give_the_same_time_in_every_tick() {
    let left = run_at(1.0);
    assert_eq!((left[0], left[69] > 0.0, left[71]), (1.0, true, 0.0));
    assert_eq!(left, run_at(1.0));
    assert_eq!(left, run_at(0.25), "a cooldown counts game time, not the player's");
}

#[test]
fn held_timers_stand_still_and_a_save_in_the_pause_brings_them_back_where_they_were() {
    let dir = std::env::temp_dir().join(format!("ponko-timers-{}", std::process::id()));
    let game = || Game::new("t", 1, 1).data_dir(&dir).sim_system(watch);
    let world = game()
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            30 => ctx.hold_timers(true),
            50 => ctx.save_world("run").unwrap(),
            90 => ctx.hold_timers(false),
            _ => {}
        })
        .run_headless_with(125, |ctx| {
            spawn_used_gun(ctx);
            ctx.world.spawn((Lifetime::seconds(1.0),));
        });
    let left = &world.resource::<Left>().0;
    assert_eq!((left[30], left[60], left[91]), (0.5, 0.5, 0.5 - 1.0 / 60.0));
    assert_eq!(left[120], 0.0);

    // Another run, whose clock stands elsewhere.
    let mut world = game()
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 3 && !ctx.timers_held() && ctx.world.query::<&Lifetime>().count() == 0 {
                ctx.load_world("run").unwrap();
                assert!(ctx.timers_held(), "it was saved in the pause");
                ctx.hold_timers(false);
            }
        })
        .run_headless_with(40, |ctx| ctx.world.insert_resource(Left::default()));
    assert!((world.resource::<Left>().0.last().unwrap() - 0.0).abs() < 0.02);
    assert!(world.query::<&Lifetime>().count() <= 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_repeat_loses_none_in_slow_ticks_and_recent_forgets() {
    #[derive(Component)]
    struct Timers(Repeat, Repeat, Recent, u32, u32);
    let mut world = Game::new("t", 1, 1)
        .fixed_hz(2) // a tick lasts longer than the first one's seconds
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            ctx.world.query::<&mut Timers>().for_each(|t| {
                t.3 += t.0.due(&ctx.time);
                t.4 += t.1.due(&ctx.time);
                t.2.set(&ctx.time, tick == 2);
                assert_eq!(t.2.within(&ctx.time, 1.0), (2..=4).contains(&tick), "tick {tick}");
                assert!(!t.2.within(&ctx.time, 0.0) || tick == 2);
            });
        })
        .run_headless_with(21, |ctx| {
            let timers = Timers(Repeat::new(0.1), Repeat::new(4.0).after(0.0), Recent::new(), 0, 0);
            ctx.world.spawn((timers,));
        });
    let t = world.query::<&Timers>().iter().next().map(|t| (t.3, t.4)).unwrap();
    assert_eq!(t, (100, 3), "ten seconds: every 0.1 s, and at 0, 4 and 8 s");
}

#[test]
fn a_repeat_that_rested_goes_on_with_one_and_a_rare_system_loses_none() {
    #[derive(Component)]
    struct Spawner(Repeat, Vec<u64>);
    fn spawn(ctx: &mut Ctx) {
        let (time, tick) = (&ctx.time, ctx.time.sim_tick());
        ctx.world.query::<&mut Spawner>().for_each(|s| {
            let due = s.0.due(time);
            s.1.extend((0..due).map(|_| tick));
        });
    }
    let run = |game: Game, every: f32, ticks: u64| {
        let mut world = game.run_headless_with(ticks, move |ctx| {
            ctx.world.spawn((Spawner(Repeat::new(every), Vec::new()),));
        });
        let made = world
            .query::<&mut Spawner>()
            .include_disabled()
            .iter()
            .next()
            .map(|s| std::mem::take(&mut s.1));
        made.unwrap()
    };
    // Disabled from 3 s to 63 s: one at once, then every two seconds again.
    let game = Game::new("t", 1, 1).sim_system(spawn).sim_system(|ctx: &mut Ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 180 || tick == 3780 {
            let spawner = ctx
                .world
                .query::<(Entity, &Spawner)>()
                .include_disabled()
                .iter()
                .next()
                .unwrap()
                .0;
            ctx.world.set_disabled(spawner, tick == 180);
        }
    });
    let made = run(game, 2.0, 3780 + 250);
    assert_eq!(made.len(), 4, "{made:?}");
    assert!(made[0] < 180 && (3780..=3782).contains(&made[1]), "{made:?}");
    assert_eq!((made[2] - made[1], made[3] - made[2]), (120, 120));

    // Its system runs twice a second, it is due ten times a second.
    let made = run(Game::new("t", 1, 1).add(Phase::AfterPhysics, spawn.every(30)), 0.1, 601);
    assert!((95..=100).contains(&made.len()), "{}", made.len());
}

#[test]
#[should_panic(expected = "must be more than 0")]
fn a_repeat_without_time_in_between_is_refused() {
    let _ = Repeat::new(0.0);
}

#[test]
fn a_lifetime_fades_its_sprite_and_takes_its_entity_and_children_away() {
    #[derive(Default)]
    struct Alpha(Vec<f32>);
    let mut world = Game::new("t", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            let alpha = ctx.world.query::<&Sprite>().iter().next().map(|s| s.color.a);
            ctx.world.resource_mut::<Alpha>().0.extend(alpha);
        })
        .run_headless_with(120, |ctx| {
            ctx.world.insert_resource(Alpha::default());
            let e = ctx.world.spawn((
                d2::Transform::default(),
                Sprite::new(Texture::NONE),
                Lifetime::seconds(1.0).fade(0.5),
            ));
            let child = ctx.world.spawn((d2::Transform::default(),));
            ctx.world.set_parent(child, e).unwrap();
        });
    let alpha = &world.resource::<Alpha>().0;
    assert_eq!(alpha.len(), 61, "gone at the end of the tick one second later");
    assert_eq!(alpha[30], 1.0);
    assert!((alpha[46] - 0.5).abs() < 0.01, "{}", alpha[46]);
    assert!(alpha[60] < 0.04);
    assert_eq!(world.query::<Entity>().count(), 0, "the child went too");
}
