//! `ctx.rewind`: a game that went back and runs on with the same input ends
//! up in the same world, with 2D and 3D physics, random numbers, events and
//! entities that come and go; what isn't taken along is named.
#![cfg(all(feature = "physics", feature = "physics3d"))]

use std::sync::{Arc, Mutex};

use ponko::d2;
use ponko::d3::{Collider, RigidBody, Transform};
use ponko::prelude::*;
use ponko::reflect::world_hash;
use serde::{Deserialize, Serialize};

#[derive(Component, Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
struct Pos(Vec3);

#[derive(Component, Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
struct Shot(u32);

#[derive(Clone)]
struct Score(u32);
struct Mood(u32);

struct Bang;

fn setup(ctx: &mut Ctx) {
    ctx.world.reflect::<Pos>();
    ctx.world.reflect::<Shot>();
    ctx.world.insert_resource(Score(0));
    ctx.world.snapshot_resource::<Score>();
    ctx.world.insert_resource(Mood(0));
    ctx.world.spawn((
        Transform::at(vec3(0.0, -0.5, 0.0)),
        RigidBody::fixed(),
        Collider::cuboid(vec3(30.0, 1.0, 30.0)),
    ));
    for i in 0..12 {
        let at = vec3((i % 3) as f32 * 0.7 - 0.7, 0.5 + (i / 3) as f32 * 1.05, 0.0);
        ctx.world.spawn((
            Pos(at),
            Transform::at(at),
            RigidBody::dynamic(),
            Collider::cuboid(Vec3::ONE),
        ));
    }
    ctx.world.spawn((
        d2::Transform::at(vec2(0.0, 200.0)),
        d2::RigidBody::fixed(),
        d2::Collider::rect(vec2(600.0, 20.0)),
    ));
    for i in 0..6 {
        let at = vec2((i % 2) as f32 * 9.0, i as f32 * 22.0);
        ctx.world.spawn((
            Pos(at.extend(0.0)),
            d2::Transform::at(at),
            d2::RigidBody::dynamic(),
            d2::Collider::rect(vec2(20.0, 20.0)),
        ));
    }
}

/// Pushes, shoots, scores, and draws random numbers.
fn play(ctx: &mut Ctx) {
    let tick = ctx.time.sim_tick();
    if tick % 7 == 3 {
        let push = ctx.random().stream(0).range(-3.0, 3.0);
        let boxes: Vec<Entity> = ctx.world.query::<Entity>().filter::<With<Pos>>().iter().collect();
        let picked = boxes[tick as usize % boxes.len()];
        if ctx.world.get::<Transform>(picked).is_some() {
            ctx.physics3d.apply_impulse(picked, vec3(push, 4.0, push));
        } else {
            ctx.physics.apply_impulse(picked, vec2(push * 50.0, -900.0));
        }
        ctx.world.spawn((Shot(5),));
        ctx.events.send(Bang);
    }
    let mut gone = Vec::new();
    ctx.world.query::<(Entity, &mut Shot)>().for_each(|(e, shot)| {
        shot.0 -= 1;
        if shot.0 == 0 {
            gone.push(e);
        }
    });
    for e in gone {
        ctx.world.despawn(e);
    }
}

fn score(ctx: &mut Ctx) {
    let bangs = ctx.events.read::<Bang>().len() as u32;
    ctx.world.resource_mut::<Score>().0 += bangs;
    ctx.world.resource_mut::<Mood>().0 += bangs;
    ctx.world
        .query::<(&Transform, &mut Pos)>()
        .for_each(|(t, pos)| pos.0 = t.position);
    ctx.world
        .query::<(&d2::Transform, &mut Pos)>()
        .for_each(|(t, pos)| pos.0 = t.position.extend(0.0));
}

type Hashes = Arc<Mutex<Vec<(u64, u64, u32)>>>;

fn game(seen: &Hashes) -> Game {
    let seen = seen.clone();
    Game::new("rewind", 100, 100)
        .headless_frames(true)
        .physics(vec2(0.0, 900.0))
        .physics3d(vec3(0.0, -9.8, 0.0))
        .setup(setup)
        .sim_system(play)
        .sim_system(score)
        .add(Phase::SimLast, move |ctx: &mut Ctx| {
            let entry = (
                ctx.time.sim_tick(),
                world_hash(&ctx.world),
                ctx.world.resource::<Score>().0,
            );
            seen.lock().expect("one thread").push(entry);
        })
}

fn ticks(seen: &Hashes) -> Vec<(u64, u64, u32)> {
    std::mem::take(&mut *seen.lock().expect("one thread"))
}

#[test]
fn a_game_that_went_back_runs_on_to_the_same_world() {
    let seen = Hashes::default();
    game(&seen).run_headless(121);
    let once = ticks(&seen);
    game(&seen)
        .setup(|ctx: &mut Ctx| ctx.rewind.keep_seconds(5.0))
        .sim_system(|ctx: &mut Ctx| {
            // Three times, because a restore may leave something behind.
            let been = ctx.world.resource::<Mood>().0;
            if ctx.time.sim_tick() == 110 && been < 45 {
                ctx.rewind.to(40);
            }
        })
        .run_headless(121 + 210);
    let again = ticks(&seen);
    assert!(again.iter().filter(|entry| entry.0 == 40).count() > 1, "it went back");
    assert!(once[110].2 > 10 && once[..].windows(2).any(|pair| pair[0].1 != pair[1].1));
    for entry in &again {
        if let Some(first) = once.get(entry.0 as usize) {
            assert_eq!(entry, first, "tick {}", entry.0);
        }
    }
    assert!(again.last().expect("it ran").0 >= 110, "and on from there");
}

/// A game that counts in the world, in an event and on the screen.
#[derive(Component, Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
struct Count(u64);

fn counting(seconds: f32) -> Game {
    Game::new("rewind", 100, 100)
        .headless_frames(true)
        .setup(move |ctx: &mut Ctx| {
            ctx.rewind.keep_seconds(seconds);
            ctx.world.track_changes::<Count>();
            ctx.world.spawn((Count(0),));
        })
        .sim_system(|ctx: &mut Ctx| ctx.world.query::<&mut Count>().for_each(|count| count.0 += 1))
}

fn count(world: &World) -> u64 {
    world.query_ref::<&Count>().iter().map(|count| count.0).sum()
}

#[test]
fn time_runs_backwards_while_a_system_asks_and_stands_at_the_oldest() {
    let seen = Hashes::default();
    let into = seen.clone();
    counting(0.5)
        .sim_system(move |ctx: &mut Ctx| {
            let (tick, counted) = (ctx.time.sim_tick(), count(&ctx.world));
            let mut into = into.lock().expect("one thread");
            assert_eq!(counted, tick + 1, "the world is that of the tick");
            assert_eq!(ctx.rewind.is_rewinding(), into.len() > 60, "{tick}");
            into.push((tick, counted, 0));
            if into.len() > 60 {
                ctx.rewind.back(2);
            }
        })
        .run_headless(100);
    let ticks: Vec<u64> = ticks(&seen).iter().map(|entry| entry.0).collect();
    assert_eq!(ticks[58..64], [58, 59, 60, 58, 56, 54]);
    assert_eq!(ticks[80..], [30; 20], "half a second is as far as it goes");
}

#[test]
fn a_frame_system_goes_back_and_forwards_again() {
    let seen = Hashes::default();
    let into = seen.clone();
    let world = counting(1.0)
        .add(Phase::Frame, move |ctx: &mut Ctx| {
            let mut into = into.lock().expect("one thread");
            into.push((ctx.time.sim_tick(), count(&ctx.world), 0));
            match into.len() {
                40 => ctx.rewind.to(10),
                41 => ctx.rewind.to(30),
                42 => {
                    assert_eq!(ctx.rewind.ticks(), Some(0..=40));
                    ctx.rewind.to(1000);
                }
                43 => ctx.rewind.to(20),
                45 => assert_eq!(ctx.rewind.ticks(), Some(0..=20), "another future now"),
                _ => {}
            }
        })
        .run_headless(50);
    let entries = ticks(&seen);
    assert!(entries.iter().all(|entry| entry.0 == entry.1), "{entries:?}");
    let ticks: Vec<u64> = entries.iter().map(|entry| entry.0).collect();
    assert_eq!(ticks[38..46], [39, 40, 10, 30, 40, 20, 21, 22]);
    assert_eq!(count(&world), 26);
}

#[test]
fn a_tick_that_follows_shows_its_events_and_changes() {
    let seen = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    let into = seen.clone();
    let mut frames = 0;
    counting(1.0)
        .sim_system(|ctx: &mut Ctx| ctx.events.send(ctx.time.sim_tick()))
        .sim_system(|ctx: &mut Ctx| {
            // Always the one just sent, never one from before.
            assert_eq!(ctx.events.read::<u64>().to_vec(), [ctx.time.sim_tick()]);
        })
        .add(Phase::Frame, move |ctx: &mut Ctx| {
            frames += 1;
            let mut into = into.lock().expect("one thread");
            into.0.extend_from_slice(ctx.events.read::<u64>());
            into.1
                .push(ctx.world.query::<&Count>().filter::<Changed<Count>>().count());
            if frames == 20 {
                ctx.rewind.to(5);
            }
        })
        .run_headless(30);
    let (events, changed) = &*seen.lock().expect("one thread");
    assert_eq!(events[17..24], [17, 18, 19, 5, 6, 7, 8]);
    assert!(changed.iter().all(|&count| count == 1), "{changed:?}");
}

#[test]
fn what_does_not_go_back_is_named() {
    counting(1.0)
        .setup(|ctx: &mut Ctx| {
            ctx.world.insert_resource(Score(1));
            ctx.world.insert_resource(Mood(1));
            ctx.world.snapshot_resource::<Score>();
        })
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            10 => ctx.rewind.back(5),
            _ if ctx.rewind.is_rewinding() => {
                assert_eq!(ctx.rewind.left_out(), ["rewind::Mood"]);
                ctx.quit();
            }
            tick => assert!(tick < 12),
        })
        .run_headless(30);

    #[derive(Component)]
    struct Thread(u32);
    #[derive(Component)]
    struct Socket(u32);
    let world = counting(1.0)
        .setup(|ctx: &mut Ctx| {
            ctx.world.spawn((Thread(1), Socket(2)));
        })
        .sim_system(|ctx: &mut Ctx| {
            ctx.rewind.back(5);
            let problem = ctx.rewind.problem().expect("they aren't `Clone`");
            assert!(problem.contains("Thread") && problem.contains("Socket"), "{problem}");
            assert_eq!(ctx.rewind.ticks(), None);
        })
        .run_headless(10);
    assert_eq!(count(&world), 10, "it just runs on");
    assert_eq!(
        world
            .query_ref::<(&Thread, &Socket)>()
            .iter()
            .map(|(t, s)| t.0 + s.0)
            .sum::<u32>(),
        3
    );
}

#[test]
fn little_memory_keeps_the_far_past_coarsely() {
    game(&Hashes::default())
        .setup(|ctx: &mut Ctx| {
            ctx.rewind.keep_seconds(10.0);
            ctx.rewind.memory_limit(1 << 20);
        })
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            if tick > 400 {
                let problem = ctx.rewind.problem().expect("one tick is more than that");
                assert!(problem.contains("limit") && ctx.rewind.bytes() == 0, "{problem}");
                return;
            }
            assert!(ctx.rewind.bytes() <= 1 << 20 && ctx.rewind.problem().is_none());
            if tick == 400 {
                let ticks = ctx.rewind.ticks().expect("it is on");
                assert!(*ticks.start() < 120 && *ticks.end() == 400, "{ticks:?}");
                ctx.rewind.memory_limit(1000);
            }
        })
        .run_headless(402);
}

/// One that isn't would keep every game that has it from going back.
#[test]
fn the_engines_own_components_can_be_copied() {
    let world = Game::new("t", 1, 1).run_headless(1);
    let all = (0..)
        .map_while(|i| world.component_at(i))
        .map(|id| world.component_info(id));
    let cannot: Vec<&str> = all.filter(|c| !c.can_snapshot()).map(|c| c.name()).collect();
    assert_eq!(cannot, Vec::<&str>::new(), "derive `Clone` for them");
}

/// "New" is what came since a frame system last ran, not what came back.
#[test]
fn a_frame_system_greets_nothing_twice() {
    let greeted = Arc::new(Mutex::new((0, 0)));
    let into = greeted.clone();
    let mut frames = 0;
    counting(1.0)
        .add(Phase::Frame, move |ctx: &mut Ctx| {
            frames += 1;
            let mut into = into.lock().expect("one thread");
            into.0 += ctx.world.query::<&Count>().filter::<Added<Count>>().count();
            into.1 += ctx.world.query::<&Count>().filter::<Changed<Count>>().count();
            if frames > 20 && frames < 25 {
                ctx.rewind.to(5);
            }
        })
        .run_headless(30);
    assert_eq!(
        *greeted.lock().expect("one thread"),
        (1, 30),
        "each frame shows a change"
    );
}

#[test]
fn a_dug_out_tile_and_a_looping_sound_come_back() {
    let world = game(&Hashes::default())
        .headless_frames(true)
        .setup(|ctx: &mut Ctx| {
            ctx.rewind.keep_seconds(1.0);
            let level = ctx.spawn_level("levels/meadow.tmx", Vec2::ZERO).expect("in assets");
            let hum = ctx.audio.create(8000, &[0.1; 800]);
            let stream = ctx
                .world
                .spawn((d2::Transform::default(), d2::AudioSource::looping(hum)));
            ctx.world.insert_resource((level, stream));
        })
        .sim_system(|ctx: &mut Ctx| {
            let (level, stream) = *ctx.world.resource::<(Entity, Entity)>();
            let tile = |ctx: &mut Ctx| ctx.level_tile(level, 0, ivec2(3, 2));
            let sound = |ctx: &Ctx| {
                ctx.world
                    .get::<d2::AudioSource>(stream)
                    .map(|s| s.playing().expect("it plays"))
            };
            let begun = ctx.world.get_resource::<Playing>().copied();
            match ctx.time.sim_tick() {
                5 if begun.is_none() => {
                    let playing = sound(ctx).expect("it is there");
                    ctx.world.insert_resource(playing);
                    assert!(tile(ctx).is_some());
                }
                6 if begun.is_some_and(|begun| Some(begun) != sound(ctx)) => {
                    assert!(tile(ctx).is_some(), "the hole is gone");
                    ctx.world.insert_resource(Shot(1));
                    ctx.quit();
                }
                10 => {
                    ctx.world.despawn(stream);
                    assert!(ctx.set_level_tile(level, 0, ivec2(3, 2), None));
                }
                20 => {
                    assert_eq!(tile(ctx), None);
                    ctx.rewind.to(5);
                }
                _ => assert!(ctx.time.sim_tick() < 20),
            }
        })
        .run_headless(100);
    assert!(world.get_resource::<Shot>().is_some(), "it came to the end");
}

/// Its UI stays as it is, like the screen's, though the entity goes back and
/// even when it was gone.
#[test]
fn a_panel_in_the_world_keeps_its_ui() {
    use ponko::d3::UiPanel;
    use ponko::ui::{UiId, UiLayout, UiWidget};
    #[derive(Clone, Copy)]
    struct Shop(Entity, UiId);

    let panel = |ctx: &mut Ctx, text: &str| {
        let (mut panel, model) = ctx.gfx.create_ui_panel(60, 40, vec2(1.0, 0.5));
        let label = panel.ui.add(UiWidget::Button, UiLayout::auto());
        panel.ui.set_text(label, text);
        Shop(ctx.world.spawn((Transform::at(Vec3::ZERO), model, panel)), label)
    };
    let shows = |world: &World, Shop(entity, label): Shop| {
        let panel = world.get::<UiPanel>(entity).expect("it is there");
        panel.ui.text(label).map(str::to_string)
    };
    let mut asked = 0;
    let world = Game::new("t", 1, 1)
        .setup(move |ctx| {
            ctx.rewind.keep_seconds(1.0);
            let shops = [panel(ctx, "Buy"), panel(ctx, "Sell")];
            ctx.world.insert_resource(shops);
        })
        .sim_system(move |ctx: &mut Ctx| {
            let [buy, sell] = *ctx.world.resource::<[Shop; 2]>();
            let tick = ctx.time.sim_tick();
            if asked == 0 {
                let at = ctx.world.get_mut::<Transform>(buy.0).expect("it is there");
                at.position.x = tick as f32;
            }
            match (tick, asked) {
                (10, 0) => {
                    let panel = ctx.world.get_mut::<UiPanel>(buy.0).expect("it is there");
                    panel.ui.set_text(buy.1, "Sold out");
                    ctx.world.despawn(sell.0);
                }
                (20, 0) => {
                    asked = 1;
                    ctx.rewind.to(5);
                }
                // Straight on, before anybody looked at them.
                (5, 1) => {
                    asked = 2;
                    ctx.rewind.to(3);
                }
                _ => {}
            }
        })
        .run_headless(40);
    let [buy, sell] = *world.resource::<[Shop; 2]>();
    assert_eq!(world.get::<Transform>(buy.0).expect("it is there").position.x, 2.0);
    assert_eq!(shows(&world, buy).as_deref(), Some("Sold out"));
    assert_eq!(shows(&world, sell).as_deref(), Some("Sell"));
}

#[test]
fn a_sequence_goes_back_to_the_step_it_was_at() {
    let seen = Hashes::default();
    let game = |back: bool| {
        let into = seen.clone();
        Game::new("rewind", 100, 100)
            .setup(|ctx: &mut Ctx| {
                ctx.rewind.keep_seconds(5.0);
                ctx.world.reflect::<Shot>();
                ctx.world
                    .spawn((d2::Transform::default(), ponko::hierarchy::EntityName::new("gate")));
                let scene = Sequence::new()
                    .wait(0.3)
                    .tween("gate", Tween::move_by(vec2(0.0, 50.0)).seconds(0.4))
                    .call(|ctx| _ = ctx.world.spawn((Shot(9),)))
                    .walk_to("gate", vec3(30.0, 50.0, 0.0), 60.0)
                    .wait(0.2);
                ctx.sequences.play("gate", &scene);
            })
            .sim_system(move |ctx: &mut Ctx| {
                let over = ctx.events.read::<SequenceDone>().len() as u32;
                let entry = (ctx.time.sim_tick(), world_hash(&ctx.world), over);
                let mut into = into.lock().expect("one thread");
                into.push(entry);
                // From the walk to the tween, from after the end to the wait.
                match into.len() {
                    55 if back => ctx.rewind.to(25),
                    140 if back => ctx.rewind.to(5),
                    _ => {}
                }
            })
    };
    game(false).run_headless(120);
    let once = ticks(&seen);
    assert_eq!(once.iter().map(|entry| entry.2).sum::<u32>(), 1, "it ends");
    game(true).run_headless(240);
    let again = ticks(&seen);
    for entry in again.iter().filter(|entry| entry.0 < 120) {
        assert_eq!(entry, &once[entry.0 as usize], "tick {}", entry.0);
    }
    assert_eq!(again.iter().map(|entry| entry.2).sum::<u32>(), 2, "it ended twice");
}
