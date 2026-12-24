//! The `coin_dash` reference game in its languages: the string tables are
//! complete, every key the game asks for exists, the language the player
//! chose is there again at the next start (Arabic, right to left, with the
//! `text-shaping` feature), and the pseudo-locale's longer text still fits
//! the screen.

#[path = "../examples/coin_dash/game.rs"]
mod game;

use game::*;
use ponko::locale::Strings;
use ponko::prelude::*;

/// The tables the game loads, as the game loads them.
fn tables() -> Strings {
    let mut strings = None;
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        for table in LANGUAGES {
            ctx.assets.load_strings(&mut ctx.world, table);
        }
        strings = Some(ctx.world.resource::<Strings>().clone());
    });
    strings.unwrap()
}

#[test]
fn every_language_has_every_key_plural_form_and_argument() {
    let strings = tables();
    assert_eq!(strings.languages(), ["en", "ar"]);
    let report = strings.missing_report();
    assert!(report.is_empty(), "the string tables have gaps:\n{report}");
}

/// The string literals in the game's source that look like table keys
/// (`"result.won"`), leaving out UI node names (`.name("...")`).
fn keys_in_source() -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let prefixes = ["title.", "progress.", "paused.", "result.", "save.", "hud.", "control."];
    let mut keys = Vec::new();
    for file in [
        "examples/coin_dash/game.rs",
        "examples/coin_dash/settings.rs",
        "assets/coin_dash/ui/pause.json",
    ] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        for line in source
            .lines()
            .filter(|l| !l.contains(".name(") && !l.trim_start().starts_with("//"))
        {
            for literal in line.split('"').skip(1).step_by(2) {
                let is_key = prefixes.iter().any(|p| literal.starts_with(p))
                    && !literal.ends_with(".json")
                    && !literal.ends_with(".rs")
                    && literal.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_');
                if is_key {
                    keys.push(literal.to_string());
                }
            }
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

#[test]
fn every_key_the_game_asks_for_is_in_the_reference_table() {
    let strings = tables();
    let keys = keys_in_source();
    assert!(keys.len() > 20, "the scan found the keys: {keys:?}");
    let reference = strings.table(strings.reference()).unwrap();
    let missing: Vec<&String> = keys.iter().filter(|k| !reference.contains(k)).collect();
    assert!(missing.is_empty(), "keys the game uses but en.json lacks: {missing:?}");
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-coin-dash-lang-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Starts the game with its files in `data` and gives what `see` finds.
fn started<T: 'static>(data: &std::path::Path, see: impl FnOnce(&mut Ctx) -> T + 'static) -> T {
    let mut found = None;
    let game = Game::new("t", 1, 1).data_dir(data).plugin(CoinDash);
    game.run_headless_with(0, |ctx| found = Some(see(ctx)));
    found.unwrap()
}

#[cfg(feature = "text-shaping")]
#[test]
fn the_language_the_player_chose_is_there_again_at_the_next_start() {
    let data = temp_dir("arabic");
    started(&data, |ctx| ctx.settings.set_language("ar"));
    let lines = started(&data, |ctx| {
        let strings = ctx.world.resource::<Strings>();
        assert_eq!(strings.language(), "ar");
        assert!(strings.is_rtl());
        screen_lines(&ctx.world)
    });
    assert_eq!(lines[0].text, "سباق العملات");
    assert_eq!(
        lines[1].text, "اجمع ٨ عملات في ٢٠ ثانية",
        "Arabic plural form and digits"
    );
    let last = &lines.last().unwrap().text;
    assert!(last.contains("Enter: العب"), "{last}");
}

#[test]
fn a_saved_language_the_game_does_not_have_falls_back_to_english() {
    let data = temp_dir("unknown");
    std::fs::write(data.join("settings.json"), r#"{"language":"xx"}"#).unwrap();
    let language = started(&data, |ctx| ctx.world.resource::<Strings>().language().to_string());
    assert_eq!(language, "en");
}

/// The widest line of every screen with text (title, pause, both results),
/// in the current language, at `scale`, in window pixels.
fn widest_line(ctx: &mut Ctx, scale: f32) -> (f32, String) {
    let font = ctx.world.resource::<Strings>().font().unwrap_or(Font::DEFAULT);
    let mut widest = (0.0, String::new());
    for screen in [
        Screen::Title,
        Screen::Result(Outcome::Won),
        Screen::Result(Outcome::Lost),
    ] {
        ctx.world.insert_resource(screen);
        ctx.world.resource_mut::<Round>().new_best = true;
        for line in screen_lines(&ctx.world) {
            let width = ctx.gfx.measure_text_ex(&line.text, font, line.size * scale).x;
            if width > widest.0 {
                widest = (width, line.text);
            }
        }
    }
    widest
}

#[test]
fn the_pseudo_locales_longer_text_still_fits_the_arena() {
    Game::new("t", ARENA.x as u32, ARENA.y as u32)
        .plugin(CoinDash)
        .run_headless_with(0, |ctx| {
            // Played rounds make the progress line the longest.
            let progress = ctx.world.resource_mut::<Progress>();
            progress.rounds_played = 12;
            progress.rounds_won = 10;
            progress.best_time = Some(12.5);
            progress.best_coins = COINS;
            let (english, _) = widest_line(ctx, 1.0);
            assert!(ctx.world.resource_mut::<Strings>().set_language(Strings::PSEUDO));
            let (pseudo, text) = widest_line(ctx, 1.0);
            // Key names and numbers stay as they are, so a line grows less than a third.
            assert!(
                pseudo > english * 1.1,
                "the pseudo-locale is longer: {pseudo} vs {english}"
            );
            assert!(pseudo < ARENA.x - 24.0, "\"{text}\" is {pseudo} px wide");
        });
}
