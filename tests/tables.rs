//! Tables from spreadsheets: typed rows, mistakes with their row and column,
//! changes while the game runs, and all languages in one file.
mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ponko::assets::MemorySource;
use ponko::locale::{Arg, StringTable, Strings};
use ponko::prelude::*;

// ANCHOR: table
#[derive(serde::Deserialize)]
struct Item {
    name: String,
    price: u32,
    #[serde(default)]
    damage: i32,
    kind: Kind,
    /// The seasons it is sold in: `spring; summer`.
    #[serde(default)]
    seasons: Vec<String>,
    /// Nothing for what can't be planted.
    days_to_grow: Option<f32>,
}

#[derive(serde::Deserialize, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Seed,
    Weapon,
}

fn load_items(ctx: &mut Ctx) {
    ctx.assets.load_table::<Item>(&mut ctx.world, "items.csv");
}

/// What the player pays for `count` of `id`.
fn price(items: &Table<Item>, id: &str, count: u32) -> u32 {
    items[id].price * count
}
// ANCHOR_END: table

const ITEMS: &str = "\
id,name,price,damage,kind,seasons,days_to_grow,#balancing
turnip,Turnip seeds,20,,seed,spring; summer,3.5,cheap on purpose
#,,,,,,,the shop's back room
bow,\"Bow, short\",65,2,weapon,,,
";

fn wrong(text: &str) -> String {
    let wrong = Table::<Item>::from_csv(text).err().expect("a mistake");
    wrong.message().to_string()
}

#[test]
fn rows_are_typed_and_found_by_their_first_column() {
    // The same table from Excel in Germany, and from Google Sheets.
    let german = ITEMS
        .replace("3.5", "3;5")
        .replace("; ", "|")
        .replace(',', "\t")
        .replace(';', ",")
        .replace('|', "; ");
    for text in [ITEMS, &format!("\u{feff}{}", german.replace('\n', "\r\n"))] {
        let items = Table::<Item>::from_csv(text).unwrap();
        let ids: Vec<&str> = items.iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["turnip", "bow"]);
        assert_eq!(price(&items, "turnip", 3), 60);
        assert_eq!(items["turnip"].seasons, ["spring", "summer"]);
        assert_eq!(items["turnip"].days_to_grow, Some(3.5));
        assert_eq!((items["turnip"].damage, items["bow"].damage), (0, 2));
        assert!(items["bow"].name.starts_with("Bow") && items["bow"].days_to_grow.is_none());
        assert_eq!(items.rows()[1].kind, Kind::Weapon);
    }
}

#[test]
fn cells_become_what_the_field_is() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Row {
        yes: bool,
        share: f32,
        at: Vec2,
        color: Color,
        cost: std::collections::BTreeMap<String, u32>,
        text: String,
    }
    let text = "id,yes,share,at,color,cost,text\na,TRUE,35%,1.5;-2,#ff0000,\"{\"\"wood\"\": 3}\",\n";
    let row = &Table::<Row>::from_csv(text).unwrap()["a"];
    assert!(row.yes && row.share == 0.35 && row.text.is_empty());
    assert_eq!((row.at, row.color, row.cost["wood"]), (vec2(1.5, -2.0), Color::RED, 3));
}

#[test]
fn a_mistake_names_its_row_and_column() {
    let head = "id,name,price,kind,seasons,days_to_grow\n";
    let of = |rows: &str| wrong(&format!("{head}{rows}"));
    assert_eq!(of("a,A,4O,seed,,\n"), "row 2, price: \"4O\" is not a number");
    assert_eq!(of("a,\"A\nB\",1,seed,,\n\nb,B,,seed,,\n"), "row 4, price: it is empty");
    assert_eq!(of("a,A,1.5,seed,,\n"), "row 2, price: \"1.5\" is not a whole number");
    assert_eq!(
        of("a,A,-1,seed,,\n"),
        "row 2, price: -1 doesn't fit: it goes from 0 to 4294967295"
    );
    assert!(of("a,A,\"1,200\",seed,,\n").contains("write 1200 or 1.200"));
    assert_eq!(
        of("a,A,1,sead,,\n"),
        "row 2, kind: \"sead\" isn't known, did you mean \"seed\"?"
    );
    assert!(of("a,A,1,seed,,#DIV/0!\n").contains("days_to_grow: the spreadsheet couldn't work it out"));
    // All of them at once, and a name that is there twice.
    let both = of("a,A,1,seed,,\na,B,1,seed,,\n,C,1,seed,,\n");
    assert_eq!(
        both,
        "row 3, id: \"a\" is the name of row 2 too\nrow 4, id: it is empty, and it names the row"
    );
    assert_eq!(
        wrong("id,name,prize,kind\na,A,1,seed\n"),
        "row 1: there is no column \"price\", did you mean \"prize\"? It has id, name, prize, kind"
    );
    assert_eq!(wrong("id,id\n"), "row 1: two columns are named \"id\"");
}

#[test]
fn saving_the_file_changes_the_running_game_and_a_mistake_keeps_the_rows() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = folder.join("tables-reload.csv");
    std::fs::write(&path, ITEMS).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (out, file) = (seen.clone(), path.clone());
    let name = path.to_string_lossy().into_owned();
    Game::new("tables", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            out.lock()
                .unwrap()
                .push(ctx.world.resource::<Table<Item>>()["bow"].price);
            match ctx.time.sim_tick() {
                2 => common::reload::rewrite(&file, &ITEMS.replace("65", "7O")),
                5 => common::reload::rewrite(&file, &ITEMS.replace("65", "70")),
                _ => {}
            }
        })
        .run_headless_with(9, |ctx| ctx.assets.load_table::<Item>(&mut ctx.world, &name));
    let mut seen = seen.lock().unwrap().clone();
    seen.dedup();
    assert_eq!(seen, [65, 70]);
}

#[test]
fn the_guides_table_loads() {
    Game::new("tables", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(MemorySource::new("t").with("items.csv", ITEMS));
        load_items(ctx);
        assert_eq!(ctx.world.resource::<Table<Item>>().len(), 2);
        ctx.assets.add_source(MemorySource::new("u").with("bad.csv", "id\na\n"));
        let wrong = ctx
            .assets
            .try_load_table::<Item>(&mut ctx.world, "bad.csv")
            .unwrap_err();
        assert!(
            wrong
                .message()
                .starts_with("bad.csv: row 1: there is no column \"name\""),
            "{wrong}"
        );
        assert_eq!(wrong.path(), Some("bad.csv"));
    });
}

const TEXTS: &str = "\
key,en,de,pl,#where
@name,English,Deutsch,Polski,
@decimal,,\",\",,
menu.play,Play,Spielen,,the first button
hud.coins#one,{count} coin,{count} Münze,{count} moneta,
hud.coins#few,,,{count} monety,
hud.coins#other,{count} coins,{count} Münzen,{count} monet,
";

#[test]
fn all_languages_stand_in_one_table() {
    Game::new("tables", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets
            .add_source(MemorySource::new("t").with("lang/texts.csv", TEXTS));
        ctx.assets.load_strings(&mut ctx.world, "lang/texts.csv");
        let strings = ctx.world.resource_mut::<Strings>();
        assert_eq!(strings.languages(), ["en", "de", "pl"]);
        let coins = |strings: &Strings, n: i32| strings.format("hud.coins", &[("count", Arg::from(n))]);
        assert_eq!(coins(strings, 1), "1 coin");
        strings.set_language("pl");
        assert_eq!(
            (coins(strings, 3), coins(strings, 5)),
            ("3 monety".into(), "5 monet".into())
        );
        assert_eq!(strings.get("menu.play"), "Play", "not translated yet");
        assert_eq!(strings.table("de").unwrap().name(), "Deutsch");
    });
    let wrong = |text: &str| StringTable::all_from_csv(text).unwrap_err().message().to_string();
    assert_eq!(wrong("key,en\na,A\na,B\n"), "row 3: \"a\" is in row 2 too");
    assert!(wrong("key,en\na#on,A\n").starts_with("row 2: \"on\" of \"a#on\" is not a plural form"));
    assert!(wrong("key,en\na,A\na#one,B\n").starts_with("row 3: \"a\" is there with plural forms and without"));
    assert!(wrong("key,en,de\n@digits,,123\n").starts_with("row 2, de: \"digits\" holds ten"));
}
