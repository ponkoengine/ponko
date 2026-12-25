//! Engine calls a game makes every frame, held to no heap allocation once
//! warm: filling a localized line with numbers and a plural
//! (`Strings::format_into` into a string the game keeps) and asking whether
//! a save file is there (`Storage::exists`). Each check reads the count of
//! the system that makes the call, which is its own thread's, so another
//! test running meanwhile doesn't change it.

use ponko::locale::{Arg, StringTable, Strings};
use ponko::perf::CountingAllocator;
use ponko::prelude::*;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// A HUD line kept between frames, and the strings it is filled from.
struct Hud {
    strings: Strings,
    line: String,
}

/// Fills the HUD line the way a HUD does every frame: an integer with
/// group separators, a number with decimals, a plural picked by a count,
/// in a language whose plural rules and digits differ from English.
fn hud(ctx: &mut Ctx) {
    let frame = ctx.time.frame();
    ctx.world.resource_scope::<Hud, _>(|_, hud| {
        let args = [
            ("points", Arg::from(12_500 + frame)),
            ("time", Arg::from(frame as f64 * 0.25)),
            ("count", Arg::from(frame % 7)),
        ];
        hud.strings.format_into("hud", &args, &mut hud.line);
        assert!(!hud.line.is_empty());
    });
}

#[test]
fn filling_a_localized_line_allocates_nothing() {
    let game = Game::new("t", 320, 240).headless_frames(true).system(hud);
    let (_world, report) = game.profile_headless_with(30, 120, |ctx| {
        let mut strings = Strings::default();
        let table = r#"{"language": "pl-PL", "decimal": ",", "group": " ", "strings": {
            "hud": "{points} pkt, {time:2} s",
            "coins": {"one": "{count} moneta", "few": "{count} monety", "many": "{count} monet", "other": "{count} monety"}}}"#;
        strings.insert(StringTable::from_json(table).expect("a valid table"));
        let mut hud = Hud {
            strings,
            line: String::with_capacity(64),
        };
        // The plural form, then the line with numbers, both checked once.
        hud.strings.format_into("coins", &[("count", Arg::from(5))], &mut hud.line);
        assert_eq!(hud.line, "5 monet");
        hud.strings.format_into(
            "hud",
            &[("points", Arg::from(12_500)), ("time", Arg::from(1.5))],
            &mut hud.line,
        );
        assert_eq!(hud.line, "12 500 pkt, 1,50 s");
        ctx.world.insert_resource(hud);
    });
    let hud = report.system("hud").expect("the hud system ran");
    assert_eq!(hud.allocs_per_frame, 0.0, "{report}");
}

/// Asks every frame whether the save is there, as a title screen does to
/// show "Continue".
fn has_save(ctx: &mut Ctx) {
    assert!(ctx.storage.exists("saves/slot1.json"));
}

#[test]
fn asking_whether_a_file_exists_allocates_nothing() {
    let dir = std::env::temp_dir().join(format!("ponko-steady-alloc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let game = Game::new("t", 320, 240)
        .data_dir(&dir)
        .headless_frames(true)
        .system(has_save);
    let (_world, report) = game.profile_headless_with(30, 120, |ctx| {
        ctx.storage
            .write("saves/slot1.json", b"{}")
            .expect("the data folder is writable");
        assert!(ctx.storage.exists("saves/slot1.json"));
        assert!(!ctx.storage.exists("saves/slot2.json"));
        // Windows' device names are refused whatever their case.
        assert!(!ctx.storage.exists("con.json") && !ctx.storage.exists("Lpt1"));
    });
    let _ = std::fs::remove_dir_all(&dir);
    let has_save = report.system("has_save").expect("the system ran");
    assert_eq!(has_save.allocs_per_frame, 0.0, "{report}");
}

/// The ids of a HUD's nodes: a line that changes every frame and one that
/// stays.
#[derive(Clone, Copy)]
struct Panel {
    time: ponko::ui::UiId,
    health: ponko::ui::UiId,
}

/// Writes a HUD anew every frame, kept nodes and drawn text alike.
fn write_hud(ctx: &mut Ctx) {
    let panel = *ctx.world.resource::<Panel>();
    let tick = 100 + ctx.time.sim_tick() % 800;
    ctx.ui.set_text(panel.time, format_args!("{tick} s"));
    ctx.ui.set_text(panel.health, format_args!("Health {} / {}", 3, 5));
    let line = format_args!("Shards {tick} / {}", 900);
    ctx.gfx.draw_text(line, vec2(10.0, 10.0), 18.0, Color::WHITE);
}

#[test]
fn a_hud_written_with_format_args_every_frame_allocates_nothing() {
    let game = Game::new("t", 320, 240).headless_frames(true).system(write_hud);
    let (world, report) = game.profile_headless_with(30, 120, |ctx| {
        use ponko::ui::{UiLayout, UiWidget};
        let time = ctx.ui.add(UiWidget::Label, UiLayout::auto());
        let health = ctx.ui.add(UiWidget::Label, UiLayout::auto());
        ctx.world.insert_resource(Panel { time, health });
    });
    drop(world);
    let hud = report.system("write_hud").expect("the system ran");
    assert_eq!(hud.allocs_per_frame, 0.0, "{report}");
}
