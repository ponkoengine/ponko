//! A chart appended to every tick, and a table standing still, add no
//! allocations to a frame once they reached their size: a chart keeps its
//! values in ring buffers of its capacity and works its ticks, labels and
//! downsampled lines out into buffers it keeps; appending lays nothing out.

use ponko::prelude::*;
use ponko::ui::{Ui, UiChartOptions, UiColumn, UiInput, UiLayout};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Allocations made by this thread while it is counting.
    static COUNT: Cell<Option<u64>> = const { Cell::new(None) };
}

struct Counting;

// SAFETY: every call goes to the system allocator unchanged; the counter is
// a thread-local `Cell`, touched only through `try_with` so that a thread
// being torn down still allocates safely.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// How many times this thread allocated while running `work`.
fn allocations(work: impl FnOnce()) -> u64 {
    COUNT.with(|c| c.set(Some(0)));
    work();
    COUNT.with(|c| c.replace(None)).unwrap()
}

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

#[test]
fn a_chart_appended_every_tick_allocates_nothing() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill().padding(10.0)).id();
    let options = UiChartOptions::default().with_capacity(2_000).with_fill(true);
    let chart = ui
        .line_chart(root)
        .chart_options(options)
        .layout(UiLayout::fixed(600.0, 300.0))
        .id();
    let income = ui.add_series(chart, "Income");
    let costs = ui.add_series(chart, "Costs");
    ui.push_modeless(root);
    let plot_point = |ui: &Ui, tick: usize| {
        let plot = ui.chart_plot(chart).unwrap_or_default();
        plot.min + vec2((tick % 50) as f32 * 10.0 + 5.0, plot.size().y * 0.5)
    };
    let frame = |ui: &mut Ui, tick: usize| {
        let t = tick as f64 * 0.05;
        ui.push_series(chart, income, 1000.0 + t.sin() * 400.0);
        ui.push_series(chart, costs, 800.0 + t.cos() * 300.0);
        // The pointer moves over it: its tooltip follows.
        let input = UiInput {
            pointer: plot_point(ui, tick),
            dt: 1.0 / 60.0,
            ..Default::default()
        };
        ui.frame(VIEW, &input);
        ui.events().for_each(drop);
    };
    // Past its capacity, so its series stop growing.
    for tick in 0..2_500 {
        frame(&mut ui, tick);
    }
    assert!(ui.chart_shown_point(chart).is_some());
    let count = allocations(|| {
        for tick in 2_500..2_800 {
            frame(&mut ui, tick);
        }
    });
    assert_eq!(count, 0, "allocations in 300 frames of a chart appended each tick");
}

#[test]
fn a_table_of_100_000_rows_standing_still_allocates_nothing() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill().padding(10.0)).id();
    let table = ui
        .table(
            root,
            [
                UiColumn::new("Name").with_flex(1.0),
                UiColumn::new("Gold").with_width(80.0),
                UiColumn::new("Units").with_width(80.0),
            ],
        )
        .layout(UiLayout::fill())
        .id();
    ui.set_table_len(table, 100_000);
    ui.push_modeless(root);
    let mut text = String::new();
    let mut frame = |ui: &mut Ui| {
        ui.frame(VIEW, &UiInput::default());
        ui.events().for_each(drop);
        // The game fills the shown cells every frame, into a kept string.
        for row in ui.table_shown(table) {
            for column in 0..3 {
                use std::fmt::Write;
                text.clear();
                let _ = write!(text, "{}", row * 3 + column);
                let cell = ui.table_cell(table, row, column).unwrap();
                ui.set_text(cell, &text);
            }
        }
    };
    for _ in 0..10 {
        frame(&mut ui);
    }
    let count = allocations(|| {
        for _ in 0..300 {
            frame(&mut ui);
        }
    });
    assert_eq!(count, 0, "allocations in 300 frames of a still table");
}
