//! Menus and HUDs from files (`"format": "ponko-ui"`): opened by one line,
//! driven by names, changed while they are open.

mod common;

use std::path::PathBuf;

use ponko::locale::{StringTable, Strings};
use ponko::prelude::*;
use ponko::ui::{ScreenMode, Ui, UiFile, UiId, UiInput};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

/// A folder of its own for the files of one test.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ponko-ui-files-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Writes a file with this `root` and gives its name.
    fn write(&self, name: &str, root: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, file(root)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(root: &str) -> String {
    let focus = if root.contains("\"buy\"") {
        "\"focus\": \"buy\", "
    } else {
        ""
    };
    format!("{{ \"format\": \"ponko-ui\", \"version\": 1, {focus}\n\"root\": {root} }}")
}

fn frame(ui: &mut Ui, input: UiInput) {
    ui.frame(VIEW, &input);
}

fn still(ui: &mut Ui) {
    frame(ui, UiInput::default());
}

fn click(ui: &mut Ui, id: UiId) {
    ui.layout(VIEW);
    let pointer = ui.rect(id).unwrap().center();
    let input = |pressed, released| UiInput {
        pointer,
        pressed,
        held: pressed,
        released,
        ..Default::default()
    };
    frame(ui, input(true, false));
    frame(ui, input(false, true));
}

const SHOP: &str = r##"{ "kind": "panel", "children": [
  { "kind": "title", "text": "Shop" },
  { "kind": "label", "name": "purse", "text": "{coins} coins" },
  { "kind": "progress", "name": "bar", "value": "{full}" },
  { "kind": "button", "name": "buy", "text": "Buy", "action": "buy", "enabled": "{can_buy}" },
  { "kind": "label", "name": "warning", "text": "Too little", "shown": "{poor}" },
  { "kind": "button", "name": "leave", "text": "Leave", "closes_screen": true }
] }"##;

#[test]
fn a_menu_is_opened_by_one_line_and_driven_by_names() {
    let folder = Folder::new("menu");
    let path = folder.write("shop.json", SHOP);
    let mut ui = Ui::default();
    let shop = ui.open(&path, ScreenMode::Modal);
    assert_eq!(ui.file_problems(&path), [""; 0]);
    assert_eq!(ui.top_screen(), Some(shop));
    let of = |ui: &mut Ui, name| ui.find_in(shop, name).unwrap();
    let (purse, buy, warning, bar) = (
        of(&mut ui, "purse"),
        of(&mut ui, "buy"),
        of(&mut ui, "warning"),
        of(&mut ui, "bar"),
    );
    ui.set(shop, "coins", 12);
    ui.set(shop, "full", 0.25);
    ui.set(shop, "poor", true);
    still(&mut ui);
    assert_eq!(ui.text(purse), Some("12 coins"));
    assert_eq!(ui.value(bar), Some(0.25));
    assert!(ui.is_shown(warning));
    // One that can't be used isn't.
    click(&mut ui, buy);
    assert!(!ui.action(shop, "buy"));
    ui.set(shop, "can_buy", true);
    ui.set(shop, "poor", false);
    click(&mut ui, buy);
    assert!(ui.action(shop, "buy"));
    assert!(!ui.is_shown(warning));
    // It is in the middle of the window.
    let r = ui.rect(shop).unwrap();
    assert!((r.center() - VIEW * 0.5).length() < 1.0, "{r:?}");
    // By name, for tools.
    assert_eq!(ui.find("buy"), Some(buy));
}

#[test]
fn it_is_used_with_the_keyboard_and_closes_as_any_screen() {
    let folder = Folder::new("keys");
    let path = folder.write("shop.json", SHOP);
    let mut ui = Ui::default();
    let shop = ui.open(&path, ScreenMode::Modal);
    ui.set(shop, "can_buy", true);
    still(&mut ui);
    assert_eq!(
        ui.focus(),
        ui.find_in(shop, "buy"),
        "it opens on the button the file says"
    );
    frame(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(ui.action(shop, "buy"));
    let leave = ui.find_in(shop, "leave").unwrap();
    click(&mut ui, leave);
    assert_eq!(ui.top_screen(), None);
    // The systems that read it still can; then it is gone, and driving it on
    // does nothing.
    assert!(ui.widget(shop).is_some());
    for _ in 0..40 {
        still(&mut ui);
    }
    assert!(ui.widget(shop).is_none());
    ui.set(shop, "coins", 5);
    assert!(!ui.action(shop, "buy"));
    // Again, by Escape.
    let shop = ui.open(&path, ScreenMode::Modal);
    still(&mut ui);
    frame(
        &mut ui,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(!ui.is_screen(shop));
}

/// The key that opens a menu and the one that closes it in one frame.
#[test]
fn a_menu_closed_in_the_frame_it_was_opened_is_gone_too() {
    let folder = Folder::new("at_once");
    let path = folder.write("shop.json", SHOP);
    let mut ui = Ui::default();
    let screen = ui.open(&path, ScreenMode::Modal);
    ui.close(screen);
    let hud = ui.open_hud(&path);
    ui.close(hud);
    for _ in 0..40 {
        still(&mut ui);
    }
    assert!(ui.widget(screen).is_none() && ui.widget(hud).is_none());
    assert_eq!(ui.file_screen(&path), None);
}

#[test]
fn a_node_the_game_removed_is_not_found() {
    let folder = Folder::new("removed");
    let path = folder.write("shop.json", SHOP);
    let mut ui = Ui::default();
    let shop = ui.open(&path, ScreenMode::Modal);
    let buy = ui.find_in(shop, "buy").unwrap();
    ui.remove(buy);
    assert_eq!((ui.find_in(shop, "buy"), ui.find("buy")), (None, None));
    // What a value or a click would have changed on it is let be.
    ui.set(shop, "can_buy", true);
    still(&mut ui);
    assert!(!ui.action(shop, "buy"));
}

#[test]
fn it_opens_on_the_first_button_there_is() {
    const TITLE: &str = r#"{ "kind": "panel", "children": [
        { "kind": "button", "name": "buy", "text": "Continue", "shown": "{saved}" },
        { "kind": "button", "name": "new", "text": "New game" } ] }"#;
    let folder = Folder::new("first");
    let path = folder.write("title.json", TITLE);
    for (saved, name) in [(true, "buy"), (false, "new")] {
        let mut ui = Ui::default();
        let title = ui.open(&path, ScreenMode::Modeless);
        for _ in 0..3 {
            ui.set(title, "saved", saved);
            still(&mut ui);
        }
        assert_eq!(ui.focus(), ui.find_in(title, name), "saved: {saved}");
    }
}

#[test]
fn the_focus_given_to_a_row_goes_to_the_button_in_it() {
    let row = |ui: &mut Ui, on: UiId, enabled| {
        let row = ui.panel(on).id();
        ui.label(row, "Tuesday, 22:10");
        let load = ui.button(row, "Load").enabled(enabled).id();
        let delete = ui.button(row, "Delete").enabled(enabled).id();
        (row, load, delete)
    };
    let mut ui = Ui::default();
    let list = ui.root().id();
    let (broken, ..) = row(&mut ui, list, false);
    let (first, load, _) = row(&mut ui, list, true);
    let (second, _, delete) = row(&mut ui, list, true);
    ui.set_initial_focus(delete, true);
    ui.push_modeless(list);
    assert!(ui.set_focus(first));
    assert_eq!(ui.focus(), Some(load));
    assert!(ui.set_focus(second));
    assert_eq!(ui.focus(), Some(delete), "the one that is marked");
    assert!(!ui.set_focus(broken));
    assert_eq!(ui.focus(), Some(delete), "nothing in it can have it");
}

#[test]
fn two_copies_of_a_file_have_their_own_names_and_values() {
    let folder = Folder::new("copies");
    let path = folder.write("shop.json", SHOP);
    let mut ui = Ui::default();
    let desk = ui.root().id();
    let (a, b) = (ui.add_file(desk, &path), ui.add_file(desk, &path));
    ui.push_modeless(desk);
    ui.set(a, "coins", 1);
    ui.set(b, "coins", 2);
    ui.set(b, "can_buy", true);
    still(&mut ui);
    let purses = [a, b].map(|s| ui.find_in(s, "purse").unwrap());
    assert_eq!(purses.map(|p| ui.text(p).unwrap().to_owned()), ["1 coins", "2 coins"]);
    let buy = ui.find_in(b, "buy").unwrap();
    click(&mut ui, buy);
    assert_eq!((ui.action(a, "buy"), ui.action(b, "buy")), (false, true));
}

#[test]
fn a_hud_shows_values_and_takes_no_input() {
    let folder = Folder::new("hud");
    let path = folder.write(
        "hud.json",
        r#"{ "kind": "column", "children": [
            { "kind": "label", "name": "score", "text": "{score}" },
            { "kind": "label", "name": "time", "text": "{seconds:1} s", "layout": { "pin": "bottom_right" } } ] }"#,
    );
    let mut ui = Ui::default();
    let hud = ui.open_hud(&path);
    ui.set(hud, "seconds", 4.12345);
    ui.set(hud, "score", "9 {not a value}");
    still(&mut ui);
    let [score, time] = ["score", "time"].map(|n| ui.find_in(hud, n).unwrap());
    assert_eq!(ui.text(score), Some("9 {not a value}"));
    assert_eq!(ui.text(time), Some("4.1 s"));
    assert!(ui.is_hud(hud) && !ui.wants_keyboard());
    let corner = ui.rect(time).unwrap().max;
    assert!(corner.x > 750.0 && corner.y > 550.0, "{corner}");
    ui.close(hud);
    assert!(!ui.is_hud(hud));
}

/// What is wrong is said with its line, and the rest is there.
#[test]
fn a_mistake_is_told_and_the_rest_is_shown() {
    let folder = Folder::new("mistakes");
    let path = folder.write(
        "menu.json",
        r##"{ "kind": "panel", "children": [
            { "kind": "buton", "text": "Play" },
            { "kind": "button", "name": "quit", "text": "Quit", "colour": "#fff" },
            { "kind": "label", "width": 30, "text": "Hi", "text_size": "big" },
            { "kind": "button", "name": "quit", "text": "Again", "layout": { "align_self": "middle" } }
        ] }"##,
    );
    let mut ui = Ui::default();
    let menu = ui.open(&path, ScreenMode::Modal);
    let problems = ui.file_problems(&path).join("\n");
    for expected in [
        "line 3: root > child 1: there is no kind \"buton\"; did you mean \"button\"?",
        "line 4: root > quit: a \"button\" has no key \"colour\"; did you mean \"color\"?",
        "line 5: root > child 3: a \"label\" has no key \"width\"; it belongs in \"layout\"",
        "line 5: root > child 3: \"text_size\" is \"big\", but takes a number from 0 on",
        "line 6: root > quit: another node is named \"quit\" already",
        "line 6: root > quit > layout: \"align_self\" is \"middle\", but takes one of start, center, end, stretch",
    ] {
        assert!(problems.contains(expected), "{expected}\nis not in\n{problems}");
    }
    still(&mut ui);
    let quit = ui.find_in(menu, "quit").unwrap();
    assert_eq!(ui.text(quit), Some("Quit"));
}

#[test]
fn a_missing_file_is_a_box_that_says_so() {
    let folder = Folder::new("missing");
    let path = folder.path("nothing.json").to_str().unwrap().to_owned();
    let mut ui = Ui::default();
    let menu = ui.open(&path, ScreenMode::Modal);
    still(&mut ui);
    assert!(ui.is_shown(menu) && ui.file_problems(&path).len() == 1);
    assert!(ui.rect(menu).unwrap().size().min_element() > 40.0);
    // It closes as the menu would.
    frame(
        &mut ui,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert_eq!(ui.top_screen(), None);
}

#[test]
fn what_is_loaded_and_saved_is_the_same_file() {
    let text = file(SHOP);
    let mut shop = UiFile::parse(&text).unwrap();
    assert_eq!(shop.to_text(), text);
    let names = shop.names();
    assert_eq!(names.values, ["coins", "full", "can_buy", "poor"]);
    assert_eq!(names.actions, ["buy"]);
    // One change is one place in the text.
    shop.json_mut()["root"]["children"][1]["text"] = "{coins} gold".into();
    assert_eq!(shop.to_text(), text.replace("{coins} coins", "{coins} gold"));
    // An unknown key of a later version is kept.
    let later = text.replace("\"text\": \"Shop\"", "\"text\": \"Shop\", \"glow\": 3");
    let file = UiFile::parse(&later).unwrap();
    assert_eq!((file.to_text() == later, file.problems().len()), (true, 1));
}

/// Texts by their names in the string tables take the same values.
#[test]
fn texts_of_the_string_tables_take_the_values() {
    let folder = Folder::new("keys-of-tables");
    let path = folder.write(
        "shop.json",
        r#"{ "kind": "panel", "children": [
            { "kind": "label", "name": "purse", "text_key": "purse" },
            { "kind": "dropdown", "name": "size", "item_keys": ["small", "big"], "selected": 1 } ] }"#,
    );
    let mut strings = Strings::default();
    for table in [
        r#"{ "language": "en", "strings": { "purse": "{coins} coins", "small": "Small", "big": "Big" } }"#,
        r#"{ "language": "de", "strings": { "purse": "{coins} Taler", "small": "Klein", "big": "Groß" } }"#,
    ] {
        strings.insert(StringTable::from_json(table).unwrap());
    }
    strings.set_language("en");
    let mut ui = Ui::default();
    let shop = ui.open(&path, ScreenMode::Modal);
    ui.set(shop, "coins", 3);
    ui.localize(&strings);
    let [purse, size] = ["purse", "size"].map(|n| ui.find_in(shop, n).unwrap());
    assert_eq!(ui.text(purse), Some("3 coins"));
    assert_eq!(ui.selected(size), Some(1));
    ui.set(shop, "coins", 4);
    strings.set_language("de");
    ui.localize(&strings);
    assert_eq!(ui.text(purse), Some("4 Taler"));
    assert_eq!(ui.items(size).unwrap(), ["Klein", "Groß"]);
    assert_eq!(ui.selected(size), Some(1));
}

const FORM: &str = r#"{ "kind": "panel", "children": [
  { "kind": "text_input", "name": "name", "text": "Ada" },
  { "kind": "slider", "name": "volume", "value": 0.5 },
  { "kind": "scroll", "name": "log", "layout": { "height": 60 }, "children": [
    { "kind": "label", "text": "one", "layout": { "height": 100 } },
    { "kind": "label", "text": "two", "layout": { "height": 100 } } ] },
  { "kind": "button", "text": "Go" }
] }"#;

/// A saved file changes the open screen, which stays as the player had it.
#[test]
fn a_saved_file_changes_the_screen_and_keeps_what_the_player_did() {
    let folder = Folder::new("reload");
    let path = folder.write("form.json", FORM);
    let on_disk = folder.path("form.json");
    let mut form = None;
    Game::new("ui files", 800, 600)
        .hot_reload(true)
        .headless_frames(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let ui = &mut ctx.ui;
            if form.is_none() {
                let screen = ui.open(&path, ScreenMode::Modal);
                form = Some([
                    screen,
                    ui.find("name").unwrap(),
                    ui.find("volume").unwrap(),
                    ui.find("log").unwrap(),
                ]);
            }
            let [screen, input, volume, log] = form.unwrap();
            let now = |ui: &mut Ui| {
                assert_eq!(ui.focus(), Some(input));
                assert_eq!(ui.text(input), Some("Grace"));
                assert_eq!(ui.value(volume), Some(0.9));
                assert_eq!(ui.scroll(log), Some(vec2(0.0, 30.0)));
            };
            match tick {
                2 => {
                    ui.set_focus(input);
                    ui.set_text(input, "Grace");
                    ui.set_value(volume, 0.9);
                    ui.set_scroll(log, vec2(0.0, 30.0));
                    // A new title, the button renamed and moved up.
                    let changed = FORM
                        .replace(
                            r#""children": [
  { "kind": "text_input""#,
                            r#""children": [
  { "kind": "title", "name": "title", "text": "New" },
  { "kind": "button", "text": "Go on" },
  { "kind": "text_input""#,
                        )
                        .replace(",\n  { \"kind\": \"button\", \"text\": \"Go\" }", "");
                    assert_ne!(changed, FORM);
                    // Another one of the file, removed in the same moment.
                    let spare = ui.load(&path);
                    ui.remove(spare);
                    common::reload::rewrite(&on_disk, file(&changed));
                }
                4 => {
                    assert!(ui.find_in(screen, "title").is_some(), "the new file is shown");
                    now(ui);
                    common::reload::rewrite(&on_disk, "{ \"format\": ");
                }
                6 => {
                    assert_eq!(ui.file_problems(&path).len(), 1, "what is wrong is told");
                    assert!(ui.find_in(screen, "title").is_some(), "and the screen stays");
                    now(ui);
                    common::reload::rewrite(&on_disk, file(FORM));
                }
                8 => {
                    assert!(ui.find("title").is_none() && ui.file_problems(&path).is_empty());
                    now(ui);
                }
                _ => {}
            }
        })
        .run_headless(9);
}

#[test]
fn every_kind_of_node_is_made_and_made_again() {
    let folder = Folder::new("kinds");
    let all = r##"{ "kind": "column", "children": [
        { "kind": "row", "children": [ { "kind": "image", "name": "image", "texture": "{face}" }, { "kind": "spinner" } ] },
        { "kind": "grid", "layout": { "columns": 3, "gap": 4 }, "children": [
            { "kind": "toggle", "name": "toggle", "text": "On", "value": true },
            { "kind": "number_field", "name": "number", "value": 7, "min": 0, "max": 9 },
            { "kind": "key_binding", "layout": { "span": 2 } } ] },
        { "kind": "tabs", "name": "tabs", "selected": 1, "children": [
            { "kind": "tab", "text": "A", "children": [ { "kind": "chart", "chart": "bars" } ] },
            { "kind": "tab", "text": "B", "children": [ { "kind": "table", "headers": ["Name", "Score"] } ] } ] },
        { "kind": "radio_group", "name": "radios", "selected": 1, "children": [
            { "kind": "radio", "text": "Easy" }, { "kind": "radio", "text": "Hard" } ] },
        { "kind": "split", "value": 0.3, "layout": { "flow": "column" }, "children": [
            { "kind": "list", "name": "list", "items": ["a", "b"] }, { "kind": "color_picker", "value": "#ff0000" } ] },
        { "kind": "window", "name": "window", "text": "Map", "layout": { "width": 300, "height": 200 }, "children": [
            { "kind": "color_button", "name": "colour", "value": "{tint}" } ] },
        { "kind": "dropdown", "items": ["x", "y"] }
    ] }"##;
    let path = folder.write("all.json", all);
    let on_disk = folder.path("all.json");
    let (mut opened, mut face) = (None, None);
    Game::new("ui files", 800, 600)
        .hot_reload(true)
        .headless_frames(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let face = *face.get_or_insert_with(|| ctx.gfx.create_texture(20, 30, &[255; 20 * 30 * 4]));
            let ui = &mut ctx.ui;
            let screen = *opened.get_or_insert_with(|| ui.open(&path, ScreenMode::Modal));
            ui.set(screen, "face", face);
            ui.set(screen, "tint", Color::GREEN);
            assert_eq!(ui.file_problems(&path), [""; 0]);
            match tick {
                2 | 5 => {
                    let mut of = |name| ui.find_in(screen, name).unwrap();
                    let [tabs, radios, number, colour, image] =
                        ["tabs", "radios", "number", "colour", "image"].map(&mut of);
                    assert_eq!((ui.selected(tabs), ui.selected(radios)), (Some(1), Some(1)));
                    assert_eq!(ui.number(number), Some(7.0));
                    assert_eq!(ui.color(colour), Some(Color::GREEN));
                    assert_eq!(ui.rect(image).unwrap().size(), vec2(20.0, 30.0));
                    if tick == 2 {
                        let changed = all
                            .replace("\"A\"", "\"First\"")
                            .replace("columns\": 3", "columns\": 2");
                        common::reload::rewrite(&on_disk, file(&changed));
                    } else {
                        let first = ui.tab_button(tabs, 0).unwrap();
                        assert_eq!(ui.text(first), Some("First"));
                    }
                }
                _ => {}
            }
        })
        .run_headless(6);
}

#[test]
fn an_editor_finds_the_nodes_of_a_file_and_not_those_of_its_parts() {
    let folder = Folder::new("nodes");
    folder.write(
        "card.json",
        r#"{ "kind": "panel", "children": [ { "kind": "label", "text": "In the part" }, { "kind": "slot" } ] }"#,
    );
    let part = folder.path("card.json");
    let path = folder.write(
        "menu.json",
        &format!(
            r#"{{ "kind": "panel", "children": [
              {{ "kind": "label", "text": "First" }},
              {{ "kind": "part", "file": {part:?}, "children": [ {{ "kind": "label", "text": "Given" }} ] }} ] }}"#
        ),
    );
    let mut ui = Ui::default();
    let menu = ui.open(&path, ScreenMode::Modal);
    still(&mut ui);
    let nodes: Vec<_> = ui.file_nodes(menu).collect();
    let at: Vec<&[usize]> = nodes.iter().map(|n| &n.at[..]).collect();
    assert_eq!(at, [&[][..], &[0], &[1], &[1, 0]]);
    assert_eq!(nodes[0].id, menu);
    assert_eq!(ui.text(nodes[3].id), Some("Given"));
    let outer = ui.rect(nodes[2].id).unwrap();
    assert!(outer.contains(ui.rect(nodes[3].id).unwrap().center()));

    // A change that something else wrote.
    folder.write(
        "menu.json",
        r#"{ "kind": "panel", "children": [ { "kind": "label", "text": "Only" } ] }"#,
    );
    ui.read_file_again(&path).unwrap();
    still(&mut ui);
    assert_eq!(ui.file_nodes(menu).count(), 2);
    std::fs::write(&path, "{ \"format\": ").unwrap();
    assert!(ui.read_file_again(&path).is_err());
    assert_eq!(ui.file_nodes(menu).count(), 2);
}

#[test]
fn a_change_leaves_the_rest_of_the_text_alone() {
    let before =
        "{ \"format\": \"ponko-ui\",   \"version\": 1,\n  \"root\": { \"kind\": \"panel\", \"mine\": [1,2] } }\n";
    let mut now: serde_json::Value = serde_json::from_str(before).unwrap();
    assert_eq!(ponko::ui::patched_text(before, &now).unwrap(), before);
    now["root"]["text_size"] = 20.into();
    now["root"]["name"] = "box".into();
    // Before the key only the game knows, which keeps its own text.
    let after = before.replace("\"mine\"", "\"name\": \"box\", \"text_size\": 20, \"mine\"");
    assert_eq!(ponko::ui::patched_text(before, &now).unwrap(), after);

    // A new key goes where people write it, and what gets too long for one
    // line has a line for each thing in it.
    let before = r#"{ "format": "ponko-ui", "version": 1, "root": { "kind": "button", "text": "Play" } }"#;
    let mut now: serde_json::Value = serde_json::from_str(before).unwrap();
    now["root"]["name"] = "play".into();
    assert_eq!(
        ponko::ui::patched_text(before, &now).unwrap(),
        before.replace(r#""text""#, r#""name": "play", "text""#)
    );
    now["root"] = serde_json::json!({ "kind": "column", "children": [{ "kind": "button", "name": "play" }] });
    let text = ponko::ui::patched_text(before, &now).unwrap();
    assert!(
        text.contains("\n      { \"kind\": \"button\", \"name\": \"play\" }\n"),
        "{text}"
    );
}

/// What a check of a screen finds, by the names of the nodes.
fn found(ui: &mut Ui, menu: UiId, limits: &ponko::ui::UiLimits) -> Vec<(String, &'static str)> {
    let flaws = ui.check(menu, limits).into_iter();
    flaws
        .map(|f| (ui.name(f.id).unwrap_or_default().to_string(), f.kind.word()))
        .collect()
}

#[test]
fn a_check_finds_what_a_player_would_stumble_over() {
    use ponko::ui::UiLimits;
    let folder = Folder::new("check");
    let path = folder.write(
        "menu.json",
        r#"{ "kind": "column", "layout": { "width": 500, "height": 400 }, "children": [
          { "kind": "button", "name": "fits", "text": "Play" },
          { "kind": "button", "name": "long", "text": "Alles auf einmal verkaufen", "layout": { "width": 80, "align_self": "start" } },
          { "kind": "label", "name": "small", "text": "Tiny", "text_size": 8 },
          { "kind": "label", "name": "meant", "text": "Tiny too", "text_size": 8, "fine": ["letters"] },
          { "kind": "row", "layout": { "width": 90, "align_self": "start" }, "children": [
            { "kind": "label", "name": "out", "text": "Much too long for a row" } ] },
          { "kind": "label", "name": "wraps", "wrap": true, "text": "Two lines have room here",
            "layout": { "width": 120, "align_self": "start" } },
          { "kind": "label", "name": "flat", "wrap": true, "text": "Two lines have no room here",
            "layout": { "width": 120, "height": 20, "align_self": "start" } } ] }"#,
    );
    let mut ui = Ui::default();
    let menu = ui.open(&path, ScreenMode::Modal);
    still(&mut ui);
    let all = found(&mut ui, menu, &UiLimits::default());
    let all: Vec<_> = all.iter().map(|(name, word)| (name.as_str(), *word)).collect();
    assert_eq!(
        all,
        [
            ("long", "cut"),
            ("small", "letters"),
            ("out", "outside"),
            ("flat", "cut")
        ]
    );
    // A finger wants more than a mouse.
    let touch = found(&mut ui, menu, &UiLimits::touch());
    assert!(touch.contains(&("fits".into(), "target")), "{touch:?}");

    // Under the camera of a phone.
    let path = folder.write(
        "hud.json",
        r#"{ "kind": "panel", "layout": { "width": "fill", "height": "fill" }, "children": [
          { "kind": "label", "name": "coins", "text": "60", "layout": { "pin": "top", "offset": [0, -30] } } ] }"#,
    );
    let hud = ui.open_hud(&path);
    ui.set_safe_area(Some(Rect {
        min: vec2(0.0, 47.0),
        max: VIEW,
    }));
    still(&mut ui);
    assert_eq!(
        found(&mut ui, hud, &UiLimits::default()),
        [("coins".to_string(), "covered")]
    );
}

#[test]
fn the_focus_goes_the_ways_that_the_file_names() {
    use ponko::ui::{UiDirection, UiLimits};
    let folder = Folder::new("ways");
    let menu = |ways: &str| {
        format!(
            r#"{{ "kind": "column", "layout": {{ "width": 400 }}, "children": [
              {{ "kind": "button", "name": "a", "text": "A"{ways} }},
              {{ "kind": "button", "name": "b", "text": "B" }},
              {{ "kind": "button", "name": "c", "text": "C" }} ] }}"#
        )
    };
    let path = folder.write("menu.json", &menu(r#", "neighbors": { "up": "c", "down": "c" }"#));
    let mut ui = Ui::default();
    let screen = ui.open(&path, ScreenMode::Modal);
    still(&mut ui);
    let [a, b, c] = ["a", "b", "c"].map(|name| ui.find_in(screen, name).unwrap());
    assert_eq!(ui.focus_after(a, UiDirection::Up), Some(c));
    assert_eq!(ui.focus_after(a, UiDirection::Down), Some(c));
    assert_eq!(ui.focus_after(b, UiDirection::Up), Some(a));
    assert_eq!(ui.focus_after(c, UiDirection::Down), None);
    assert!(ui.check(screen, &UiLimits::default()).is_empty());
    // Only up leads out of C, and always past B.
    let only = menu(r#", "neighbors": { "down": "c" }"#).replace(r#""C""#, r#""C", "neighbors": { "up": "a" }"#);
    folder.write("menu.json", &only);
    ui.read_file_again(&path).unwrap();
    still(&mut ui);
    assert_eq!(
        found(&mut ui, screen, &UiLimits::default()),
        [("b".to_string(), "unreachable")]
    );
    // Back to where they lie.
    folder.write("menu.json", &menu(""));
    ui.read_file_again(&path).unwrap();
    still(&mut ui);
    assert_eq!(ui.focus_after(a, UiDirection::Up), None);
    assert_eq!(ui.focus_after(a, UiDirection::Down), Some(b));
    folder.write("menu.json", &menu(r#", "neighbors": { "down": "d" }"#));
    ui.read_file_again(&path).unwrap();
    let problems = ui.file_problems(&path).join("\n");
    assert!(problems.contains("no node is named \"d\""), "{problems}");
}

#[test]
fn a_value_in_a_rich_text_is_shown_as_it_is() {
    let folder = Folder::new("rich");
    let path = folder.write(
        "chat.json",
        r#"{ "kind": "column", "children": [
  { "kind": "label", "name": "line", "rich": true, "text": "[b]{who}[/b] says hello" },
  { "kind": "label", "name": "sign", "rich": true, "text": "{hint}" } ] }"#,
    );
    let mut ui = Ui::default();
    let chat = ui.open(&path, ScreenMode::Modeless);
    ui.set(chat, "who", "[i]Ann");
    ui.set(chat, "hint", "[b]Mind[/b] the gap");
    still(&mut ui);
    let says = |ui: &Ui, name: &str| ui.accessible_name(ui.find(name).unwrap()).map(str::to_string);
    assert_eq!(says(&ui, "line").as_deref(), Some("[i]Ann says hello"));
    assert_eq!(
        says(&ui, "sign").as_deref(),
        Some("Mind the gap"),
        "the game's own text"
    );
}

#[test]
fn a_tooltip_and_what_a_screen_reader_says_have_values_of_the_game() {
    let folder = Folder::new("said");
    let slot = r#"{ "kind": "button", "name": "slot", "tooltip": "{item}, {count} of them",
        "accessible_name": "{item}", "accessible_description": "Slot {slot}" }"#;
    let path = folder.write("slot.json", slot);
    let mut ui = Ui::default();
    let screen = ui.open(&path, ScreenMode::Modeless);
    let said = |ui: &Ui| {
        let slot = ui.find("slot").unwrap();
        let name = ui.accessible_name(slot).unwrap().to_string();
        (
            name,
            [ui.tooltip(slot), ui.accessible_description(slot)].map(|t| t.unwrap_or_default().to_string()),
        )
    };
    ui.set(screen, "item", "Turnip");
    ui.set(screen, "count", 3);
    ui.set(screen, "slot", 1);
    assert_eq!(
        said(&ui),
        ("Turnip".into(), ["Turnip, 3 of them".into(), "Slot 1".into()])
    );
    ui.set(screen, "item", "Leek");
    assert_eq!(said(&ui), ("Leek".into(), ["Leek, 3 of them".into(), "Slot 1".into()]));
}
