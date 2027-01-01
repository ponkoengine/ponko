//! Timelines: things in the world animated by the keys of a file. Also with
//! `--features 3d,physics,physics3d`.

use ponko::assets::MemorySource;
use ponko::d2::Transform;
use ponko::hierarchy::EntityName;
use ponko::prelude::*;
use ponko::timeline::{CameraShot, KeyValue, Property, Timeline, Track, TrackKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a test does before each tick, with the number of ticks that are over.
type Each = Box<dyn FnMut(&mut Ctx, u64)>;

/// A game with these timelines, for `ticks` ticks.
fn run(ticks: u64, files: &[(&str, Value)], setup: impl Fn(&mut Ctx) + 'static, each: Each) -> World {
    let mut source = MemorySource::new("timelines");
    for (name, tracks) in files {
        let mut file = tracks.clone();
        file["format"] = "ponko-timeline".into();
        source = source.with(*name, file.to_string());
    }
    let mut each = each;
    Game::new("timelines", 640, 360)
        .headless_frames(true)
        .setup(move |ctx| ctx.assets.add_source(source.clone()))
        .add(Phase::Input, move |ctx: &mut Ctx| {
            let over = ctx.time.sim_tick();
            each(ctx, over);
        })
        .run_headless_with(ticks + 1, setup)
}

fn quiet() -> Each {
    Box::new(|_, _| {})
}

fn named(ctx: &mut Ctx, name: &str) -> Entity {
    named_in(&mut ctx.world, name)
}

fn named_in(world: &mut World, name: &str) -> Entity {
    let mut all = world.query::<(Entity, &EntityName)>();
    let found = all.iter().find(|(_, n)| n.as_str() == name);
    found.unwrap_or_else(|| panic!("no {name}")).0
}

fn at(world: &World, e: Entity) -> Vec2 {
    world.get::<Transform>(e).unwrap().position
}

#[derive(Debug, Clone, Default, PartialEq, Component, Serialize, Deserialize)]
struct Lamp {
    glow: f32,
    lit: bool,
    mood: String,
    place: Vec2,
}

/// A door of three parts, at `x`: what a prefab puts into the world.
fn door(ctx: &mut Ctx, x: f32) -> Entity {
    ctx.world.reflect::<Lamp>();
    let door = ctx
        .world
        .spawn((Transform::at(vec2(x, 0.0)), Timelines::new("open", "open.json")));
    let hinge = ctx.world.spawn((EntityName::new("Hinge"), Transform::default()));
    let lamp = ctx.world.spawn((
        EntityName::new("Lamp"),
        Transform::at(vec2(0.0, -20.0)),
        Lamp::default(),
    ));
    ctx.world.set_parent(hinge, door).unwrap();
    ctx.world.set_parent(lamp, door).unwrap();
    door
}

fn open() -> Value {
    json!({ "seconds": 1.0, "tracks": [
        { "part": "Hinge", "value": "rotation", "keys": [
            { "at": 0.0, "is": 0.0, "curve": "linear" }, { "at": 1.0, "is": 1.5 }] },
        { "part": "Lamp", "value": "Lamp.glow", "keys": [
            { "at": 0.5, "is": 0.0, "curve": "linear" }, { "at": 1.0, "is": 8.0 }] },
        { "part": "Lamp", "value": "Lamp.lit", "keys": [{ "at": 0.0, "is": false }, { "at": 0.5, "is": true }] },
        { "part": "Lamp", "value": "Lamp.mood", "keys": [{ "at": 0.0, "is": "asleep" }, { "at": 0.75, "is": "wide awake" }] },
        { "part": "Lamp", "value": "Lamp.place", "keys": [{ "at": 0.0, "is": [0, 0], "curve": "linear" }, { "at": 1.0, "is": [4, 8] }] },
        { "part": "Hinge", "events": [{ "at": 0.5, "name": "half open" }, { "at": 1.0, "name": "opened" }] }
    ] })
}

#[test]
fn one_file_opens_each_door_with_whatever_its_parts_are_made_of() {
    let setup = |ctx: &mut Ctx| {
        let (one, two, _) = (door(ctx, 0.0), door(ctx, 100.0), door(ctx, 200.0));
        ctx.world.play_timeline(one, "open");
        ctx.world.play_timeline(two, "open");
    };
    let mut heard: Vec<(u64, Entity, String)> = Vec::new();
    let each = Box::new(move |ctx: &mut Ctx, over: u64| {
        heard.extend(
            ctx.events
                .read::<TimelineEvent>()
                .iter()
                .map(|e| (over, e.entity, e.name.clone())),
        );
        let doors: Vec<Entity> = ctx
            .world
            .query::<(Entity, &Timelines)>()
            .iter()
            .map(|(e, _)| e)
            .collect();
        let part = |i: usize, name: &str| {
            ctx.world
                .children(doors[i])
                .find(|&e| ctx.world.get::<EntityName>(e).unwrap().as_str() == name)
        };
        let (hinge, lamp) = (part(1, "Hinge").unwrap(), part(1, "Lamp").unwrap());
        let lamp = ctx.world.get::<Lamp>(lamp).unwrap();
        let turned = ctx.world.get::<Transform>(hinge).unwrap().rotation;
        match over {
            30 => {
                assert!((turned - 0.75).abs() < 1e-3, "{turned}");
                assert_eq!((lamp.glow, lamp.lit, lamp.mood.as_str()), (0.0, true, "asleep"));
            }
            45 => {
                assert!((lamp.glow - 4.0).abs() < 1e-3 && lamp.mood == "wide awake", "{lamp:?}");
                assert!((lamp.place - vec2(3.0, 6.0)).length() < 1e-3, "{lamp:?}");
            }
            61 => {
                assert_eq!((turned, lamp.glow), (1.5, 8.0));
                assert!(!ctx.world.is_timeline_playing(doors[1], "open"));
                let third = ctx.world.get::<Transform>(part(2, "Hinge").unwrap()).unwrap();
                assert_eq!(third.rotation, 0.0, "nobody opened that one");
                let names: Vec<(u64, &str)> = heard.iter().map(|(at, _, name)| (*at, name.as_str())).collect();
                assert_eq!(
                    names,
                    [(30, "half open"), (30, "half open"), (60, "opened"), (60, "opened")]
                );
                assert!(heard.iter().any(|(_, e, _)| *e == hinge), "of the part of the track");
            }
            _ => {}
        }
    });
    run(61, &[("open.json", open())], setup, each);
}

/// 60 to the right in a second.
fn lift() -> Value {
    json!({ "seconds": 1.0, "tracks": [
        { "value": "position", "keys": [{ "at": 0, "is": [0, 0], "curve": "linear" }, { "at": 1, "is": [60, 0] }] }] })
}

#[test]
fn the_entity_itself_moves_from_where_it_stands_and_back() {
    let setup = |ctx: &mut Ctx| {
        for (name, x, turn) in [("A", 0.0, 0.0), ("B", 500.0, std::f32::consts::PI)] {
            let mut at = Transform::at(vec2(x, 10.0));
            at.rotation = turn;
            ctx.world
                .spawn((EntityName::new(name), at, Timelines::new("go", "lift.json")));
        }
    };
    let each = Box::new(|ctx: &mut Ctx, over: u64| {
        let (a, b) = (named(ctx, "A"), named(ctx, "B"));
        let x = |ctx: &Ctx, e| at(&ctx.world, e).x;
        match over {
            1 => [a, b].iter().for_each(|&e| ctx.world.play_timeline(e, "go")),
            31 => {
                assert!(
                    (x(ctx, a) - 30.0).abs() < 1e-3 && (x(ctx, b) - 470.0).abs() < 1e-3,
                    "B looks the other way"
                );
                // It turns round where it is.
                ctx.world.play_timeline_backwards(a, "go");
            }
            46 => assert!((x(ctx, a) - 15.0).abs() < 1e-3, "{}", x(ctx, a)),
            61 => {
                assert_eq!(x(ctx, a), 0.0);
                assert!((x(ctx, b) - 440.0).abs() < 1e-3);
                ctx.world.play_timeline_backwards(b, "go");
                // Somebody carries it away: it goes on from there.
                ctx.world.get_mut::<Transform>(a).unwrap().position = vec2(-100.0, 10.0);
                ctx.world.play_timeline(a, "go");
            }
            76 => {
                assert!((x(ctx, b) - 455.0).abs() < 1e-3, "{}", x(ctx, b));
                assert!((x(ctx, a) + 85.0).abs() < 1e-3, "{}", x(ctx, a));
            }
            121 => assert!((x(ctx, a) + 40.0).abs() < 1e-3 && (x(ctx, b) - 500.0).abs() < 1e-3),
            _ => {}
        }
    });
    run(121, &[("lift.json", lift())], setup, each);
}

#[test]
fn it_loops_changes_speed_and_is_looked_up_at_any_second() {
    let mut round = lift();
    round["loop"] = true.into();
    round["tracks"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "events": [{ "at": 0, "name": "start" }, { "at": 0.5, "name": "half" }] }));
    let mut heard = Vec::new();
    let each = Box::new(move |ctx: &mut Ctx, over: u64| {
        let e = named(ctx, "Saw");
        let x = at(&ctx.world, e).x;
        heard.extend(
            ctx.events
                .read::<TimelineEvent>()
                .iter()
                .map(|e| (over, e.name.clone())),
        );
        match over {
            45 => assert!((x - 45.0).abs() < 1e-3),
            90 => {
                assert!((x - 30.0).abs() < 1e-3, "{x}");
                ctx.world.set_timeline_speed(e, "saw.json", 2.0);
            }
            100 => {
                assert!((x - 50.0).abs() < 1e-3, "{x}");
                ctx.world.set_timeline_speed(e, "saw.json", 0.0);
            }
            110 => {
                assert!((x - 50.0).abs() < 1e-3, "it is held");
                ctx.world.seek_timeline(e, "saw.json", 0.25);
                assert_eq!(ctx.world.timeline_time(e, "saw.json"), Some(0.25));
            }
            111 => {
                assert!((x - 15.0).abs() < 1e-3, "{x}");
                let heard: Vec<(u64, &str)> = heard.iter().map(|(at, name)| (*at, name.as_str())).collect();
                assert_eq!(heard, [(1, "start"), (30, "half"), (60, "start"), (90, "half")]);
                ctx.world.stop_timeline(e, "saw.json");
                assert!(!ctx.world.is_timeline_playing(e, "saw.json"));
            }
            _ => {}
        }
    });
    let setup = |ctx: &mut Ctx| {
        let saw = ctx.world.spawn((EntityName::new("Saw"), Transform::default()));
        ctx.world.play_timeline(saw, "saw.json");
    };
    run(120, &[("saw.json", round)], setup, each);
}

#[test]
fn a_later_one_takes_over_what_both_change_and_only_that() {
    let still = json!({ "seconds": 0.5, "tracks": [{ "value": "position", "keys": [{ "at": 0, "is": [0, -8] }] }] });
    let mut both = lift();
    both["tracks"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "value": "scale", "keys": [
        { "at": 0, "is": 1, "curve": "linear" }, { "at": 1, "is": 3 }] }));
    let setup = |ctx: &mut Ctx| {
        let all = Timelines::new("go", "go.json").with("stand", "stand.json", PlayWhen::Asked);
        let e = ctx.world.spawn((EntityName::new("It"), Transform::default(), all));
        ctx.world.play_timeline(e, "go");
    };
    let each = Box::new(|ctx: &mut Ctx, over: u64| {
        let e = named(ctx, "It");
        let now = *ctx.world.get::<Transform>(e).unwrap();
        match over {
            30 => ctx.world.play_timeline(e, "stand"),
            45 => {
                assert_eq!(now.position, vec2(0.0, -8.0));
                assert!((now.scale.x - 2.5).abs() < 1e-3, "that goes on: {now:?}");
            }
            60 => assert_eq!((now.position, now.scale), (vec2(0.0, -8.0), Vec2::splat(3.0))),
            _ => {}
        }
    });
    run(60, &[("go.json", both), ("stand.json", still)], setup, each);
}

/// A scene with a camera, captions, events and a second timeline.
fn scene() -> Value {
    json!({ "seconds": 2.0, "tracks": [
        { "shots": [{ "at": 0.0, "from": "/Far" }, { "at": 0.5, "from": "/Near", "blend": 0.5, "ease": "linear" },
                    { "at": 1.5, "blend": 0.5, "ease": "linear" }] },
        { "captions": [{ "at": 0.5, "seconds": 0.5, "text": "Who is there?", "speaker": "Crab", "always": true }] },
        { "part": "/Gate", "timelines": [{ "at": 1.0, "play": "lift.json" }] },
        { "part": "/Gate", "value": "shown", "keys": [{ "at": 0, "is": false }, { "at": 1.0, "is": true }] },
        { "events": [{ "at": 1.0, "name": "thunder", "only_when_seen": true }, { "at": 1.9, "name": "save" }] }
    ] })
}

fn stage(ctx: &mut Ctx) {
    ctx.camera.zoom = 1.0;
    ctx.camera.look_at(vec2(0.0, 0.0));
    ctx.settings.set_captions(false);
    ctx.world.spawn((
        EntityName::new("Far"),
        Transform::at(vec2(1000.0, 0.0)),
        CameraShot::zoomed(4.0),
    ));
    ctx.world.spawn((
        EntityName::new("Near"),
        Transform::at(vec2(500.0, 100.0)),
        CameraShot::zoomed(1.0),
    ));
    ctx.world.spawn((EntityName::new("Gate"), Transform::default()));
    let play = Sequence::new().timeline("Stage", "scene").signal("over");
    ctx.world
        .spawn((EntityName::new("Stage"), Timelines::new("scene", "scene.json")));
    ctx.sequences.play("intro", &play);
}

#[test]
fn a_cutscene_has_the_camera_and_gives_it_back() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let files = [("scene.json", scene()), ("lift.json", lift())];
    let seen: Rc<RefCell<Vec<(Vec2, f32)>>> = Rc::default();
    let frames = seen.clone();
    let mut source = MemorySource::new("timelines");
    for (name, mut file) in files {
        file["format"] = "ponko-timeline".into();
        source = source.with(name, file.to_string());
    }
    let mut lines = Vec::new();
    let mut world = Game::new("scene", 640, 360)
        .headless_frames(true)
        .setup(move |ctx| ctx.assets.add_source(source.clone()))
        .sim_system(|ctx: &mut Ctx| {
            // The game's own camera never notices.
            assert_eq!((ctx.camera.center(), ctx.camera.zoom), (Vec2::ZERO, 1.0));
        })
        .add(Phase::Late, move |ctx: &mut Ctx| {
            frames.borrow_mut().push((ctx.camera.center(), ctx.camera.zoom));
            let line = ctx.captions().next().map(str::to_string);
            lines.push(line.is_some());
            if lines.len() == 130 {
                let up = lines.iter().filter(|&&up| up).count();
                assert!((29..=32).contains(&up), "half a second: {up}");
            }
        })
        .run_headless_with(130, stage);
    let seen = seen.borrow();
    let near = |i: usize, center: Vec2, zoom: f32| {
        let (c, z) = seen[i];
        assert!(
            (c - center).length() < 0.1 && (z - zoom).abs() < 0.01,
            "frame {i}: {c} {z}"
        );
    };
    near(0, vec2(1000.0, 0.0), 4.0);
    near(29, vec2(1000.0, 0.0), 4.0);
    near(44, vec2(750.0, 50.0), 2.0);
    near(60, vec2(500.0, 100.0), 1.0);
    near(104, vec2(250.0, 50.0), 1.0);
    near(125, Vec2::ZERO, 1.0);
    let gate = named_in(&mut world, "Gate");
    assert_eq!(at(&world, gate), vec2(60.0, 0.0));
}

#[test]
fn a_skipped_scene_leaves_the_world_as_if_it_had_played() {
    let mut told = Vec::new();
    let mut done = Vec::new();
    let each = Box::new(move |ctx: &mut Ctx, over: u64| {
        told.extend(ctx.events.read::<TimelineEvent>().iter().map(|e| e.name.clone()));
        done.extend(
            ctx.events
                .read::<TimelineDone>()
                .iter()
                .map(|d| (d.name.clone(), d.skipped)),
        );
        told.extend(ctx.events.read::<SequenceSignal>().iter().map(|s| s.name.clone()));
        if over == 40 {
            assert_eq!(ctx.captions().count(), 1);
            let gate = named(ctx, "Gate");
            assert!(ctx.world.is_hidden(gate));
            ctx.sequences.skip("intro");
        }
        if over == 45 {
            assert_eq!(told, ["save", "over"], "nobody saw the thunder");
            assert_eq!(done, [("scene".to_string(), true), ("lift.json".to_string(), true)]);
            assert_eq!(ctx.captions().count(), 0);
            assert_eq!(ctx.camera.center(), Vec2::ZERO);
            let gate = named(ctx, "Gate");
            assert!(!ctx.world.is_hidden(gate));
            assert_eq!(at(&ctx.world, gate), vec2(60.0, 0.0));
        }
    });
    run(45, &[("scene.json", scene()), ("lift.json", lift())], stage, each);
}

#[test]
fn a_saved_game_goes_on_in_the_middle() {
    let files = [("open.json", open()), ("lift.json", lift())];
    let setup = |ctx: &mut Ctx| {
        let door = door(ctx, 7.0);
        let all = ctx.world.get_mut::<Timelines>(door).unwrap();
        *all = all.clone().with("go", "lift.json", PlayWhen::Start);
        ctx.world.play_timeline(door, "open");
    };
    let half = run(29, &files, setup, quiet()).save().unwrap();
    let on = move |ctx: &mut Ctx| {
        ctx.world.reflect::<Lamp>();
        ctx.world.load(&half).unwrap();
    };
    let mut world = run(14, &files, on, quiet());
    let (door, _) = world.query::<(Entity, &Timelines)>().iter().next().unwrap();
    assert!((at(&world, door).x - 52.0).abs() < 1e-3, "{}", at(&world, door));
    let lamp = named_in(&mut world, "Lamp");
    assert!((world.get::<Lamp>(lamp).unwrap().glow - 4.0).abs() < 1e-3);
}

#[test]
fn on_an_entity_in_real_time_it_plays_as_fast_in_slow_motion() {
    let mut file = lift();
    file["format"] = "ponko-timeline".into();
    let source = MemorySource::new("timelines").with("lift.json", file.to_string());
    let mut world = Game::new("slow", 640, 360)
        .headless_frame_rate(60.0)
        .setup(move |ctx| ctx.assets.add_source(source.clone()))
        .run_headless_with(15, |ctx| {
            for name in ["Menu", "World"] {
                let e = ctx.world.spawn((EntityName::new(name), Transform::default()));
                if name == "Menu" {
                    ctx.world.insert(e, RealTime);
                }
                ctx.world.play_timeline(e, "lift.json");
            }
            ctx.time.set_speed(0.5);
        });
    let [menu, other] = ["Menu", "World"].map(|name| named_in(&mut world, name));
    let [menu, other] = [menu, other].map(|e| at(&world, e).x);
    assert!((menu - 2.0 * other).abs() < 2.5 && other > 10.0, "{menu} {other}");
}

#[test]
fn a_file_says_what_is_wrong_with_it() {
    let wrong = |tracks: Value| {
        let file = json!({ "format": "ponko-timeline", "seconds": 1, "tracks": tracks });
        Timeline::from_json(&file.to_string()).unwrap_err().to_string()
    };
    assert!(wrong(json!([{ "value": "positoin", "keys": [] }])).contains("did you mean `position`"));
    assert!(wrong(json!([{ "part": "Door" }])).contains("needs one of `value`"));
    assert!(wrong(json!([{ "sounds": [], "events": [] }])).contains("only one of"));
    assert!(wrong(json!([{ "keys": [] }])).contains("needs the `value`"));
    assert!(Timeline::from_json(r#"{ "format": "ponko-sheet", "seconds": 1 }"#).is_err());
    // And what is right comes back as it was.
    let mut file = scene();
    file["format"] = "ponko-timeline".into();
    let read = Timeline::from_json(&file.to_string()).unwrap();
    let again = serde_json::to_string(&read).unwrap();
    assert_eq!(Timeline::from_json(&again).unwrap(), read);
}

#[test]
fn a_track_without_its_part_or_field_leaves_the_others_alone() {
    let mut file = lift();
    let tracks = file["tracks"].as_array_mut().unwrap();
    tracks.insert(
        0,
        json!({ "part": "Nobody", "value": "position", "keys": [{ "at": 0, "is": [1, 1] }] }),
    );
    tracks.insert(0, json!({ "value": "Lamp.brightness", "keys": [{ "at": 0, "is": 1 }] }));
    let setup = |ctx: &mut Ctx| {
        let e = ctx.world.spawn((EntityName::new("It"), Transform::default()));
        ctx.world.play_timeline(e, "lift.json");
        ctx.world.play_timeline(e, "no such name");
        ctx.world.play_timeline(e, "no-such-file.json");
    };
    let mut world = run(60, &[("lift.json", file)], setup, quiet());
    let it = named_in(&mut world, "It");
    assert_eq!(at(&world, it), vec2(60.0, 0.0));
}

#[test]
fn a_timeline_can_be_made_in_code() {
    let keys = vec![
        ponko::timeline::Key::new(0.0, vec2(0.0, 0.0)),
        ponko::timeline::Key::new(1.0, vec2(8.0, 4.0)),
    ];
    let track = Track::new(
        "Lamp",
        TrackKind::Value {
            value: Property::Position,
            keys,
        },
    );
    let Some(KeyValue::Numbers(half)) = track.value_at(0.5) else {
        panic!()
    };
    assert_eq!(half.numbers(), [4.0, 2.0]);
}

#[cfg(feature = "physics")]
#[test]
fn a_door_opens_for_who_walks_up_to_it_and_shuts_behind_them() {
    use ponko::d2::{Character, Collider};
    let setup = |ctx: &mut Ctx| {
        let all = Timelines::default().with("open", "lift.json", PlayWhen::WhileTouched);
        let sensor = Collider::rect(vec2(80.0, 40.0)).sensor();
        ctx.world
            .spawn((EntityName::new("Door"), Transform::at(vec2(0.0, 0.0)), all));
        // The sensor stays where it is, the door is moved by the one it is on.
        let sensed = Timelines::default().with("open", "far.json", PlayWhen::WhileTouched);
        ctx.world
            .spawn((EntityName::new("Mat"), Transform::at(vec2(0.0, 0.0)), sensor, sensed));
        let hero = (Collider::rect(Vec2::splat(10.0)), Character::default());
        ctx.world.spawn((
            EntityName::new("Hero"),
            Transform::at(vec2(-100.0, 0.0)),
            hero.0,
            hero.1,
        ));
    };
    let far = json!({ "seconds": 0.5, "tracks": [
        { "part": "/Door", "value": "position", "keys": [{ "at": 0, "is": [0, 0] }, { "at": 0.5, "is": [0, -50] }] }] });
    let mut highest = 0.0f32;
    let each = Box::new(move |ctx: &mut Ctx, over: u64| {
        let (door, hero) = (named(ctx, "Door"), named(ctx, "Hero"));
        let x = if over < 60 { over as f32 * 2.0 - 100.0 } else { 20.0 };
        let x = if over > 150 {
            20.0 + (over - 150) as f32 * 3.0
        } else {
            x
        };
        ctx.world.get_mut::<Transform>(hero).unwrap().position = vec2(x, 0.0);
        let y = at(&ctx.world, door).y;
        highest = highest.min(y);
        match over {
            20 => assert_eq!(y, 0.0, "nobody is there"),
            100 => assert_eq!(y, -50.0),
            150 => assert_eq!(y, -50.0, "as long as they stand there"),
            240 => assert_eq!(y, 0.0),
            _ => {}
        }
    });
    let mut source = MemorySource::new("timelines");
    for (name, mut file) in [("lift.json", lift()), ("far.json", far)] {
        file["format"] = "ponko-timeline".into();
        source = source.with(name, file.to_string());
    }
    let mut each: Each = each;
    Game::new("door", 640, 360)
        .physics(Vec2::ZERO)
        .setup(move |ctx| ctx.assets.add_source(source.clone()))
        .add(Phase::Input, move |ctx: &mut Ctx| {
            let over = ctx.time.sim_tick();
            each(ctx, over);
        })
        .run_headless_with(241, setup);
}

#[test]
fn a_lever_goes_down_and_up_again() {
    use ponko::actions::InputEvent;
    use ponko::interact::{Usable, Uses};
    let setup = |ctx: &mut Ctx| {
        ctx.input
            .set_action("interact", Action::Button(vec![ButtonBinding::Key(Key::E)]));
        ctx.world.spawn((Transform::at(vec2(0.0, 10.0)), Uses::on("interact")));
        let all = Timelines::default().with("pull", "lever.json", PlayWhen::UsedInTurn);
        ctx.world
            .spawn((EntityName::new("Lever"), Transform::default(), Usable::new("Pull"), all));
    };
    let mut lever = lift();
    lever["tracks"][0]["value"] = "scale".into();
    let each = Box::new(|ctx: &mut Ctx, over: u64| {
        let lever = named(ctx, "Lever");
        let pressed = [10, 100, 230].contains(&over);
        if pressed || [12, 102, 232].contains(&over) {
            ctx.input.feed(InputEvent::Key(Key::E, pressed));
        }
        let x = ctx.world.get::<Transform>(lever).unwrap().scale.x;
        match over {
            5 => assert_eq!(x, 1.0),
            99 => assert_eq!(x, 60.0),
            200 => assert_eq!(x, 0.0),
            299 => assert_eq!(x, 60.0),
            _ => {}
        }
    });
    run(299, &[("lever.json", lever)], setup, each);
}

#[cfg(feature = "3d")]
mod three {
    use super::*;
    use ponko::d3;

    #[test]
    fn in_3d_it_turns_travels_and_takes_the_camera_along() {
        let turn = json!({ "seconds": 1.0, "tracks": [
            { "value": "position", "keys": [{ "at": 0, "is": [0, 0, 0], "curve": "linear" }, { "at": 1, "is": [0, 0, -10] }] },
            { "value": "rotation", "keys": [{ "at": 0, "is": 0, "curve": "linear" }, { "at": 1, "is": 1.0 }] },
            { "shots": [{ "at": 0, "from": "Eye" }] }] });
        let setup = |ctx: &mut Ctx| {
            ctx.scene3d.camera.position = vec3(0.0, 50.0, 0.0);
            let mut at = d3::Transform::at(vec3(5.0, 0.0, 0.0));
            at.rotation = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2);
            let car = ctx.world.spawn((EntityName::new("Car"), at));
            let eye = ctx.world.spawn((EntityName::new("Eye"), at, CameraShot::wide(0.5)));
            ctx.world.set_parent(eye, car).unwrap();
            ctx.world.play_timeline(car, "turn.json");
        };
        let mut shift = None;
        let each = Box::new(move |ctx: &mut Ctx, over: u64| {
            let car = named(ctx, "Car");
            let now = *ctx.world.get::<d3::Transform>(car).unwrap();
            let gone = shift.unwrap_or(Vec3::ZERO);
            // It looks to +X, so that is where it goes.
            let way = vec3(5.0 + over.min(60) as f32 / 6.0, 0.0, 0.0) - gone;
            assert!((now.position - way).length() < 1e-2, "{over}: {}", now.position);
            if over == 30 {
                // The world moves under it, half way.
                let delta = vec3(64.0, 0.0, 0.0);
                ponko::origin::shift(ctx, delta);
                shift = Some(delta);
            }
            if over == 65 {
                assert_eq!(
                    ctx.scene3d.camera.position + gone,
                    vec3(0.0, 50.0, 0.0),
                    "the game has its own back"
                );
            }
        });
        let mut seen = 0;
        let mut source = MemorySource::new("timelines");
        let mut file = turn;
        file["format"] = "ponko-timeline".into();
        source = source.with("turn.json", file.to_string());
        let mut each: Each = each;
        Game::new("car", 640, 360)
            .headless_frames(true)
            .setup(move |ctx| ctx.assets.add_source(source.clone()))
            .add(Phase::Input, move |ctx: &mut Ctx| {
                let over = ctx.time.sim_tick();
                each(ctx, over);
            })
            .add(Phase::Late, move |ctx: &mut Ctx| {
                seen += 1;
                let car = named(ctx, "Car");
                let car = ctx.world.get::<d3::Transform>(car).unwrap().position;
                if seen == 20 {
                    let camera = &ctx.scene3d.camera;
                    assert!((camera.position - car).length() < 1e-2, "{} {car}", camera.position);
                    assert_eq!(camera.fov_y, 0.5);
                }
            })
            .run_headless_with(66, setup);
    }
}

/// One second of silence.
#[cfg(feature = "audio")]
fn wav() -> Vec<u8> {
    let (rate, len) = (8000u32, 16_000u32);
    let mut out = b"RIFF".to_vec();
    out.extend((36 + len).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(len.to_le_bytes());
    out.resize(out.len() + len as usize, 0);
    out
}

#[cfg(feature = "audio")]
#[test]
fn a_sound_near_its_part_goes_along_and_ends_with_the_timeline() {
    use ponko::d2::AudioSource;
    let mut file = lift();
    file["format"] = "ponko-timeline".into();
    let creak = json!({ "sounds": [{ "at": 0.25, "file": "creak.wav", "volume": 0.5, "within": 200 }] });
    file["tracks"].as_array_mut().unwrap().push(creak);
    let source = MemorySource::new("timelines")
        .with("lift.json", file.to_string())
        .with("creak.wav", wav());
    Game::new("creak", 640, 360)
        .headless_frames(true)
        .setup(move |ctx| ctx.assets.add_source(source.clone()))
        .add(Phase::Input, |ctx: &mut Ctx| {
            let lift = named(ctx, "Lift");
            let mut sources = ctx.world.query::<(&Transform, &AudioSource)>();
            let from: Vec<f32> = sources.iter().map(|(at, _)| at.position.x).collect();
            match ctx.time.sim_tick() {
                10 => assert!(from.is_empty()),
                40 => {
                    assert_eq!(from.len(), 1);
                    assert!((from[0] - 40.0).abs() < 1.1, "{from:?}");
                    ctx.world.stop_timeline(lift, "lift.json");
                }
                45 => assert!(from.is_empty(), "it stopped with it"),
                _ => {}
            }
        })
        .run_headless_with(46, |ctx| {
            let lift = ctx.world.spawn((EntityName::new("Lift"), Transform::default()));
            ctx.world.play_timeline(lift, "lift.json");
        });
}
