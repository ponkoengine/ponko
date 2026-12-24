//! Parts and lists of UI files: a card that is a file, used by itself, with
//! changes, and as the rows of a list.

#[path = "common/reload.rs"]
mod reload;

use std::path::PathBuf;

use ponko::prelude::*;
use ponko::ui::{ScreenMode, Ui, UiId, UiInput};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ponko-ui-parts-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Writes a UI file with this root and gives its name.
    fn file(&self, name: &str, root: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, whole(root)).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn whole(root: &str) -> String {
    format!("{{ \"format\": \"ponko-ui\", \"version\": 1,\n\"root\": {root} }}")
}

/// A card with a title, a price and a button.
const CARD: &str = r#"{ "kind": "row", "name": "card", "layout": { "height": 50 }, "children": [
  { "kind": "label", "name": "title", "text": "{title}", "layout": { "width": 120 } },
  { "kind": "label", "name": "price", "text": "{price} coins", "color": "text" },
  { "kind": "text_input", "name": "note" },
  { "kind": "button", "name": "buy", "text": "Buy", "action": "buy", "enabled": "{can_buy}" } ] }"#;

/// The same card three times, and as the row of a list.
const SHOP: &str = r##"{ "kind": "column", "children": [
  { "kind": "part", "file": "./card.json", "name": "potion", "set": { "title": "Potion", "price": 30, "can_buy": true } },
  { "kind": "part", "file": "./card.json", "name": "best", "set": { "title": "{best}: {coins}", "price": "{coins}" },
    "change": { "price": { "color": "#ff0000", "layout": { "width": 90 } }, "buy": { "text": "Take it" } } },
  { "kind": "part", "file": "./card.json", "set": { "title": "{{ok}}" }, "shown": "{rich}" },
  { "kind": "list", "name": "goods", "row": "./card.json", "empty": "Sold out", "layout": { "height": 200 } } ] }"##;

fn frame(ui: &mut Ui, input: UiInput) {
    ui.frame(VIEW, &input);
}

fn click(ui: &mut Ui, id: UiId) {
    let pointer = ui.rect(id).unwrap().center();
    for (pressed, released) in [(true, false), (false, true)] {
        frame(
            ui,
            UiInput {
                pointer,
                pressed,
                held: pressed,
                released,
                ..Default::default()
            },
        );
    }
}

fn arrow(ui: &mut Ui, x: f32, y: f32) {
    let input = UiInput {
        direction: vec2(x, y),
        ..Default::default()
    };
    frame(ui, input);
}

/// The node of action `goods/buy` in the row of `item`, and what the row's
/// title and price say.
fn row(ui: &Ui, list: UiId, item: usize) -> Option<(UiId, String, String)> {
    let (row, _) = ui.list_rows(list).find(|r| r.1 == item)?;
    let nodes = inside(ui, row);
    let named = |name: &str| nodes.iter().copied().find(|&id| ui.name(id) == Some(name)).unwrap();
    let text = |name: &str| ui.text(named(name)).unwrap().to_owned();
    Some((named("buy"), text("title"), text("price")))
}

/// The nodes in `id` that are there, from the top down.
fn inside(ui: &Ui, id: UiId) -> Vec<UiId> {
    let around = |mut at: UiId| {
        loop {
            match ui.parent(at) {
                _ if at == id => return true,
                Some(parent) => at = parent,
                None => return false,
            }
        }
    };
    let tree = ui.accessibility_tree();
    tree.nodes().iter().map(|n| n.id).filter(|&n| around(n)).collect()
}

fn can_use(ui: &Ui, id: UiId) -> bool {
    !ui.accessibility_tree().get(id).unwrap().disabled
}

fn open(folder: &Folder) -> (Ui, UiId, UiId) {
    folder.file("card.json", CARD);
    let path = folder.file("shop.json", SHOP);
    let mut ui = Ui::default();
    let shop = ui.open(&path, ScreenMode::Modal);
    assert_eq!(ui.file_problems(&path), [""; 0]);
    let list = ui.find_in(shop, "goods").unwrap();
    (ui, shop, list)
}

/// Fills the list with items whose title is their number.
fn fill(ui: &mut Ui, shop: UiId, items: impl IntoIterator<Item = u32>) {
    ui.fill(shop, "goods", items, |item, row| {
        row.key(item);
        row.set("title", format!("Item {item}")).set("price", item * 3);
        // Some rows say nothing of this one.
        if item % 4 != 3 {
            row.set("can_buy", true);
        }
    });
}

#[test]
fn a_part_has_its_own_names_and_what_it_is_given() {
    let folder = Folder::new("names");
    let (mut ui, shop, _) = open(&folder);
    ui.set(shop, "best", "Sword");
    ui.set(shop, "coins", 80);
    frame(&mut ui, UiInput::default());
    let find = |ui: &mut Ui, name: &str| ui.find_in(shop, name).unwrap();
    let text = |ui: &mut Ui, name: &str| {
        let id = find(ui, name);
        ui.text(id).unwrap().to_owned()
    };
    assert_eq!(text(&mut ui, "potion/title"), "Potion");
    assert_eq!(text(&mut ui, "potion/price"), "30 coins");
    assert_eq!(
        text(&mut ui, "best/title"),
        "Sword: 80",
        "a text around values of the screen"
    );
    assert_eq!(text(&mut ui, "best/price"), "80 coins");
    assert_eq!(text(&mut ui, "best/buy"), "Take it", "changed from outside");
    let price = find(&mut ui, "best/price");
    assert_eq!(ui.paint(price).unwrap().color, Color::hex(0xff0000));
    assert_eq!(ui.rect(price).unwrap().size().x, 90.0);
    let other = find(&mut ui, "potion/price");
    assert_eq!(
        ui.paint(other).unwrap().color,
        ui.theme().text,
        "the others are as they were"
    );

    let buy = find(&mut ui, "potion/buy");
    click(&mut ui, buy);
    assert!(ui.action(shop, "potion/buy") && !ui.action(shop, "best/buy"));
    // The game can set what the file gave, and what it left out.
    ui.set(shop, "potion/price", 45);
    ui.set(shop, "best/can_buy", true);
    assert_eq!(text(&mut ui, "potion/price"), "45 coins");
    let buy = find(&mut ui, "best/buy");
    assert!(can_use(&ui, buy));
    // The third is hidden, and its nodes have no name for code.
    ui.set(shop, "rich", true);
    frame(&mut ui, UiInput::default());
    let labels = inside(&ui, shop);
    assert!(
        labels.iter().any(|&id| ui.text(id) == Some("{ok}")),
        "a brace stays one"
    );
}

#[test]
fn ten_thousand_rows_are_a_few_nodes_and_know_their_item() {
    let folder = Folder::new("rows");
    let (mut ui, shop, list) = open(&folder);
    fill(&mut ui, shop, 0..10_000);
    frame(&mut ui, UiInput::default());
    assert_eq!(ui.list_len(list), Some(10_000));
    assert!(inside(&ui, list).len() < 60, "{}", inside(&ui, list).len());
    let (buy, title, price) = row(&ui, list, 2).unwrap();
    assert_eq!((title.as_str(), price.as_str()), ("Item 2", "6 coins"));
    click(&mut ui, buy);
    // Filled anew before anyone asks: it is the row as it was pressed.
    fill(&mut ui, shop, 5000..5100);
    assert_eq!(ui.action_row(shop, "goods/buy"), Some(2));
    assert_eq!(ui.action_row(shop, "goods/sell"), None);

    // A row that comes to another item has nothing of the one before.
    fill(&mut ui, shop, 0..10_000);
    frame(&mut ui, UiInput::default());
    for (id, _) in ui.list_rows(list).collect::<Vec<_>>() {
        let nodes = inside(&ui, id);
        let note = nodes.iter().copied().find(|&n| ui.name(n) == Some("note")).unwrap();
        ui.set_text(note, "mine");
    }
    ui.scroll_to_item(list, 7003);
    frame(&mut ui, UiInput::default());
    let (buy, title, _) = row(&ui, list, 7003).unwrap();
    assert_eq!(title, "Item 7003");
    assert!(!can_use(&ui, buy), "no row said it can be bought");
    let notes = inside(&ui, list).into_iter().filter(|&n| ui.name(n) == Some("note"));
    assert!(notes.into_iter().all(|n| ui.text(n) != Some("mine")));

    // None at all: it says so.
    fill(&mut ui, shop, []);
    frame(&mut ui, UiInput::default());
    let says = |ui: &Ui| inside(ui, list).iter().any(|&id| ui.text(id) == Some("Sold out"));
    assert!(says(&ui));
    fill(&mut ui, shop, [1]);
    assert!(!says(&ui));
    // The game took the list away; the system that fills it runs on.
    ui.remove(list);
    fill(&mut ui, shop, []);
    frame(&mut ui, UiInput::default());
    assert_eq!(ui.find_in(shop, "goods"), None);
}

/// Only a value in it is another: a price, while nothing else happens.
#[test]
fn a_list_at_rest_shows_the_new_values_of_its_items() {
    let folder = Folder::new("rest");
    let (mut ui, shop, list) = open(&folder);
    let give = |ui: &mut Ui, title: &str| {
        ui.fill(shop, "goods", [title], |title, row| {
            row.set("title", title);
        });
        frame(ui, UiInput::default());
    };
    // Texts it had before don't show through its rows.
    ui.set_items(list, ["Plain"]);
    frame(&mut ui, UiInput::default());
    for _ in 0..5 {
        give(&mut ui, "Sword");
    }
    give(&mut ui, "Shield");
    let texts: Vec<_> = inside(&ui, list).into_iter().filter_map(|id| ui.text(id)).collect();
    assert!(texts.contains(&"Shield"), "{texts:?}");
    assert!(ui.list_rows(list).all(|(row, _)| ui.text(row) == Some("")));
}

#[test]
fn the_focus_goes_through_the_rows_and_stays_on_its_item() {
    let folder = Folder::new("focus");
    let (mut ui, shop, list) = open(&folder);
    // Every fourth can't be bought: it has a note to write, but no button.
    fill(&mut ui, shop, 0..100);
    frame(&mut ui, UiInput::default());
    let (buy, ..) = row(&ui, list, 0).unwrap();
    ui.set_focus(buy);
    let item = |ui: &Ui| {
        let focus = ui.focus().expect("the focus stays");
        let row = ui.list_rows(list).find(|r| inside(ui, r.0).contains(&focus));
        let (row, item) = row.expect("in the list");
        let (view, rect) = (ui.rect(list).unwrap(), ui.rect(row).unwrap());
        assert!(
            view.min.y <= rect.min.y + 0.5 && rect.max.y <= view.max.y + 0.5,
            "it is seen: {rect:?} in {view:?}"
        );
        (item, ui.name(focus).unwrap().to_owned())
    };
    for to in 1..=9 {
        arrow(&mut ui, 0.0, 1.0);
        assert_eq!(item(&ui).0, to);
    }
    assert_eq!(
        item(&ui),
        (9, "note".into()),
        "one that can't be bought moved it to the note"
    );
    // The arrows across move the caret in it: Tab goes on.
    let input = UiInput {
        next: true,
        ..Default::default()
    };
    frame(&mut ui, input);
    assert_eq!(item(&ui), (9, "buy".into()));
    for to in (4..9).rev() {
        arrow(&mut ui, 0.0, -1.0);
        assert_eq!(item(&ui).0, to);
    }
    // Sorted the other way round, the focus is on the same item.
    let before = item(&ui).1;
    fill(&mut ui, shop, (0..100).rev());
    frame(&mut ui, UiInput::default());
    assert_eq!(item(&ui), (95, before));
    assert_eq!(row(&ui, list, 95).unwrap().1, "Item 4");
    // Tab goes to the next thing in the row, and on to the next row.
    let mut seen = vec![item(&ui)];
    for _ in 0..3 {
        let input = UiInput {
            next: true,
            ..Default::default()
        };
        frame(&mut ui, input);
        seen.push(item(&ui));
    }
    let rows: Vec<usize> = seen.iter().map(|s| s.0).collect();
    assert!(rows.is_sorted() && rows[3] > 95, "{seen:?}");
}

/// A slot of a bag: what is in it can be dragged onto another one.
const SLOT: &str = r#"{ "kind": "button", "name": "slot", "action": "use", "draggable": "{full}", "drop_target": true,
  "layout": { "height": 50 }, "children": [ { "kind": "label", "text": "{what}" } ] }"#;

#[test]
fn what_is_dragged_from_row_to_row_says_which() {
    let folder = Folder::new("drag");
    folder.file("slot.json", SLOT);
    let path = folder.file(
        "bag.json",
        r#"{ "kind": "column", "children": [
        { "kind": "list", "name": "bag", "row": "./slot.json", "columns": 4, "layout": { "height": 100 } },
        { "kind": "list", "name": "chest", "row": "./slot.json", "columns": 4, "layout": { "height": 100 } } ] }"#,
    );
    let mut ui = Ui::default();
    let screen = ui.open(&path, ScreenMode::Modal);
    assert_eq!(ui.file_problems(&path), [""; 0]);
    // The first six places of forty are full.
    for list in ["bag", "chest"] {
        ui.fill(screen, list, 0..40, |i, row| {
            row.set("full", i < 6).set("what", i);
        });
    }
    frame(&mut ui, UiInput::default());
    let slot = |ui: &mut Ui, list: &str, item: usize| {
        let list = ui.find_in(screen, list).unwrap();
        let (row, _) = ui.list_rows(list).find(|r| r.1 == item).unwrap();
        *inside(ui, row).iter().find(|&&n| ui.name(n) == Some("slot")).unwrap()
    };
    // A press scrolls its slot into view, and rows show others then: the
    // nodes are looked up anew.
    let drag = |ui: &mut Ui, from: (&str, usize), to: (&str, usize)| {
        for (at, x, pressed, held, released) in [
            (from, 0.0, true, true, false),
            (from, 10.0, false, true, false),
            (to, 0.0, false, true, false),
            (to, 0.0, false, false, true),
        ] {
            let node = slot(ui, at.0, at.1);
            let input = UiInput {
                pointer: ui.rect(node).unwrap().center() + vec2(x, 0.0),
                pressed,
                held,
                released,
                ..Default::default()
            };
            frame(ui, input);
        }
    };
    drag(&mut ui, ("bag", 1), ("bag", 7));
    assert_eq!(ui.dropped_row(screen, "bag", "bag"), Some((1, 7)));
    assert_eq!(ui.dropped_row(screen, "bag", "chest"), None);
    assert_eq!(ui.action_row(screen, "bag/use"), None, "a drag is no press");
    drag(&mut ui, ("bag", 1), ("chest", 2));
    assert_eq!(ui.dropped_row(screen, "bag", "chest"), Some((1, 2)));
    // An empty place has nothing to drag, until it has.
    drag(&mut ui, ("bag", 7), ("bag", 5));
    assert_eq!(ui.dropped_row(screen, "bag", "bag"), None);
    ui.fill(screen, "bag", 0..40, |i, row| {
        row.set("full", i == 7).set("what", i);
    });
    frame(&mut ui, UiInput::default());
    drag(&mut ui, ("bag", 5), ("bag", 7));
    assert_eq!(ui.dropped_row(screen, "bag", "bag"), None);
    drag(&mut ui, ("bag", 7), ("bag", 5));
    assert_eq!(ui.dropped_row(screen, "bag", "bag"), Some((7, 5)));

    // With a controller: confirm, arrows down until the list has scrolled,
    // confirm. The row it was picked up from shows another item by then.
    let confirm = || UiInput {
        confirm: true,
        ..Default::default()
    };
    let seven = slot(&mut ui, "bag", 7);
    ui.set_focus(seven);
    frame(&mut ui, confirm());
    for _ in 0..5 {
        arrow(&mut ui, 0.0, 1.0);
        frame(&mut ui, UiInput::default());
    }
    frame(&mut ui, confirm());
    assert_eq!(ui.dropped_row(screen, "bag", "bag"), Some((7, 27)));
}

#[test]
fn a_frame_goes_around_anything() {
    let folder = Folder::new("slot");
    let frame_file = folder.file(
        "frame.json",
        r#"{ "kind": "panel", "children": [
        { "kind": "title", "text": "{title}" },
        { "kind": "column", "children": [ { "kind": "slot", "children": [ { "kind": "label", "text": "Nothing yet" } ] } ] },
        { "kind": "button", "text": "Close", "closes_screen": true } ] }"#,
    );
    let path = folder.file(
        "bag.json",
        r#"{ "kind": "part", "file": "./frame.json", "set": { "title": "Bag" }, "children": [
        { "kind": "label", "name": "gold", "text": "{gold} gold" } ] }"#,
    );
    let mut ui = Ui::default();
    let texts = |ui: &Ui, root| -> Vec<String> {
        let texts = inside(ui, root)
            .into_iter()
            .filter_map(|id| ui.text(id).map(String::from));
        texts.filter(|t| !t.is_empty()).collect()
    };
    let bag = ui.open(&path, ScreenMode::Modal);
    ui.set(bag, "gold", 7);
    assert_eq!(ui.file_problems(&path), [""; 0]);
    assert_eq!(texts(&ui, bag), ["Bag", "7 gold", "Close"]);
    assert!(
        ui.find_in(bag, "gold").is_some(),
        "what is in the slot is the outer file's"
    );
    // The frame opened alone.
    let alone = ui.open(&frame_file, ScreenMode::Modal);
    ui.set(alone, "title", "Empty");
    assert_eq!(texts(&ui, alone), ["Empty", "Nothing yet", "Close"]);
}

#[test]
fn a_button_can_be_a_file() {
    let folder = Folder::new("button");
    folder.file(
        "go.json",
        r#"{ "kind": "button", "text": "{text}", "action": "go", "layout": { "height": 40 } }"#,
    );
    let path = folder.file(
        "menu.json",
        r#"{ "kind": "panel", "children": [
        { "kind": "part", "file": "./go.json", "name": "play", "set": { "text": "Play" }, "layout": { "height": 60 } },
        { "kind": "part", "file": "./go.json", "name": "quit", "set": { "text": "Quit" } } ] }"#,
    );
    let mut ui = Ui::default();
    let menu = ui.open(&path, ScreenMode::Modal);
    frame(&mut ui, UiInput::default());
    let (play, quit) = (ui.find_in(menu, "play").unwrap(), ui.find_in(menu, "quit").unwrap());
    assert_eq!((ui.text(play), ui.text(quit)), (Some("Play"), Some("Quit")));
    let height = |id| ui.rect(id).unwrap().size().y;
    assert_eq!((height(play), height(quit)), (60.0, 40.0));
    click(&mut ui, quit);
    assert!(ui.action(menu, "quit/go") && !ui.action(menu, "play/go"));
}

#[test]
fn a_saved_card_changes_every_copy() {
    let folder = Folder::new("reload");
    folder.file("card.json", CARD);
    let path = folder.file("shop.json", SHOP);
    let card = folder.0.join("card.json");
    let mut open = None;
    Game::new("parts", 800, 600)
        .hot_reload(true)
        .headless_frames(true)
        .headless_frame_duration(reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let ui = &mut ctx.ui;
            let shop = *open.get_or_insert_with(|| ui.open(&path, ScreenMode::Modal));
            fill(ui, shop, 0..50);
            let list = ui.find_in(shop, "goods").unwrap();
            let texts: Vec<String> = inside(ui, shop)
                .into_iter()
                .filter(|&id| ui.name(id).is_some_and(|n| n.ends_with("price")))
                .map(|id| ui.text(id).unwrap().to_owned())
                .collect();
            match ctx.time.sim_tick() {
                2 => {
                    assert!(
                        texts.len() > 5 && texts.iter().all(|t| t.ends_with(" coins")),
                        "{texts:?}"
                    );
                    reload::rewrite(&card, whole(&CARD.replace("{price} coins", "{price} gold")));
                }
                4 => {
                    assert!(
                        texts.len() > 5 && texts.iter().all(|t| t.ends_with(" gold")),
                        "{texts:?}"
                    );
                    assert_eq!(row(ui, list, 1).unwrap().2, "3 gold");
                    reload::rewrite(&card, "{ \"format\": ");
                }
                6 => {
                    assert!(texts.iter().any(|t| t == "3 gold"), "the rows stay: {texts:?}");
                    assert_eq!(ui.file_problems(card.to_str().unwrap()).len(), 1);
                }
                _ => {}
            }
        })
        .run_headless(7);
}

#[test]
fn mistakes_with_parts_are_told() {
    let folder = Folder::new("mistakes");
    folder.file("card.json", CARD);
    folder.file(
        "a.json",
        r#"{ "kind": "panel", "children": [ { "kind": "part", "file": "./b.json" } ] }"#,
    );
    let b = folder.file(
        "b.json",
        r#"{ "kind": "panel", "children": [ { "kind": "part", "file": "./a.json" } ] }"#,
    );
    let path = folder.file(
        "menu.json",
        r#"{ "kind": "panel", "children": [
        { "kind": "part", "file": "./card.json", "name": "one", "set": { "titel": "x" } },
        { "kind": "part", "file": "./card.json", "change": { "bye": { "text": "x" }, "buy": { "txt": "x", "name": "y" } } },
        { "kind": "part", "file": "./card.json", "children": [ { "kind": "label" } ] },
        { "kind": "part", "name": "gone", "file": "./none.json" },
        { "kind": "part" },
        { "kind": "part", "file": "./a.json" } ] }"#,
    );
    let mut ui = Ui::default();
    let menu = ui.open(&path, ScreenMode::Modal);
    let problems = ui.file_problems(&path).join("\n") + "\n" + &ui.file_problems(&b).join("\n");
    for expected in [
        "line 3: root > one: \"set\": ",
        "shows no value \"titel\"; did you mean \"title\"?",
        "is named \"bye\"; did you mean \"buy\"?",
        "buy: a \"button\" has no key \"txt\"; did you mean \"text\"?",
        "buy: \"name\" can't be changed from outside",
        "has no \"slot\" for \"children\"",
        "line 6: root > gone: ",
        "line 7: root > child 5: a \"part\" says which",
        "it is a part of itself: ",
    ] {
        assert!(problems.contains(expected), "{expected}\nis not in\n{problems}");
    }
    assert!(ui.find_in(menu, "one/buy").is_some(), "the rest is there");
    if cfg!(debug_assertions) {
        assert!(
            ui.find_in(menu, "gone").is_some(),
            "a box stands for a part that isn't there"
        );
    }
}

/// A day with its quests, each of which can be claimed.
const DAY: &str = r#"{ "kind": "column", "layout": { "height": 150 }, "children": [
  { "kind": "label", "name": "day", "text": "{day}" },
  { "kind": "list", "name": "quests", "row": "./quest.json", "empty": "A day off", "layout": { "height": 100 } } ] }"#;
const QUEST: &str = r#"{ "kind": "row", "layout": { "height": 30 }, "children": [
  { "kind": "label", "name": "title", "text": "{title}" },
  { "kind": "button", "name": "claim", "text": "Claim", "action": "claim" } ] }"#;

#[test]
fn a_list_in_a_row_is_filled_and_knows_both_its_rows() {
    type Days<'a> = &'a [(&'a str, &'a [&'a str])];
    let folder = Folder::new("inner");
    folder.file("quest.json", QUEST);
    folder.file("day.json", DAY);
    let log = r#"{ "kind": "column", "children": [
        { "kind": "list", "name": "days", "row": "./day.json", "layout": { "height": 320 } } ] }"#;
    let mut ui = Ui::default();
    let log = ui.open(&folder.file("log.json", log), ScreenMode::Modal);
    let fill = |ui: &mut Ui, days: Days| {
        ui.fill(log, "days", days, |(day, quests), row| {
            row.key(day);
            row.set("day", *day);
            row.fill("quests", *quests, |quest, row| {
                row.set("title", *quest);
            });
        });
        for _ in 0..2 {
            frame(ui, UiInput::default());
        }
    };
    // What is seen of a day: its name, and its quests.
    let shown = |ui: &mut Ui, day: usize| {
        let days = ui.find_in(log, "days").unwrap();
        let (row, _) = ui.list_rows(days).find(|r| r.1 == day).unwrap();
        let texts = inside(ui, row).into_iter().filter_map(|id| ui.text(id));
        let texts = texts.filter(|text| *text != "Claim" && !text.is_empty());
        texts.map(str::to_string).collect::<Vec<_>>()
    };
    let monday: (&str, &[&str]) = ("Monday", &["Fish", "Sweep"]);
    let sunday: (&str, &[&str]) = ("Sunday", &[]);
    let friday: (&str, &[&str]) = ("Friday", &["Rest", "Cook", "Sing"]);
    fill(&mut ui, &[monday, sunday, friday]);
    assert_eq!(shown(&mut ui, 0), ["Monday", "Fish", "Sweep"]);
    assert_eq!(shown(&mut ui, 1), ["Sunday", "A day off"]);

    // The arrows go through the quests, on to the next day that has some,
    // though it isn't on the screen yet.
    let mut visited = Vec::new();
    for _ in 0..8 {
        let confirm = UiInput {
            confirm: true,
            ..Default::default()
        };
        frame(&mut ui, confirm);
        visited.extend(ui.action_rows(log, "days/quests/claim"));
        arrow(&mut ui, 0.0, 1.0);
        frame(&mut ui, UiInput::default());
    }
    visited.dedup();
    assert_eq!(visited, [vec![0, 0], vec![0, 1], vec![2, 0], vec![2, 1], vec![2, 2]]);

    // Other quests, and another order.
    fill(&mut ui, &[("Friday", &["Cook"]), monday]);
    assert_eq!(shown(&mut ui, 0), ["Friday", "Cook"]);
    assert_eq!(shown(&mut ui, 1), ["Monday", "Fish", "Sweep"]);
}
