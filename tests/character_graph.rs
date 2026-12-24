//! 3D characters that move by an animation graph from a file.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::anim::{CharacterAnimator, GraphValue, Skeleton};
use ponko::assets::MemorySource;
use ponko::prelude::*;

const HERO: &str = "shard_grove/warden.glb";

/// Stands and walks by its speed, and jumps from anywhere.
const MOVES: &str = r#"{
    "format": "ponko-graph",
    "character": "shard_grove/warden.glb",
    "parameters": [
        { "name": "speed", "float": 0, "range": [0, 6], "from": "speed" },
        { "name": "jump", "trigger": false }
    ],
    "states": [
        { "name": "ground", "blend1d": { "parameter": "speed", "clips": [[0, "idle"], [2, "walk"]] } },
        { "name": "jump", "clip": "pulse", "loop": false }
    ],
    "transitions": [
        { "to": "jump", "when": [{ "trigger": "jump" }], "duration": 0.1 },
        { "from": "jump", "to": "ground", "exit_time": 0.9, "duration": 0.1 }
    ],
    "layout": { "ground": [40, 40], "jump": [240, 40] }
}"#;

/// Runs `ticks` of a game with a character that has `graph`: `script` says
/// where it is and what it is told.
fn run(ticks: u64, graph: &'static str, script: fn(&mut Ctx, Entity, u64)) -> World {
    Game::new("character graph", 1, 1)
        .headless_frames(true)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let hero = ctx.world.query::<(Entity, &CharacterAnimator)>().iter().next().map(|(e, _)| e);
            script(ctx, hero.expect("it was spawned"), tick);
        })
        .run_headless_with(ticks, move |ctx| {
            ctx.assets.add_source(MemorySource::new("graphs").with("moves.json", graph));
            let hero = CharacterAnimator::new(HERO).with_graph("moves.json");
            ctx.world.spawn((d3::Transform::default(), hero));
        })
}

fn animator<R>(world: &mut World, with: impl FnOnce(&mut CharacterAnimator) -> R) -> R {
    let mut all = world.query::<&mut CharacterAnimator>();
    with(all.iter_mut().next().expect("there is one"))
}

fn state(world: &mut World) -> String {
    animator(world, |a| a.state().unwrap_or("none").to_string())
}

#[test]
fn a_character_walks_by_how_fast_it_moves_and_jumps_when_told() {
    let mut world = run(90, MOVES, |ctx, hero, tick| {
        ctx.world.get_mut::<d3::Transform>(hero).unwrap().position.x += 3.0 / 60.0;
        let (state, speed) = animator(&mut ctx.world, |a| {
            if tick == 40 {
                a.fire("jump");
            }
            (a.state().map(str::to_string), a.value("speed"))
        });
        match tick {
            38 => {
                assert_eq!(state.as_deref(), Some("ground"));
                let Some(GraphValue::Number(speed)) = speed else { panic!("it has a speed") };
                assert!((speed - 3.0).abs() < 0.2, "{speed}");
            }
            44 => assert_eq!(state.as_deref(), Some("jump")),
            _ => {}
        }
    });
    // Nobody asks for another jump: the one it was told is used up.
    let mut later = run(200, MOVES, |ctx, _, tick| {
        if tick == 5 {
            animator(&mut ctx.world, |a| a.fire("jump"));
        }
    });
    assert_eq!(state(&mut later), "ground");
    assert_eq!(animator(&mut world, |a| a.missing().count()), 0);
}

#[test]
fn a_clip_it_lacks_is_named_and_leaves_the_pose_it_had() {
    const LOST: &str = r#"{
        "format": "ponko-graph",
        "parameters": [{ "name": "go", "bool": false }],
        "states": [{ "name": "stand", "clip": "idle" }, { "name": "run", "clip": "wlak" }],
        "transitions": [{ "from": "stand", "to": "run", "when": [{ "bool": ["go", true] }] }]
    }"#;
    let turned = |world: &mut World| {
        let mut all = world.query::<&Skeleton>();
        let skeleton = all.iter_mut().next().expect("it has one");
        let rest = skeleton.joints().iter().map(|j| j.rest.rotation);
        let away = rest.zip(&skeleton.pose.local).map(|(rest, now)| rest.angle_between(now.rotation));
        away.fold(0.0, f32::max)
    };
    let mut world = run(60, LOST, |ctx, _, tick| {
        if tick == 30 {
            animator(&mut ctx.world, |a| a.set("go", true));
        }
    });
    assert_eq!(state(&mut world), "run");
    let missing: Vec<String> = animator(&mut world, |a| a.missing().map(str::to_string).collect());
    assert_eq!(missing, ["the state \"run\" plays \"wlak\" (did you mean \"walk\"?)"]);
    assert!(turned(&mut world) > 0.05, "it doesn't stand in the pose it was made in");
}

#[test]
fn a_changed_graph_is_taken_in_and_a_broken_one_is_not() {
    let mut world = run(60, MOVES, |ctx, _, tick| {
        let with = |ctx: &mut Ctx, text: &str| {
            let source = MemorySource::new("graphs").with("moves.json", text);
            ctx.assets.add_source(source);
            ctx.reload_graph("moves.json").map_err(|e| e.to_string())
        };
        match tick {
            20 => {
                let error = with(ctx, &MOVES.replace("\"to\": \"ground\"", "\"to\": \"grund\"")).unwrap_err();
                assert!(error.contains("grund"), "{error}");
            }
            22 => assert_eq!(state(&mut ctx.world), "ground", "the good one goes on"),
            30 => with(ctx, &MOVES.replace("ground", "on foot")).unwrap(),
            _ => {}
        }
    });
    assert_eq!(state(&mut world), "on foot");
}

#[test]
fn a_saved_character_has_its_graph_and_values_again() {
    let mut world = run(30, MOVES, |ctx, _, tick| {
        if tick == 1 {
            animator(&mut ctx.world, |a| {
                a.follow_movement(false);
                a.set("speed", 1.5);
            });
        }
    });
    let saved = world.save().unwrap();
    let text = saved.to_string();
    assert!(text.contains("moves.json") && text.contains("1.5"), "{text}");
    let mut again = World::new();
    again.load(&saved).unwrap();
    animator(&mut again, |a| assert_eq!(a.graph(), Some("moves.json")));
}
