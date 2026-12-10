//! A dense screen standing still allocates nothing: eight floating windows
//! with a table of 10,000 rows the game fills every frame, 500 buttons
//! with an icon and a caption in a scrolling grid, three charts, a log and
//! text in five sizes, run through the UI's frame, its draw list and the
//! renderer's ordering and batching, as a window's frame runs them. (The
//! counting allocator of the crate's tests is built with `3d`.)
use std::fmt::Write;

use glam::{Vec2, vec2};

use crate::ctx::Ctx;
use crate::texture::Texture;
use crate::ui::{UiChartKind, UiChartOptions, UiColumn, UiId, UiLayout, UiWindowOptions};

const VIEW: Vec2 = Vec2::new(1920.0, 1080.0);

struct Dense {
    table: UiId,
    clock: UiId,
}

fn dense(ctx: &mut Ctx) -> Dense {
    let icon = Texture::new(3, 24, 24);
    let ui = &mut ctx.ui;
    let desk = ui.desk();
    let window = |ui: &mut crate::ui::Ui, title: &str, at: Vec2, size: Vec2| {
        let options = UiWindowOptions::default().with_position(at).with_size(size);
        let w = ui.window(desk, title, options).id();
        ui.window_content(w).unwrap()
    };
    let content = window(ui, "Table", vec2(10.0, 10.0), vec2(740.0, 560.0));
    let table = ui
        .table(
            content,
            [
                UiColumn::new("Name").with_flex(1.0),
                UiColumn::new("Amount").with_width(100.0),
                UiColumn::new("Price").with_width(100.0),
            ],
        )
        .layout(UiLayout::fill())
        .id();
    ui.set_table_len(table, 10_000);
    let content = window(ui, "Grid", vec2(760.0, 10.0), vec2(560.0, 560.0));
    let grid = ui.scroll_area(content).layout(UiLayout::fill()).id();
    let cells = ui.panel(grid).layout(UiLayout::grid(4, 40.0).gap(4.0)).id();
    for i in 0..500 {
        let button = ui.button(cells, "").layout(UiLayout::auto().horizontal().gap(6.0)).id();
        ui.image(button, icon).layout(UiLayout::fixed(24.0, 24.0));
        ui.label(button, format!("Item {i}")).size(13.0);
    }
    let content = window(ui, "Line", vec2(1330.0, 10.0), vec2(580.0, 300.0));
    let line = ui
        .line_chart(content)
        .chart_options(UiChartOptions::default().with_capacity(600).with_fill(true))
        .layout(UiLayout::fill())
        .id();
    for s in 0..3 {
        let series = ui.add_series(line, format!("Series {s}"));
        let values: Vec<f64> = (0..600).map(|i| (i as f64 * 0.05 + s as f64).sin()).collect();
        ui.set_series(line, series, &values);
    }
    for (title, kind, y) in [
        ("Bars", UiChartKind::Bar, 320.0),
        ("Stacked", UiChartKind::StackedBar, 580.0),
    ] {
        let content = window(ui, title, vec2(1330.0, y), vec2(580.0, 250.0));
        let mut options = UiChartOptions::bars();
        options.kind = kind;
        let bars = ui
            .bar_chart(content)
            .chart_options(options)
            .layout(UiLayout::fill())
            .id();
        ui.set_chart_categories(bars, ["A", "B", "C", "D"]);
        for s in 0..2 {
            let series = ui.add_series(bars, format!("Series {s}"));
            ui.set_series(bars, series, &[30.0, 45.0 + s as f64, 25.0, 60.0]);
        }
    }
    let content = window(ui, "Text", vec2(10.0, 580.0), vec2(420.0, 480.0));
    for size in [11.0, 14.0, 18.0, 24.0, 32.0] {
        ui.label(content, format!("Text at {size}")).size(size);
    }
    ui.label(content, "A paragraph that wraps over several lines in its window.")
        .wrap()
        .layout(UiLayout::auto());
    let content = window(ui, "Status", vec2(440.0, 580.0), vec2(360.0, 480.0));
    let clock = ui.label(content, "00:00").size(18.0).id();
    let content = window(ui, "Log", vec2(810.0, 580.0), vec2(490.0, 480.0));
    let log = ui.scroll_area(content).layout(UiLayout::fill()).id();
    for i in 0..200 {
        ui.label(log, format!("Line {i} of the log")).size(12.0);
    }
    Dense { table, clock }
}

/// One frame as a window runs it for the UI: the game fills the table's
/// shown cells (with the text they show), the UI takes its input and is
/// drawn, and the draw list is ordered and batched.
fn frame(ctx: &mut Ctx, d: &Dense, text: &mut String) {
    for row in ctx.ui.table_shown(d.table) {
        for column in 0..3 {
            text.clear();
            let _ = write!(text, "{row}:{column}");
            if let Some(cell) = ctx.ui.table_cell(d.table, row, column) {
                ctx.ui.set_text(cell, text.as_str());
            }
        }
    }
    ctx.update_retained_ui();
    ctx.draw_retained_ui();
    let (sprites, batches) = ctx.gfx.ui_list.finish();
    assert!(!sprites.is_empty() && !batches.is_empty());
    ctx.gfx.ui_list.clear();
}

#[test]
fn a_dense_screen_standing_still_allocates_nothing() {
    let mut ctx = Ctx::new(1.0 / 60.0, VIEW);
    ctx.gfx.stand_in_textures();
    let d = dense(&mut ctx);
    let mut text = String::with_capacity(32);
    for _ in 0..30 {
        frame(&mut ctx, &d, &mut text);
    }
    let ((), still) = crate::three::lights::tests::count_allocations(|| {
        for _ in 0..60 {
            frame(&mut ctx, &d, &mut text);
        }
    });
    assert_eq!(still, 0, "allocations in 60 still frames");
    // The control: a label that changes every frame is laid out again,
    // and the layout allocates (Taffy's scratch for each container on the
    // way to it), so the count sees the frames.
    let ((), changing) = crate::three::lights::tests::count_allocations(|| {
        for i in 0..60 {
            text.clear();
            let _ = write!(text, "00:{i:02}");
            ctx.ui.set_text(d.clock, text.as_str());
            frame(&mut ctx, &d, &mut text);
        }
    });
    assert!(changing > 0, "the count sees a changing frame's layout");
}
