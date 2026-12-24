//! The `coin_dash` reference game, played headlessly: the title screen, rounds,
//! pause, the result screen, saved progress (including a missing or damaged
//! save file) and the input mapping, with no window and no GPU. The tests drive
//! the game's own systems (`examples/coin_dash/game.rs`) with a scripted player
//! or with scheduled raw key presses.

#[path = "../examples/coin_dash/game.rs"]
mod game;

use game::smoke::{press, steer};
use game::*;
#[allow(unused_imports)]
use ponko::actions::InputEvent;
#[allow(unused_imports)]
use ponko::d2::Transform as Transform2D;
#[allow(unused_imports)]
use ponko::input::{Gamepad, GamepadAxis, GamepadButton, Input};
use ponko::prelude::*;
#[allow(unused_imports)]
use ponko::scenario::InputScenario;
use ponko::state::State;
#[allow(unused_imports)]
use ponko::ui::UiInput;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// The sim runs at the default 60 Hz: ticks per second, for readable run lengths.
const HZ: u64 = 60;

// ANCHOR: script
/// The game with `f` as its player: a system that runs before the rules in
/// every tick and presses keys (`press`) and moves the stick (`steer`).
fn script(f: impl FnMut(&mut Ctx) + 'static) -> Game {
    script_saving(None, f)
}

/// [`script`] with progress kept at `save` (the game's storage is that
/// file's folder, and the settings go beside it). The game's plugin is added
/// unchanged, after the scripted player.
fn script_saving(save: Option<PathBuf>, f: impl FnMut(&mut Ctx) + 'static) -> Game {
    let game = Game::new("coin dash test", 800, 600);
    let game = match save.as_deref() {
        Some(path) => game.data_dir(folder_of(path)),
        None => game,
    };
    game.seed(SEED).sim_system(f).plugin(CoinDash)
}

/// The storage folder of a progress file at `path`.
fn folder_of(path: &std::path::Path) -> PathBuf {
    path.parent().expect("a progress file in a folder").to_path_buf()
}

/// Storage holding the progress file at `path`, as the game sees it.
fn storage_of(path: &std::path::Path) -> ponko::storage::Storage {
    ponko::storage::Storage::in_folder(folder_of(path))
}
// ANCHOR_END: script

/// For a [`script`]ed game: nothing more at startup, so it begins on the
/// title screen.
fn on_title(_: &mut Ctx) {}

/// For a [`script`]ed game: skips the title screen, round 1 runs from the first tick.
fn first_round(ctx: &mut Ctx) {
    ctx.set_state(Screen::Playing);
}

/// The game's startup alone, for tests that call its systems by hand in a
/// game without them: every layer's `setup`, in the plugin's order.
fn setup_with(ctx: &mut Ctx, save: Option<PathBuf>) {
    if let Some(path) = save {
        ctx.storage = storage_of(&path);
    }
    // The state `Rules` gives a game; these games have no ticks to enter it.
    ctx.world.insert_resource(State::new(Screen::Title));
    PlayerInput.setup(ctx);
    SettingsScreen.setup(ctx);
    Rules.setup(ctx);
    Drawing.setup(ctx);
}

/// [`setup_with`] nothing saved, then round 1 already running.
fn setup_playing(ctx: &mut Ctx) {
    setup_with(ctx, None);
    ctx.world.insert_resource(State::new(Screen::Playing));
    new_round(ctx);
}

fn player_and_coins(ctx: &mut Ctx) -> (Vec2, Vec<Vec2>) {
    let mut player = Vec2::ZERO;
    for (t, _) in ctx.world.query::<(&Transform2D, &Player)>().iter() {
        player = t.position;
    }
    let coins = ctx
        .world
        .query::<(&Transform2D, &Coin)>()
        .iter()
        .map(|(t, _)| t.position)
        .collect();
    (player, coins)
}

// ANCHOR: chase
/// Walks straight to the nearest coin.
fn chase_nearest_coin(ctx: &mut Ctx) {
    let (player, coins) = player_and_coins(ctx);
    let nearest = coins
        .into_iter()
        .min_by(|a, b| a.distance(player).total_cmp(&b.distance(player)));
    let direction = nearest.map_or(Vec2::ZERO, |c| (c - player).normalize_or_zero());
    steer(ctx, direction);
}
// ANCHOR_END: chase

fn coin_layout(world: &mut World) -> Vec<Vec2> {
    let mut coins: Vec<Vec2> = world
        .query::<(&Transform2D, &Coin)>()
        .iter()
        .map(|(t, _)| t.position)
        .collect();
    coins.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    coins
}

/// A fresh, empty folder for one test's save file (under the system temp dir).
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-coin-dash-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Plays round 1 to a win (chasing coins) with progress kept in `save`.
fn win_a_round(save: &std::path::Path) -> World {
    let save = save.to_path_buf();
    script_saving(Some(save), chase_nearest_coin).run_headless_with(ROUND_SECONDS as u64 * HZ, first_round)
}

/// Starts on the title screen with progress in `save`, runs `ticks`, returns the world.
fn open_game(save: Option<PathBuf>, ticks: u64) -> World {
    script_saving(save, |_| {}).run_headless_with(ticks, on_title)
}

// ---- Rounds -----------------------------------------------------------------

// ANCHOR: win
#[test]
fn collecting_every_coin_wins_the_round() {
    let mut world = script(chase_nearest_coin).run_headless_with(ROUND_SECONDS as u64 * HZ, first_round);
    let round = world.resource::<Round>().clone();
    assert_eq!(screen(&world), Screen::Result(Outcome::Won));
    assert_eq!((round.collected, round.number), (COINS, 1));
    assert!(round.time_left > 0.0, "won with time to spare, got {}", round.time_left);
    assert_eq!(world.query::<&Coin>().iter().count(), 0);
}
// ANCHOR_END: win

#[test]
fn a_finished_round_stays_finished_until_the_player_moves_on() {
    let mut frozen = None;
    let mut world = script(move |ctx| {
        chase_nearest_coin(ctx);
        // Once won, keep "walking" and let the clock run: nothing may change.
        if matches!(screen(&ctx.world), Screen::Result(_)) {
            let round = ctx.world.resource::<Round>().clone();
            let seen = (round.collected, round.time_left);
            assert_eq!(*frozen.get_or_insert(seen), seen, "state changed after winning");
        }
    })
    .run_headless_with(ROUND_SECONDS as u64 * HZ, first_round);
    assert_eq!(screen(&world), Screen::Result(Outcome::Won));
    assert_eq!(world.query::<&Player>().iter().count(), 1);
}

#[test]
fn running_out_of_time_loses_the_round() {
    let ticks = ROUND_SECONDS as u64 * HZ + 10; // a few spare ticks for rounding
    let world = script(|_| {}).run_headless_with(ticks, first_round);
    let round = world.resource::<Round>();
    assert_eq!(screen(&world), Screen::Result(Outcome::Lost));
    assert_eq!((round.collected, round.time_left), (0, 0.0));
}

/// Plays one round with `play`, asks for a new round on the first tick the
/// result screen shows, and stops on that tick.
fn restart_when_over(mut play: impl FnMut(&mut Ctx) + 'static) -> impl FnMut(&mut Ctx) + 'static {
    move |ctx| {
        if screen(&ctx.world) == Screen::Playing {
            play(ctx);
        } else {
            press(ctx, Key::Enter);
            ctx.quit(); // the tick still finishes, so `rules` handles it
        }
    }
}

fn assert_fresh_round(world: &mut World, number: u32) {
    let round = world.resource::<Round>().clone();
    assert_eq!(screen(world), Screen::Playing);
    assert_eq!((round.number, round.collected, round.new_best), (number, 0, false));
    assert_eq!(round.time_left, ROUND_SECONDS);
    assert_eq!(world.query::<&Coin>().iter().count(), COINS);
    let players: Vec<Vec2> = world
        .query::<(&Transform2D, &Player)>()
        .iter()
        .map(|(t, _)| t.position)
        .collect();
    assert_eq!(players, [ARENA / 2.0], "one player, back in the middle");
}

#[test]
fn playing_again_after_a_win_starts_a_fresh_round() {
    let mut world =
        script(restart_when_over(chase_nearest_coin)).run_headless_with(2 * ROUND_SECONDS as u64 * HZ, first_round);
    assert_fresh_round(&mut world, 2);
}

#[test]
fn playing_again_after_a_loss_starts_a_fresh_round() {
    let mut world = script(restart_when_over(|_| {})).run_headless_with(2 * ROUND_SECONDS as u64 * HZ, first_round);
    assert_fresh_round(&mut world, 2);
}

#[test]
fn restart_works_in_the_middle_of_a_round_too() {
    let taken_before_restart = Rc::new(Cell::new(0));
    let seen = taken_before_restart.clone();
    let mut world = script(move |ctx| {
        chase_nearest_coin(ctx);
        if ctx.time.sim_tick() == 2 * HZ {
            seen.set(ctx.world.resource::<Round>().collected);
            press(ctx, Key::R);
            ctx.quit();
        }
    })
    .run_headless_with(10 * HZ, first_round);
    assert!(taken_before_restart.get() > 0, "the round was under way");
    assert_fresh_round(&mut world, 2);
}

#[test]
fn the_next_round_can_be_won_too() {
    // Win, play again, win again: the whole loop twice.
    let mut world = script(move |ctx| {
        if matches!(screen(&ctx.world), Screen::Result(_)) && ctx.world.resource::<Round>().number == 1 {
            press(ctx, Key::Enter);
        }
        chase_nearest_coin(ctx);
    })
    .run_headless_with(2 * ROUND_SECONDS as u64 * HZ, first_round);
    let round = world.resource::<Round>().clone();
    assert_eq!(
        (screen(&world), round.number, round.collected),
        (Screen::Result(Outcome::Won), 2, COINS)
    );
    assert_eq!(world.query::<&Coin>().iter().count(), 0);
}

#[test]
fn rounds_are_reproducible_and_each_round_has_its_own_layout() {
    // Round 1 starts with the first tick.
    let layout_after = |ticks| coin_layout(&mut script(|_| {}).run_headless_with(ticks, first_round));
    assert_eq!(layout_after(1), layout_after(1), "same seed, same coins");
    assert_eq!(layout_after(1).len(), COINS);

    // Same inputs on both runs: identical games, tick for tick.
    let play =
        || script(restart_when_over(chase_nearest_coin)).run_headless_with(2 * ROUND_SECONDS as u64 * HZ, first_round);
    let (mut a, mut b) = (play(), play());
    assert_eq!(coin_layout(&mut a), coin_layout(&mut b));
    assert_eq!(a.resource::<Round>().time_left, b.resource::<Round>().time_left);

    // Round 2 is not round 1 again.
    assert_ne!(layout_after(1), coin_layout(&mut a));
}

#[test]
fn the_player_stays_in_the_arena_and_diagonals_are_not_faster() {
    let ticks = HZ; // one second
    let mut world = script(|ctx| steer(ctx, vec2(1.0, 1.0))).run_headless_with(1, first_round);
    let moved = world
        .query::<(&Transform2D, &Player)>()
        .iter()
        .next()
        .unwrap()
        .0
        .position
        - ARENA / 2.0;
    let one_tick = SPEED / HZ as f32;
    assert!(
        (moved.length() - one_tick).abs() < 1e-3,
        "moved {moved}, expected length {one_tick}"
    );

    let mut world = script(|ctx| steer(ctx, vec2(1.0, 1.0))).run_headless_with(ticks * 10, first_round);
    let at = world
        .query::<(&Transform2D, &Player)>()
        .iter()
        .next()
        .unwrap()
        .0
        .position;
    assert_eq!(at, ARENA, "pinned in the bottom-right corner");
}

// ---- Title, pause and result screens ----------------------------------------

#[test]
fn the_game_starts_on_an_empty_title_screen_that_ignores_movement() {
    let world = script(|ctx| steer(ctx, vec2(1.0, 0.0))).run_headless_with(2 * HZ, on_title);
    assert_eq!(screen(&world), Screen::Title);
    assert_eq!(world.resource::<Round>().number, 0);
    assert!(world.is_empty(), "no player and no coins before the first round");
}

#[test]
fn confirm_on_the_title_screen_starts_round_one() {
    let mut world = script(|ctx| {
        if ctx.time.sim_tick() == 3 {
            press(ctx, Key::Enter);
            ctx.quit();
        }
    })
    .run_headless_with(10, on_title);
    assert_fresh_round(&mut world, 1);
}

#[test]
fn restart_and_pause_do_not_start_a_round_from_the_title_screen() {
    let world = script(|ctx| {
        press(ctx, Key::R);
        steer(ctx, vec2(1.0, 1.0));
    })
    .run_headless_with(5, on_title);
    assert_eq!(screen(&world), Screen::Title);
}

#[test]
fn pause_or_back_on_the_title_screen_quits_the_game() {
    for key in [Key::Escape, Key::Q] {
        let ticks = Rc::new(Cell::new(0));
        let counted = ticks.clone();
        script(move |ctx| {
            counted.set(counted.get() + 1);
            if ctx.time.sim_tick() == 2 {
                press(ctx, key);
            }
        })
        .run_headless_with(100, on_title);
        assert_eq!(ticks.get(), 3, "the game stops on the tick after the request");
    }
}

#[test]
fn pausing_freezes_the_round_and_resuming_continues_it() {
    // Chase for one second, pause for five, resume.
    let at_pause = Rc::new(RefCell::new(None));
    let record = at_pause.clone();
    let mut world = script(move |ctx| {
        let tick = ctx.time.sim_tick();
        if tick == HZ {
            press(ctx, Key::Escape);
        }
        if tick == 6 * HZ {
            press(ctx, Key::Enter); // resume
        }
        let snapshot = {
            let round = ctx.world.resource::<Round>();
            (round.collected, round.time_left, player_and_coins(ctx))
        };
        if screen(&ctx.world) == Screen::Paused {
            // Held movement and coins in reach must change nothing while paused.
            let first = record.borrow_mut().get_or_insert(snapshot.clone()).clone();
            assert_eq!(first, snapshot, "something moved at tick {tick} while paused");
        }
        chase_nearest_coin(ctx);
    })
    .run_headless_with(6 * HZ + 1, first_round);
    assert!(at_pause.borrow().is_some(), "the game was paused");
    // Resumed on the last tick: the clock runs again from where it stopped.
    assert_eq!(screen(&world), Screen::Playing);
    let (_, time_at_pause, _) = at_pause.borrow().clone().unwrap();
    let time_left = world.resource::<Round>().time_left;
    assert!(
        time_left <= time_at_pause && time_at_pause - time_left < 0.1,
        "{time_at_pause} -> {time_left}"
    );
    assert!(
        time_left > ROUND_SECONDS - 2.0,
        "five paused seconds were not counted: {time_left}"
    );
    assert_eq!(world.query::<&Player>().iter().count(), 1);
}

#[test]
fn pause_toggles_with_the_pause_button_and_confirm_resumes() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    script(move |ctx| {
        log.borrow_mut().push(screen(&ctx.world));
        match ctx.time.sim_tick() {
            1 | 5 => press(ctx, Key::Escape), // pause ...
            3 => press(ctx, Key::Enter),      // ... resume with confirm
            7 => press(ctx, Key::Escape),     // ... resume with pause
            8 => press(ctx, Key::Enter),      // confirm while playing does nothing
            _ => {}
        }
    })
    .run_headless_with(10, first_round);
    use Screen::*;
    // Each entry is the screen at the start of a tick, before that tick's rules ran,
    // so a request made on tick `t` shows on tick `t + 1`.
    assert_eq!(
        *seen.borrow(),
        [
            Playing, Playing, Paused, Paused, Playing, Playing, Paused, Paused, Playing, Playing
        ]
    );
}

#[test]
fn restart_from_the_pause_screen_starts_a_fresh_round_and_back_returns_to_the_title() {
    let mut world = script(|ctx| {
        match ctx.time.sim_tick() {
            HZ => press(ctx, Key::Escape),
            n if n == HZ + 2 => {
                press(ctx, Key::R);
                ctx.quit();
            }
            _ => {}
        }
        chase_nearest_coin(ctx);
    })
    .run_headless_with(5 * HZ, first_round);
    assert_fresh_round(&mut world, 2);

    let world = script(|ctx| match ctx.time.sim_tick() {
        5 => press(ctx, Key::Escape),
        7 => {
            press(ctx, Key::Q);
            ctx.quit();
        }
        _ => {}
    })
    .run_headless_with(20, first_round);
    assert_eq!(screen(&world), Screen::Title);
    assert!(world.is_empty(), "the field is cleared");
    assert_eq!(world.resource::<Round>().number, 1, "the round counter goes on");
}

#[test]
fn back_does_nothing_while_playing() {
    let world = script(|ctx| press(ctx, Key::Q)).run_headless_with(HZ, first_round);
    assert_eq!(screen(&world), Screen::Playing);
}

#[test]
fn result_screen_offers_play_again_and_back_to_the_title() {
    // Title -> play -> lose -> play again (round 2) -> lose -> back to title.
    let world = script(|ctx| {
        let over = matches!(screen(&ctx.world), Screen::Result(_));
        let number = ctx.world.resource::<Round>().number;
        if over {
            if number == 1 {
                press(ctx, Key::R); // the restart button works here too
            } else {
                press(ctx, Key::Q);
                ctx.quit();
            }
        } else if screen(&ctx.world) == Screen::Title {
            press(ctx, Key::Enter);
        }
    })
    .run_headless_with(5 * ROUND_SECONDS as u64 * HZ, on_title);
    assert_eq!(screen(&world), Screen::Title);
    let round = world.resource::<Round>();
    assert_eq!(round.number, 2, "title, round 1, round 2");
    assert!(world.is_empty());
}

#[test]
fn pause_on_the_result_screen_goes_back_to_the_title() {
    let world = script(|ctx| {
        if matches!(screen(&ctx.world), Screen::Result(_)) {
            press(ctx, Key::Escape);
            ctx.quit();
        }
    })
    .run_headless_with(2 * ROUND_SECONDS as u64 * HZ, first_round);
    assert_eq!(screen(&world), Screen::Title);
}

#[test]
fn each_screen_shows_its_own_text() {
    let text = |world: &World| -> String {
        screen_lines(world)
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let title = open_game(None, 0);
    let text_title = text(&title);
    assert!(
        text_title.contains("COIN DASH") && text_title.contains("Enter: play"),
        "{text_title}"
    );
    assert!(text_title.contains("No rounds played yet"), "{text_title}");

    let playing = script(|_| {}).run_headless_with(1, first_round);
    assert!(
        screen_lines(&playing).is_empty(),
        "the HUD line is drawn by hud, nothing else"
    );

    let paused = script(|ctx| {
        if ctx.time.sim_tick() == 1 {
            press(ctx, Key::Escape);
        }
    })
    .run_headless_with(3, first_round);
    assert_eq!(screen(&paused), Screen::Paused);
    assert!(screen_lines(&paused).is_empty(), "the pause menu is a file");

    let won = script(chase_nearest_coin).run_headless_with(ROUND_SECONDS as u64 * HZ, first_round);
    let text_won = text(&won);
    assert!(
        text_won.contains("You win!") && text_won.contains("Time "),
        "{text_won}"
    );
    assert!(text_won.contains("Enter: play again"), "{text_won}");

    let lost = script(|_| {}).run_headless_with(ROUND_SECONDS as u64 * HZ + 10, first_round);
    let text_lost = text(&lost);
    assert!(
        text_lost.contains("Time's up") && text_lost.contains(&format!("Coins 0/{COINS}")),
        "{text_lost}"
    );
}

// ---- Saved progress ---------------------------------------------------------

#[test]
fn progress_keeps_the_best_time_and_the_most_coins() {
    let mut p = Progress::default();
    // A loss with 3 coins: a high score but no time.
    assert!(p.record(Outcome::Lost, 3, ROUND_SECONDS));
    assert_eq!(
        (p.best_time, p.best_coins, p.rounds_played, p.rounds_won),
        (None, 3, 1, 0)
    );
    // A win in 14 s: best time, and best coins (8 > 3).
    assert!(p.record(Outcome::Won, COINS, 14.0));
    assert_eq!(
        (p.best_time, p.best_coins, p.rounds_played, p.rounds_won),
        (Some(14.0), COINS, 2, 1)
    );
    // A slower win, then a worse loss: no new best, counters still count.
    assert!(!p.record(Outcome::Won, COINS, 15.0));
    assert!(!p.record(Outcome::Lost, 1, ROUND_SECONDS));
    assert_eq!(
        (p.best_time, p.best_coins, p.rounds_played, p.rounds_won),
        (Some(14.0), COINS, 4, 2)
    );
    // A faster win beats the time.
    assert!(p.record(Outcome::Won, COINS, 9.5));
    assert_eq!(p.best_time, Some(9.5));
}

#[test]
fn a_finished_round_is_saved_and_the_next_run_starts_from_it() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("save").join("progress.json"); // the folder doesn't exist yet
    let won = win_a_round(&path);
    let round = won.resource::<Round>().clone();
    let elapsed = ROUND_SECONDS - round.time_left;
    assert!(round.new_best, "the first win is a best");
    assert!(!won.resource::<SaveFile>().save_failed);

    // A new run (a new process, in effect) reads it back from the title screen.
    let again = open_game(Some(path.clone()), 0);
    let progress = again.resource::<Progress>().clone();
    assert_eq!(again.resource::<SaveFile>().load, LoadStatus::Loaded);
    assert_eq!(
        progress,
        Progress {
            version: SAVE_VERSION,
            best_time: Some(elapsed),
            best_coins: COINS,
            rounds_played: 1,
            rounds_won: 1
        }
    );
    let title: Vec<String> = screen_lines(&again).into_iter().map(|l| l.text).collect();
    assert!(
        title.iter().any(|t| t.contains(&format!("Best time {elapsed:.1} s"))),
        "{title:?}"
    );
    assert!(
        !path.with_extension("json.tmp").exists(),
        "no temporary file is left behind"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_second_round_adds_to_the_saved_progress_without_losing_a_better_best() {
    let dir = temp_dir("accumulate");
    let path = dir.join("progress.json");
    // A saved best that no scripted run can beat (0.5 s), from an earlier run.
    let earlier = Progress {
        version: SAVE_VERSION,
        best_time: Some(0.5),
        best_coins: COINS,
        rounds_played: 4,
        rounds_won: 3,
    };
    earlier.save(&mut storage_of(&path)).unwrap();
    let won = win_a_round(&path);
    assert!(!won.resource::<Round>().new_best, "slower than 0.5 s");
    let (saved, status) = Progress::load(&mut storage_of(&path));
    assert_eq!(status, LoadStatus::Loaded);
    assert_eq!(
        saved,
        Progress {
            rounds_played: 5,
            rounds_won: 4,
            ..earlier
        }
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_save_file_is_a_first_run_and_is_only_written_when_a_round_ends() {
    let dir = temp_dir("missing");
    let path = dir.join("progress.json");
    let world = open_game(Some(path.clone()), 5);
    assert_eq!(world.resource::<SaveFile>().load, LoadStatus::Fresh);
    assert_eq!(*world.resource::<Progress>(), Progress::default());
    assert!(
        !path.exists(),
        "opening the game and staying on the title writes nothing"
    );

    // Quitting a round halfway (back to the title) doesn't count either.
    let quit_midway = script_saving(Some(path.clone()), |ctx| match ctx.time.sim_tick() {
        0 => press(ctx, Key::Enter),
        30 => press(ctx, Key::Escape),
        32 => press(ctx, Key::Q),
        _ => {}
    })
    .run_headless_with(40, on_title);
    assert_eq!(screen(&quit_midway), Screen::Title);
    assert_eq!(quit_midway.resource::<Progress>().rounds_played, 0);
    assert!(!path.exists());

    win_a_round(&path);
    assert!(path.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_damaged_save_file_is_replaced_by_fresh_progress_and_kept_as_a_backup() {
    let valid_but_impossible = [
        r#"{"version":1,"best_time":-3.0}"#,
        r#"{"version":1,"best_time":0.0}"#,
        r#"{"version":1,"best_time":999.0}"#,
        r#"{"version":1,"best_coins":99}"#,
        r#"{"version":1,"rounds_played":1,"rounds_won":5}"#,
        r#"{"version":7,"best_coins":2}"#, // from some other version of the game
        r#"{"best_coins":2}"#,             // no version
    ];
    let broken: [&[u8]; 6] = [
        b"",
        b"not json at all",
        b"{\"version\":1,\"best_coins\":",
        b"[]",
        b"{\"version\":1,\"best_coins\":\"many\"}",
        &[0xff, 0xfe, 0x00, 0x9f], // not even text
    ];
    let cases: Vec<Vec<u8>> = broken
        .iter()
        .map(|b| b.to_vec())
        .chain(valid_but_impossible.iter().map(|s| s.as_bytes().to_vec()))
        .collect();
    for (n, bytes) in cases.iter().enumerate() {
        let dir = temp_dir(&format!("damaged-{n}"));
        let path = dir.join("progress.json");
        std::fs::write(&path, bytes).unwrap();

        let world = open_game(Some(path.clone()), 0);
        let label = String::from_utf8_lossy(bytes).to_string();
        assert_eq!(world.resource::<SaveFile>().load, LoadStatus::Recovered, "{label:?}");
        assert_eq!(*world.resource::<Progress>(), Progress::default(), "{label:?}");
        assert_eq!(screen(&world), Screen::Title, "the game still starts: {label:?}");
        assert_eq!(
            std::fs::read(dir.join("progress.json.bad")).unwrap(),
            *bytes,
            "backup of {label:?}"
        );
        let title: Vec<String> = screen_lines(&world).into_iter().map(|l| l.text).collect();
        assert!(
            title.iter().any(|t| t.contains("unreadable")),
            "the player is told: {title:?}"
        );

        // And the game is playable and saves again: the next win replaces the file.
        win_a_round(&path);
        let (progress, status) = Progress::load(&mut storage_of(&path));
        assert_eq!(status, LoadStatus::Loaded, "{label:?}");
        assert_eq!((progress.rounds_played, progress.rounds_won), (1, 1), "{label:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn an_unreadable_save_location_does_not_stop_the_game() {
    // The "file" is a folder: it can't be read as a save, and can't be written.
    let dir = temp_dir("folder-as-file");
    let path = dir.join("progress.json");
    std::fs::create_dir(&path).unwrap();
    let world = open_game(Some(path.clone()), 0);
    assert_eq!(world.resource::<SaveFile>().load, LoadStatus::Recovered);
    assert_eq!(*world.resource::<Progress>(), Progress::default());

    // Losing a round tries to save, fails, says so, and the game carries on.
    let lost = script_saving(Some(path), |_| {}).run_headless_with(ROUND_SECONDS as u64 * HZ + 10, first_round);
    assert_eq!(screen(&lost), Screen::Result(Outcome::Lost));
    assert!(lost.resource::<SaveFile>().save_failed);
    let lines: Vec<String> = screen_lines(&lost).into_iter().map(|l| l.text).collect();
    assert!(lines.iter().any(|t| t.contains("could not be saved")), "{lines:?}");
    assert_eq!(lost.resource::<Progress>().rounds_played, 1, "still counted in memory");
    let _ = std::fs::remove_dir_all(dir);

    // A save path below a regular file can't be created either.
    let dir = temp_dir("below-a-file");
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let won = win_a_round(&blocker.join("progress.json"));
    assert!(won.resource::<SaveFile>().save_failed);
    assert_eq!(screen(&won), Screen::Result(Outcome::Won));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_game_without_a_save_path_just_does_not_keep_progress() {
    let won = script(chase_nearest_coin).run_headless_with(ROUND_SECONDS as u64 * HZ, first_round);
    assert_eq!(won.resource::<SaveFile>().load, LoadStatus::Fresh);
    assert!(!won.resource::<SaveFile>().save_failed);
    assert_eq!(won.resource::<Progress>().rounds_won, 1);
}

// ---- Input ------------------------------------------------------------------

/// A scripted full session from raw key presses only.
fn keyed(scenario: InputScenario, extra: impl FnMut(&mut Ctx) + 'static) -> Game {
    Game::new("coin dash keys", 800, 600)
        .seed(SEED)
        .input_scenario(scenario)
        .sim_system(extra)
        .plugin(Rules)
}

fn tap(scenario: InputScenario, tick: u64, key: Key) -> InputScenario {
    scenario
        .at(tick, InputEvent::Key(key, true))
        .at(tick + 1, InputEvent::Key(key, false))
}

/// The scenario file `name` in `examples/coin_dash/scenarios`, which the C++
/// port (`examples/cpp/coin_dash/scenarios.cpp`) runs: it must hold exactly
/// `scenario`, so both builds pass the same test. `PONKO_UPDATE_SCENARIOS=1`
/// rewrites it.
fn same_as_file(scenario: &InputScenario, name: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/coin_dash/scenarios")
        .join(name);
    if std::env::var_os("PONKO_UPDATE_SCENARIOS").is_some() {
        let text = serde_json::to_string_pretty(&scenario.to_json()).expect("a scenario is JSON");
        std::fs::write(&path, text + "\n").expect("the scenarios folder is writable");
    }
    let file = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let read = InputScenario::from_json(&file).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
    assert_eq!(
        read.to_json(),
        scenario.to_json(),
        "{name} is not this test's scenario: run it with PONKO_UPDATE_SCENARIOS=1"
    );
}

#[test]
fn a_whole_session_can_be_played_from_key_presses() {
    let dir = temp_dir("session");
    let path = dir.join("progress.json");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();

    // Enter starts; Esc pauses; P resumes; the player then chases to a win;
    // Space plays again; R restarts mid-round; Esc, Q returns to the title.
    let mut scenario = InputScenario::new();
    for (tick, key) in [
        (5, Key::Enter),
        (30, Key::Escape),
        (60, Key::P),
        (1500, Key::Space),
        (1600, Key::R),
        (1700, Key::Escape),
        (1710, Key::Q),
    ] {
        scenario = tap(scenario, tick, key);
    }
    same_as_file(&scenario, "session.json");
    let world = keyed(scenario, move |ctx| {
        // The "player's hands" for the chase: movement only while a round runs.
        if screen(&ctx.world) == Screen::Playing {
            let (player, coins) = player_and_coins(ctx);
            let nearest = coins
                .into_iter()
                .min_by(|a, b| a.distance(player).total_cmp(&b.distance(player)));
            steer(ctx, nearest.map_or(Vec2::ZERO, |c| (c - player).normalize_or_zero()));
        }
        log.borrow_mut().push((ctx.time.sim_tick(), screen(&ctx.world)));
    })
    .run_headless_with(1800, {
        let path = path.clone();
        move |ctx| setup_with(ctx, Some(path))
    });

    let at = |tick: u64| seen.borrow().iter().find(|(t, _)| *t == tick).unwrap().1;
    assert_eq!(at(4), Screen::Title);
    assert_eq!(at(10), Screen::Playing, "Enter started round 1");
    assert_eq!(at(40), Screen::Paused, "Escape paused");
    assert_eq!(at(70), Screen::Playing, "P resumed");
    assert_eq!(at(1400), Screen::Result(Outcome::Won), "round 1 won by chasing");
    assert_eq!(at(1510), Screen::Playing, "Space played again");
    assert_eq!(at(1650), Screen::Playing, "R restarted round 2 as round 3");
    assert_eq!(at(1705), Screen::Paused);
    assert_eq!(screen(&world), Screen::Title, "Q went back to the title");
    assert_eq!(world.resource::<Round>().number, 3);

    // The win was saved; the abandoned rounds were not counted.
    let (saved, status) = Progress::load(&mut storage_of(&path));
    assert_eq!(status, LoadStatus::Loaded);
    assert_eq!((saved.rounds_played, saved.rounds_won, saved.best_coins), (1, 1, COINS));
    assert_eq!(*world.resource::<Progress>(), saved);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn keys_and_gamepad_move_the_same_way() {
    Game::new("t", 800, 600).run_headless_with(0, |ctx| {
        setup_playing(ctx);
        let direction = |ctx: &Ctx| ctx.input.action_axis2("move");
        // Keyboard: A is left, S is down.
        ctx.input.feed(InputEvent::Key(Key::A, true));
        ctx.input.feed(InputEvent::Key(Key::S, true));
        let d = direction(ctx);
        assert!(d.x < 0.0 && d.y > 0.0, "left and down, got {d}");
        ctx.input.feed(InputEvent::Key(Key::A, false));
        ctx.input.feed(InputEvent::Key(Key::S, false));

        // Arrow keys do the same as WASD.
        ctx.input.feed(InputEvent::Key(Key::Right, true));
        assert!(direction(ctx).x > 0.0);
        ctx.input.feed(InputEvent::Key(Key::Right, false));

        // The left stick, past its dead zone, pushes up.
        let pad = Gamepad::from_slot(0).unwrap();
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickY, -1.0));
        assert!(direction(ctx).y < 0.0, "stick up");
        ctx.input
            .feed(InputEvent::GamepadAxis(pad, GamepadAxis::LeftStickY, 0.0));

        // Nothing held: standing still.
        assert_eq!(direction(ctx), Vec2::ZERO);
    });
}

#[test]
fn every_button_presses_its_own_action_in_one_tick() {
    let pad = Gamepad::from_slot(0).unwrap();
    let key = |k| (InputEvent::Key(k, true), InputEvent::Key(k, false));
    let button = |b| {
        (
            InputEvent::GamepadButton(pad, b, true),
            InputEvent::GamepadButton(pad, b, false),
        )
    };
    let table = [
        (
            "confirm",
            vec![key(Key::Enter), key(Key::Space), button(GamepadButton::South)],
        ),
        ("restart", vec![key(Key::R), button(GamepadButton::West)]),
        (
            "pause",
            vec![key(Key::Escape), key(Key::P), button(GamepadButton::Start)],
        ),
        ("back", vec![key(Key::Q), button(GamepadButton::East)]),
    ];
    for (name, presses) in table {
        for (press, release) in presses {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let log = seen.clone();
            Game::new("t", 800, 600)
                .plugin(PlayerInput)
                .state(Screen::Title)
                .sim_system(move |ctx: &mut Ctx| {
                    if ctx.time.sim_tick() == 2 {
                        ctx.input.feed(press);
                        ctx.input.feed(release);
                    }
                    let down = ["confirm", "restart", "pause", "back"].map(|a| ctx.input.action_pressed(a));
                    for (action, _) in ["confirm", "restart", "pause", "back"]
                        .iter()
                        .zip(down)
                        .filter(|(_, d)| *d)
                    {
                        log.borrow_mut().push((ctx.time.sim_tick(), *action));
                    }
                })
                .run_headless(5);
            assert_eq!(*seen.borrow(), [(2, name)], "{press:?}: this action, in this tick only");
        }
    }
}

#[test]
fn every_control_name_is_a_binding() {
    // `Act` resolves names once; a name `bindings` doesn't define would
    // read false forever, so the two lists must agree.
    let map = settings::bindings();
    for name in Act::NAMES {
        assert!(map.resolve(name).is_ok(), "`{name}` is not bound");
    }
}

// ---- Settings: the engine's options page with this game's controls ----------

/// The game with frames, as in a window, its files in `dir`, and a player who
/// does `steps`, one in each tenth frame.
fn play_steps(dir: &std::path::Path, steps: Vec<fn(&mut Ctx)>) -> World {
    let (mut frame, count) = (0, steps.len());
    Game::new("coin dash test", 800, 600)
        .data_dir(dir)
        .seed(SEED)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            if frame % 10 == 0
                && let Some(step) = steps.get(frame / 10)
            {
                step(ctx);
            }
            frame += 1;
        })
        .plugin(CoinDash)
        .run_headless(10 * count as u64)
}

fn tap_key(ctx: &mut Ctx, key: Key) {
    ctx.input.feed(InputEvent::Key(key, true));
    ctx.input.feed(InputEvent::Key(key, false));
}

/// What a screen reader has on the screen.
fn seen(ctx: &Ctx) -> String {
    ctx.ui.accessibility_tree().to_string()
}

#[test]
fn the_settings_open_from_the_title_and_escape_goes_back_there() {
    let dir = temp_dir("settings-open");
    let world = play_steps(
        &dir,
        vec![
            |ctx| tap_key(ctx, Key::O),
            |ctx| {
                assert_eq!(screen(&ctx.world), Screen::Settings);
                assert!(ctx.options_open());
                let seen = seen(ctx);
                assert!(seen.contains("\"Settings\"") && seen.contains("\"Music\""), "{seen}");
                assert!(screen_lines(&ctx.world).is_empty(), "the page has the window to itself");
            },
            // It is Pause's key too, which would leave the game on the title.
            |ctx| tap_key(ctx, Key::Escape),
            |ctx| {
                assert!(!ctx.options_open());
                assert_eq!(screen(&ctx.world), Screen::Title);
            },
            // And again.
            |ctx| tap_key(ctx, Key::O),
            |ctx| assert!(ctx.options_open()),
        ],
    );
    assert_eq!(screen(&world), Screen::Settings);
    let _ = std::fs::remove_dir_all(dir);
}

// ANCHOR: rebind_test
#[test]
fn a_key_the_player_chose_is_what_the_game_reads_and_says_also_next_time() {
    let dir = temp_dir("settings-rebind");
    play_steps(
        &dir,
        vec![
            |ctx| {
                ctx.settings.rebind("confirm", Key::K).expect("no action has K");
                assert!(ctx.settings.rebind("restart", Key::K).is_err(), "now one has");
            },
            |ctx| {
                let title: Vec<String> = screen_lines(&ctx.world).into_iter().map(|l| l.text).collect();
                assert!(title.iter().any(|t| t.starts_with("K: play")), "{title:?}");
            },
        ],
    );
    let world = play_steps(&dir, vec![|_| {}, |ctx| tap_key(ctx, Key::K), |_| {}]);
    assert_eq!(screen(&world), Screen::Playing, "K starts a round after the restart");
    let _ = std::fs::remove_dir_all(dir);
}
// ANCHOR_END: rebind_test

#[test]
fn a_damaged_settings_file_does_not_stop_the_game() {
    for text in ["", "not json", r#"{"volume":"loud","text_size":1.5}"#] {
        let dir = temp_dir("settings-damaged");
        std::fs::write(dir.join("settings.json"), text).unwrap();
        let world = play_steps(&dir, vec![|_| {}, |ctx| tap_key(ctx, Key::Enter), |_| {}]);
        assert_eq!(screen(&world), Screen::Playing, "{text:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn every_screen_fits_the_window_at_every_text_size() {
    Game::new("t", 800, 600).run_headless_with(0, |ctx| {
        setup_with(ctx, None);
        // As many lines as a screen ever has: a damaged save and a failed write.
        ctx.world.resource_mut::<SaveFile>().load = LoadStatus::Recovered;
        ctx.world.resource_mut::<SaveFile>().save_failed = true;
        ctx.world.resource_mut::<Round>().new_best = true;
        ctx.world.resource_mut::<Progress>().rounds_played = 12;
        ctx.world.resource_mut::<Progress>().rounds_won = 12;
        ctx.world.resource_mut::<Progress>().best_time = Some(12.3);
        ctx.world.resource_mut::<Progress>().best_coins = COINS;
        for scale in [0.85, 1.0, 1.25, 1.5, 2.0] {
            ctx.ui.set_scale(scale);
            for shown in [
                Screen::Title,
                Screen::Result(Outcome::Won),
                Screen::Result(Outcome::Lost),
            ] {
                ctx.world.insert_resource(State::new(shown));
                for placed in hud_text(ctx) {
                    let size = ctx.gfx.measure_text(&placed.text, placed.size);
                    let (from, to) = (placed.at, placed.at + size);
                    assert!(
                        from.min_element() >= 0.0 && to.x <= ARENA.x && to.y <= ARENA.y,
                        "{shown:?} at {scale}: \"{}\" goes from {from} to {to}",
                        placed.text
                    );
                }
            }
        }
    });
}

// ---- The packaged smoke walk-through ----------------------------------------

use game::smoke::{MAX_TICKS, Smoke, setup_smoke, smoke_game};

fn walk_through(save: &std::path::Path) -> game::smoke::Report {
    let game = Game::new("Coin Dash", ARENA.x as u32, ARENA.y as u32).data_dir(folder_of(save));
    let mut world = smoke_game(game).run_headless_with(MAX_TICKS + 1, |ctx| {
        setup_smoke(ctx, None, "headless");
    });
    let smoke = world.remove_resource::<Smoke>().unwrap();
    assert!(
        smoke.finished(),
        "the walk-through did not finish: {:?}",
        smoke.report()
    );
    smoke.report().clone()
}

#[test]
fn the_smoke_walk_through_plays_the_whole_game_and_reports_it() {
    let dir = temp_dir("smoke");
    let path = dir.join("data").join("progress.json");
    let report = walk_through(&path);
    assert_eq!(
        report.screens,
        ["Title", "Settings", "Title", "Playing", "Result(Won)", "Title"]
    );
    assert_eq!((report.rounds_played, report.rounds_won), (1, 1));
    assert!(report.best_time.is_some());
    assert_eq!(report.asset, "coin_dash/coin.png");
    assert_eq!(report.asset_size, [32, 32], "the coin picture was found and decoded");
    assert_eq!(
        (report.progress_at_start.as_str(), report.settings_at_start.as_str()),
        ("Fresh", "Fresh")
    );
    assert!(path.exists(), "progress was saved");
    assert!(
        dir.join("data").join("settings.json").exists(),
        "leaving the settings saved them"
    );

    // A second run starts from what the first one saved.
    let again = walk_through(&path);
    assert_eq!(
        (again.progress_at_start.as_str(), again.settings_at_start.as_str()),
        ("Loaded", "Loaded")
    );
    assert_eq!((again.rounds_played, again.rounds_won), (2, 2));

    // And a damaged file is recovered from, then written again.
    std::fs::write(&path, b"{ broken").unwrap();
    let recovered = walk_through(&path);
    assert_eq!(recovered.progress_at_start, "Recovered");
    assert_eq!(recovered.rounds_played, 1);
    assert!(dir.join("data").join("progress.json.bad").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_smoke_walk_through_gives_up_instead_of_hanging() {
    // A game that never leaves the title screen (the walk-through's own rules
    // are replaced by nothing): it ends at MAX_TICKS and says it did not finish.
    let mut world = Game::new("coin dash stuck", 800, 600)
        .seed(SEED)
        .sim_system(game::smoke::autoplay)
        .run_headless_with(MAX_TICKS + 1, |ctx| {
            setup_with(ctx, None);
            setup_smoke(ctx, None, "headless");
            ctx.world.insert_resource(State::new(Screen::Paused)); // nothing here moves it on
        });
    let smoke = world.remove_resource::<Smoke>().unwrap();
    assert!(!smoke.finished());
}

// ---- The package's content notices ------------------------------------------

#[test]
fn the_content_notice_names_every_file_the_game_ships() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let notice = std::fs::read_to_string(root.join("examples/coin_dash/CONTENT-NOTICES.txt")).unwrap();
    let mut shipped = Vec::new();
    for entry in std::fs::read_dir(root.join("assets/coin_dash")).unwrap() {
        shipped.push(entry.unwrap().file_name().to_string_lossy().to_string());
    }
    assert!(shipped.contains(&"coin.png".to_string()), "{shipped:?}");
    for file in shipped {
        assert!(
            notice.contains(&format!("coin_dash/{file}")),
            "assets/coin_dash/{file} is shipped but not named in CONTENT-NOTICES.txt"
        );
    }
    assert!(notice.contains(game::COIN_ASSET));
}

#[test]
fn the_content_notice_uses_the_license_files_copyright_holder() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let license = std::fs::read_to_string(root.join("LICENSE-MIT")).unwrap();
    let holder = license
        .lines()
        .find_map(|l| l.strip_prefix("Copyright (c) "))
        .expect("LICENSE-MIT has a copyright line");
    let notice = std::fs::read_to_string(root.join("examples/coin_dash/CONTENT-NOTICES.txt")).unwrap();
    let lines: Vec<&str> = notice.lines().filter(|l| l.contains("Copyright (c)")).collect();
    assert!(!lines.is_empty());
    for line in lines {
        assert!(
            line.contains(holder.trim_end_matches('.')),
            "the notice's copyright line {line:?} differs from LICENSE-MIT's {holder:?}"
        );
    }
}

// ANCHOR: touch_test
/// The whole loop by touch alone, as on a phone: a tap starts, the
/// on-screen stick chases the coins, the corner button pauses, the menu's
/// button resumes,
/// and a tap plays again. Frames run too, so the controls show, follow the
/// window and press their actions as they do in the browser.
#[test]
fn a_round_can_be_played_by_touch_alone() {
    let dir = temp_dir("touch");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let middle = vec2(400.0, 300.0);
    let world = Game::new("coin dash touch", 800, 600)
        .seed(SEED)
        .data_dir(&dir)
        .headless_frames(true)
        // The player's fingers, before the game reads its input.
        .add(Phase::Input, move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let on = screen(&ctx.world);
            let stick = ctx.input.touch_control_center("move").expect("a stick");
            let pause = ctx.input.touch_control_center("pause").expect("a pause button");
            let tap = |ctx: &mut Ctx, id: u64, at: Vec2| {
                ctx.input.feed(InputEvent::touch_start(id, at));
                ctx.input.feed(InputEvent::touch_end(id, at));
            };
            match tick {
                5 => tap(ctx, 10, middle), // the title: start
                30 => tap(ctx, 11, pause), // pause, the stick finger still down
                60 => {
                    let menu = ctx.ui.file_screen(PAUSE_MENU).expect("the pause menu is up");
                    let resume = ctx.ui.find_in(menu, "resume").expect("its button");
                    let at = ctx.ui.rect(resume).expect("laid out").center();
                    tap(ctx, 12, at);
                }
                _ => {}
            }
            // One finger on the stick while a round runs, pushed to the
            // nearest coin; lifted otherwise.
            let held = ctx.input.touches().iter().any(|t| t.id() == 1);
            if on == Screen::Playing && tick > 8 {
                let (player, coins) = player_and_coins(ctx);
                let nearest = coins
                    .into_iter()
                    .min_by(|a, b| a.distance(player).total_cmp(&b.distance(player)));
                let push = nearest.map_or(Vec2::ZERO, |c| (c - player).normalize_or_zero()) * 200.0;
                if held {
                    ctx.input.feed(InputEvent::touch_move(1, stick + push));
                } else {
                    ctx.input.feed(InputEvent::touch_start(1, stick));
                }
            } else if held && on != Screen::Paused {
                ctx.input.feed(InputEvent::touch_end(1, stick));
            }
            if matches!(on, Screen::Result(_)) && !log.borrow().iter().any(|&(_, s)| matches!(s, Screen::Result(_))) {
                tap(ctx, 13, middle); // play again
            }
            log.borrow_mut().push((tick, on));
        })
        .plugin(CoinDash)
        .run_headless(1600);
    let seen = seen.borrow();
    let at = |tick: u64| seen.iter().find(|(t, _)| *t == tick).unwrap().1;
    assert_eq!(at(4), Screen::Title);
    assert_eq!(at(10), Screen::Playing, "a tap started round 1");
    assert_eq!(at(40), Screen::Paused, "the corner button paused");
    assert_eq!(at(70), Screen::Playing, "Resume resumed");
    let won = seen
        .iter()
        .position(|&(_, s)| s == Screen::Result(Outcome::Won))
        .expect("the stick chased down every coin");
    assert_eq!(seen[won + 3].1, Screen::Playing, "a tap played again");
    assert_eq!(world.resource::<Round>().number, 2);
    assert!(world.resource::<Progress>().rounds_won >= 1);
    let _ = std::fs::remove_dir_all(dir);
}
// ANCHOR_END: touch_test
