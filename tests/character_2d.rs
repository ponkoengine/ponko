//! The 2D character (feature `physics`): slopes, steps, seams, moving and
//! one-way platforms, walls, sensors and crates.
#![cfg(feature = "physics")]

use ponko::collision::CollisionStarted;
use ponko::d2::{Character, Collider, RigidBody, Transform, Velocity};
use ponko::prelude::*;

const GRAVITY: Vec2 = vec2(0.0, 980.0);
const SIZE: Vec2 = vec2(10.0, 16.0);

/// What the hero was after each tick.
#[derive(Default)]
struct Log(Vec<(Vec2, Character)>);

/// Runs `ticks` of a world made by `build`, with a hero at `at` walking at
/// `speed`; `act` sees the tick and the hero before each step.
fn play(
    ticks: u64,
    at: Vec2,
    speed: f32,
    build: impl FnOnce(&mut Ctx) + 'static,
    act: impl FnMut(&mut Ctx, u64, Entity) + 'static,
) -> (World, Vec<(Vec2, Character)>) {
    let hero = (Collider::rect(SIZE), Character::default());
    play_as(hero, ticks, at, speed, build, act)
}

fn play_as(
    hero: (Collider, Character),
    ticks: u64,
    at: Vec2,
    speed: f32,
    build: impl FnOnce(&mut Ctx) + 'static,
    mut act: impl FnMut(&mut Ctx, u64, Entity) + 'static,
) -> (World, Vec<(Vec2, Character)>) {
    let mut world = Game::new("character", 1, 1)
        .physics(GRAVITY)
        .add(Phase::BeforePhysics, move |ctx: &mut Ctx| {
            let hero = ctx.world.query::<(Entity, &Character)>().iter().next().unwrap().0;
            ctx.world.get_mut::<Character>(hero).unwrap().velocity.x = speed;
            let tick = ctx.time.sim_tick();
            act(ctx, tick, hero);
        })
        .sim_system(|ctx: &mut Ctx| {
            let now = {
                let mut heroes = ctx.world.query::<(&Transform, &Character)>();
                let (t, c) = heroes.iter().next().unwrap();
                (t.position, *c)
            };
            ctx.world.resource_mut::<Log>().0.push(now);
        })
        .run_headless_with(ticks, move |ctx| {
            ctx.world.insert_resource(Log::default());
            build(ctx);
            ctx.world.spawn((Transform::at(at), hero.0, hero.1));
        });
    let log = std::mem::take(&mut world.resource_mut::<Log>().0);
    (world, log)
}

fn rect(ctx: &mut Ctx, min: Vec2, max: Vec2) -> Entity {
    ctx.world
        .spawn((Transform::at((min + max) * 0.5), Collider::rect(max - min)))
}

/// A floor from x -200 to 2000 with its top at y 100.
fn floor(ctx: &mut Ctx) {
    rect(ctx, vec2(-200.0, 100.0), vec2(2000.0, 140.0));
}

#[test]
fn it_falls_onto_the_floor_stands_and_jumps() {
    let (_, log) = play(120, vec2(0.0, 50.0), 0.0, floor, |ctx, tick, hero| {
        if tick == 60 {
            ctx.world.get_mut::<Character>(hero).unwrap().jump(300.0);
        }
    });
    assert!(!log[5].1.grounded && log[5].1.ground.is_none());
    assert_eq!(log.iter().filter(|l| l.1.landed).count(), 2, "the fall and the jump");
    let (at, c) = log[59];
    assert!((at.y - 92.0).abs() < 0.2 && c.grounded && c.ground.is_some(), "{at}");
    assert_eq!(log.iter().position(|l| l.1.jumped), Some(60));
    let top = log.iter().skip(60).map(|l| l.0.y).fold(f32::MAX, f32::min);
    // As high as on paper: v² / 2g.
    assert!((92.0 - top - 45.9).abs() < 0.3, "jumped {} high", 92.0 - top);
}

#[test]
fn it_runs_over_the_seams_of_a_tiled_floor_without_catching() {
    for speed in [35.0, 120.0, 400.0] {
        let tiles = |ctx: &mut Ctx| {
            for i in 0..60 {
                let x = i as f32 * 16.0 - 32.0;
                rect(ctx, vec2(x, 100.0), vec2(x + 16.0, 116.0));
            }
        };
        let (_, log) = play(120, vec2(0.0, 92.0), speed, tiles, |_, _, _| {});
        for pair in log[2..].windows(2) {
            let step = pair[1].0 - pair[0].0;
            assert!((step.x - speed / 60.0).abs() < 0.01, "{step} at {}", pair[1].0);
            assert!(step.y.abs() < 0.01 && pair[1].1.grounded, "{step} at {}", pair[1].0);
        }
    }
}

#[test]
fn it_follows_slopes_up_and_down_and_slides_off_steep_ones() {
    // 30 degrees up, then down again.
    let hill = |ctx: &mut Ctx| {
        floor(ctx);
        let points = [vec2(-104.0, 0.0), vec2(0.0, -60.0), vec2(104.0, 0.0)];
        ctx.world
            .spawn((Transform::at(vec2(200.0, 100.0)), Collider::polygon(&points)));
    };
    let (_, log) = play(240, vec2(0.0, 92.0), 120.0, hill, |_, _, _| {});
    assert!(log[2..].iter().all(|l| l.1.grounded), "it never left the ground");
    let top = log.iter().map(|l| l.0.y).fold(f32::MAX, f32::min);
    assert!((31.9..36.0).contains(&top), "over the top: {top}");
    let (at, _) = log[239];
    assert!(at.x > 400.0 && (at.y - 92.0).abs() < 0.2, "and down: {at}");

    // 70 degrees is a wall.
    let steep = |ctx: &mut Ctx| {
        floor(ctx);
        let points = [vec2(0.0, 0.0), vec2(40.0, -110.0), vec2(40.0, 0.0)];
        ctx.world
            .spawn((Transform::at(vec2(100.0, 100.0)), Collider::polygon(&points)));
    };
    let (_, log) = play(120, vec2(0.0, 92.0), 120.0, steep, |_, _, _| {});
    let (at, c) = log[119];
    assert!(at.x < 97.0 && at.y > 90.0, "it stays at the foot: {at}");
    assert_eq!(c.wall, 1.0);
}

#[test]
fn it_climbs_small_steps_and_stops_at_walls() {
    let stairs = |ctx: &mut Ctx| {
        floor(ctx);
        for i in 0..4 {
            let x = 60.0 + i as f32 * 20.0;
            rect(ctx, vec2(x, 100.0 - 4.0 * (i + 1) as f32), vec2(200.0, 100.0));
        }
        rect(ctx, vec2(200.0, 60.0), vec2(220.0, 100.0));
    };
    let (_, log) = play(240, vec2(0.0, 92.0), 100.0, stairs, |_, _, _| {});
    let (at, c) = log[239];
    assert!((at.y - 76.0).abs() < 0.3, "up four steps: {at}");
    assert!(
        (at.x - 195.0).abs() < 0.3 && c.wall == 1.0 && c.grounded,
        "at the wall: {at}"
    );
    assert!(c.velocity.x.abs() < 0.01, "a wall takes the speed: {}", c.velocity.x);
    assert!(log[2..].iter().all(|l| l.1.grounded));
}

#[test]
fn it_rides_platforms_that_move_sideways_up_and_down() {
    for velocity in [vec2(70.0, 0.0), vec2(0.0, -50.0), vec2(0.0, 90.0), vec2(-40.0, 40.0)] {
        let (mut world, log) = play(
            120,
            vec2(0.0, 92.0),
            0.0,
            move |ctx| {
                ctx.world.spawn((
                    Transform::at(vec2(0.0, 104.0)),
                    RigidBody::kinematic(),
                    Collider::rect(vec2(60.0, 8.0)),
                    Velocity::linear(velocity),
                ));
            },
            |_, _, _| {},
        );
        let platform = world
            .query::<(&Transform, &RigidBody)>()
            .iter()
            .find(|(_, body)| body.kind == BodyKind::Kinematic)
            .unwrap()
            .0
            .position;
        let (at, c) = log[119];
        let offset = at - platform;
        assert!(
            (offset - vec2(0.0, -12.0)).length() < 2.5,
            "{velocity}: off by {offset}"
        );
        assert!(
            log[30..].iter().all(|l| l.1.grounded),
            "{velocity}: it stood all the time once it had landed"
        );
        assert!((c.ground_velocity - velocity).length() < 0.5, "{}", c.ground_velocity);
    }
}

#[test]
fn it_jumps_up_through_a_ledge_stands_on_it_and_drops_down() {
    let ledge = |ctx: &mut Ctx| {
        floor(ctx);
        ctx.world.spawn((
            Transform::at(vec2(0.0, 64.0)),
            Collider::rect(vec2(100.0, 8.0)).one_way(Vec2::NEG_Y),
        ));
    };
    let (_, log) = play(200, vec2(0.0, 92.0), 0.0, ledge, |ctx, tick, hero| match tick {
        20 => ctx.world.get_mut::<Character>(hero).unwrap().jump(330.0),
        120 => assert!(ctx.physics.drop_through(hero)),
        _ => {}
    });
    assert!(
        (log[119].0.y - 52.0).abs() < 0.2 && log[119].1.grounded,
        "{}",
        log[119].0
    );
    assert!((log[199].0.y - 92.0).abs() < 0.2, "{}", log[199].0);
}

#[test]
fn it_lands_on_a_thin_ledge_at_full_speed() {
    let ledge = |ctx: &mut Ctx| {
        ctx.world.spawn((
            Transform::at(vec2(0.0, 1000.0)),
            Collider::rect(vec2(100.0, 2.0)).one_way(Vec2::NEG_Y),
        ));
    };
    let (_, log) = play(150, vec2(0.0, 0.0), 0.0, ledge, |_, _, _| {});
    assert!((log[149].0.y - 991.0).abs() < 0.2, "{}", log[149].0);
}

#[test]
fn it_sets_off_sensors_and_pushes_crates() {
    struct Touched(usize);
    let things = |ctx: &mut Ctx| {
        floor(ctx);
        ctx.world.insert_resource(Touched(0));
        ctx.world.spawn((
            Transform::at(vec2(40.0, 92.0)),
            Collider::rect(Vec2::splat(8.0)).sensor(),
        ));
        ctx.world.spawn((
            Transform::at(vec2(100.0, 92.0)),
            RigidBody::dynamic(),
            Collider::rect(Vec2::splat(16.0)),
        ));
    };
    let (mut world, _) = play(120, vec2(0.0, 92.0), 100.0, things, |ctx, _, hero| {
        let hits = ctx.events.read::<CollisionStarted>();
        let n = hits.iter().filter(|h| h.sensor && (h.a == hero || h.b == hero)).count();
        ctx.world.resource_mut::<Touched>().0 += n;
    });
    assert_eq!(world.resource::<Touched>().0, 1, "the sensor, once");
    let crate_x = world
        .query::<(&Transform, &RigidBody)>()
        .iter()
        .find(|(_, b)| b.kind == BodyKind::Dynamic)
        .unwrap()
        .0
        .position
        .x;
    assert!(crate_x > 130.0, "the crate went to {crate_x}");
}

#[test]
fn a_capsule_runs_over_tiles_and_slides_down_a_steep_slope() {
    let capsule = (Collider::capsule(14.0, 5.0), Character::default());
    let tiles = |ctx: &mut Ctx| {
        for i in 0..20 {
            let x = i as f32 * 16.0 - 32.0;
            rect(ctx, vec2(x, 100.0), vec2(x + 16.0, 116.0));
        }
    };
    let (_, log) = play_as(capsule, 100, vec2(0.0, 93.0), 90.0, tiles, |_, _, _| {});
    for pair in log[2..].windows(2) {
        let step = pair[1].0 - pair[0].0;
        assert!((step - vec2(1.5, 0.0)).length() < 0.01, "{step} at {}", pair[1].0);
    }

    // It lands on 70 degrees and ends at the foot.
    let steep = |ctx: &mut Ctx| {
        floor(ctx);
        let points = [vec2(0.0, 0.0), vec2(40.0, -110.0), vec2(40.0, 0.0)];
        ctx.world
            .spawn((Transform::at(vec2(100.0, 100.0)), Collider::polygon(&points)));
    };
    let (_, log) = play_as(capsule, 180, vec2(125.0, -20.0), 0.0, steep, |_, _, _| {});
    let (at, c) = log[179];
    assert!(at.x < 100.0 && (at.y - 93.0).abs() < 0.2 && c.grounded, "{at}");
}

#[test]
fn without_gravity_it_slides_along_walls_in_both_directions() {
    let hero = Character {
        gravity_scale: 0.0,
        ..Character::default()
    };
    let room = |ctx: &mut Ctx| {
        rect(ctx, vec2(50.0, -100.0), vec2(60.0, 400.0));
        rect(ctx, vec2(-100.0, 200.0), vec2(60.0, 210.0));
    };
    let hero = (Collider::rect(SIZE), hero);
    let (_, log) = play_as(hero, 240, Vec2::ZERO, 60.0, room, |ctx, _, hero| {
        ctx.world.get_mut::<Character>(hero).unwrap().velocity.y = 60.0;
    });
    let (at, c) = log[99];
    assert!((at - vec2(45.0, 100.0)).length() < 0.2, "along the wall: {at}");
    assert_eq!(c.wall, 1.0);
    let (at, c) = log[239];
    assert!(
        (at - vec2(45.0, 192.0)).length() < 0.2 && !c.grounded,
        "in the corner: {at}"
    );
}
