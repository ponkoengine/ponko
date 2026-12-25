//! The table and the charts drawn offscreen at UI scale 1, with the
//! window's sprite pipeline (the rig of `ui_render_test`), checked by what
//! they must show, each with a negative control that shows the check can
//! fail:
//! - a table: its sorted header's arrow (none when unsorted), the chosen
//!   row tinted with the accent (not when nothing is chosen), zebra rows,
//!   text in its cells;
//! - a line chart: each series' line where its values are, in its legend
//!   swatch's color (nothing in that color with no values);
//! - a bar chart: each bar's top at its value (none for zeros);
//! - a sparkline: its line across its whole width (none when empty).
//!
//! Skips without a GPU (a skip is not a pass).
use super::render_test_support::{Image, keep_image};
use super::ui_render_test::{Painter, Screen};
use crate::camera::Rect;
use crate::text::TextAlign;
use crate::ui::{UiColumn, UiId, UiInput, UiLayout, UiSortDirection, UiTableOptions, UiTheme};
use glam::{Vec2, vec2};

const SIZE: Vec2 = Vec2::new(256.0, 200.0);

fn frame(screen: &mut Screen) {
    screen.ctx.ui.frame(
        SIZE,
        &UiInput {
            pointer: vec2(-10.0, -10.0),
            ..Default::default()
        },
    );
    screen.ctx.ui.events().for_each(drop);
}

fn draw(painter: &Painter, screen: &mut Screen) -> Image {
    screen.ctx.draw_retained_ui();
    let image = painter.shot(screen, SIZE);
    keep_image(&image);
    image
}

fn at(image: &Image, p: Vec2) -> [u8; 4] {
    image.pixel(p.x.clamp(0.0, SIZE.x - 1.0) as u32, p.y.clamp(0.0, SIZE.y - 1.0) as u32)
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= 16)
}

fn far(a: [u8; 4], b: [u8; 4]) -> bool {
    (0..3).any(|c| a[c].abs_diff(b[c]) > 40)
}

/// How many pixels of `area` are near `color`.
fn count(image: &Image, area: Rect, color: [u8; 4]) -> usize {
    let mut n = 0;
    for y in area.min.y.max(0.0) as u32..area.max.y.min(SIZE.y) as u32 {
        for x in area.min.x.max(0.0) as u32..area.max.x.min(SIZE.x) as u32 {
            if near(image.pixel(x, y), color) {
                n += 1;
            }
        }
    }
    n
}

fn root(screen: &mut Screen) -> UiId {
    let ui = &mut screen.ctx.ui;
    ui.set_theme(UiTheme::dark());
    let root = ui.root().layout(UiLayout::fill().padding(8.0)).id();
    ui.push_modeless(root);
    root
}

/// A table of 100 rows, sorted descending by its second column with
/// `sorted`, its third row chosen with `chosen`.
fn table_screen(painter: &Painter, sorted: bool, chosen: bool) -> (Screen, UiId, Image) {
    let mut screen = painter.screen(SIZE);
    let root = root(&mut screen);
    let ui = &mut screen.ctx.ui;
    let table = ui
        .table(
            root,
            [
                UiColumn::new("City").with_flex(1.0),
                UiColumn::new("People").with_width(90.0).with_align(TextAlign::End),
            ],
        )
        .table_options(UiTableOptions::default())
        .layout(UiLayout::fill())
        .id();
    ui.set_table_len(table, 100);
    if sorted {
        ui.set_table_sort(table, Some((1, UiSortDirection::Descending)));
    }
    if chosen {
        ui.set_selected(table, Some(2));
    }
    frame(&mut screen);
    let ui = &mut screen.ctx.ui;
    for row in ui.table_shown(table) {
        let city = ui.table_cell(table, row, 0).unwrap();
        ui.set_text(city, format_args!("City {row}"));
        let people = ui.table_cell(table, row, 1).unwrap();
        ui.set_text(people, format_args!("{}", 1000 - row));
    }
    frame(&mut screen);
    let image = draw(painter, &mut screen);
    (screen, table, image)
}

/// The row node showing `row`.
fn row_rect(screen: &Screen, table: UiId, row: usize) -> Rect {
    let ui = &screen.ctx.ui;
    let cell = ui.table_cell(table, row, 0).unwrap();
    ui.rect(ui.parent(ui.parent(cell).unwrap()).unwrap()).unwrap()
}

#[test]
fn a_table_draws_its_sort_arrow_chosen_row_zebra_rows_and_cells() {
    let Some(painter) = Painter::new() else { return };
    let (screen, table, image) = table_screen(&painter, true, true);
    let ui = &screen.ctx.ui;
    let ink = {
        let c = ui.theme().text;
        [(c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8, 255]
    };
    // The sorted column's header has its arrow at the start (its text is
    // at the end): ink in the arrow's 8 × 6 box.
    let header = ui.rect(ui.table_header(table, 1).unwrap()).unwrap();
    let arrow = Rect::new(header.min.x + 4.0, header.center().y - 4.0, 14.0, 8.0);
    let arrow_ink = count(&image, arrow, ink);
    assert!(arrow_ink >= 6, "the sorted header's arrow: {arrow_ink} pixels");
    // The chosen row is tinted with the accent; the rows around it aren't.
    let probe = |r: Rect| vec2(r.min.x + 3.0, r.center().y);
    let chosen = at(&image, probe(row_rect(&screen, table, 2)));
    let plain = at(&image, probe(row_rect(&screen, table, 0)));
    let zebra = at(&image, probe(row_rect(&screen, table, 1)));
    assert!(far(chosen, plain), "chosen row {chosen:?}, plain row {plain:?}");
    assert!(
        chosen[0] > plain[0] + 20,
        "the accent (orange) tints the chosen row: {chosen:?}"
    );
    // Every other row is a shade lighter.
    assert!(
        zebra != plain && zebra[0] >= plain[0],
        "zebra {zebra:?}, plain {plain:?}"
    );
    // The cells show their text.
    let cell = row_rect(&screen, table, 4);
    assert!(count(&image, Rect::new(cell.min.x, cell.min.y, 60.0, cell.size().y), ink) > 10);

    // Negative control: unsorted and nothing chosen.
    let (screen, table, image) = table_screen(&painter, false, false);
    let ui = &screen.ctx.ui;
    let header = ui.rect(ui.table_header(table, 1).unwrap()).unwrap();
    let arrow = Rect::new(header.min.x + 4.0, header.center().y - 4.0, 14.0, 8.0);
    assert_eq!(count(&image, arrow, ink), 0, "an unsorted header has no arrow");
    let unchosen = at(&image, probe(row_rect(&screen, table, 2)));
    assert!(near(unchosen, plain), "an unchosen row {unchosen:?} is plain {plain:?}");
}

/// A line chart of two series, 0..=100 up and down; `empty` leaves them
/// without values.
fn line_chart(painter: &Painter, empty: bool) -> (Screen, UiId, Image) {
    let mut screen = painter.screen(SIZE);
    let root = root(&mut screen);
    let ui = &mut screen.ctx.ui;
    let chart = ui.line_chart(root).layout(UiLayout::fill()).id();
    let up = ui.add_series(chart, "Up");
    let down = ui.add_series(chart, "Down");
    if !empty {
        let rising: Vec<f64> = (0..=20).map(|i| i as f64 * 5.0).collect();
        let falling: Vec<f64> = rising.iter().rev().copied().collect();
        ui.set_series(chart, up, &rising);
        ui.set_series(chart, down, &falling);
    }
    frame(&mut screen);
    let image = draw(painter, &mut screen);
    (screen, chart, image)
}

/// Where value `v` is drawn on a chart's plot, by its ticks.
fn value_y(screen: &Screen, chart: UiId, v: f64) -> f32 {
    let ui = &screen.ctx.ui;
    let plot = ui.chart_plot(chart).unwrap();
    let ticks: Vec<f64> = ui.chart_y_ticks(chart).collect();
    let (lo, hi) = (ticks[0], *ticks.last().unwrap());
    plot.max.y - ((v - lo) / (hi - lo)) as f32 * plot.size().y
}

/// The color series `series`' legend swatch is drawn in.
fn swatch(screen: &Screen, image: &Image, chart: UiId, series: usize) -> [u8; 4] {
    let ui = &screen.ctx.ui;
    let label = ui.rect(ui.series_label(chart, series).unwrap()).unwrap();
    at(image, vec2(label.min.x + 4.0, label.center().y))
}

#[test]
fn a_line_chart_draws_each_series_where_its_values_are() {
    let Some(painter) = Painter::new() else { return };
    let (screen, chart, image) = line_chart(&painter, false);
    let plot = screen.ctx.ui.chart_plot(chart).unwrap();
    let up = swatch(&screen, &image, chart, 0);
    let down = swatch(&screen, &image, chart, 1);
    assert!(far(up, down), "two series, two colors: {up:?} {down:?}");
    // At a quarter, a half and three quarters across, each line is within
    // three pixels of its value there.
    for (fraction, rising) in [(0.25, 25.0), (0.5, 50.0), (0.75, 75.0)] {
        let x = plot.min.x + plot.size().x * fraction;
        for (color, v) in [(up, rising), (down, 100.0 - rising)] {
            let y = value_y(&screen, chart, v);
            let found = count(&image, Rect::new(x - 1.0, y - 3.0, 3.0, 6.0), color);
            assert!(found > 0, "the line of {v} at {fraction} across, near y {y}");
        }
    }
    // Negative control: no values, nothing in their colors in the plot.
    let (screen, chart, image) = line_chart(&painter, true);
    let plot = screen.ctx.ui.chart_plot(chart).unwrap();
    assert_eq!(count(&image, plot, up), 0);
    assert_eq!(count(&image, plot, down), 0);
}

/// A bar chart of four categories, 25 to 100; `zeros` makes every value 0.
fn bar_chart(painter: &Painter, zeros: bool) -> (Screen, UiId, Image) {
    let mut screen = painter.screen(SIZE);
    let root = root(&mut screen);
    let ui = &mut screen.ctx.ui;
    let chart = ui.bar_chart(root).layout(UiLayout::fill()).id();
    ui.set_chart_categories(chart, ["A", "B", "C", "D"]);
    let s = ui.add_series(chart, "Units");
    let values = if zeros { [0.0; 4] } else { [25.0, 50.0, 75.0, 100.0] };
    ui.set_series(chart, s, &values);
    frame(&mut screen);
    let image = draw(painter, &mut screen);
    (screen, chart, image)
}

#[test]
fn a_bar_chart_draws_each_bar_up_to_its_value() {
    let Some(painter) = Painter::new() else { return };
    let (screen, chart, image) = bar_chart(&painter, false);
    let plot = screen.ctx.ui.chart_plot(chart).unwrap();
    let color = swatch(&screen, &image, chart, 0);
    let slot = plot.size().x / 4.0;
    for (i, v) in [25.0, 50.0, 75.0, 100.0].into_iter().enumerate() {
        let x = plot.min.x + slot * (i as f32 + 0.5);
        let top = value_y(&screen, chart, v);
        assert!(
            near(at(&image, vec2(x, top + 3.0)), color),
            "bar {i} below its top {top}"
        );
        assert!(
            !near(at(&image, vec2(x, top - 3.0)), color),
            "bar {i} stops at its top {top}"
        );
    }
    // Negative control: zeros draw no bars.
    let (screen, chart, image) = bar_chart(&painter, true);
    let plot = screen.ctx.ui.chart_plot(chart).unwrap();
    assert_eq!(count(&image, plot, color), 0);
}

#[test]
fn a_sparkline_draws_its_line_across_its_width() {
    let Some(painter) = Painter::new() else { return };
    for empty in [false, true] {
        let mut screen = painter.screen(SIZE);
        let root = root(&mut screen);
        let ui = &mut screen.ctx.ui;
        let spark = ui.sparkline(root).layout(UiLayout::fixed(120.0, 24.0)).id();
        let s = ui.add_series(spark, "Price");
        if !empty {
            ui.set_series(spark, s, &[3.0, 4.0, 3.5, 5.0, 4.5, 6.0]);
        }
        frame(&mut screen);
        let image = draw(&painter, &mut screen);
        let ui = &screen.ctx.ui;
        let rect = ui.rect(spark).unwrap();
        let back = at(&image, rect.min + vec2(1.0, 1.0));
        // Columns with line in them: something not the background.
        let columns = (rect.min.x as u32 + 2..rect.max.x as u32 - 2)
            .filter(|&x| (rect.min.y as u32..rect.max.y as u32).any(|y| far(image.pixel(x, y), back)))
            .count();
        let width = rect.size().x as usize - 4;
        if empty {
            assert_eq!(columns, 0, "an empty sparkline draws nothing");
        } else {
            assert!(columns >= width - 2, "{columns} of {width} columns have line");
        }
    }
}
