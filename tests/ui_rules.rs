//! One menu for every screen: what a file says about small windows, phones
//! and controllers (`"when"`), smallest and largest sizes, pins and the
//! notch, and languages from right to left.

use std::path::PathBuf;

use ponko::input::{FakeGamepads, GamepadButton, GamepadInfo};
use ponko::locale::{StringTable, Strings};
use ponko::prelude::*;
use ponko::ui::{ScreenMode, Ui, UiAlign, UiDevice, UiFile, UiId, UiInput, UiLayout, UiLimits, UiPin};

const WIDE: Vec2 = Vec2::new(1280.0, 800.0);
const PHONE: Vec2 = Vec2::new(390.0, 844.0);

/// A folder of its own for the files of one test.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ponko-ui-rules-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Writes a file with these keys and gives its name.
    fn write(&self, name: &str, keys: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, file(keys)).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(keys: &str) -> String {
    format!("{{ \"format\": \"ponko-ui\", \"version\": 1,\n{keys} }}")
}

fn still(ui: &mut Ui, view: Vec2) {
    ui.frame(view, &UiInput::default());
}

fn rect(ui: &mut Ui, screen: UiId, name: &str) -> Rect {
    let id = ui.find_in(screen, name).unwrap();
    ui.rect(id).unwrap()
}

const SHOP: &str = r#""focus": "bow",
"when": [
  { "narrower_than": 600, "change": {
      "goods": { "layout": { "columns": 1 } }, "preview": { "shown": false } } },
  { "touch": true, "change": { "buy": { "layout": { "height": 56 } } } },
  { "controller": true, "change": { "hint": { "text": "Press A" } } }
],
"root": { "kind": "column", "children": [
  { "kind": "grid", "name": "goods", "layout": { "columns": 3 }, "children": [
    { "kind": "button", "name": "bow", "text": "Bow" },
    { "kind": "button", "name": "axe", "text": "Axe" },
    { "kind": "button", "name": "map", "text": "Map" } ] },
  { "kind": "button", "name": "preview", "text": "Look closer" },
  { "kind": "text_input", "name": "search" },
  { "kind": "label", "name": "hint", "text": "Click" },
  { "kind": "button", "name": "buy", "text": "Buy", "layout": { "height": 30 } }
] }"#;

#[test]
fn a_shop_has_one_column_as_soon_as_the_window_is_narrow() {
    let folder = Folder::new("shop");
    let mut ui = Ui::default();
    still(&mut ui, WIDE);
    let shop = ui.open(&folder.write("shop.json", SHOP), ScreenMode::Modal);
    still(&mut ui, WIDE);
    let [bow, map] = ["bow", "map"].map(|name| rect(&mut ui, shop, name));
    assert_eq!(bow.min.y, map.min.y);
    let (search, preview) = (
        ui.find_in(shop, "search").unwrap(),
        ui.find_in(shop, "preview").unwrap(),
    );
    ui.set_text(search, "rope");
    ui.set_focus(preview);

    still(&mut ui, vec2(500.0, 800.0));
    let [bow, map] = ["bow", "map"].map(|name| rect(&mut ui, shop, name));
    assert!(map.min.y > bow.max.y && map.min.x == bow.min.x, "{bow:?} {map:?}");
    assert_eq!(ui.find_in(shop, "search"), Some(search), "the same node");
    assert_eq!(ui.text(search), Some("rope"));
    assert!(!ui.is_shown(preview));
    // What had the focus is gone: what was nearest to it has it.
    let focus = ui.focus().unwrap();
    assert!([ui.find_in(shop, "map"), Some(search)].contains(&Some(focus)));

    // Room again, and all is as it was.
    still(&mut ui, WIDE);
    let [bow, map] = ["bow", "map"].map(|name| rect(&mut ui, shop, name));
    assert_eq!(bow.min.y, map.min.y);
    assert!(ui.is_shown(preview));
}

#[test]
fn sizes_are_those_after_the_players_scale() {
    let folder = Folder::new("scale");
    let mut ui = Ui::default();
    let shop = ui.open(&folder.write("shop.json", SHOP), ScreenMode::Modal);
    ui.set_scale(1.0);
    still(&mut ui, vec2(1000.0, 800.0));
    assert_eq!(rect(&mut ui, shop, "bow").min.y, rect(&mut ui, shop, "map").min.y);
    ui.set_scale(2.0);
    still(&mut ui, vec2(1000.0, 800.0));
    assert!(rect(&mut ui, shop, "map").min.y > rect(&mut ui, shop, "bow").min.y);
}

#[test]
fn rules_cost_nothing_while_the_window_stays() {
    let folder = Folder::new("still");
    let mut ui = Ui::default();
    ui.open(&folder.write("shop.json", SHOP), ScreenMode::Modal);
    for _ in 0..3 {
        still(&mut ui, PHONE);
    }
    let passes = ui.layout_passes();
    for _ in 0..5 {
        still(&mut ui, PHONE);
    }
    assert_eq!(ui.layout_passes(), passes);
    // Another width that says the same changes no node.
    still(&mut ui, PHONE + vec2(10.0, 0.0));
}

#[test]
fn the_device_counts_a_moment_after_it_is_taken() {
    let folder = Folder::new("device");
    let path = folder.write("shop.json", SHOP);
    let menu = path.clone();
    let pads = FakeGamepads::new();
    let pad = pads.connect(GamepadInfo::new("Pad"));
    let mut shop = None;
    let mut frame = 0;
    let presses = pads.clone();
    Game::new("rules", 1280, 800)
        .gamepad_backend(pads)
        .sim_system(move |ctx: &mut Ctx| {
            let shop = *shop.get_or_insert_with(|| ctx.ui.open(&menu, ScreenMode::Modeless));
            if frame == 10 {
                presses.press(pad, GamepadButton::West);
            }
            let hint = ctx.ui.find_in(shop, "hint").unwrap();
            let says = ctx.ui.text(hint).unwrap_or_default();
            assert!(frame > 15 || says == "Click", "too soon, in frame {frame}");
            assert!(frame < 60 || says == "Press A", "in frame {frame}");
            frame += 1;
        })
        .run_headless(90);

    let mut ui = Ui::default();
    let shop = ui.open(&path, ScreenMode::Modal);
    ui.set_device(UiDevice::Touch);
    still(&mut ui, WIDE);
    assert_eq!(rect(&mut ui, shop, "buy").size().y, 56.0);
    ui.set_device(UiDevice::Pointer);
    still(&mut ui, WIDE);
    assert_eq!(rect(&mut ui, shop, "buy").size().y, 30.0);
}

#[test]
fn the_last_rule_that_applies_has_the_last_word() {
    let folder = Folder::new("order");
    let card = r#""when": [ { "upright": true, "change": {
        "card": { "background": null }, "price": { "text": "{cost} each" } } } ],
      "root": { "kind": "panel", "name": "card", "background": "accent", "children": [
        { "kind": "label", "name": "price", "text": "{cost}" } ] }"#;
    folder.write("card.json", card);
    let shop = r#""when": [
        { "narrower_than": 900, "change": { "buy": { "text": "Narrow" } } },
        { "narrower_than": 500, "upright": true, "change": { "buy": { "text": "Phone" } } },
        { "wider_than": 900, "shorter_than": 500, "change": { "potion/price": { "text": "Flat" } } } ],
      "root": { "kind": "column", "children": [
        { "kind": "part", "name": "potion", "file": "./card.json", "set": { "cost": 30 } },
        { "kind": "button", "name": "buy", "text": "Wide" } ] }"#;
    let path = folder.write("shop.json", shop);
    let mut ui = Ui::default();
    let screen = ui.open(&path, ScreenMode::Modal);
    let mut says = |view: Vec2| {
        still(&mut ui, view);
        ["buy", "potion/price"].map(|name| {
            let id = ui.find_in(screen, name).unwrap();
            ui.text(id).unwrap().to_string()
        })
    };
    assert_eq!(says(WIDE), ["Wide", "30"]);
    assert_eq!(says(vec2(800.0, 600.0)), ["Narrow", "30"]);
    assert_eq!(says(PHONE), ["Phone", "30 each"]);
    assert_eq!(says(vec2(1000.0, 400.0)), ["Wide", "Flat"]);
    assert!(ui.file_problems(&path).is_empty(), "{:?}", ui.file_problems(&path));
}

#[test]
fn what_is_wrong_in_a_rule_is_said_with_its_line() {
    let text = file(
        r#""when": [
  { "narower_than": 600, "change": {} },
  { "change": { "buy": { "text": "x" } } },
  { "touch": 3 },
  { "upright": true, "change": {
    "buyy": { "shown": false },
    "buy": { "kind": "label", "tekst": "x", "layout": { "widht": 3 } } } }
],
"root": { "kind": "column", "children": [ { "kind": "button", "name": "buy" } ] }"#,
    );
    let problems = UiFile::parse(&text).unwrap().problems();
    let expected = [
        "line 3: when > rule 1: a rule has no key \"narower_than\"; did you mean \"narrower_than\"?",
        "line 4: when > rule 2: it doesn't say when: one of narrower_than, wider_than, shorter_than, upright, touch, controller",
        "line 5: when > rule 3: \"touch\" is 3, but takes true or false",
        "line 7: when > rule 4: no node is named \"buyy\"; did you mean \"buy\"?",
        "line 8: when > rule 4: buy: \"kind\" can't be changed from outside",
    ];
    for line in expected {
        assert!(problems.iter().any(|p| p == line), "{line}\n{problems:#?}");
    }
    let near = |word: &str| problems.iter().any(|p| p.starts_with("line 8") && p.contains(word));
    assert!(
        near("\"text\"") && near("buy > layout: ") && near("\"width\""),
        "{problems:#?}"
    );
    assert_eq!(problems.len(), 7, "{problems:#?}");
}

const HUD: &str = r#""root": { "kind": "column", "layout": { "padding": 16 }, "children": [
  { "kind": "panel", "name": "sky", "layout": { "pin": "fill", "bleed": true } },
  { "kind": "panel", "name": "health", "layout": { "pin": "top_left", "width": 120, "height": 24 } },
  { "kind": "panel", "name": "coins", "layout": { "pin": "top_right", "width": 80, "height": 24 } },
  { "kind": "panel", "name": "map", "layout": { "pin": "bottom_left", "width": 90, "height": 90 } },
  { "kind": "panel", "name": "ammo", "layout": { "pin": "bottom_right", "width": 60, "height": 30 } }
] }"#;

#[test]
fn a_hud_with_four_corners_is_right_on_every_screen() {
    let folder = Folder::new("hud");
    let mut ui = Ui::default();
    let hud = ui.open_hud(&folder.write("hud.json", HUD));
    let phone = Rect::new(0.0, 47.0, 390.0, 810.0);
    for (view, clear) in [
        (WIDE, None),
        (PHONE, Some(phone)),
        (vec2(2520.0, 1080.0), Some(Rect::new(60.0, 0.0, 2460.0, 1059.0))),
    ] {
        ui.set_safe_area(clear);
        still(&mut ui, view);
        let whole = Rect::new(0.0, 0.0, view.x, view.y);
        let clear = clear.unwrap_or(whole);
        let inside = Rect::new(
            clear.min.x + 16.0,
            clear.min.y + 16.0,
            clear.max.x - 16.0,
            clear.max.y - 16.0,
        );
        let corners = ["health", "coins", "map", "ammo"].map(|name| rect(&mut ui, hud, name));
        assert_eq!(corners[0].min, inside.min);
        assert_eq!((corners[1].max.x, corners[1].min.y), (inside.max.x, inside.min.y));
        assert_eq!((corners[2].min.x, corners[2].max.y), (inside.min.x, inside.max.y));
        assert_eq!(corners[3].max, inside.max);
        assert_eq!(corners[3].size(), vec2(60.0, 30.0));
        assert_eq!(rect(&mut ui, hud, "sky"), whole, "a background goes to the edges");
    }
}

#[test]
fn a_menu_with_a_background_covers_the_window_and_keeps_clear_of_the_notch() {
    let folder = Folder::new("notch");
    let menu = r#""root": { "kind": "panel", "layout": { "pin": "fill", "padding": 10 }, "children": [
        { "kind": "button", "name": "play", "text": "Play" },
        { "kind": "button", "name": "back", "text": "Back", "layout": { "pin": "bottom_left" } } ] }"#;
    let mut ui = Ui::default();
    let screen = ui.open(&folder.write("menu.json", menu), ScreenMode::Modal);
    still(&mut ui, PHONE);
    assert_eq!(rect(&mut ui, screen, "play").min, vec2(10.0, 10.0));
    ui.set_safe_area(Some(Rect::new(0.0, 47.0, 390.0, 810.0)));
    still(&mut ui, PHONE);
    assert_eq!(ui.rect(screen).unwrap(), Rect::new(0.0, 0.0, 390.0, 844.0));
    assert_eq!(rect(&mut ui, screen, "play").min, vec2(10.0, 57.0));
    assert_eq!(rect(&mut ui, screen, "back").max.y, 800.0);
    let flaws = ui.check(screen, &UiLimits::default());
    assert!(flaws.is_empty(), "{flaws:?}");
}

#[test]
fn a_smallest_and_a_largest_size_hold_everywhere() {
    let mut ui = Ui::default();
    let limits = || UiLayout::auto().min_width(100.0).max_width(200.0).height(20.0);
    let root = ui.root().layout(UiLayout::fill()).id();
    // In a column, stretched and shrunk; in a row, filling and squeezed.
    let wide = ui.panel(root).layout(limits().fill_width()).id();
    let row = ui.panel(root).layout(UiLayout::auto().horizontal()).id();
    let fills = ui.panel(row).layout(limits().fill_width()).id();
    let tight = ui.panel(root).layout(UiLayout::auto().horizontal().width(150.0)).id();
    let squeezed = ui.panel(tight).layout(limits().fill_width()).id();
    ui.panel(tight).layout(UiLayout::fixed(120.0, 20.0));
    // In a grid with wide and with narrow columns.
    let grid = ui.panel(root).layout(UiLayout::columns(2).width(800.0)).id();
    let cell = ui.panel(grid).layout(limits().fill_width()).id();
    let dense = ui.panel(root).layout(UiLayout::columns(4).width(200.0)).id();
    let small = ui.panel(dense).layout(limits().fill_width()).id();
    // Pinned.
    let pinned = ui
        .panel(root)
        .layout(limits().pin(UiPin::BottomRight).fill_width())
        .id();
    let share = ui
        .panel(root)
        .layout(limits().pin(UiPin::Center).width_fraction(0.9))
        .id();
    let tiny = ui.panel(root).layout(limits().pin(UiPin::TopRight)).id();
    ui.push_modal(root);
    ui.layout(vec2(1000.0, 700.0));
    let width = |id| ui.rect(id).unwrap().size().x;
    for id in [wide, fills, cell, pinned, share] {
        assert_eq!(width(id), 200.0);
    }
    for id in [squeezed, small, tiny] {
        assert_eq!(width(id), 100.0);
    }
    assert_eq!(ui.rect(share).unwrap().center(), vec2(500.0, 350.0));
    assert_eq!(
        ui.rect(pinned).unwrap().max,
        vec2(1000.0, 700.0),
        "pinned where it says"
    );
}

fn arabic() -> Strings {
    let table = |name: &str, rtl: &str| {
        StringTable::from_json(&format!(
            "{{ \"language\": \"{name}\", \"name\": \"{name}\", {rtl} \"strings\": {{ \"play\": \"{name}\" }} }}"
        ))
        .unwrap()
    };
    let mut strings = Strings::default();
    strings.insert(table("en", ""));
    strings.insert(table("ar", "\"direction\": \"rtl\","));
    strings
}

#[test]
fn a_language_from_right_to_left_mirrors_rows_and_pins() {
    let mut strings = arabic();
    strings.set_language("ar");
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill().paddings(30.0, 0.0, 10.0, 0.0)).id();
    let row = ui.panel(root).layout(UiLayout::auto().horizontal().gap(5.0)).id();
    let [first, second] = [0, 1].map(|_| ui.panel(row).layout(UiLayout::fixed(50.0, 20.0)).id());
    let keys = ui
        .panel(root)
        .layout(UiLayout::auto().horizontal().mirrored(false))
        .id();
    let [w, e] = [0, 1].map(|_| ui.panel(keys).layout(UiLayout::fixed(50.0, 20.0)).id());
    let grid = ui.panel(root).layout(UiLayout::columns(2)).id();
    let [a, b] = [0, 1].map(|_| ui.panel(grid).layout(UiLayout::fixed(50.0, 20.0)).id());
    let end = ui
        .panel(root)
        .layout(UiLayout::fixed(40.0, 20.0).align_self(UiAlign::End))
        .id();
    let clock = UiLayout::fixed(80.0, 20.0).pin(UiPin::TopLeft).offset(6.0, 100.0);
    let map = ui.panel(root).layout(clock.clone().mirrored(false)).id();
    let clock = ui.panel(root).layout(clock).id();
    ui.push_modal(root);

    let places = |ui: &Ui| {
        [first, second, w, e, a, b, end, clock, map].map(|id| {
            let r = ui.rect(id).unwrap();
            (r.min.x, r.max.x)
        })
    };
    ui.layout(vec2(800.0, 600.0));
    let was = places(&ui);
    ui.localize(&strings);
    ui.layout(vec2(800.0, 600.0));
    let now = places(&ui);
    // In a mirror: what was `x` from the left is `x` from the right.
    for i in [0, 1, 4, 5, 6, 7] {
        assert_eq!((800.0 - now[i].1, 800.0 - now[i].0), was[i], "{i}");
    }
    // The row of keys is where it was mirrored to, in its own order.
    assert!(now[2].0 < now[3].0);
    // A map stays at the left, inside a padding that is mirrored.
    assert_eq!(now[8].0, 10.0 + 6.0);
    // The layout reads back as it was given.
    assert_eq!(ui.node_layout(row), Some(UiLayout::auto().horizontal().gap(5.0)));

    strings.set_language("en");
    ui.localize(&strings);
    ui.layout(vec2(800.0, 600.0));
    assert_eq!(places(&ui), was);
}
