//! Localization: string tables loaded from files (and reloaded), arguments,
//! plural rules, the missing-key report, the pseudo-locale, and retained UI
//! labels that follow the language.
mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ponko::assets::MemorySource;
use ponko::locale::{
    Arg, Missing, MissingKind, PluralCategory, StringTable, Strings, plural_categories, plural_category,
};
use ponko::prelude::*;

const EN: &str = r#"{
  "language": "en",
  "name": "English",
  "strings": {
    "menu.play": "Play",
    "menu.quit": "Quit",
    "hud.coins": { "one": "{count} coin", "other": "{count} coins" },
    "hud.time": "Time {seconds:1} s"
  }
}"#;

const AR: &str = r#"{
  "language": "ar",
  "name": "العربية",
  "decimal": "٫",
  "digits": "٠١٢٣٤٥٦٧٨٩",
  "strings": {
    "menu.play": "العب",
    "hud.coins": {
      "zero": "لا عملات", "one": "عملة واحدة", "two": "عملتان",
      "few": "{count} عملات", "many": "{count} عملة", "other": "{count} عملة"
    },
    "hud.time": "الوقت {seconds:1} ث"
  }
}"#;

fn tables() -> Strings {
    let mut strings = Strings::default();
    strings.insert(StringTable::from_json(EN).unwrap());
    strings.insert(StringTable::from_json(AR).unwrap());
    strings
}

fn count(n: i64) -> [(&'static str, Arg); 1] {
    [("count", Arg::from(n))]
}

#[test]
fn the_first_table_is_the_reference_and_the_current_language() {
    let strings = tables();
    assert_eq!(strings.languages(), ["en", "ar"]);
    assert_eq!(strings.reference(), "en");
    assert_eq!(strings.language(), "en");
    assert_eq!(strings.table("ar").unwrap().name(), "العربية");
    assert!(!strings.is_rtl());
}

#[test]
fn keys_resolve_in_the_current_language_then_the_reference_then_as_the_key() {
    let mut strings = tables();
    assert!(strings.set_language("ar"));
    assert!(strings.is_rtl());
    assert_eq!(strings.get("menu.play"), "العب");
    assert_eq!(strings.get("menu.quit"), "Quit");
    assert_eq!(strings.get("menu.nothing"), "menu.nothing");
    assert!(!strings.contains("menu.nothing"));
}

#[test]
fn an_unknown_language_keeps_the_current_one() {
    let mut strings = tables();
    let before = strings.revision();
    assert!(!strings.set_language("xx"));
    assert_eq!(strings.language(), "en");
    assert_eq!(strings.revision(), before, "nothing changed");
    assert!(strings.set_language("ar"));
    assert_ne!(strings.revision(), before);
}

#[test]
fn the_count_argument_picks_the_plural_form_by_the_languages_rules() {
    let mut strings = tables();
    assert_eq!(strings.format("hud.coins", &count(1)), "1 coin");
    assert_eq!(strings.format("hud.coins", &count(0)), "0 coins");
    assert_eq!(strings.format("hud.coins", &count(21)), "21 coins");
    strings.set_language("ar");
    let ar = |n| strings.format("hud.coins", &count(n));
    assert_eq!(ar(0), "لا عملات");
    assert_eq!(ar(1), "عملة واحدة");
    assert_eq!(ar(2), "عملتان");
    assert_eq!(ar(3), "٣ عملات", "Arabic digits from the table");
    assert_eq!(ar(11), "١١ عملة");
    assert_eq!(ar(100), "١٠٠ عملة");
}

#[test]
fn numbers_use_the_placeholders_decimals_and_the_tables_separators() {
    let mut strings = tables();
    let seconds = [("seconds", Arg::from(12.25f32))];
    assert_eq!(strings.format("hud.time", &seconds), "Time 12.2 s");
    strings.set_language("ar");
    assert_eq!(strings.format("hud.time", &seconds), "الوقت ١٢٫٢ ث");
}

#[test]
fn a_placeholder_asking_for_absurd_decimals_gets_twenty() {
    // A table is data (a mod's language file); Rust panics formatting more
    // than u16::MAX decimals, and the table must not make the game do so.
    let mut strings = Strings::default();
    strings.insert(
        StringTable::from_json(
            r#"{"language": "en", "strings": {"huge": "{n:70000}", "big": "{n:21}", "max": "{n:20}"}}"#,
        )
        .unwrap(),
    );
    let twenty = format!("1.{}", "0".repeat(20));
    for key in ["huge", "big", "max"] {
        assert_eq!(strings.format(key, &[("n", Arg::from(1))]), twenty, "{key}");
        assert_eq!(strings.format(key, &[("n", Arg::from(1.0))]), twenty, "{key}");
    }
}

#[test]
fn format_into_reuses_the_string() {
    let strings = tables();
    let mut out = String::from("old text");
    strings.format_into("hud.coins", &count(5), &mut out);
    assert_eq!(out, "5 coins");
}

#[test]
fn plural_rules_follow_cldr_for_the_built_in_languages() {
    use PluralCategory::*;
    let cases: &[(&str, f64, PluralCategory)] = &[
        ("en", 1.0, One),
        ("en", 1.5, Other),
        ("de-AT", 1.0, One),
        ("fr", 0.0, One),
        ("fr", 1.5, One),
        ("fr", 2.0, Other),
        ("pt-BR", 0.0, One),
        ("pt-PT", 0.0, Other),
        ("ru", 1.0, One),
        ("ru", 11.0, Many),
        ("ru", 21.0, One),
        ("ru", 22.0, Few),
        ("ru", 25.0, Many),
        ("ru", 1.5, Other),
        ("uk", 104.0, Few),
        ("pl", 1.0, One),
        ("pl", 12.0, Many),
        ("pl", 102.0, Few),
        ("pl", 21.0, Many),
        ("cs", 3.0, Few),
        ("cs", 5.0, Other),
        ("cs", 1.5, Many),
        ("hr", 21.0, One),
        ("hr", 5.0, Other),
        ("ar", 0.0, Zero),
        ("ar", 2.0, Two),
        ("ar", 103.0, Few),
        ("ar", 111.0, Many),
        ("ar", 100.0, Other),
        ("he", 2.0, Two),
        ("he", 20.0, Other),
        ("ro", 0.0, Few),
        ("ro", 20.0, Other),
        ("lt", 21.0, One),
        ("lt", 12.0, Other),
        ("lv", 0.0, Zero),
        ("lv", 31.0, One),
        ("sl", 1.0, One),
        ("sl", 102.0, Two),
        ("sl", 4.0, Few),
        ("sl", 1.5, Few),
        ("sl", 5.0, Other),
        ("is", 21.0, One),
        ("is", 11.0, Other),
        ("is", 1.5, Other),
        ("mk", 31.0, One),
        ("mk", 0.1, One),
        ("cy", 0.0, Zero),
        ("cy", 6.0, Many),
        ("cy", 4.0, Other),
        ("ga", 6.0, Few),
        ("ga", 10.0, Many),
        ("ga", 11.0, Other),
        ("mt", 0.0, Few),
        ("mt", 110.0, Few),
        ("mt", 12.0, Many),
        ("mt", 20.0, Other),
        ("ja", 1.0, Other),
        ("zh-Hant", 1.0, Other),
    ];
    for &(language, n, want) in cases {
        assert_eq!(plural_category(language, n), want, "{language} {n}");
        assert!(plural_categories(language).contains(&want), "{language} lists {want:?}");
    }
}

#[test]
fn a_text_of_the_reference_language_takes_its_plural_forms() {
    let mut strings = tables();
    strings.insert(StringTable::from_json(r#"{"language": "ja", "strings": {}}"#).unwrap());
    strings.set_language("ja");
    assert_eq!(strings.format("hud.coins", &count(1)), "1 coin");
}

#[test]
fn missing_lists_keys_plural_forms_and_arguments_a_language_lacks() {
    let mut strings = tables();
    strings.insert(
        StringTable::from_json(
            r#"{"language": "ru", "strings": {
                "menu.play": "Играть", "menu.quit": "Выйти",
                "hud.coins": {"one": "{count} монета", "two": "{count} монеты", "other": "{count} монет"},
                "hud.time": "Время"}}"#,
        )
        .unwrap(),
    );
    let gaps = |language| -> Vec<(String, MissingKind)> {
        strings
            .missing(language)
            .into_iter()
            .map(|m: Missing| (m.key, m.what))
            .collect()
    };
    assert_eq!(gaps("en"), []);
    assert_eq!(gaps("ar"), [("menu.quit".to_string(), MissingKind::Key)]);
    assert_eq!(
        gaps("ru"),
        [
            ("hud.coins".to_string(), MissingKind::PluralForm(PluralCategory::Few)),
            ("hud.coins".to_string(), MissingKind::PluralForm(PluralCategory::Many)),
            ("hud.coins".to_string(), MissingKind::UnusedForm(PluralCategory::Two)),
            ("hud.time".to_string(), MissingKind::Argument("seconds".into())),
        ]
    );
    let report = strings.missing_report();
    assert!(report.contains("ar: \"menu.quit\" is missing"), "{report}");
    assert!(
        report.contains("ru: \"hud.coins\" has no \"few\" plural form"),
        "{report}"
    );
    assert!(report.contains("ru: \"hud.time\" doesn't use {seconds}"), "{report}");
    assert_eq!(report.lines().count(), 5);
}

#[test]
fn the_pseudo_locale_accents_and_lengthens_the_reference_text() {
    let mut strings = tables();
    strings.set_language("ar");
    assert!(strings.set_language(Strings::PSEUDO));
    assert_eq!(strings.language(), Strings::PSEUDO);
    assert!(!strings.is_rtl());
    let play = strings.get("menu.play");
    assert_eq!(play, "[Ƥļàý··]");
    let coins = strings.format("hud.coins", &count(2));
    assert!(coins.starts_with("[2 ") && coins.ends_with(']'), "{coins}");
    assert!(!coins.contains("coins"), "letters are accented: {coins}");
    assert_eq!(strings.get("menu.nothing"), "menu.nothing", "unknown keys stay plain");
    assert!(strings.set_language("en"));
    assert_eq!(strings.get("menu.play"), "Play");
}

#[test]
fn the_other_pseudo_locale_runs_from_right_to_left() {
    let mut strings = tables();
    assert!(strings.set_language(Strings::PSEUDO_RTL));
    assert!(strings.is_rtl());
    let shown = |text: &str| text.chars().filter(char::is_ascii).collect::<String>();
    let coins = strings.format("hud.coins", &count(21));
    assert_eq!(shown(&coins), "21 coins");
    assert!(
        coins.starts_with("21 \u{200f}\u{202e}coins"),
        "the number isn't turned: {coins:?}"
    );
}

#[test]
fn bad_tables_say_what_is_wrong() {
    let err = |json: &str| StringTable::from_json(json).unwrap_err().to_string();
    assert!(err(r#"{"strings": {}}"#).contains("\"language\""));
    assert!(err(r#"{"language": "en", "strings": {"a": 3}}"#).contains("\"a\""));
    assert!(err(r#"{"language": "en", "strings": {"a": {"lots": "x"}}}"#).contains("\"lots\" is not a plural form"));
    assert!(err(r#"{"language": "en", "digits": "0123"}"#).contains("ten characters"));
    assert!(err(r#"{"language": "en", "direction": "up"}"#).contains("direction"));
    assert_eq!(StringTable::from_json("[1]").unwrap_err().kind(), ErrorKind::Decode);
}

fn temp_file(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-locale-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn try_load_strings_reports_a_missing_file_and_load_strings_adds_the_resource() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(
            MemorySource::new("built-in")
                .with("lang/en.json", EN)
                .with("lang/ar.json", AR),
        );
        ctx.assets.load_strings(&mut ctx.world, "lang/en.json");
        ctx.assets.load_strings(&mut ctx.world, "lang/ar.json");
        assert_eq!(ctx.world.resource::<Strings>().languages(), ["en", "ar"]);
        let err = ctx.assets.try_load_strings(&mut ctx.world, "lang/xx.json").unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotFound);
    });
}

/// Loads `path`, edits it on tick 2 with `edit`, and returns `menu.play`'s
/// text on every tick.
fn run_reloading(path: &Path, edit: impl Fn() + 'static) -> Vec<String> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let name = path.to_str().unwrap().to_string();
    let path = path.to_path_buf();
    Game::new("hot", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            log.lock()
                .unwrap()
                .push(ctx.world.resource::<Strings>().get("menu.play").into_owned());
            if ctx.time.sim_tick() == 2 {
                common::reload::edit(&path, &edit);
            }
        })
        .run_headless_with(5, move |ctx| ctx.assets.load_strings(&mut ctx.world, &name));
    seen.lock().unwrap().clone()
}

#[test]
fn an_edited_table_is_reloaded_and_a_broken_one_keeps_the_old_text() {
    let path = temp_file("en.json", EN);
    let p = path.clone();
    let seen = run_reloading(&path, move || {
        std::fs::write(&p, EN.replace("\"Play\"", "\"Start\"")).unwrap()
    });
    assert_eq!(seen, ["Play", "Play", "Play", "Start", "Start"]);

    let path = temp_file("en-broken.json", EN);
    let p = path.clone();
    let seen = run_reloading(&path, move || std::fs::write(&p, "{ not json").unwrap());
    assert!(seen.iter().all(|t| t == "Play"), "{seen:?}");
}

#[test]
fn keyed_labels_follow_the_language_from_the_next_frame() {
    let texts = Arc::new(Mutex::new(Vec::new()));
    let log = texts.clone();
    Game::new("t", 320, 240)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let label = ctx.ui.find("coins").unwrap();
            log.lock().unwrap().push(ctx.ui.text(label).unwrap().to_string());
            if ctx.time.frame() == 1 {
                ctx.world.resource_mut::<Strings>().set_language("ar");
            }
        })
        .run_headless_with(3, |ctx| {
            ctx.world.insert_resource(tables());
            let root = ctx.ui.root().id();
            let label = ctx.ui.label(root, "").name("coins").id();
            ctx.ui.set_text_key(label, "hud.coins", &count(2));
            ctx.ui.push_modeless(root);
        });
    let texts = texts.lock().unwrap().clone();
    assert_eq!(texts.first().map(String::as_str), Some("2 coins"));
    assert_eq!(texts.last().map(String::as_str), Some("عملتان"));
}

#[test]
fn a_keyed_node_uses_the_languages_font_and_its_own_without_one() {
    let mut strings = tables();
    let mut other = None;
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        other = Some(ctx.gfx.load_font("fonts/NotoSansArabic-Subset.ttf"));
    });
    let other = other.unwrap();
    let mut ui = ponko::ui::Ui::default();
    let root = ui.root().id();
    let label = ui.label(root, "").text_key("menu.play").id();
    let own = ui.paint(label).unwrap().font;
    assert_ne!(other, own);
    ui.localize(&strings);
    assert_eq!(ui.text(label), Some("Play"));

    strings.set_font("ar", other);
    strings.set_language("ar");
    ui.localize(&strings);
    assert_eq!(ui.paint(label).unwrap().font, other);
    assert_eq!(ui.text(label), Some("العب"));
    strings.set_language("en");
    ui.localize(&strings);
    assert_eq!(ui.paint(label).unwrap().font, own);

    // Plain text lets go of the key: it no longer follows.
    ui.set_text(label, "Fixed");
    strings.set_language("ar");
    ui.localize(&strings);
    assert_eq!(ui.text(label), Some("Fixed"));
}

#[test]
fn a_tables_font_file_is_loaded_for_its_language_with_the_built_in_font_behind_it() {
    let seen = Arc::new(Mutex::new(None));
    let log = seen.clone();
    let loaded = Arc::new(Mutex::new(None));
    let handle = loaded.clone();
    Game::new("t", 320, 240)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            // Frames count from 1.
            if ctx.time.frame() == 1 {
                ctx.world.resource_mut::<Strings>().set_language("ar");
            } else {
                let play = ctx.ui.find("play").unwrap();
                let font = ctx.ui.paint(play).unwrap().font;
                *log.lock().unwrap() = Some((
                    font,
                    ctx.world.resource::<Strings>().font(),
                    ctx.gfx.font_fallbacks(font).to_vec(),
                    ctx.ui.text(play).unwrap().to_string(),
                ));
            }
        })
        .run_headless_with(3, move |ctx| {
            let ar = AR.replace("\"name\"", "\"font\": \"fonts/NotoSansArabic-Subset.ttf\", \"name\"");
            ctx.assets
                .add_source(MemorySource::new("built-in").with("en.json", EN).with("ar.json", ar));
            ctx.assets.load_strings(&mut ctx.world, "en.json");
            ctx.assets.load_strings(&mut ctx.world, "ar.json");
            assert_eq!(
                ctx.world.resource::<Strings>().table("ar").unwrap().font_path(),
                Some("fonts/NotoSansArabic-Subset.ttf")
            );
            let root = ctx.ui.root().id();
            ctx.ui.label(root, "").text_key("menu.play").name("play");
            ctx.ui.push_modeless(root);
            *handle.lock().unwrap() = Some(ctx.gfx.load_font("fonts/NotoSansArabic-Subset.ttf"));
        });
    let arabic = loaded.lock().unwrap().unwrap();
    let (font, strings_font, fallbacks, text) = seen.lock().unwrap().clone().expect("frame 1 ran");
    assert_eq!(font, arabic, "the label is drawn with the table's font");
    assert_eq!(strings_font, Some(arabic));
    assert_eq!(fallbacks, [Font::DEFAULT], "Latin text inside Arabic still draws");
    assert_eq!(text, "العب");
}

#[test]
#[should_panic(expected = "ponko:")]
fn load_strings_panics_with_the_engine_message_for_a_missing_table() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| ctx.assets.load_strings(&mut ctx.world, "lang/none.json"));
}

#[test]
fn a_table_built_in_code_has_plural_forms_by_category_name() {
    // Forms come from somewhere other than a table file (a spreadsheet
    // export, say) by their CLDR names.
    let mut table = StringTable::new("pl");
    let rows = [
        ("one", "{count} moneta"),
        ("few", "{count} monety"),
        ("many", "{count} monet"),
    ];
    for (name, text) in rows {
        table.set_plural("hud.coins", PluralCategory::from_name(name).unwrap(), text);
    }
    assert_eq!(PluralCategory::from_name("lots"), None);
    let mut strings = Strings::default();
    strings.insert(table);
    assert!(strings.set_language("pl"));
    let coins = |n: i64| strings.format("hud.coins", &[("count", Arg::from(n))]);
    assert_eq!(coins(1), "1 moneta");
    assert_eq!(coins(3), "3 monety");
    assert_eq!(coins(5), "5 monet");
}

#[cfg(feature = "3d")]
#[test]
fn a_sign_in_a_level_keeps_its_key_and_the_name_of_its_font() {
    let sign = ponko::prelude::json!({ "Text3D": {
        "text": "shop.sign", "font": "no/such.ttf", "size": 0.5, "color": { "r": 1.0, "g": 0.5, "b": 0.0, "a": 1.0 },
        "outline": { "r": 0.0, "g": 0.0, "b": 0.0, "a": 0.0 }, "outline_width": 0.0, "softness": 0.0,
        "align": "center", "billboard": true,
    } });
    let level = ponko::prelude::json!({ "format": "ponko-world", "version": 1,
        "entities": [{ "entity": 0, "components": sign }] });
    ponko::prelude::Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        let files = ponko::assets::MemorySource::new("test").with("sign-level.json", level.to_string());
        ctx.assets.add_source(files);
        ctx.load_scene("sign-level.json").unwrap();
        let saved = ctx.world.save().unwrap();
        assert_eq!(saved["entities"][0]["components"], sign);
        ctx.world.spawn((ponko::d3::Text::new("OPEN"),));
        assert!(ctx.world.save().unwrap().to_string().contains(r#""font":null"#));
    });
}

/// What the editor's menu "Language" does to a running game.
#[test]
fn a_running_game_changes_its_language_when_a_tool_asks() {
    use std::io::{BufRead, BufReader, Write};
    use std::time::Duration;
    let (send, addr) = std::sync::mpsc::channel();
    let (say, said) = std::sync::mpsc::channel();
    let game = std::thread::spawn(move || {
        let mut last = String::new();
        Game::new("languages", 1, 1)
            .control_endpoint(true)
            .sim_system(move |ctx: &mut Ctx| {
                let now = ctx.world.resource::<Strings>().get("play").into_owned();
                if now != last {
                    last.clone_from(&now);
                    let _ = say.send(now);
                }
            })
            .run_headless_with(u64::MAX, move |ctx| {
                let table = |code: &str, text: &str| {
                    let mut table = StringTable::new(code);
                    table.set("play", text);
                    table
                };
                let mut strings = Strings::default();
                strings.insert(table("en", "Play"));
                strings.insert(table("de", "Spielen"));
                ctx.world.insert_resource(strings);
                send.send(ctx.control_addr().unwrap()).unwrap();
            })
    });
    let addr = addr.recv_timeout(Duration::from_secs(10)).unwrap();
    let folder = std::env::var_os("PONKO_INSTANCES_DIR").map_or_else(
        || match std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
            Some(data) => PathBuf::from(data).join("ponko/instances"),
            None => PathBuf::from(std::env::var_os("HOME").unwrap()).join(".ponko/instances"),
        },
        PathBuf::from,
    );
    let info = std::fs::read_to_string(folder.join(format!("{}-{}.json", std::process::id(), addr.port()))).unwrap();
    let info: serde_json::Value = serde_json::from_str(&info).unwrap();
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut answers = BufReader::new(stream.try_clone().unwrap()).lines();
    let mut ask = |method: &str, params: serde_json::Value| {
        let ask = serde_json::json!({ "id": 1, "token": info["token"], "method": method, "params": params });
        writeln!(stream, "{ask}").unwrap();
        serde_json::from_str::<serde_json::Value>(&answers.next().unwrap().unwrap()).unwrap()
    };
    assert_eq!(said.recv_timeout(Duration::from_secs(10)).unwrap(), "Play");
    let answer = ask("texts.language", serde_json::json!({ "language": "de" }));
    assert_eq!(
        answer["result"],
        serde_json::json!({ "language": "de", "languages": ["en", "de"] })
    );
    assert_eq!(said.recv_timeout(Duration::from_secs(10)).unwrap(), "Spielen");
    let answer = ask("texts.language", serde_json::json!({ "language": "fr" }));
    assert!(answer["error"].as_str().unwrap().contains("en, de"), "{answer}");
    ask("game.quit", serde_json::json!({}));
    drop(said);
    game.join().unwrap();
}
