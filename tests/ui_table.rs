//! The table, driven headless: sorting by its headers, choosing rows by
//! pointer, keyboard and gamepad (the same `UiInput` fields a gamepad's
//! d-pad and South button fill), its columns' widths and resizing, the
//! rows it builds (only those on screen), right-to-left layout and what
//! assistive technology sees of it.
use ponko::locale::{StringTable, Strings};
use ponko::prelude::*;
use ponko::text::TextAlign;
use ponko::ui::{Ui, UiColumn, UiEvent, UiId, UiInput, UiLayout, UiRole, UiSortDirection, UiTableOptions, UiWidget};

const VIEW: Vec2 = Vec2::new(640.0, 480.0);

/// A 400 × 268 table of 100,000 rows: a 28-unit header and 240 units of
/// 24-unit rows.
fn cities(options: UiTableOptions) -> (Ui, UiId) {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill().padding(10.0)).id();
    let table = ui
        .table(
            root,
            [
                UiColumn::new("City").with_flex(1.0),
                UiColumn::new("People").with_width(100.0).with_align(TextAlign::End),
                UiColumn::new("Flag")
                    .with_width(40.0)
                    .with_sortable(false)
                    .with_resizable(false),
            ],
        )
        .table_options(options)
        .layout(UiLayout::fixed(400.0, 268.0))
        .id();
    ui.set_table_len(table, 100_000);
    ui.push_modeless(root);
    idle(&mut ui);
    (ui, table)
}

fn idle(ui: &mut Ui) -> Vec<UiEvent> {
    step(ui, UiInput::default())
}

fn step(ui: &mut Ui, input: UiInput) -> Vec<UiEvent> {
    ui.frame(VIEW, &input);
    ui.events().collect()
}

fn press(at: Vec2, shift: bool) -> UiInput {
    UiInput {
        pointer: at,
        pressed: true,
        held: true,
        shift,
        ..Default::default()
    }
}

fn release(at: Vec2, shift: bool) -> UiInput {
    UiInput {
        pointer: at,
        released: true,
        shift,
        ..Default::default()
    }
}

/// Drags from `from` to `to`, held for a frame there.
fn drag(ui: &mut Ui, from: Vec2, to: Vec2) -> Vec<UiEvent> {
    let mut events = step(ui, press(from, false));
    events.extend(step(
        ui,
        UiInput {
            pointer: to,
            held: true,
            ..Default::default()
        },
    ));
    events.extend(step(ui, release(to, false)));
    events
}

fn click(ui: &mut Ui, at: Vec2, shift: bool) -> Vec<UiEvent> {
    let mut events = step(ui, press(at, shift));
    events.extend(step(ui, release(at, shift)));
    events
}

fn arrow(y: f32, shift: bool) -> UiInput {
    UiInput {
        direction: vec2(0.0, y),
        shift,
        ..Default::default()
    }
}

fn confirm() -> UiInput {
    UiInput {
        confirm: true,
        ..Default::default()
    }
}

fn sorted(table: UiId, column: u32, direction: UiSortDirection) -> UiEvent {
    UiEvent::Sorted {
        table,
        column,
        direction,
    }
}

/// The middle of row `row`'s cell in `column`.
fn cell_center(ui: &Ui, table: UiId, row: usize, column: usize) -> Vec2 {
    ui.rect(ui.table_cell(table, row, column).expect("a shown row"))
        .unwrap()
        .center()
}

#[test]
fn clicking_a_header_sorts_ascending_then_descending() {
    let (mut ui, table) = cities(UiTableOptions::default());
    let people = ui.rect(ui.table_header(table, 1).unwrap()).unwrap().center();
    let events = click(&mut ui, people, false);
    assert_eq!(events, [sorted(table, 1, UiSortDirection::Ascending)]);
    assert_eq!(ui.table_sort(table), Some((1, UiSortDirection::Ascending)));
    let events = click(&mut ui, people, false);
    assert_eq!(events, [sorted(table, 1, UiSortDirection::Descending)]);
    let events = click(&mut ui, people, false);
    assert_eq!(events, [sorted(table, 1, UiSortDirection::Ascending)]);
    // Another column starts ascending.
    let city = ui.rect(ui.table_header(table, 0).unwrap()).unwrap().center();
    assert_eq!(
        click(&mut ui, city, false),
        [sorted(table, 0, UiSortDirection::Ascending)]
    );
    // A column that doesn't sort: its header is clicked like any button.
    let flag_header = ui.table_header(table, 2).unwrap();
    let flag = ui.rect(flag_header).unwrap().center();
    assert_eq!(click(&mut ui, flag, false), [UiEvent::Clicked(flag_header)]);
    assert_eq!(ui.table_sort(table), Some((0, UiSortDirection::Ascending)));
}

#[test]
fn headers_sort_with_the_keyboard_and_a_gamepad() {
    let (mut ui, table) = cities(UiTableOptions::default());
    let header = ui.table_header(table, 0).unwrap();
    ui.set_focus(header);
    // Confirm is Enter or a gamepad's South button.
    assert_eq!(step(&mut ui, confirm()), [sorted(table, 0, UiSortDirection::Ascending)]);
    // Right (the d-pad) moves to the next header.
    step(
        &mut ui,
        UiInput {
            direction: vec2(1.0, 0.0),
            ..Default::default()
        },
    );
    assert_eq!(ui.focus(), ui.table_header(table, 1));
    assert_eq!(step(&mut ui, confirm()), [sorted(table, 1, UiSortDirection::Ascending)]);
    // Setting the sort from code queues nothing.
    ui.set_table_sort(table, Some((0, UiSortDirection::Descending)));
    assert!(idle(&mut ui).is_empty());
    assert_eq!(ui.table_sort(table), Some((0, UiSortDirection::Descending)));
}

#[test]
fn only_the_rows_on_screen_are_built() {
    let (mut ui, table) = cities(UiTableOptions::default());
    // 240 / 24 = 10 rows on screen and one scrolling in, of 100,000.
    assert_eq!(ui.table_shown(table), 0..11);
    let rows = |ui: &Ui| {
        ui.accessibility_tree()
            .nodes()
            .iter()
            .filter(|n| n.role == UiRole::TableRow)
            .count()
    };
    let cells = |ui: &Ui| {
        ui.accessibility_tree()
            .nodes()
            .iter()
            .filter(|n| n.role == UiRole::TableCell)
            .count()
    };
    // The header is a row too.
    assert_eq!(rows(&ui), 11 + 1);
    assert_eq!(cells(&ui), 11 * 3);
    // Scrolled far down, the same nodes show other rows.
    let body = ui.table_body(table).unwrap();
    let first_cell = ui.table_cell(table, 0, 0).unwrap();
    ui.scroll_to_row(table, 75_000);
    let events = idle(&mut ui);
    assert!(events.contains(&UiEvent::RowsShown(table)), "{events:?}");
    assert!(ui.table_shown(table).contains(&75_000));
    assert_eq!((rows(&ui), cells(&ui)), (12, 33));
    assert!(ui.table_cell(table, 0, 0).is_none());
    let shown = ui.table_shown(table);
    let reused = shown
        .clone()
        .any(|row| ui.table_cell(table, row, 0) == Some(first_cell));
    assert!(reused, "the first cell node shows one of {shown:?}");
    // Each cell says which row it shows now.
    for row in shown {
        let cell = ui.table_cell(table, row, 1).unwrap();
        assert_eq!(ui.table_row_of(cell), Some(row));
    }
    assert_eq!(ui.widget(body), Some(UiWidget::List));
}

#[test]
fn the_game_fills_the_shown_cells() {
    let (mut ui, table) = cities(UiTableOptions::default());
    for row in ui.table_shown(table) {
        let cell = ui.table_cell(table, row, 0).unwrap();
        ui.set_text(cell, format!("City {row}"));
    }
    let cell = ui.table_cell(table, 3, 0).unwrap();
    assert_eq!(ui.text(cell), Some("City 3"));
    // A column of bars: each cell gets its own, now and for rows made later.
    ui.set_table_cells(table, 2, |ui, cell| ui.progress_bar(cell).layout(UiLayout::fill()).id());
    let bar = ui.table_cell(table, 0, 2).unwrap();
    assert_eq!(ui.widget(bar), Some(UiWidget::Progress));
    ui.set_value(bar, 0.5);
    assert_eq!(ui.value(bar), Some(0.5));
    // A taller table makes more rows, with bars of their own.
    ui.set_layout(table, UiLayout::fixed(400.0, 412.0));
    idle(&mut ui);
    assert_eq!(ui.table_shown(table), 0..17);
    assert_eq!(
        ui.widget(ui.table_cell(table, 16, 2).unwrap()),
        Some(UiWidget::Progress)
    );
}

#[test]
fn cells_made_again_take_the_place_of_the_old_ones() {
    let (mut ui, table) = cities(UiTableOptions::default());
    let button = |ui: &mut Ui, cell: UiId| ui.button(cell, "Buy").id();
    ui.set_table_cells(table, 1, button);
    idle(&mut ui);
    let first = ui.table_cell(table, 3, 1).unwrap();
    ui.set_table_cells(table, 1, |ui, cell| ui.label(cell, "Sold").id());
    idle(&mut ui);
    let second = ui.table_cell(table, 3, 1).unwrap();
    assert_eq!(ui.widget(first), None, "the button is gone");
    assert_eq!(ui.children(ui.parent(second).unwrap()), [second]);
}

#[test]
fn a_click_chooses_a_row_and_shift_extends_it() {
    let (mut ui, table) = cities(UiTableOptions::default().with_multi_select(true));
    let at = cell_center(&ui, table, 2, 0);
    let events = click(&mut ui, at, false);
    assert!(events.contains(&UiEvent::Changed(table)), "{events:?}");
    assert_eq!(ui.selected(table), Some(2));
    assert_eq!(ui.table_selection(table), 2..3);
    // Shift with a click: every row from the first chosen.
    let at = cell_center(&ui, table, 6, 1);
    click(&mut ui, at, true);
    assert_eq!(ui.selected(table), Some(6));
    assert_eq!(ui.table_selection(table), 2..7);
    // Without Shift, one row again.
    let at = cell_center(&ui, table, 4, 0);
    click(&mut ui, at, false);
    assert_eq!(ui.table_selection(table), 4..5);
    // On the last row of a range, too, though that row stays chosen.
    let at = cell_center(&ui, table, 7, 0);
    click(&mut ui, at, true);
    assert_eq!(ui.table_selection(table), 4..8);
    let events = click(&mut ui, at, false);
    assert_eq!(ui.table_selection(table), 7..8);
    assert!(events.contains(&UiEvent::Changed(table)), "{events:?}");
    assert!(!click(&mut ui, at, false).contains(&UiEvent::Changed(table)));
    // A table of one choice ignores Shift.
    let (mut ui, table) = cities(UiTableOptions::default());
    let (one, five) = (cell_center(&ui, table, 1, 0), cell_center(&ui, table, 5, 0));
    click(&mut ui, one, false);
    click(&mut ui, five, true);
    assert_eq!(ui.table_selection(table), 5..6);
}

#[test]
fn rows_are_chosen_with_the_keyboard_and_a_gamepad() {
    let (mut ui, table) = cities(UiTableOptions::default().with_multi_select(true));
    let body = ui.table_body(table).unwrap();
    ui.set_focus(body);
    // The d-pad or the arrows: the first row, then down.
    let events = step(&mut ui, arrow(1.0, false));
    assert_eq!(events, [UiEvent::Changed(table)]);
    assert_eq!(ui.selected(table), Some(0));
    step(&mut ui, arrow(1.0, false));
    step(&mut ui, arrow(1.0, true));
    step(&mut ui, arrow(1.0, true));
    assert_eq!(ui.table_selection(table), 1..4);
    // Confirm submits the table.
    assert_eq!(step(&mut ui, confirm()), [UiEvent::Submitted(table)]);
    // Far down the rows, the table scrolls with the choice.
    for _ in 0..30 {
        step(&mut ui, arrow(1.0, false));
    }
    assert_eq!(ui.selected(table), Some(33));
    assert!(ui.table_shown(table).contains(&33));
    // From code: no event.
    ui.set_selected(table, Some(99_999));
    assert!(idle(&mut ui).is_empty());
    assert_eq!(ui.table_selection(table), 99_999..100_000);
}

#[test]
fn flexible_columns_share_what_the_fixed_ones_leave() {
    let (mut ui, table) = cities(UiTableOptions::default());
    // 400 wide, less the rows' 12-unit scroll bar: 388; 140 fixed.
    assert_eq!(ui.table_column_width(table, 0), Some(248.0));
    assert_eq!(ui.table_column_width(table, 1), Some(100.0));
    // The header and the cells line up.
    for column in 0..3 {
        let header = ui.rect(ui.table_header(table, column).unwrap()).unwrap();
        let cell = ui.rect(ui.table_cell(table, 4, column).unwrap()).unwrap();
        assert_eq!(
            (header.min.x, header.max.x),
            (cell.min.x, cell.max.x),
            "column {column}"
        );
    }
    // Few rows: no scroll bar, the flexible column takes its room.
    ui.set_table_len(table, 3);
    idle(&mut ui);
    assert_eq!(ui.table_column_width(table, 0), Some(260.0));
}

#[test]
fn dragging_a_header_edge_resizes_its_column() {
    let (mut ui, table) = cities(UiTableOptions::default());
    let header = ui.rect(ui.table_header(table, 1).unwrap()).unwrap();
    let edge = vec2(header.max.x - 2.0, header.center().y);
    let events = drag(&mut ui, edge, edge + vec2(30.0, 0.0));
    // Resizing doesn't sort.
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(ui.table_column_width(table, 1), Some(130.0));
    assert_eq!(ui.table_columns(table).unwrap()[1].width, 130.0);
    // The flexible column gives up the room.
    assert_eq!(ui.table_column_width(table, 0), Some(218.0));
    // Never narrower than its smallest width.
    let header = ui.rect(ui.table_header(table, 1).unwrap()).unwrap();
    let edge = vec2(header.max.x - 2.0, header.center().y);
    drag(&mut ui, edge, edge - vec2(300.0, 0.0));
    assert_eq!(ui.table_column_width(table, 1), Some(24.0));
    // A column that doesn't resize sorts nothing and resizes nothing.
    let flag = ui.rect(ui.table_header(table, 2).unwrap()).unwrap();
    let edge = vec2(flag.max.x - 2.0, flag.center().y);
    drag(&mut ui, edge, edge + vec2(40.0, 0.0));
    assert_eq!(ui.table_column_width(table, 2), Some(40.0));
}

#[test]
fn a_right_to_left_language_mirrors_the_columns() {
    let mut strings = Strings::default();
    strings.insert(StringTable::from_json(r#"{"language": "ar", "direction": "rtl"}"#).unwrap());
    let (mut ui, table) = cities(UiTableOptions::default());
    let first = ui.rect(ui.table_header(table, 0).unwrap()).unwrap();
    let second = ui.rect(ui.table_header(table, 1).unwrap()).unwrap();
    assert!(first.max.x <= second.min.x);
    ui.localize(&strings);
    idle(&mut ui);
    let first = ui.rect(ui.table_header(table, 0).unwrap()).unwrap();
    let second = ui.rect(ui.table_header(table, 1).unwrap()).unwrap();
    assert!(first.min.x >= second.max.x, "{first:?} {second:?}");
    // The first column starts at the right, next to the scroll bar.
    let rows = ui.rect(ui.table_body(table).unwrap()).unwrap();
    assert_eq!(first.max.x, rows.max.x - 12.0);
    // A column aligned to its start is aligned to the right.
    let cell = ui.table_cell(table, 0, 0).unwrap();
    assert_eq!(ui.paint(cell).unwrap().align, TextAlign::End);
    let cell = ui.table_cell(table, 0, 1).unwrap();
    assert_eq!(ui.paint(cell).unwrap().align, TextAlign::Start);
    // Its edge to drag is its left one.
    let edge = vec2(second.min.x + 2.0, second.center().y);
    drag(&mut ui, edge, edge - vec2(20.0, 0.0));
    assert_eq!(ui.table_column_width(table, 1), Some(120.0));
}

#[test]
fn zebra_rows_follow_the_theme_and_can_be_off() {
    let (ui, table) = cities(UiTableOptions::default());
    let row_fill = |ui: &Ui, row: usize| {
        let cell = ui.table_cell(table, row, 0).unwrap();
        let row_node = ui.parent(ui.parent(cell).unwrap()).unwrap();
        ui.paint(row_node).unwrap().background
    };
    assert_eq!(row_fill(&ui, 0).a, 0.0);
    assert!(row_fill(&ui, 1).a > 0.0);
    assert_ne!(row_fill(&ui, 1), ui.theme().panel);
    let (ui, table) = cities(UiTableOptions::default().with_zebra(false));
    let cell = ui.table_cell(table, 1, 0).unwrap();
    let row_node = ui.parent(ui.parent(cell).unwrap()).unwrap();
    assert_eq!(ui.paint(row_node).unwrap().background.a, 0.0);
}

#[test]
fn a_table_is_a_table_of_rows_and_cells_to_assistive_technology() {
    let (mut ui, table) = cities(UiTableOptions::default());
    ui.set_selected(table, Some(2));
    idle(&mut ui);
    let tree = ui.accessibility_tree();
    let body = tree.get(ui.table_body(table).unwrap()).unwrap();
    assert_eq!(body.role, UiRole::Table);
    assert!(body.focusable);
    let header = tree.get(ui.table_header(table, 1).unwrap()).unwrap();
    assert_eq!((header.role, header.name.as_str()), (UiRole::ColumnHeader, "People"));
    let row = ui
        .parent(ui.parent(ui.table_cell(table, 2, 0).unwrap()).unwrap())
        .unwrap();
    let row = tree.get(row).unwrap();
    assert_eq!(row.role, UiRole::TableRow);
    assert_eq!(row.position, Some((3, 100_000)));
    assert!(row.selected);
    assert_eq!(UiRole::ColumnHeader.as_str(), "column-header");
}

#[test]
fn removing_a_table_drops_its_events() {
    let (mut ui, table) = cities(UiTableOptions::default());
    let people = ui.rect(ui.table_header(table, 1).unwrap()).unwrap().center();
    step(&mut ui, press(people, false));
    ui.frame(VIEW, &release(people, false));
    ui.remove(table);
    assert_eq!(ui.events().count(), 0);
    assert_eq!(ui.table_sort(table), None);
}

#[test]
fn a_new_table_shows_its_rows_after_one_layout() {
    // The table restyles its header and rows on its first layout; the rows
    // it shows are counted in that same layout, so the first frame is full.
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let table = ui
        .table(root, [UiColumn::new("Name").with_flex(1.0)])
        .layout(UiLayout::fixed(300.0, 268.0))
        .id();
    ui.set_table_len(table, 1_000);
    ui.push_modeless(root);
    ui.layout(VIEW);
    // 240 units of 24-unit rows under a 28-unit header: 10, and one coming in.
    assert_eq!(ui.table_shown(table), 0..11);
    assert!(ui.table_cell(table, 10, 0).is_some());
}

// ---- the guide's example --------------------------------------------------------

/// The guide's market, `examples/ui_data.rs`: its nodes and what it does
/// with an event, without its `main`.
#[allow(dead_code)]
#[path = "../examples/ui_data.rs"]
mod market;

#[test]
fn the_market_example_sorts_its_goods_and_fills_the_shown_rows() {
    let mut ui = Ui::default();
    let mut m = market::build(&mut ui, 1_000);
    ui.push_modeless(m.root);
    let frame = |ui: &mut Ui, m: &mut market::Market, input: UiInput| {
        for event in step(ui, input) {
            market::react(ui, m, event);
        }
        market::fill(ui, m);
    };
    frame(&mut ui, &mut m, UiInput::default());
    frame(&mut ui, &mut m, UiInput::default());
    let cell = ui.table_cell(m.table, 0, 0).unwrap();
    assert_eq!(ui.text(cell), Some("Good 0"));

    // Sort by price, highest first: click the header twice.
    let header = ui.table_header(m.table, 2).unwrap();
    let at = ui.rect(header).unwrap().center();
    for _ in 0..2 {
        for event in click(&mut ui, at, false) {
            market::react(&mut ui, &mut m, event);
        }
        market::fill(&mut ui, &mut m);
    }
    assert_eq!(ui.table_sort(m.table), Some((2, UiSortDirection::Descending)));
    assert!(m.goods.windows(2).all(|w| w[0].price >= w[1].price));
    frame(&mut ui, &mut m, UiInput::default());
    let price = ui.table_cell(m.table, 0, 2).unwrap();
    assert_eq!(ui.text(price), Some(format!("{:.2}", m.goods[0].price).as_str()));

    // Choosing a row names it and gives the sparkline its history.
    let row = cell_center(&ui, m.table, 1, 0);
    for event in click(&mut ui, row, false) {
        market::react(&mut ui, &mut m, event);
    }
    assert_eq!(ui.text(m.status), Some(m.goods[1].name.as_str()));
    assert_eq!(ui.series_len(m.trend, 0), Some(24));
    // The prices got a value each frame.
    assert!(ui.series_len(m.prices, 0).unwrap() >= 4);
}

#[test]
fn a_table_that_grows_takes_what_its_siblings_leave_and_stays_that_tall() {
    for layout in [UiLayout::auto().grow(1.0), UiLayout::fill()] {
        let mut ui = Ui::default();
        let root = ui.root().layout(UiLayout::fill()).id();
        let table = ui
            .table(root, [UiColumn::new("City").with_flex(1.0)])
            .layout(layout)
            .id();
        ui.set_table_len(table, 100_000);
        let below = ui.panel(root).layout(UiLayout::row(120.0)).id();
        ui.push_modeless(root);
        idle(&mut ui);
        idle(&mut ui);
        let seen = |ui: &Ui| (ui.rect(table).unwrap(), ui.rect(below).unwrap(), ui.table_shown(table));
        let early = seen(&ui);
        assert_eq!(early.0.size().y, VIEW.y - 120.0);
        assert_eq!(early.1.max.y, VIEW.y);
        for _ in 0..600 {
            idle(&mut ui);
        }
        assert_eq!(seen(&ui), early);
    }
}

/// A list and a table with an automatic width are as wide as what is in them
/// asks for, not as wide as they were in the last frame.
#[test]
fn an_automatic_width_stays_the_same_from_frame_to_frame() {
    let layouts = [
        UiLayout::auto(),
        UiLayout::auto().grow(1.0),
        UiLayout::row(100.0).padding(9.0),
        UiLayout::grid(2, 40.0).padding(12.0),
    ];
    for (nth, layout) in layouts.into_iter().enumerate() {
        let mut ui = Ui::default();
        let root = ui.root().layout(UiLayout::fill()).id();
        let row = ui.panel(root).layout(UiLayout::row(300.0)).id();
        let list = ui.list(row, 24.0).layout(layout.clone()).id();
        ui.set_items(list, (0..100).map(|i| format!("Item number {i}")));
        let columns = [
            UiColumn::new("Name").with_flex(1.0),
            UiColumn::new("Gold").with_width(60.0),
        ];
        let table = ui.table(row, columns).layout(layout).id();
        ui.set_table_len(table, 100);
        ui.push_modeless(root);
        for view in [VIEW, vec2(420.0, 300.0), vec2(900.0, 300.0)] {
            let mut frames = |n: usize| {
                for _ in 0..n {
                    ui.frame(view, &UiInput::default());
                }
                (ui.rect(list), ui.rect(table), ui.layout_passes())
            };
            let settled = frames(3);
            assert!(settled.0.unwrap().size().x > 40.0, "layout {nth}: {settled:?}");
            assert_eq!(frames(600), settled, "layout {nth}, {view} wide");
        }
    }
}
