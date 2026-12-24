//! The retained UI's table and line chart with 100,000 rows or points. One
//! timed frame is what a window's frame runs for the UI: the game's update
//! (filling the shown cells, appending a value), the UI's frame (input,
//! layout, events) and its draw list, with text drawn as with a GPU (each
//! glyph pushed; a headless run skips them).
//!
//! - `ui/table-still-100k`: a 760 x 520 table of four columns and 100,000
//!   rows standing still; the game sets the text of every shown cell each
//!   frame.
//! - `ui/table-scroll-100k`: the same table scrolled three rows a frame,
//!   back to the top at the end; the shown rows are new each frame.
//! - `ui/chart-line-100k`: a 760 x 320 line chart of one series of 100,000
//!   points (its capacity) with its fill, axes, grid and legend; one value
//!   is appended each frame, so the oldest one drops and every column of
//!   the plot is downsampled and drawn again.
//! - `ui/chart-line-100k-hover`: the same chart with the pointer moving
//!   over it, its tooltip following the nearest value.
use std::fmt::Write;
use std::hint::black_box;
use std::time::Instant;

use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::ui::{UiChartOptions, UiColumn, UiId, UiLayout};

use crate::{Bench, report};

const WARMUP: usize = 10;
const FRAMES: usize = 300;
const DT: f32 = 1.0 / 60.0;
const ROWS: usize = 100_000;
const POINTS: usize = 100_000;

/// Every timed frame.
struct Times(Vec<std::time::Duration>);

#[derive(Clone, Copy, PartialEq)]
enum Case {
    TableStill,
    TableScroll,
    Chart,
    ChartHover,
}

pub fn run(b: &mut Bench) {
    for (name, case) in [
        ("ui/table-still-100k", Case::TableStill),
        ("ui/table-scroll-100k", Case::TableScroll),
        ("ui/chart-line-100k", Case::Chart),
        ("ui/chart-line-100k-hover", Case::ChartHover),
    ] {
        if b.skips(name) {
            continue;
        }
        let mut world = Game::new("ui data bench", 1280, 720).run_headless_with(0, move |ctx| {
            ctx.bench_ui_glyphs();
            let root = ctx.ui.root().layout(UiLayout::fill().padding(20.0)).id();
            ctx.ui.push_modeless(root);
            let mut times = Vec::with_capacity(FRAMES);
            match case {
                Case::TableStill | Case::TableScroll => {
                    let table = table(ctx, root);
                    let mut text = String::new();
                    let mut first = 0;
                    for frame in 0..WARMUP + FRAMES {
                        let start = Instant::now();
                        if case == Case::TableScroll {
                            first = if first + 3 + 21 >= ROWS { 0 } else { first + 3 };
                            ctx.ui.scroll_to_row(table, first);
                        }
                        fill(ctx, table, &mut text);
                        ctx.bench_ui_frame(DT);
                        ctx.ui.events().for_each(drop);
                        black_box(ctx.bench_ui_draw());
                        if frame >= WARMUP {
                            times.push(start.elapsed());
                        }
                    }
                    assert!(ctx.ui.table_shown(table).len() > 15, "the table shows its rows");
                }
                Case::Chart | Case::ChartHover => {
                    let options = UiChartOptions::default().with_capacity(POINTS).with_fill(true);
                    let chart = ctx
                        .ui
                        .line_chart(root)
                        .chart_options(options)
                        .layout(UiLayout::fixed(760.0, 320.0))
                        .id();
                    let series = ctx.ui.add_series(chart, "Output");
                    let values: Vec<f64> = (0..POINTS).map(value).collect();
                    ctx.ui.set_series(chart, series, &values);
                    for frame in 0..WARMUP + FRAMES {
                        let start = Instant::now();
                        ctx.ui.push_series(chart, series, value(POINTS + frame));
                        if case == Case::ChartHover {
                            let along = (frame % 140) as f32;
                            let along = along.min(140.0 - along);
                            ctx.input.feed(InputEvent::MouseMove(vec2(120.0 + along * 4.5, 160.0)));
                        }
                        ctx.bench_ui_frame(DT);
                        ctx.ui.events().for_each(drop);
                        black_box(ctx.bench_ui_draw());
                        if frame >= WARMUP {
                            times.push(start.elapsed());
                        }
                    }
                    assert_eq!(ctx.ui.series_len(chart, series), Some(POINTS));
                    if case == Case::ChartHover {
                        assert!(
                            ctx.ui.chart_shown_point(chart).is_some(),
                            "the tooltip shows while timed"
                        );
                    }
                }
            }
            ctx.world.insert_resource(Times(times));
        });
        let mut times = world.remove_resource::<Times>().expect("the times").0;
        b.report(report::Record::new(name, report::Kind::Steady, WARMUP, &mut times));
    }
}

/// A value of the chart's series: a slow wave with a fast wobble.
fn value(i: usize) -> f64 {
    let t = i as f64;
    1000.0 + (t * 0.001).sin() * 400.0 + (t * 0.37).sin() * 60.0
}

/// A table of four columns and [`ROWS`] rows under `root`.
fn table(ctx: &mut Ctx, root: UiId) -> UiId {
    let table = ctx
        .ui
        .table(
            root,
            [
                UiColumn::new("Name").with_flex(1.0),
                UiColumn::new("Stock").with_width(110.0),
                UiColumn::new("Price").with_width(110.0),
                UiColumn::new("Change").with_width(110.0),
            ],
        )
        .layout(UiLayout::fixed(760.0, 520.0))
        .id();
    ctx.ui.set_table_len(table, ROWS);
    table
}

/// The game fills the shown cells, into a kept string.
fn fill(ctx: &mut Ctx, table: UiId, text: &mut String) {
    for row in ctx.ui.table_shown(table) {
        for column in 0..4 {
            text.clear();
            let _ = match column {
                0 => write!(text, "Item {row}"),
                1 => write!(text, "{}", row * 7 % 1000),
                2 => write!(text, "{}.{:02}", row % 300, row % 100),
                _ => write!(text, "{:+}", row as i64 % 21 - 10),
            };
            if let Some(cell) = ctx.ui.table_cell(table, row, column) {
                ctx.ui.set_text(cell, text.as_str());
            }
        }
    }
}
