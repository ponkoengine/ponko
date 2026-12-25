//! Steam's store-side services against the fake backend: achievements and
//! stats, leaderboards, cloud saves kept in step with `Storage`, rich presence, the
//! overlay, Deck and Big Picture text input, and an absent Steam. The real
//! calls are on the person's checklist (two Steam accounts).
#![cfg(feature = "steam")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use ponko::prelude::*;
use ponko::steam::{CloudSync, LeaderboardScores, ScoreOrder, Steam, SteamText, SteamTextMode};
use ponko::storage::Storage;

fn folder(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ponko-steam-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Sets the file's modification time, as if written at `at`.
fn written_at(storage: &Storage, name: &str, at: SystemTime) {
    let file = std::fs::File::options()
        .write(true)
        .open(storage.dir().unwrap().join(name))
        .unwrap();
    file.set_modified(at).unwrap();
}

#[test]
fn achievements_unlock_clear_and_read_back() {
    let (steam, fake) = Steam::fake();
    fake.define_achievements(&["FIRST_WIN", "ALL_LEVELS"]);
    assert_eq!(steam.achievement("FIRST_WIN"), Some(false));
    assert!(steam.unlock_achievement("FIRST_WIN"));
    assert!(fake.achieved("FIRST_WIN"));
    assert_eq!(steam.achievement("FIRST_WIN"), Some(true));
    assert_eq!(steam.achievement("ALL_LEVELS"), Some(false));
    assert!(steam.clear_achievement("FIRST_WIN"));
    assert!(!fake.achieved("FIRST_WIN"));
    assert!(!steam.unlock_achievement("NOT_SET_UP"), "Steam refuses unknown names");
    assert_eq!(steam.achievement("NOT_SET_UP"), None);
}

#[test]
fn stats_set_read_back_and_store() {
    let (steam, fake) = Steam::fake();
    fake.define_stats(&["wins", "distance"]);
    assert_eq!(steam.stat_i32("wins"), Some(0));
    assert!(steam.set_stat_i32("wins", 7));
    assert!(steam.set_stat_f32("distance", 1.5));
    assert_eq!(steam.stat_i32("wins"), Some(7));
    assert_eq!(steam.stat_f32("distance"), Some(1.5));
    assert!(!steam.set_stat_i32("losses", 1), "unknown stats are refused");
    assert_eq!(steam.stat_f32("losses"), None);
    assert_eq!(fake.stores(), 0, "nothing is sent until store_stats");
    assert!(steam.store_stats());
    assert_eq!(fake.stores(), 1);
    assert_eq!(fake.stat("wins"), Some(7.0));
}

#[test]
fn an_absent_steam_does_nothing_and_answers_none() {
    let steam = Steam::absent();
    assert!(!steam.is_running());
    assert!(!steam.unlock_achievement("A"));
    assert!(!steam.clear_achievement("A"));
    assert_eq!(steam.achievement("A"), None);
    assert!(!steam.set_stat_i32("s", 1));
    assert!(!steam.set_stat_f32("s", 1.0));
    assert_eq!(steam.stat_i32("s"), None);
    assert!(!steam.store_stats());
    assert!(!steam.set_rich_presence("status", "Menu"));
    steam.clear_rich_presence();
    steam.update();
    assert!(!steam.overlay_open());
    assert!(!steam.is_steam_deck());
    assert!(!steam.is_big_picture());
    assert!(!steam.show_text_input(SteamTextMode::SingleLine, "Name", "", 16));
    assert!(!steam.show_floating_keyboard(SteamTextMode::SingleLine, 0, 0, 10, 10));
    assert_eq!(steam.take_text_input(), None);
    assert!(!steam.cloud_enabled());
    assert!(steam.client().is_none());
}

#[test]
fn without_steam_the_folder_stays_the_only_copy() {
    let dir = folder("absent");
    let mut storage = Storage::in_folder(&dir);
    storage.write("saves/slot1.json", b"{}").unwrap();
    let steam = Steam::absent();
    assert_eq!(
        steam.sync_cloud(&mut storage, &["saves/"]).unwrap(),
        CloudSync::default()
    );
    steam.delete_cloud_file(&mut storage, "saves/slot1.json").unwrap();
    assert!(!storage.exists("saves/slot1.json"), "the local file still goes");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rich_presence_sets_removes_and_clears() {
    let (steam, fake) = Steam::fake();
    assert!(steam.set_rich_presence("status", "In the menu"));
    assert!(steam.set_rich_presence("steam_display", "#Playing"));
    assert_eq!(fake.rich_presence("status").as_deref(), Some("In the menu"));
    assert!(steam.set_rich_presence("status", ""), "empty removes the key");
    assert_eq!(fake.rich_presence("status"), None);
    assert!(!steam.set_rich_presence(&"k".repeat(65), "x"), "Steam's key limit");
    assert!(!steam.set_rich_presence("status", "a\0b"), "a NUL never reaches Steam");
    steam.clear_rich_presence();
    assert_eq!(fake.rich_presence("steam_display"), None);
}

#[test]
fn the_overlay_state_follows_steam_at_each_update() {
    let (steam, fake) = Steam::fake();
    assert!(!steam.overlay_open());
    fake.set_overlay(true);
    assert!(!steam.overlay_open(), "seen at the next update only");
    steam.update();
    assert!(steam.overlay_open());
    fake.set_overlay(false);
    fake.set_overlay(true);
    fake.set_overlay(false);
    steam.update();
    assert!(!steam.overlay_open(), "the last report wins");
    steam.update();
    assert!(!steam.overlay_open());
}

#[test]
fn a_game_pauses_while_the_overlay_is_open() {
    let (steam, fake) = Steam::fake();
    let world = Game::new("steam", 64, 64)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            match ctx.time.frame() {
                3 => fake.set_overlay(true),
                6 => fake.set_overlay(false),
                _ => {}
            }
            steam.update();
            if steam.overlay_open() {
                ctx.time.pause();
            } else {
                ctx.time.resume();
            }
            let paused = ctx.time.is_paused();
            ctx.world.resource_mut::<Vec<bool>>().push(paused);
        })
        .run_headless_with(9, |ctx| ctx.world.insert_resource(Vec::<bool>::new()));
    let seen = world.resource::<Vec<bool>>();
    assert!(seen.iter().any(|p| *p), "paused while open: {seen:?}");
    assert!(!seen.last().unwrap(), "running again once closed: {seen:?}");
}

#[test]
fn the_text_input_opens_on_a_deck_or_big_picture_and_returns_the_text() {
    let (steam, fake) = Steam::fake();
    assert!(
        !steam.show_text_input(SteamTextMode::SingleLine, "Name", "", 16),
        "on a desktop the game shows its own keyboard"
    );
    fake.set_big_picture(true);
    assert!(steam.is_big_picture());
    assert!(steam.show_text_input(SteamTextMode::SingleLine, "Name", "Crab", 16));
    assert!(fake.text_input_open());
    assert!(
        !steam.show_text_input(SteamTextMode::SingleLine, "Name", "", 16),
        "one at a time"
    );
    steam.update();
    assert_eq!(steam.take_text_input(), None, "still open");
    fake.close_text_input(Some("Sandy"));
    steam.update();
    assert_eq!(steam.take_text_input(), Some(SteamText::Submitted("Sandy".into())));
    assert_eq!(steam.take_text_input(), None, "taken once");
    assert!(steam.show_text_input(SteamTextMode::Password, "Password", "", 32));
    fake.close_text_input(None);
    steam.update();
    assert_eq!(steam.take_text_input(), Some(SteamText::Cancelled));
    assert!(!steam.show_text_input(SteamTextMode::SingleLine, "a\0b", "", 8));
}

#[test]
fn the_floating_keyboard_opens_on_a_deck_only() {
    let (steam, fake) = Steam::fake();
    assert!(!steam.show_floating_keyboard(SteamTextMode::SingleLine, 10, 10, 200, 30));
    assert!(!fake.keyboard_open());
    fake.set_steam_deck(true);
    assert!(steam.is_steam_deck());
    assert!(steam.show_floating_keyboard(SteamTextMode::Numeric, 10, 10, 200, 30));
    assert!(fake.keyboard_open());
}

#[test]
fn cloud_sync_copies_files_found_on_one_side_only() {
    let dir = folder("one-side");
    let mut storage = Storage::in_folder(&dir);
    let (steam, fake) = Steam::fake();
    storage.write("saves/here.json", b"here").unwrap();
    storage.write("settings.json", b"{}").unwrap();
    fake.put_cloud_file("saves/there.json", b"there", SystemTime::now());
    fake.put_cloud_file("other/skip.json", b"no", SystemTime::now());
    let done = steam.sync_cloud(&mut storage, &["saves/"]).unwrap();
    assert_eq!(done.uploaded, ["saves/here.json"]);
    assert_eq!(done.downloaded, ["saves/there.json"]);
    assert_eq!(storage.read("saves/there.json").unwrap(), b"there");
    assert_eq!(fake.cloud_file("saves/here.json").as_deref(), Some(&b"here"[..]));
    assert_eq!(fake.cloud_file("settings.json"), None, "only the files named");
    assert!(!storage.exists("other/skip.json"));
    assert_eq!(
        steam.sync_cloud(&mut storage, &["saves/"]).unwrap(),
        CloudSync::default(),
        "in step: a second sync copies nothing"
    );
    let done = steam.sync_cloud(&mut storage, &["settings.json"]).unwrap();
    assert_eq!(done.uploaded, ["settings.json"], "a file named exactly");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cloud_sync_keeps_the_newest_copy() {
    let dir = folder("newest");
    let mut storage = Storage::in_folder(&dir);
    let (steam, fake) = Steam::fake();
    let hour = Duration::from_secs(3600);
    let now = SystemTime::now();

    // Another computer saved later: the cloud wins.
    storage.write("saves/a.json", b"old").unwrap();
    written_at(&storage, "saves/a.json", now - hour);
    fake.put_cloud_file("saves/a.json", b"new", now);
    let done = steam.sync_cloud(&mut storage, &["saves/"]).unwrap();
    assert_eq!(done.downloaded, ["saves/a.json"]);
    assert_eq!(storage.read("saves/a.json").unwrap(), b"new");

    // This computer saved later (played while Steam was off): it wins.
    storage.write("saves/a.json", b"newer").unwrap();
    fake.put_cloud_file("saves/a.json", b"new", now - hour);
    let done = steam.sync_cloud(&mut storage, &["saves/"]).unwrap();
    assert_eq!(done.uploaded, ["saves/a.json"]);
    assert_eq!(fake.cloud_file("saves/a.json").as_deref(), Some(&b"newer"[..]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cloud_sync_does_nothing_when_the_player_turned_the_cloud_off() {
    let dir = folder("off");
    let mut storage = Storage::in_folder(&dir);
    let (steam, fake) = Steam::fake();
    fake.set_cloud_enabled(false);
    storage.write("saves/a.json", b"x").unwrap();
    fake.put_cloud_file("saves/b.json", b"y", SystemTime::now());
    assert!(!steam.cloud_enabled());
    assert_eq!(
        steam.sync_cloud(&mut storage, &["saves/"]).unwrap(),
        CloudSync::default()
    );
    assert!(!storage.exists("saves/b.json"));
    assert_eq!(fake.cloud_file("saves/a.json"), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cloud_sync_reports_a_full_cloud_and_bad_entries() {
    let dir = folder("full");
    let mut storage = Storage::in_folder(&dir);
    let (steam, fake) = Steam::fake();
    storage.write("saves/a.json", b"x").unwrap();
    fake.set_cloud_full(true);
    let e = steam.sync_cloud(&mut storage, &["saves/"]).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Io);
    assert_eq!(e.path(), Some("saves/a.json"));
    assert_eq!(
        steam.sync_cloud(&mut storage, &[""]).unwrap_err().kind(),
        ErrorKind::Invalid
    );
    assert_eq!(
        steam
            .sync_cloud(&mut Storage::default(), &["saves/"])
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported,
        "a game without an app id keeps no files"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn deleting_a_cloud_file_keeps_it_from_coming_back() {
    let dir = folder("delete");
    let mut storage = Storage::in_folder(&dir);
    let (steam, fake) = Steam::fake();
    storage.write("saves/a.json", b"x").unwrap();
    steam.sync_cloud(&mut storage, &["saves/"]).unwrap();
    steam.delete_cloud_file(&mut storage, "saves/a.json").unwrap();
    assert_eq!(fake.cloud_file("saves/a.json"), None);
    assert_eq!(
        steam.sync_cloud(&mut storage, &["saves/"]).unwrap(),
        CloudSync::default()
    );
    assert!(!storage.exists("saves/a.json"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A few frames, for Steam's answers.
fn frames(steam: &Steam) {
    (0..4).for_each(|_| steam.update());
}

fn ranks(scores: Option<LeaderboardScores>) -> Vec<(u32, i32)> {
    let scores = scores.expect("Steam has answered");
    scores.iter().map(|e| (e.rank, e.score)).collect()
}

#[test]
fn a_leaderboard_keeps_the_best_score_and_says_what_became_of_each() {
    let (steam, fake) = Steam::fake();
    fake.put_leaderboard_score("daily", "Ana", 1000, false);
    let board = steam.leaderboard("daily", ScoreOrder::Highest);
    assert!(board.submit(800, &[7, -2]));
    assert_eq!(board.take_result(), None, "Steam answers later");
    frames(&steam);
    let first = board.take_result().unwrap();
    assert_eq!((first.score, first.new_best), (800, true));
    assert_eq!((first.rank, first.previous_rank), (Some(2), None));

    board.submit(700, &[]);
    frames(&steam);
    let worse = board.take_result().unwrap();
    assert_eq!((worse.score, worse.new_best, worse.rank), (700, false, Some(2)));
    assert_eq!(fake.leaderboard_score("daily"), Some(800));

    // Three in one frame: the first is on its way, and of the others only
    // the best follows.
    for score in [810, 1200, 900] {
        assert!(board.submit(score, &[score]));
    }
    frames(&steam);
    let last = board.take_result().unwrap();
    assert_eq!((last.score, last.rank, last.previous_rank), (1200, Some(1), Some(2)));
    let _ = board.top(1);
    frames(&steam);
    let top = board.top(1).unwrap();
    assert_eq!((top[0].details.as_slice(), top[0].is_me), (&[1200][..], true));
}

#[test]
fn a_leaderboard_shows_the_top_the_places_around_the_player_and_friends() {
    let (steam, fake) = Steam::fake();
    for (i, name) in ["Ana", "Bo", "Cy", "Di", "Ed", "Flo"].into_iter().enumerate() {
        fake.put_leaderboard_score("lap", name, 60_000 + 1000 * i as i32, name == "Ed");
    }
    let board = steam.leaderboard("lap", ScoreOrder::Fastest);
    let _ = (board.top(2), board.around_me(1), board.friends());
    frames(&steam);
    assert_eq!(ranks(board.top(2)), [(1, 60_000), (2, 61_000)], "the shortest first");
    assert!(ranks(board.around_me(1)).is_empty(), "the player has no score yet");
    assert_eq!(ranks(board.friends()), [(5, 64_000)]);

    // A new best asks for all of them again.
    board.submit(62_500, &[]);
    frames(&steam);
    assert_eq!(ranks(board.around_me(1)), [(3, 62_000), (4, 62_500), (5, 63_000)]);
    assert_eq!(ranks(board.friends()), [(4, 62_500), (6, 64_000)]);
    // At an end of the board, the rest comes from the other side.
    board.submit(1, &[]);
    frames(&steam);
    assert_eq!(ranks(board.around_me(1)), [(1, 1), (2, 60_000), (3, 61_000)]);

    // Others' scores show after `refresh`, and the old list stays till then.
    fake.put_leaderboard_score("lap", "Gus", 0, false);
    frames(&steam);
    assert_eq!(ranks(board.top(2)), [(1, 1), (2, 60_000)]);
    board.refresh();
    assert_eq!(ranks(board.top(2)), [(1, 1), (2, 60_000)]);
    frames(&steam);
    assert_eq!(ranks(board.top(2)), [(1, 0), (2, 1)]);
}

#[test]
fn a_leaderboard_that_was_offline_is_found_later_with_the_score_that_waited() {
    let (steam, fake) = Steam::fake();
    fake.set_leaderboards_down(true);
    let board = steam.leaderboard("daily", ScoreOrder::Highest);
    assert!(board.submit(500, &[]));
    assert_eq!(board.top(3), None);
    frames(&steam);
    assert_eq!((board.top(3), board.take_result()), (None, None));
    fake.set_leaderboards_down(false);
    frames(&steam);
    assert_eq!(board.top(3), None, "nobody asked again");
    steam.leaderboard("daily", ScoreOrder::Highest).refresh(); // the same board
    frames(&steam);
    assert_eq!(ranks(board.top(3)), [(1, 500)]);
    assert!(board.take_result().is_some_and(|r| r.new_best));
}

#[test]
fn a_leaderboard_refuses_what_steam_would_and_does_nothing_without_it() {
    let (steam, _fake) = Steam::fake();
    let board = steam.leaderboard("daily", ScoreOrder::Highest);
    assert!(board.submit(1, &[0; 64]));
    assert!(!board.submit(2, &[0; 65]), "at most 64 numbers");
    for name in ["", "a\0b", &"n".repeat(129)] {
        assert!(!steam.leaderboard(name, ScoreOrder::Highest).submit(1, &[]), "{name:?}");
    }
    let none = Steam::absent().leaderboard("daily", ScoreOrder::Highest);
    assert!(!none.submit(1, &[]));
    none.refresh();
    assert_eq!((none.top(1), none.around_me(1), none.friends()), (None, None, None));
    assert_eq!(none.take_result(), None);
}

#[test]
fn the_guide_daily_run_sends_its_score_and_shows_the_places_around_it() {
    let (steam, fake) = Steam::fake();
    fake.put_leaderboard_score("daily-2026-12-23", "Ana", 900, false);
    let (score, seed) = (1200, 77);
    let at_end = steam.clone();
    let game = Game::new("Crabs", 1280, 720).headless_frames(true);
    // ANCHOR: steam_leaderboard
    let game = game.system(move |ctx: &mut Ctx| {
        steam.update();
        // One board a day; the seed comes back with each score.
        let daily = steam.leaderboard("daily-2026-12-23", ScoreOrder::Highest);
        if ctx.time.frame() == 2 {
            daily.submit(score, &[seed]); // the run is over
        }
        if daily.take_result().is_some_and(|r| r.new_best) {
            ctx.ui.toast("New best!");
        }
        let mut at = vec2(20.0, 20.0);
        for e in daily.around_me(5).iter().flatten() {
            let line = format_args!("{}. {}  {}", e.rank, e.name, e.score);
            let color = if e.is_me { Color::YELLOW } else { Color::WHITE };
            ctx.gfx.draw_text(line, at, 20.0, color);
            at.y += 24.0;
        }
    });
    // ANCHOR_END: steam_leaderboard
    game.run_headless(8);
    let daily = at_end.leaderboard("daily-2026-12-23", ScoreOrder::Highest);
    let scores = daily.around_me(5).expect("asked for while the game ran");
    assert_eq!((scores.len(), scores[0].score, scores[0].details[0]), (2, 1200, 77));
    assert_eq!(daily.take_result(), None, "the game took it");
}

#[test]
fn clones_share_one_steam() {
    let (steam, fake) = Steam::fake();
    let other = steam.clone();
    fake.set_overlay(true);
    other.update();
    assert!(steam.overlay_open());
    let _ = format!("{steam:?} {fake:?}");
}

#[test]
fn the_guide_game_syncs_saves_tracks_the_overlay_and_unlocks() {
    let dir = folder("guide");
    let (steam, fake) = Steam::fake();
    fake.define_achievements(&["FIRST_WIN"]);
    fake.define_stats(&["wins"]);
    fake.put_cloud_file("saves/slot1.json", b"{}", SystemTime::now());
    let game = Game::new("Crabs", 1280, 720).data_dir(&dir).headless_frames(true);
    // ANCHOR: steam_services
    // let steam = ponko::steam::Steam::start(480); // at launch; absent without Steam
    let at_launch = steam.clone();
    let game = game
        .setup(move |ctx| {
            // Another computer may have played since: the newest copy wins.
            let _ = at_launch.sync_cloud(&mut ctx.storage, &["saves/"]);
        })
        .system(move |ctx: &mut Ctx| {
            steam.update(); // once a frame: the overlay's state, the text input
            if steam.overlay_open() {
                ctx.time.pause();
            }
            steam.set_rich_presence("status", "Level 3");
            if ctx.time.frame() == 2 {
                // The player won.
                steam.unlock_achievement("FIRST_WIN");
                steam.set_stat_i32("wins", steam.stat_i32("wins").unwrap_or(0) + 1);
                steam.store_stats();
            }
        });
    // ANCHOR_END: steam_services
    game.run_headless(4);
    assert!(Storage::in_folder(&dir).exists("saves/slot1.json"));
    assert!(fake.achieved("FIRST_WIN"));
    assert_eq!(fake.stat("wins"), Some(1.0));
    assert_eq!(fake.stores(), 1);
    assert_eq!(fake.rich_presence("status").as_deref(), Some("Level 3"));
    let _ = std::fs::remove_dir_all(dir);
}
