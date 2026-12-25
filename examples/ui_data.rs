//! The retained UI's data widgets: a sortable table and charts.
//!
//!   `cargo run --example ui_data`
//!
//! A market of 100 000 goods in a table: click a header to sort by it (again
//! to reverse), pick rows with the mouse, the arrows or a gamepad's d-pad
//! (Shift extends the choice), drag a header's edge to resize its column.
//! Under it, a line chart of two prices that gets a new value every tick, a
//! bar chart of a year's trade in quarters (grouped; B stacks it) and a
//! sparkline next to the chosen good's price.

use std::fmt::Write;

use ponko::prelude::*;
use ponko::text::TextAlign;
use ponko::ui::{Ui, UiChartKind, UiChartOptions, UiColumn, UiEvent, UiId, UiLayout, UiSortDirection, UiTableOptions};

/// One good of the market: the game's own data, which the table shows.
pub struct Good {
    pub name: String,
    pub stock: u32,
    pub price: f64,
}

/// The market screen's nodes and data.
pub struct Market {
    pub root: UiId,
    pub table: UiId,
    pub prices: UiId,
    pub trade: UiId,
    pub trend: UiId,
    pub status: UiId,
    pub goods: Vec<Good>,
    /// Kept for the cells' text, so filling them allocates nothing.
    text: String,
    tick: usize,
}

/// Builds the market screen with `count` goods.
pub fn build(ui: &mut Ui, count: usize) -> Market {
    let root = ui.root().layout(UiLayout::fill().padding(16.0).gap(10.0)).id();

    // ANCHOR: table
    let table = ui
        .table(
            root,
            [
                UiColumn::new("Good").with_flex(1.0).with_min_width(80.0),
                UiColumn::new("Stock").with_width(90.0).with_align(TextAlign::End),
                UiColumn::new("Price").with_width(90.0).with_align(TextAlign::End),
            ],
        )
        .table_options(UiTableOptions::default().with_multi_select(true))
        // What the charts leave of the window, not as tall as its rows.
        .layout(UiLayout::fill())
        .id();
    // Only the rows on screen get nodes: 100 000 rows cost what 20 do.
    ui.set_table_len(table, count);
    // ANCHOR_END: table

    let goods = (0..count)
        .map(|i| Good {
            name: format!("Good {i}"),
            stock: (i * 7919 % 1000) as u32,
            price: 1.0 + (i * 104_729 % 10_000) as f64 / 100.0,
        })
        .collect();

    // ANCHOR: charts
    let charts = ui.panel(root).layout(UiLayout::row(200.0).gap(10.0)).id();
    // A line chart keeping the last 600 values of each series.
    let prices = ui
        .line_chart(charts)
        .chart_options(UiChartOptions::default().with_capacity(600).with_fill(true))
        .layout(UiLayout::auto().grow(2.0))
        .accessible_name("Prices")
        .id();
    ui.add_series(prices, "Grain");
    ui.add_series(prices, "Ore");
    // A bar chart: one bar per series in each category.
    let trade = ui
        .bar_chart(charts)
        .layout(UiLayout::auto().grow(1.0))
        .accessible_name("Trade")
        .id();
    ui.set_chart_categories(trade, ["Q1", "Q2", "Q3", "Q4"]);
    let bought = ui.add_series(trade, "Bought");
    let sold = ui.add_series(trade, "Sold");
    ui.set_series(trade, bought, &[120.0, 80.0, 95.0, 140.0]);
    ui.set_series(trade, sold, &[90.0, 110.0, 70.0, 150.0]);
    // ANCHOR_END: charts

    let footer = ui.panel(root).layout(UiLayout::row(24.0).gap(10.0)).id();
    let status = ui
        .label(footer, "Click a header to sort")
        .layout(UiLayout::fixed(320.0, 24.0))
        .id();
    // ANCHOR: sparkline
    let trend = ui.sparkline(footer).layout(UiLayout::fixed(120.0, 24.0)).id();
    ui.add_series(trend, "Price");
    // ANCHOR_END: sparkline

    Market {
        root,
        table,
        prices,
        trade,
        trend,
        status,
        goods,
        text: String::new(),
        tick: 0,
    }
}

/// What the market does with one UI event.
// ANCHOR: events
pub fn react(ui: &mut Ui, m: &mut Market, event: UiEvent) {
    match event {
        // The table only says what the player asked for: the game sorts its
        // own data, and the shown cells get their new text in `fill`.
        UiEvent::Sorted {
            table,
            column,
            direction,
        } if table == m.table => {
            match column {
                0 => m.goods.sort_by(|a, b| a.name.cmp(&b.name)),
                1 => m.goods.sort_by_key(|g| g.stock),
                _ => m.goods.sort_by(|a, b| a.price.total_cmp(&b.price)),
            }
            if direction == UiSortDirection::Descending {
                m.goods.reverse();
            }
        }
        // The chosen rows changed.
        UiEvent::Changed(table) if table == m.table => {
            let rows = ui.table_selection(table);
            let text = match rows.len() {
                0 => String::new(),
                1 => m.goods[rows.start].name.clone(),
                n => format!("{n} goods"),
            };
            ui.set_text(m.status, text);
            // The chosen good's price history (made up here).
            if let Some(good) = m.goods.get(rows.start) {
                let history: Vec<f64> = (0..24)
                    .map(|h| good.price * (1.0 + (h as f64 * 0.7).sin() * 0.1))
                    .collect();
                ui.set_series(m.trend, 0, &history);
            }
        }
        // Enter, a double click or a gamepad's South on a row.
        UiEvent::Submitted(table) if table == m.table => {
            let row = ui.table_selection(table).start;
            ui.set_text(m.status, format_args!("Buy {}", m.goods[row].name));
        }
        // Escape pops even the last screen; the market is the whole game here.
        UiEvent::ScreenPopped(id) if id == m.root => ui.push_modeless(m.root),
        _ => {}
    }
}
// ANCHOR_END: events

/// Every frame: the shown rows' cells get their good's text, and each
/// price chart gets this tick's value.
// ANCHOR: fill
pub fn fill(ui: &mut Ui, m: &mut Market) {
    for row in ui.table_shown(m.table) {
        let good = &m.goods[row];
        for column in 0..3 {
            m.text.clear();
            let _ = match column {
                0 => write!(m.text, "{}", good.name),
                1 => write!(m.text, "{}", good.stock),
                _ => write!(m.text, "{:.2}", good.price),
            };
            if let Some(cell) = ui.table_cell(m.table, row, column) {
                ui.set_text(cell, &m.text);
            }
        }
    }
    // Appending moves the line along; no node is made or laid out.
    m.tick += 1;
    let t = m.tick as f64 * 0.02;
    ui.push_series(m.prices, 0, 50.0 + t.sin() * 20.0 + (t * 7.0).sin() * 3.0);
    ui.push_series(m.prices, 1, 40.0 + (t * 0.6).cos() * 15.0);
}
// ANCHOR_END: fill

fn setup(ctx: &mut Ctx) {
    let mut market = build(&mut ctx.ui, 100_000);
    ctx.ui.push_modeless(market.root);
    fill(&mut ctx.ui, &mut market);
    ctx.world.insert_resource(market);
}

fn update(ctx: &mut Ctx) {
    let mut market = ctx.world.remove_resource::<Market>().expect("setup built the market");
    while let Some(event) = ctx.ui.next_event() {
        react(&mut ctx.ui, &mut market, event);
    }
    fill(&mut ctx.ui, &mut market);
    // B switches the bar chart between grouped and stacked bars.
    if ctx.input.key_pressed(Key::B) {
        let options = ctx.ui.chart_options(market.trade).unwrap_or_else(UiChartOptions::bars);
        let kind = if options.kind == UiChartKind::Bar {
            UiChartKind::StackedBar
        } else {
            UiChartKind::Bar
        };
        ctx.ui.set_chart_options(market.trade, options.with_kind(kind));
    }
    ctx.world.insert_resource(market);
}

fn main() {
    Game::new("Market", 900, 680).system(update).setup(setup).run();
}
