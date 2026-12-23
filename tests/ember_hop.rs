//! The `ember_hop` reference platformer, played headlessly: running and
//! jumping on the level's colliders, sparks, the flare and stomping drips,
//! hazards, braziers that save and losses that load, the way out to the next
//! level and the end of a run, continuing a saved run, the progress file, the
//! camera, the input mapping (keys, gamepad and "any key" through headless
//! frames), and a whole run played by the autopilot. No window, no GPU.
//!
//! The tests drive the game's own plugin (`examples/ember_hop/game.rs`) with
//! a scripted player that writes the `Intent` before the rules run.
#![cfg(feature = "physics")]

#[path = "../examples/ember_hop/game.rs"]
mod game;

use game::fit2d;
use game::*;
use ponko::actions::InputEvent;
use ponko::d2::{Transform, Velocity};
use ponko::input::{Gamepad, GamepadAxis, GamepadButton};
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::tilemap::{LevelObject, LevelRoot, TileMap};
use std::path::PathBuf;

/// A fresh data folder for one test.
fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-ember-hop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

// ANCHOR: script
/// The game with its files in `dir` and `script` deciding, each tick before
/// the rules, what the player does.
fn scripted(dir: &std::path::Path, script: impl FnMut(&mut Ctx) + 'static) -> Game {
    Game::new("ember hop test", 960, 540)
        .data_dir(dir)
        .seed(SEED)
        .sim_system(script)
        .plugin(EmberHop)
}
// ANCHOR_END: script

fn hero(ctx: &mut Ctx) -> Option<(Entity, Vec2)> {
    ctx.world
        .query::<(Entity, &Transform, &Player)>()
        .iter()
        .next()
        .map(|(e, t, _)| (e, t.position))
}

fn hero_in(world: &mut World) -> Option<Vec2> {
    world
        .query::<(&Transform, &Player)>()
        .iter()
        .next()
        .map(|(t, _)| t.position)
}

/// Puts the hero at `at`, at rest (the body teleports there).
fn teleport(ctx: &mut Ctx, at: Vec2) {
    if let Some((e, _)) = hero(ctx) {
        ctx.world.get_mut::<Transform>(e).expect("a transform").position = at;
        ctx.world.get_mut::<Velocity>(e).expect("a velocity").linear = Vec2::ZERO;
    }
}

/// Where the first entity with component `T` is.
fn first<T: Component>(ctx: &mut Ctx) -> Option<Vec2> {
    ctx.world
        .query::<(&Transform, &T)>()
        .iter()
        .next()
        .map(|(t, _)| t.position)
}

fn intent(ctx: &mut Ctx) -> &mut Intent {
    ctx.world.resource_mut::<Intent>()
}

#[test]
fn the_game_starts_on_the_title_scene() {
    let dir = data_dir("title");
    let mut world = scripted(&dir, |_| {}).run_headless(2);
    assert_eq!(screen(&world), Screen::Title);
    // The title is a scene file: its sprites, a lit brazier and the embers.
    assert!(world.query::<&Sprite>().iter().count() > 20);
    assert_eq!(world.query::<&Checkpoint>().iter().count(), 1);
    assert_eq!(world.query::<&ponko::d2::ParticleEmitter>().iter().count(), 1);
    assert!(hero_in(&mut world).is_none(), "no hero on the title");
}

#[test]
fn a_level_spawns_from_its_file_with_autotiled_ground_prefabs_and_sensors() {
    let dir = data_dir("level");
    let mut world = scripted(&dir, |ctx| {
        if ctx.time.sim_tick() == 1 {
            new_run(ctx);
        }
    })
    .run_headless(3);
    assert_eq!(screen(&world), Screen::Playing);
    assert_eq!(world.resource::<CurrentLevel>().title, "The Mossy Hollow");
    assert_eq!(world.resource::<CurrentLevel>().size, vec2(64.0 * 16.0, 18.0 * 16.0));
    // Every spark of the file is a prefab with its component.
    let sparks = world.query::<&Spark>().iter().count();
    assert_eq!(sparks, 11);
    assert_eq!(world.resource::<Run>().level_total, 11);
    assert_eq!(world.query::<&Drip>().iter().count(), 3);
    assert_eq!(world.query::<&Checkpoint>().iter().count(), 1);
    // The way out is a prefab with children: the lantern and its embers.
    let parts = world
        .query::<(&Exit, &PrefabParts)>()
        .iter()
        .map(|(_, p)| p.0.len())
        .next();
    assert_eq!(parts, Some(2));
    // The ground is one rock tile in the file; autotiling picks the piece by
    // its neighbours (N 1, E 2, S 4, W 8). The start stands on open ground: the
    // cell under it has rock east, south and west but not north.
    let ground = world
        .query::<(&TileMap, &ponko::tilemap::LevelLayer)>()
        .iter()
        .find(|(_, l)| l.name == "Ground")
        .map(|(m, _)| m.clone())
        .expect("a ground layer");
    assert_eq!(ground.get(3, 15), Some(2 | 4 | 8));
    assert_eq!(ground.get(3, 16), Some(15), "inside the rock: all four neighbours");
    // Hazards are sensors.
    let hazards = world.query::<(&Hazard, &ponko::d2::Collider)>().iter().count();
    assert!(hazards >= 3, "{hazards} hazard sensors");
    assert!(world.query::<&LevelRoot>().iter().count() == 1);
}

#[test]
fn the_hero_runs_on_the_ground_and_faces_where_it_goes() {
    let dir = data_dir("run");
    let start = std::rc::Rc::new(std::cell::Cell::new(Vec2::ZERO));
    let seen = start.clone();
    let mut world = scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 10 {
            seen.set(hero(ctx).expect("a hero").1);
        }
        if (10..70).contains(&tick) {
            intent(ctx).move_x = 1.0;
        } else if (70..90).contains(&tick) {
            intent(ctx).move_x = -1.0;
        }
    })
    .run_headless(90);
    let start = start.get();
    let at = hero_in(&mut world).expect("a hero");
    assert!(at.x > start.x + 50.0, "ran right: {start} -> {at}");
    assert!((at.y - start.y).abs() < 1.0, "stayed on the ground: {start} -> {at}");
    let (player, scale, flipped) = world
        .query::<(&Player, &Transform, &Sprite)>()
        .iter()
        .map(|(p, t, s)| (p.clone(), t.scale.x, s.flip_x))
        .next()
        .unwrap();
    assert!(player.grounded);
    assert_eq!(player.facing, -1.0, "turned to run back left");
    assert!(flipped, "the sprite is mirrored");
    assert_eq!(scale, 1.0, "with a flip, not a negative scale");
}

/// Highest point of a jump held for `hold` ticks, and where it landed.
fn jump_height(name: &str, hold: u64) -> (f32, Vec2, Vec2, Tally) {
    let dir = data_dir(name);
    let top = std::rc::Rc::new(std::cell::Cell::new((f32::MAX, Vec2::ZERO)));
    let seen = top.clone();
    let mut world = scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 20 {
            let at = hero(ctx).unwrap().1;
            seen.set((f32::MAX, at));
            intent(ctx).jump = true;
        }
        intent(ctx).jump_held = (20..20 + hold).contains(&tick);
        if tick > 20
            && let Some((_, at)) = hero(ctx)
        {
            let (best, start) = seen.get();
            seen.set((best.min(at.y), start));
        }
    })
    .run_headless(120);
    let (best, start) = top.get();
    let tally = world.resource::<Tally>().clone();
    (start.y - best, start, hero_in(&mut world).unwrap(), tally)
}

#[test]
fn a_held_jump_clears_three_tiles_and_lands_again() {
    let (height, start, end, tally) = jump_height("jump", 60);
    assert_eq!(tally.jumps, 1);
    assert!(height > 48.0 && height < 60.0, "jumped {height} pixels");
    assert!(
        (end.y - start.y).abs() < 1.0,
        "landed where it started: {start} -> {end}"
    );
}

#[test]
fn letting_go_early_makes_a_short_hop() {
    let (high, ..) = jump_height("hop-high", 60);
    let (low, ..) = jump_height("hop-low", 3);
    assert!(low < high * 0.6, "a tap jumps {low}, a hold {high}");
}

#[test]
fn the_planks_are_climbed_from_below_and_dropped_through() {
    let dir = data_dir("planks");
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heights = seen.clone();
    scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        match tick {
            1 => {
                enter_level(ctx, 1);
                ctx.set_state(Screen::Playing);
            }
            // Under the planks, away from the brazier.
            5 => teleport(ctx, vec2(580.0, 152.0)),
            20 | 80 => intent(ctx).jump = true,
            140 | 200 => {
                intent(ctx).jump = true;
                intent(ctx).down = true;
            }
            _ => {}
        }
        intent(ctx).jump_held = (20..130).contains(&tick);
        if let Some((_, at)) = hero(ctx) {
            heights.borrow_mut().push((tick, at.y));
        }
    })
    .run_headless(260);
    let seen = seen.borrow();
    let y = |tick: u64| seen.iter().find(|(t, _)| *t == tick).expect("a hero").1;
    let ground = y(19);
    for (tick, up) in [(79, 32.0), (139, 64.0), (199, 32.0), (259, 0.0)] {
        assert!(
            (ground - y(tick) - up).abs() < 1.0,
            "tick {tick}: {} up",
            ground - y(tick)
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn touching_a_spark_collects_it() {
    let dir = data_dir("spark");
    let world = scripted(&dir, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            let spark = first::<Spark>(ctx).expect("a spark");
            teleport(ctx, spark);
        }
    })
    .run_headless(12);
    let run = world.resource::<Run>();
    assert_eq!((run.sparks, run.level_sparks), (1, 1));
    assert_eq!(run.level_total, 11);
}

#[test]
fn the_flare_burns_drips_close_by() {
    let dir = data_dir("flare");
    let mut world = scripted(&dir, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            let drip = first::<Drip>(ctx).expect("a drip");
            teleport(ctx, drip + vec2(-20.0, -8.0));
        }
        if tick == 7 {
            intent(ctx).flare = true;
        }
    })
    .run_headless(9);
    assert_eq!(world.resource::<Tally>().burned, 1);
    assert_eq!(world.query::<&Drip>().iter().count(), 2);
    assert_eq!(screen(&world), Screen::Playing, "the hero is fine");
}

#[test]
fn landing_on_a_drip_stomps_it_and_bounces() {
    let dir = data_dir("stomp");
    let world = scripted(&dir, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            let drip = first::<Drip>(ctx).expect("a drip");
            teleport(ctx, drip + vec2(0.0, -40.0));
            // Hold the drips still so the hero lands right on this one.
            for (_, d) in ctx.world.query::<(Entity, &mut Drip)>().iter() {
                d.speed = 0.0;
            }
        }
    })
    .run_headless(40);
    let tally = world.resource::<Tally>().clone();
    assert_eq!((tally.stomps, tally.burned), (1, 1));
    assert_eq!(screen(&world), Screen::Playing);
    assert_eq!(world.resource::<Run>().deaths, 0);
}

/// Every on-enter and on-exit of every screen, in order: `("enter", name)`.
type Changes = std::rc::Rc<std::cell::RefCell<Vec<(&'static str, &'static str)>>>;

/// `game` with on-enter and on-exit work on every screen that logs into the
/// returned list.
fn logging_screen_changes(mut game: Game) -> (Game, Changes) {
    let changes = Changes::default();
    let mut screens = vec![
        Screen::Title,
        Screen::Playing,
        Screen::Paused,
        Screen::Dying,
        Screen::Finished,
    ];
    screens.push(Screen::Transition { to: None });
    screens.extend((0..LEVELS.len()).map(|l| Screen::Transition { to: Some(l) }));
    for s in screens {
        let name = game::smoke::screen_name(s);
        let (enter, exit) = (changes.clone(), changes.clone());
        game = game
            .on_enter(s, move |_: &mut Ctx| enter.borrow_mut().push(("enter", name)))
            .on_exit(s, move |_: &mut Ctx| exit.borrow_mut().push(("exit", name)));
    }
    (game, changes)
}

#[test]
fn walking_into_a_drip_loses_the_hero_and_starts_the_level_again() {
    let dir = data_dir("drip");
    let start = std::rc::Rc::new(std::cell::Cell::new(Vec2::ZERO));
    let seen = start.clone();
    let mut world = scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
            seen.set(hero(ctx).unwrap().1);
        }
        if tick == 5 {
            let spark = first::<Spark>(ctx).unwrap();
            teleport(ctx, spark);
        }
        if tick == 10 {
            let drip = first::<Drip>(ctx).expect("a drip");
            teleport(ctx, drip + vec2(-2.0, 0.0));
        }
    })
    .run_headless(80);
    assert_eq!(screen(&world), Screen::Playing, "back after the loss");
    let run = world.resource::<Run>().clone();
    assert_eq!(run.deaths, 1);
    assert_eq!(
        (run.sparks, run.level_sparks),
        (0, 0),
        "the spark is back: the level's start was saved"
    );
    assert_eq!(world.query::<&Spark>().iter().count(), 11);
    assert_eq!(world.resource::<Tally>().loads, 1);
    let at = hero_in(&mut world).unwrap();
    assert!(at.distance(start.get()) < 2.0, "back at the start: {at}");
}

#[test]
fn a_loss_enters_dying_once_and_playing_once_after_the_delay() {
    let dir = data_dir("dying-once");
    let (game, changes) = logging_screen_changes(scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 10 {
            let drip = first::<Drip>(ctx).expect("a drip");
            teleport(ctx, drip + vec2(-2.0, 0.0));
        }
    }));
    // DEATH_DELAY is 0.8 s: about 48 ticks of the dying screen.
    let world = game.run_headless(80);
    assert_eq!(screen(&world), Screen::Playing, "back after the loss");
    assert_eq!(
        *changes.borrow(),
        [
            ("enter", "Title"),
            ("exit", "Title"),
            ("enter", "Playing"),
            ("exit", "Playing"),
            ("enter", "Dying"),
        ],
        "the dying screen's timer doesn't leave and enter it every tick; the \
         respawn loads the run's save, which brings the playing screen back \
         with the world (a load isn't a change: nothing is left or entered)"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn spikes_water_and_the_fall_are_hazards() {
    for (name, kind) in [("spikes", 0), ("water", 1), ("fall", 2)] {
        let dir = data_dir(name);
        let world = scripted(&dir, move |ctx| {
            let tick = ctx.time.sim_tick();
            if tick == 1 {
                new_run(ctx);
            }
            if tick == 5 {
                let at = match kind {
                    // The spike pit is the hazard below the brazier's floor.
                    0 | 1 => {
                        let hazards: Vec<LevelObject> = ctx
                            .world
                            .query::<&LevelObject>()
                            .iter()
                            .filter(|o| o.class == "Hazard")
                            .cloned()
                            .collect();
                        // Spikes are half a tile high, water three quarters.
                        let pick = hazards
                            .iter()
                            .find(|o| (o.size.y < 10.0) == (kind == 0))
                            .expect("a hazard of that kind");
                        pick.position
                    }
                    _ => vec2(16.0 * 11.0, ctx.world.resource::<CurrentLevel>().size.y + 48.0),
                };
                teleport(ctx, at);
            }
        })
        .run_headless(8);
        assert!(matches!(screen(&world), Screen::Dying), "{name}: {:?}", screen(&world));
    }
}

#[test]
fn a_lit_brazier_saves_the_run_and_a_loss_returns_there() {
    let dir = data_dir("brazier");
    let brazier = std::rc::Rc::new(std::cell::Cell::new(Vec2::ZERO));
    let seen = brazier.clone();
    let mut world = scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            // A spark before the brazier counts in the save.
            let spark = first::<Spark>(ctx).unwrap();
            teleport(ctx, spark);
        }
        if tick == 10 {
            let at = first::<Checkpoint>(ctx).unwrap();
            seen.set(at);
            teleport(ctx, at);
        }
        if tick == 20 {
            // One after it doesn't: it comes back.
            let at = seen.get();
            let spark = ctx
                .world
                .query::<(&Transform, &Spark)>()
                .iter()
                .map(|(t, _)| t.position)
                .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
                .unwrap();
            teleport(ctx, spark);
        }
        if tick == 30 {
            let drip = first::<Drip>(ctx).unwrap();
            teleport(ctx, drip);
        }
    })
    .run_headless(100);
    assert_eq!(screen(&world), Screen::Playing);
    let run = world.resource::<Run>().clone();
    assert_eq!(run.deaths, 1);
    assert_eq!(run.sparks, 1, "the spark collected before the brazier stays");
    assert!(run.time > 0.7, "the clock kept counting through the load: {}", run.time);
    let tally = world.resource::<Tally>().clone();
    assert_eq!((tally.checkpoints, tally.saves, tally.loads), (1, 2, 1));
    let lit: Vec<bool> = world.query::<&Checkpoint>().iter().map(|c| c.lit).collect();
    assert_eq!(lit, [true], "the brazier is still lit");
    let at = hero_in(&mut world).unwrap();
    assert!(at.distance(brazier.get()) < 4.0, "back at the brazier: {at}");
    // The save is the engine's world save, in the slot's file.
    let save: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("saves/run.json")).expect("a save slot")).unwrap();
    assert_eq!(save["format"], "ponko-world");
    assert_eq!(save["resources"]["Run"]["sparks"], 1);
    // It holds the hero and the prefab objects, not the level's tiles and
    // colliders (the engine leaves those out), and their animations.
    for e in save["entities"].as_array().unwrap() {
        let c = &e["components"];
        let ours = [
            "Player",
            "Spark",
            "Drip",
            "Checkpoint",
            "Exit",
            "Attached",
            "ParticleEmitter2D",
        ];
        assert!(
            ours.iter().any(|name| c.get(name).is_some()),
            "level geometry saved: {c}"
        );
        if c.get("Spark").is_some() || c.get("Player").is_some() {
            assert!(c.get("Animation").is_some(), "the animation is saved: {c}");
        }
    }
    // After the load: the level once, the lit brazier still burning.
    assert_eq!(world.query::<&LevelRoot>().iter().count(), 1);
    let brazier_frames: Vec<(u32, u32)> = world
        .query::<(&Checkpoint, &ponko::sheet::Animation)>()
        .iter()
        .map(|(_, a)| (a.first, a.frames))
        .collect();
    assert_eq!(
        brazier_frames,
        [(1, 2)],
        "the lit brazier's flames came back with the save"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_way_out_leads_to_the_next_level() {
    let dir = data_dir("exit");
    let mut world = scripted(&dir, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            let exit = first::<Exit>(ctx).unwrap();
            teleport(ctx, exit);
        }
    })
    .run_headless(12);
    assert!(matches!(screen(&world), Screen::Transition { to: Some(1), .. }));
    // Halfway through the fade the next level is there.
    let dir2 = data_dir("exit2");
    let mut world2 = scripted(&dir2, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            let exit = first::<Exit>(ctx).unwrap();
            teleport(ctx, exit);
        }
    })
    .run_headless(80);
    assert_eq!(screen(&world2), Screen::Playing);
    assert_eq!(world2.resource::<Run>().level, 1);
    assert_eq!(world2.resource::<CurrentLevel>().title, "The Dripping Deep");
    assert_eq!(world2.resource::<Tally>().levels_cleared, 1);
    assert_eq!(
        world2.query::<&LevelRoot>().iter().count(),
        1,
        "the first level is gone"
    );
    assert!(hero_in(&mut world2).is_some());
    let _ = hero_in(&mut world);
}

#[test]
fn clearing_the_last_level_records_the_run_and_deletes_its_save() {
    let dir = data_dir("finish");
    let world = scripted(&dir, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
            enter_level(ctx, 1);
        }
        if tick == 5 {
            let exit = first::<Exit>(ctx).unwrap();
            teleport(ctx, exit);
        }
    })
    .run_headless(80);
    assert_eq!(screen(&world), Screen::Finished);
    let progress = world.resource::<Progress>().clone();
    assert_eq!(progress.runs_finished, 1);
    assert!(progress.best_time.is_some());
    assert!(progress.last_new_best);
    let file: Progress =
        serde_json::from_slice(&std::fs::read(dir.join(PROGRESS_FILE)).expect("progress saved")).unwrap();
    assert_eq!(file.runs_finished, 1);
    assert!(!dir.join("saves/run.json").exists(), "the finished run's slot is gone");
    let lines = screen_lines(&world, &ponko::storage::Storage::in_folder(&dir));
    assert!(lines.iter().any(|l| l.text.contains("A new best")), "{lines:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn continue_picks_up_the_saved_run_from_the_title() {
    let dir = data_dir("continue");
    let brazier = std::rc::Rc::new(std::cell::Cell::new(Vec2::ZERO));
    let seen = brazier.clone();
    let mut world = scripted(&dir, move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 3 {
            intent(ctx).confirm = true;
        }
        if tick == 8 {
            let spark = first::<Spark>(ctx).unwrap();
            teleport(ctx, spark);
        }
        if tick == 14 {
            let at = first::<Checkpoint>(ctx).unwrap();
            seen.set(at);
            teleport(ctx, at);
        }
        if tick == 20 {
            intent(ctx).pause = true;
        }
        if tick == 22 {
            intent(ctx).back = true;
        }
        if tick == 24 {
            assert_eq!(screen(&ctx.world), Screen::Title);
            assert!(has_saved_run(&ctx.storage));
            intent(ctx).resume_run = true;
        }
    })
    .run_headless(30);
    assert_eq!(screen(&world), Screen::Playing);
    assert_eq!(world.resource::<Run>().sparks, 1);
    let at = hero_in(&mut world).unwrap();
    assert!(at.distance(brazier.get()) < 4.0, "continued at the brazier: {at}");
    assert_eq!(world.query::<&LevelRoot>().iter().count(), 1);
    assert_eq!(
        world.query::<&Exit>().iter().count(),
        1,
        "one way out, not the saved one and the file's"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_title_and_pause_text_fade_in_on_the_ui_clock() {
    let dir = data_dir("menu-motion");
    // Each tick: the screen whose text was drawn last frame, and how far
    // that text had come in.
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    scripted(&dir, move |ctx| {
        match ctx.time.sim_tick() {
            25 => new_run(ctx),
            50 => intent(ctx).pause = true,
            _ => {}
        }
        let fade = *ctx.world.resource::<MenuFade>();
        log.borrow_mut().push((fade.screen, fade.shown));
    })
    .headless_frames(true)
    .run_headless(90);
    let seen = seen.borrow();
    let text_of = |screen: Screen| -> Vec<f32> {
        let on = seen
            .iter()
            .filter(|s| s.0 == Some(screen))
            .map(|s| s.1)
            .collect::<Vec<_>>();
        assert!(!on.is_empty(), "{screen:?} was drawn");
        on
    };
    for screen in [Screen::Title, Screen::Paused] {
        let shown = text_of(screen);
        assert!(
            shown[0] < 1.0 && shown.iter().any(|&v| v > 0.0 && v < 1.0),
            "{screen:?}: {shown:?}"
        );
        assert!(
            shown.windows(2).all(|w| w[1] >= w[0]),
            "{screen:?} only comes in: {shown:?}"
        );
        assert_eq!(*shown.last().unwrap(), 1.0, "{screen:?} ends in place");
    }
}

#[test]
fn pausing_holds_the_physics_step() {
    let dir = data_dir("pause");
    let mut world = scripted(&dir, |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == 1 {
            new_run(ctx);
        }
        if tick == 5 {
            // In the air.
            let at = hero(ctx).unwrap().1;
            teleport(ctx, at + vec2(0.0, -40.0));
            intent(ctx).pause = true;
        }
    })
    .run_headless(60);
    assert_eq!(screen(&world), Screen::Paused);
    let at = hero_in(&mut world).unwrap();
    let level = world.resource::<CurrentLevel>().clone();
    let _ = level;
    let start = 14.0 * 16.0 + 8.0 - 40.0;
    assert!((at.y - start).abs() < 3.0, "still in the air: {at}");
}

#[test]
fn the_title_quits_on_escape() {
    let dir = data_dir("quit");
    let ticks = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = ticks.clone();
    scripted(&dir, move |ctx| {
        count.set(ctx.time.sim_tick());
        if ctx.time.sim_tick() == 3 {
            intent(ctx).pause = true;
        }
    })
    .run_headless(50);
    assert!(ticks.get() < 10, "quit after {} ticks", ticks.get());
}

#[test]
fn a_damaged_progress_file_is_set_aside() {
    let dir = data_dir("damaged");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PROGRESS_FILE), b"{ not json").unwrap();
    let world = scripted(&dir, |_| {}).run_headless(2);
    assert!(matches!(world.resource::<LoadStatus>(), LoadStatus::Recovered(_)));
    assert_eq!(std::fs::read(dir.join("progress.json.bad")).unwrap(), b"{ not json");
    let lines = screen_lines(&world, &ponko::storage::Storage::in_folder(&dir));
    assert!(lines.iter().any(|l| l.text.contains("damaged")), "{lines:?}");
    let _ = std::fs::remove_dir_all(dir);
}

// ANCHOR: input_test
#[test]
fn keys_and_gamepad_drive_the_hero_through_headless_frames() {
    let dir = data_dir("input");
    let pad = Gamepad::from_slot(0).unwrap();
    let key = |tick, key, down| (tick, InputEvent::Key(key, down));
    let mut scenario = InputScenario::new();
    for (tick, event) in [
        key(5, Key::Enter, true), // the title: a new run
        key(6, Key::Enter, false),
        key(20, Key::Right, true), // run right
        key(60, Key::Right, false),
        key(70, Key::Space, true), // jump
        key(90, Key::Space, false),
    ] {
        scenario = scenario.at(tick, event);
    }
    scenario = scenario
        .at(130, InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, -1.0)) // the stick: left
        .at(160, InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickX, 0.0))
        .at(170, InputEvent::GamepadButton(pad, GamepadButton::South, true)) // jump
        .at(175, InputEvent::GamepadButton(pad, GamepadButton::South, false))
        .at(220, InputEvent::GamepadButton(pad, GamepadButton::Start, true)) // pause
        .at(221, InputEvent::GamepadButton(pad, GamepadButton::Start, false))
        .duration(230);
    let track = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = track.clone();
    let (world, report) = Game::new("ember hop input", 960, 540)
        .data_dir(&dir)
        .seed(SEED)
        .headless_frames(true) // frames too: `read_input` and the camera run
        .plugin(EmberHop)
        .sim_system(move |ctx: &mut Ctx| {
            if let Some((_, at)) = hero(ctx) {
                log.borrow_mut().push((ctx.time.sim_tick(), at, ctx.camera.center()));
            }
        })
        .run_headless_scenario(scenario);
    report.assert_passed();
    let track = track.borrow();
    let at = |tick: u64| track.iter().find(|(t, ..)| *t == tick).map(|(_, p, _)| *p).unwrap();
    assert!(at(60).x > at(20).x + 40.0, "the keys ran right");
    assert!(at(80).y < at(69).y - 30.0, "Space jumped");
    assert!(at(160).x < at(130).x - 30.0, "the stick ran left");
    assert!(at(185).y < at(169).y - 20.0, "South jumped");
    assert_eq!(world.resource::<Tally>().jumps, 2);
    assert_eq!(screen(&world), Screen::Paused, "Start paused");
    // Near the level's left edge the camera stays inside the level.
    let half = vec2(WINDOW.x, WINDOW.y) / ZOOM / 2.0;
    for (_, _, c) in track.iter() {
        assert!(c.x >= half.x - 0.5 && c.y >= half.y - 0.5, "inside the level: {c}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
// ANCHOR_END: input_test

/// The same run by touch alone, as in a phone's browser: a tap on the
/// title starts, the on-screen stick runs, its buttons jump and pause.
#[test]
fn the_onscreen_controls_drive_the_hero_by_touch() {
    let dir = data_dir("touch");
    let track = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = track.clone();
    let world = Game::new("ember hop touch", 960, 540)
        .data_dir(&dir)
        .seed(SEED)
        .headless_frames(true)
        // The fingers, before the game reads its input.
        .add(Phase::Input, |ctx: &mut Ctx| {
            let stick = ctx.input.touch_control_center("move").expect("a stick");
            let jump = ctx.input.touch_control_center("jump").expect("a jump button");
            let pause = ctx.input.touch_control_center("pause").expect("a pause button");
            let feed = |ctx: &mut Ctx, event| ctx.input.feed(event);
            match ctx.time.sim_tick() {
                5 => {
                    // A tap on the title (not on a control) starts a run.
                    feed(ctx, InputEvent::touch_start(9, vec2(480.0, 200.0)));
                    feed(ctx, InputEvent::touch_end(9, vec2(480.0, 200.0)));
                }
                20 => feed(ctx, InputEvent::touch_start(1, stick)),
                21 => feed(ctx, InputEvent::touch_move(1, stick + vec2(200.0, 0.0))), // run right
                60 => feed(ctx, InputEvent::touch_end(1, stick + vec2(200.0, 0.0))),
                70 => feed(ctx, InputEvent::touch_start(2, jump)), // jump, held for height
                90 => feed(ctx, InputEvent::touch_end(2, jump)),
                130 => feed(ctx, InputEvent::touch_start(3, stick + vec2(-200.0, 10.0))), // off the stick: no run
                131 => feed(ctx, InputEvent::touch_end(3, stick + vec2(-200.0, 10.0))),
                132 => feed(ctx, InputEvent::touch_start(4, stick)),
                133 => feed(ctx, InputEvent::touch_move(4, stick + vec2(-200.0, 0.0))), // run left...
                170 => feed(ctx, InputEvent::touch_start(5, jump)),                     // ...and jump while running
                175 => feed(ctx, InputEvent::touch_end(5, jump)),
                178 => feed(ctx, InputEvent::touch_end(4, stick + vec2(-200.0, 0.0))),
                220 => feed(ctx, InputEvent::touch_start(6, pause)),
                221 => feed(ctx, InputEvent::touch_end(6, pause)),
                _ => {}
            }
        })
        .plugin(EmberHop)
        .sim_system(move |ctx: &mut Ctx| {
            if let Some((_, at)) = hero(ctx) {
                log.borrow_mut().push((ctx.time.sim_tick(), at));
            }
        })
        .run_headless(230);
    let track = track.borrow();
    let at = |tick: u64| track.iter().find(|(t, _)| *t == tick).map(|(_, p)| *p).unwrap();
    assert!(at(60).x > at(20).x + 40.0, "the stick ran right");
    assert!(at(80).y < at(69).y - 30.0, "the jump button jumped");
    assert!(at(170).x < at(133).x - 30.0, "the stick ran left");
    assert!(at(185).y < at(169).y - 20.0, "jumped while running");
    assert_eq!(world.resource::<Tally>().jumps, 2);
    assert_eq!(screen(&world), Screen::Paused, "the corner button paused");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_camera_follows_the_hero_and_stays_inside_the_level() {
    let dir = data_dir("camera");
    let track = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = track.clone();
    let world = Game::new("ember hop camera", 960, 540)
        .data_dir(&dir)
        .seed(SEED)
        .headless_frames(true) // the camera is a frame system
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            1 => new_run(ctx),
            10 => teleport(ctx, vec2(37.0 * 16.0, 12.0 * 16.0)), // mid-level
            70 => teleport(ctx, vec2(59.0 * 16.0, 12.0 * 16.0)), // the right end, before the way out
            _ => {}
        })
        .plugin(EmberHop)
        .sim_system(move |ctx: &mut Ctx| {
            if let Some((_, at)) = hero(ctx) {
                log.borrow_mut().push((ctx.time.sim_tick(), at, ctx.camera.center()));
            }
        })
        .run_headless(130);
    let track = track.borrow();
    let at = |tick: u64| *track.iter().find(|(t, ..)| *t == tick).unwrap();
    let (_, hero_mid, camera_mid) = at(60);
    assert!(
        (camera_mid.x - hero_mid.x).abs() < 32.0,
        "the camera eased to the hero: {camera_mid} for {hero_mid}"
    );
    let (_, hero_end, camera_end) = at(129);
    let size = world.resource::<CurrentLevel>().size;
    let half = vec2(WINDOW.x, WINDOW.y) / ZOOM / 2.0;
    assert!(
        (camera_end.x - (size.x - half.x)).abs() < 1.0,
        "stopped at the level's right edge: {camera_end}"
    );
    assert!(hero_end.x > camera_end.x, "the hero is right of the centre there");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn any_key_or_button_leaves_the_end_screen() {
    // `pressed_this_frame`: a key no action binds still counts.
    for (name, event) in [
        ("any-key", InputEvent::Key(Key::G, true)),
        (
            "any-button",
            InputEvent::GamepadButton(Gamepad::from_slot(0).unwrap(), GamepadButton::LeftBumper, true),
        ),
    ] {
        let dir = data_dir(name);
        let scenario = InputScenario::new().at(10, event).duration(14);
        let (world, report) = Game::new("ember hop any", 960, 540)
            .data_dir(&dir)
            .seed(SEED)
            .headless_frames(true)
            .plugin(EmberHop)
            .run_headless_scenario_with(scenario, |ctx| {
                ctx.set_state(Screen::Finished);
            });
        report.assert_passed();
        assert_eq!(screen(&world), Screen::Title, "{name}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn the_autopilot_plays_the_whole_game() {
    let dir = data_dir("autopilot");
    let (game, changes) = logging_screen_changes(game::smoke::smoke_game(
        Game::new("ember hop smoke", 960, 540).data_dir(&dir),
    ));
    let world = game.run_headless_with(game::smoke::MAX_TICKS + 1, |ctx| {
        game::smoke::setup_smoke(ctx, None, "test")
    });
    let smoke = world.resource::<game::smoke::Smoke>();
    let report = smoke.report();
    assert!(smoke.finished(), "{report:#?}");
    assert_eq!(report.levels_cleared, 2);
    assert_eq!(
        report.screens,
        [
            "Title",
            "Playing",
            "Transition",
            "Playing",
            "Paused",
            "Title",
            "Playing",
            "Transition",
            "Finished",
            "Title"
        ]
    );
    // On-enter work runs once per screen change, and nowhere else.
    // Continuing loads the run's save, which is on the playing screen: the
    // load brings it back with the world, without entering it.
    let entered: Vec<_> = changes
        .borrow()
        .iter()
        .filter(|c| c.0 == "enter")
        .map(|c| c.1)
        .collect();
    assert_eq!(
        entered,
        [
            "Title",
            "Playing",
            "Transition",
            "Playing",
            "Paused",
            "Title",
            "Transition",
            "Finished",
            "Title"
        ],
        "{:?}",
        changes.borrow()
    );
    let left: Vec<_> = changes.borrow().iter().filter(|c| c.0 == "exit").map(|c| c.1).collect();
    assert_eq!(
        left,
        [
            "Title",
            "Playing",
            "Transition",
            "Paused",
            "Playing",
            "Playing",
            "Transition",
            "Finished"
        ],
        "leaving the pause for the title leaves the play below it too"
    );
    assert!(report.loads >= 1, "continued the saved run");
    assert!(report.drips_burned >= 3);
    assert_eq!(report.runs_finished, 1);
    assert_eq!(report.asset_size, [128, 16]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_file_the_game_ships_is_in_the_content_notices() {
    let notices = include_str!("../examples/ember_hop/CONTENT-NOTICES.txt");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut stack = vec![root.join("ember_hop")];
    let mut files = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if !path.file_name().unwrap().to_string_lossy().starts_with('.') {
                files.push(path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    assert!(files.len() > 20, "{files:?}");
    for file in files {
        assert!(
            notices.contains(&format!("assets/{file}")),
            "{file} isn't in CONTENT-NOTICES.txt"
        );
    }
}

// ---- laid out for phones ---------------------------------------------------------

/// A phone's window and the insets its system reports: iPhone (the Dynamic
/// Island, the home bar) and Android (the camera cutout, the navigation
/// bar), upright and turned, as the mobile checks measured them.
const PHONES: [(&str, Vec2, ponko::window::SafeInsets); 4] = [
    ("iPhone upright", vec2(402.0, 874.0), insets(62.0, 0.0, 34.0, 0.0)),
    ("iPhone turned", vec2(874.0, 402.0), insets(0.0, 62.0, 21.0, 62.0)),
    ("Android upright", vec2(411.0, 914.0), insets(52.0, 0.0, 24.0, 0.0)),
    ("Android turned", vec2(914.0, 411.0), insets(0.0, 0.0, 24.0, 52.0)),
];

const fn insets(top: f32, right: f32, bottom: f32, left: f32) -> ponko::window::SafeInsets {
    ponko::window::SafeInsets {
        top,
        right,
        bottom,
        left,
    }
}

/// What the player sees in one frame.
#[derive(Debug, Clone)]
struct Seen {
    screen: Screen,
    window: Vec2,
    safe: Rect,
    /// The title scene's corners, in window pixels.
    title: Rect,
    /// The hero, in window pixels.
    hero: Option<Vec2>,
    text: Vec<fit2d::Placed>,
    /// The on-screen pause button, in window pixels, while it is up.
    pause: Option<Rect>,
    zoom: f32,
    position: Vec2,
}

/// The ticks the script below shows each screen on: the title, a run, the
/// pause, and the title again with the run saved.
const LAYOUT_TICKS: [u64; 4] = [40, 150, 190, 240];

/// Plays title → run → pause → title in a window `size` large with
/// `insets`, on a touch screen if `touch`, and looks at each screen.
fn play_laid_out(size: Vec2, insets: ponko::window::SafeInsets, touch: bool, scenario: InputScenario) -> Vec<Seen> {
    use std::cell::RefCell;
    use std::rc::Rc;
    static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = data_dir(&format!("layout-{run}"));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let (_, report) = Game::new("ember hop layout", size.x as u32, size.y as u32)
        .data_dir(&dir)
        .seed(SEED)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let intent = ctx.world.resource_mut::<Intent>();
            match tick {
                60 => intent.confirm = true,
                151 => intent.pause = true,
                191 => intent.back = true,
                _ => {}
            }
        })
        .plugin(EmberHop)
        .add(Phase::Late, move |ctx: &mut Ctx| {
            if !LAYOUT_TICKS.contains(&ctx.time.sim_tick()) {
                return;
            }
            let text = hud_text(ctx);
            let camera = ctx.camera;
            let hero = hero(ctx).map(|(_, at)| camera.world_to_screen(at));
            let pause = ctx
                .input
                .touch_controls_shown()
                .then(|| ctx.ui.find("touch.pause").and_then(|id| ctx.ui.rect(id)))
                .flatten()
                .filter(|r| r.size().x > 0.0);
            let seen = Seen {
                screen: screen(&ctx.world),
                window: ctx.window_size(),
                safe: ctx.window.safe_area(),
                title: Rect {
                    min: camera.world_to_screen(TITLE_VIEW.min),
                    max: camera.world_to_screen(TITLE_VIEW.max),
                },
                hero,
                text,
                pause,
                zoom: camera.zoom,
                position: camera.position,
            };
            log.borrow_mut().push(seen);
        })
        .setup(move |ctx: &mut Ctx| {
            ctx.window.feed_safe_insets(insets);
            ctx.input.set_touch_device(touch);
        })
        .run_headless_scenario(scenario.duration(LAYOUT_TICKS[3] + 1));
    report.assert_passed();
    let _ = std::fs::remove_dir_all(dir);
    seen.take()
}

fn within(outer: Rect, inner: Rect) -> bool {
    let slack = 0.5;
    inner.min.x >= outer.min.x - slack
        && inner.min.y >= outer.min.y - slack
        && inner.max.x <= outer.max.x + slack
        && inner.max.y <= outer.max.y + slack
}

/// Everything a phone shows is where it must be: on the title the whole
/// scene, in a run the hero; every line inside the safe area, readable, the
/// menus centred, the status line clear of the pause button, touch hints.
fn check_phone(name: &str, seen: &[Seen]) {
    let screens: Vec<Screen> = seen.iter().map(|s| s.screen).collect();
    assert_eq!(
        screens,
        [Screen::Title, Screen::Playing, Screen::Paused, Screen::Title],
        "{name}"
    );
    for s in seen {
        let what = format!("{name} {:?}", s.screen);
        let window = Rect::new(0.0, 0.0, s.window.x, s.window.y);
        if s.screen == Screen::Title {
            // The whole title scene, as large as fits, centred.
            assert!(within(window, s.title), "{what}: {:?}", s.title);
            let spans = (s.title.size() - s.window).abs().min_element();
            assert!(spans < 0.5, "{what}: {:?} fills the window one way", s.title);
            assert!((s.title.center() - s.window / 2.0).length() < 0.5, "{what}");
            // Upright there is room above the scene: the text is there, not on it.
            if s.window.y > s.window.x {
                for line in &s.text {
                    assert!(
                        line.rect().max.y <= s.title.min.y,
                        "{what}: {:?} over the scene",
                        line.text
                    );
                }
            }
        } else {
            let hero = s.hero.expect("a hero in a run");
            assert!(s.safe.contains(hero), "{what}: the hero at {hero}");
            assert!(s.pause.is_some(), "{what}: the pause button is up");
            assert!(
                s.text[0].text.starts_with("The Mossy Hollow"),
                "{what}: {:?}",
                s.text[0]
            );
        }
        assert!(!s.text.is_empty(), "{what}");
        for line in &s.text {
            assert!(line.text.is_empty() || line.size >= 8.0, "{what}: {:?}", line.text);
            assert!(
                within(s.safe, line.rect()),
                "{what}: {:?} at {:?}",
                line.text,
                line.rect()
            );
            if let Some(pause) = s.pause {
                assert!(
                    line.rect().max.x <= pause.min.x || line.rect().min.y >= pause.max.y,
                    "{what}: {:?} under the pause button {pause:?}",
                    line.text
                );
            }
            for key in ["Enter", "Esc", "Space", "arrows"] {
                assert!(!line.text.contains(key), "{what}: {:?}", line.text);
            }
        }
        let menu = if s.screen == Screen::Title {
            &s.text[..]
        } else {
            &s.text[1..]
        };
        for line in menu.iter().filter(|l| !l.text.is_empty()) {
            let middle = line.rect().center().x;
            assert!(
                (middle - s.safe.center().x).abs() < 0.5,
                "{what}: {:?} centred",
                line.text
            );
        }
    }
    let texts = |i: usize| seen[i].text.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    assert!(texts(0).contains(&"Tap: new run".to_string()), "{name}: {:?}", texts(0));
    assert!(
        texts(2).contains(&"Tap or II: resume".to_string()),
        "{name}: {:?}",
        texts(2)
    );
    assert!(
        texts(3).contains(&"Hold: continue the saved run".to_string()),
        "{name}: {:?}",
        texts(3)
    );
}

#[test]
fn on_a_phone_upright_and_turned_the_title_the_run_and_the_text_fit() {
    for (name, size, insets) in PHONES {
        let seen = play_laid_out(size, insets, true, InputScenario::new());
        check_phone(name, &seen);
    }
}

#[test]
fn the_layout_follows_the_safe_area_when_it_changes_without_a_restart() {
    // Upright, then the notch is on the left from the run on, as when the
    // phone turns: the layout is worked out every frame.
    let (_, size, upright) = PHONES[0];
    let left = insets(0.0, 0.0, 34.0, 62.0);
    let seen = play_laid_out(size, upright, true, InputScenario::new().safe_insets(80, left));
    let turned = Rect::new(62.0, 0.0, size.x - 62.0, size.y - 34.0);
    assert!(seen[0].text.iter().all(|l| l.at.y >= 62.0), "below the island first");
    for s in &seen[1..] {
        assert_eq!(s.safe, turned);
        for line in &s.text {
            assert!(within(turned, line.rect()), "{:?} at {:?}", line.text, line.rect());
        }
    }
    assert!(seen[1].text[0].at.x >= 62.0 + 14.0 - 0.5, "{:?}", seen[1].text[0]);
}

#[test]
fn the_desktop_window_is_laid_out_as_it_always_was() {
    let seen = play_laid_out(WINDOW, ponko::window::SafeInsets::NONE, false, InputScenario::new());
    // The title scene three times as large, its corner at the window's.
    assert_eq!((seen[0].zoom, seen[0].position), (ZOOM, Vec2::ZERO));
    assert_eq!(seen[0].title, Rect::new(0.0, 0.0, WINDOW.x, WINDOW.y));
    // The status line and the keys along the bottom, where and as large as
    // they were.
    let run = &seen[1].text;
    assert_eq!((run[0].at, run[0].size), (vec2(14.0, 10.0), 22.0));
    assert_eq!((run[1].at, run[1].size), (vec2(14.0, WINDOW.y - 26.0), 14.0));
    assert!(run[1].text.starts_with("Move: arrows"), "{:?}", run[1].text);
    // The title's lines at their sizes, centred, the block above the middle.
    let title = &seen[0].text;
    let sizes: Vec<f32> = title.iter().map(|l| l.size).collect();
    assert_eq!(sizes, [64.0, 24.0, 16.0, 22.0, 18.0]);
    let height: f32 = sizes.iter().map(|s| s * 1.4).sum();
    assert_eq!(title[0].at.y, (WINDOW.y - height) / 2.0 - 40.0);
    for line in title {
        assert!((line.at.x - (WINDOW.x - line.width) / 2.0).abs() < 1e-3, "{line:?}");
    }
}
