//! A dense management-game screen (`ui/dense-...`): eight floating windows
//! open at once on a desk over the game, holding a table of 10,000 rows,
//! 500 buttons with an icon and a caption each in a scrolling grid, three
//! charts, a log of 200 lines, and text in five sizes. Text is drawn as with
//! a GPU (each glyph pushed; a headless run skips them).
//!
//! One timed frame is what a window's frame runs for the UI, split into its
//! phases, each reported as a record of its own:
//!
//! - `.../frame`: the game's update (it writes the text of every shown
//!   table cell, as a game that fills its table each frame does) and the
//!   UI's frame: input, animations, layout (text measured), events.
//! - `.../draw`: the draw list: each node's sprites, drawn again or
//!   replayed (text laid out and its glyphs pushed).
//! - `.../finish`: the list ordered and batched as the renderer does
//!   before uploading it.
//! - `.../upload`: comparing the list with what the GPU holds from the last
//!   frame, as the renderer's mirror does to upload only what changed (the
//!   bytes that differ are reported, not written: no GPU here).
//!
//! The total is reported under the case's name. Each case also prints the
//! sprites, the draw calls (batches), the bytes that changed since the last
//! frame, the layouts and the nodes drawn again per frame, and the heap
//! allocations per frame (the whole process, from the runner's allocator).
//!
//! - `ui/dense-still`: nothing changes; the game still writes the table's
//!   shown cells with the text they show.
//! - `ui/dense-label`: as still, and one label's text changes every frame
//!   (a clock in a status window).
//! - `ui/dense-hover`: as still, and the pointer moves over the grid of
//!   buttons, so a button under it fades its fill.
use std::fmt::Write;
use std::hint::black_box;
use std::time::{Duration, Instant};

use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::ui::{UiChartKind, UiChartOptions, UiColumn, UiId, UiLayout, UiWindowOptions};

use crate::{Bench, alloc, report};

const WARMUP: usize = 20;
const FRAMES: usize = 300;
const DT: f32 = 1.0 / 60.0;
const ROWS: usize = 10_000;
const COLUMNS: usize = 5;
const BUTTONS: usize = 500;

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Still,
    Label,
    Hover,
}

/// What a case measured, handed out of the headless run.
#[derive(Default)]
struct Measured {
    total: Vec<Duration>,
    frame: Vec<Duration>,
    draw: Vec<Duration>,
    finish: Vec<Duration>,
    upload: Vec<Duration>,
    sprites: usize,
    batches: usize,
    changed_bytes: u64,
    layouts: u64,
    redraws: u64,
    allocs: alloc::Counts,
}

/// The nodes a frame touches.
pub struct Dense {
    pub table: UiId,
    pub clock: UiId,
    pub grid: UiId,
}

pub fn run(b: &mut Bench) {
    for (name, case) in [
        ("ui/dense-still", Case::Still),
        ("ui/dense-label", Case::Label),
        ("ui/dense-hover", Case::Hover),
    ] {
        if b.skips(name) {
            continue;
        }
        let mut world = Game::new("ui dense bench", 1920, 1080).run_headless(0, move |ctx| {
            // The icon is made headless (a stand-in), before text pushes
            // its glyphs as with a GPU.
            let dense = build(ctx);
            ctx.bench_ui_glyphs();
            let mut m = Measured::default();
            let mut kept = Kept::default();
            let mut counted = alloc::Counts::default();
            let mut before = (0, 0);
            for frame in 0..WARMUP + FRAMES {
                if frame == WARMUP {
                    before = ctx.bench_ui_counts();
                }
                let allocs = alloc::Counts::now();
                let step = step(ctx, &dense, case, frame, &mut kept);
                if frame >= WARMUP {
                    counted = alloc::Counts::now().since(allocs).plus(counted);
                    m.total.push(step.upload - step.start);
                    m.frame.push(step.frame - step.start);
                    m.draw.push(step.draw - step.frame);
                    m.finish.push(step.finish - step.draw);
                    m.upload.push(step.upload - step.finish);
                    m.sprites = step.sprites;
                    m.batches = step.batches;
                    m.changed_bytes += step.changed;
                }
            }
            let after = ctx.bench_ui_counts();
            m.layouts = after.0 - before.0;
            m.redraws = after.1 - before.1;
            m.allocs = counted;
            // `PONKO_ALLOC_SITES=n`: n more frames, every allocation's call
            // stack kept and grouped by where it came from (slow; not
            // measured).
            let sites = std::env::var("PONKO_ALLOC_SITES")
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok());
            if let Some(n) = sites {
                alloc::sites::start();
                for frame in 0..n {
                    step(ctx, &dense, case, WARMUP + FRAMES + frame, &mut kept);
                }
                for (site, count) in alloc::sites::stop() {
                    println!("    {:>9.1}  {site}", count as f64 / n.max(1) as f64);
                }
            }
            if case == Case::Hover {
                assert!(ctx.ui.wants_pointer(), "the pointer is over the grid");
            }
            assert!(ctx.ui.table_shown(dense.table).len() > 10, "the table shows its rows");
            let _ = dense.grid;
            ctx.world.insert_resource(m);
        });
        let mut m = world.remove_resource::<Measured>().expect("the measurements");
        let frames = m.total.len() as f64;
        println!(
            "{name}: {} sprites, {} draw calls, {:.0} bytes changed/frame, {:.2} layouts/frame, \
             {:.1} nodes drawn again/frame, {:.2} allocs/frame ({:.0} bytes)",
            m.sprites,
            m.batches,
            m.changed_bytes as f64 / frames,
            m.layouts as f64 / frames,
            m.redraws as f64 / frames,
            m.allocs.count as f64 / frames,
            m.allocs.bytes as f64 / frames,
        );
        let mut total = report::Record::new(name, report::Kind::Steady, WARMUP, &mut m.total);
        total.set_allocs(m.allocs, FRAMES);
        b.report(total);
        for (phase, times) in [
            ("frame", &mut m.frame),
            ("draw", &mut m.draw),
            ("finish", &mut m.finish),
            ("upload", &mut m.upload),
        ] {
            b.report(report::Record::new(
                &format!("{name}/{phase}"),
                report::Kind::Steady,
                WARMUP,
                times,
            ));
        }
    }
}

/// What frames keep from one to the next.
#[derive(Default)]
struct Kept {
    text: String,
    /// The last frame's sprites, as the GPU holds them.
    last: Vec<u8>,
}

/// One frame's phases: when each ended, and what the frame drew.
struct Step {
    start: Instant,
    frame: Instant,
    draw: Instant,
    finish: Instant,
    upload: Instant,
    sprites: usize,
    batches: usize,
    changed: u64,
}

/// Runs frame `frame` of `case`.
fn step(ctx: &mut Ctx, dense: &Dense, case: Case, frame: usize, kept: &mut Kept) -> Step {
    let start = Instant::now();
    let text = &mut kept.text;
    if case == Case::Label {
        text.clear();
        let _ = write!(
            text,
            "Day {} {:02}:{:02}",
            1 + frame / 1440,
            frame / 60 % 24,
            frame % 60
        );
        ctx.ui.set_text(dense.clock, text.as_str());
    }
    if case == Case::Hover {
        let along = (frame % 120) as f32;
        let along = along.min(120.0 - along);
        ctx.input
            .feed(InputEvent::MouseMove(vec2(780.0 + along * 3.0, 200.0 + along)));
    }
    fill(ctx, dense.table, text);
    ctx.bench_ui_frame(DT);
    ctx.ui.events().for_each(drop);
    let framed = Instant::now();
    black_box(ctx.bench_ui_draw_list());
    let drawn = Instant::now();
    let (bytes, batches) = ctx.bench_ui_finish();
    let finished = Instant::now();
    let changed = changed_bytes(&mut kept.last, bytes);
    let sprites = bytes.len() / SPRITE;
    Step {
        start,
        frame: framed,
        draw: drawn,
        finish: finished,
        upload: Instant::now(),
        sprites,
        batches,
        changed,
    }
}

/// A sprite's bytes on the GPU.
const SPRITE: usize = 36;

/// The bytes of `now` that differ from `last` in whole 36-byte pages (one
/// sprite each), as the renderer's mirror compares them; `last` becomes
/// `now`.
fn changed_bytes(last: &mut Vec<u8>, now: &[u8]) -> u64 {
    let mut changed = 0;
    for (i, page) in now.chunks(SPRITE).enumerate() {
        let at = i * SPRITE;
        if last.get(at..at + page.len()) != Some(page) {
            changed += page.len() as u64;
        }
    }
    last.clear();
    last.extend_from_slice(now);
    changed
}

/// The game fills the shown cells, into a kept string.
fn fill(ctx: &mut Ctx, table: UiId, text: &mut String) {
    for row in ctx.ui.table_shown(table) {
        for column in 0..COLUMNS {
            text.clear();
            let _ = match column {
                0 => write!(text, "Station {row}"),
                1 => write!(text, "{}", row * 7 % 1000),
                2 => write!(text, "{}.{:02}", row % 300, row % 100),
                3 => write!(text, "{:+}", row as i64 % 21 - 10),
                _ => write!(text, "{}%", row * 13 % 100),
            };
            if let Some(cell) = ctx.ui.table_cell(table, row, column) {
                ctx.ui.set_text(cell, text.as_str());
            }
        }
    }
}

/// Eight windows on a desk: the dense screen.
pub fn build(ctx: &mut Ctx) -> Dense {
    let icon = ctx.gfx.create_texture(2, 2, &[255; 16]);
    let ui = &mut ctx.ui;
    let desk = ui.desk();
    let window = |ui: &mut ponko::ui::Ui, title: &str, at: (f32, f32), size: (f32, f32)| {
        let w = ui
            .window(
                desk,
                title,
                UiWindowOptions::default()
                    .with_position(vec2(at.0, at.1))
                    .with_size(vec2(size.0, size.1)),
            )
            .id();
        ui.window_content(w).expect("a window has content")
    };

    // 1. A table of 10,000 rows.
    let content = window(ui, "Stations", (10.0, 10.0), (740.0, 560.0));
    let table = ui
        .table(
            content,
            [
                UiColumn::new("Name").with_flex(1.0),
                UiColumn::new("Cargo").with_width(100.0),
                UiColumn::new("Price").with_width(100.0),
                UiColumn::new("Change").with_width(90.0),
                UiColumn::new("Rating").with_width(80.0),
            ],
        )
        .layout(UiLayout::fill())
        .id();
    ui.set_table_len(table, ROWS);

    // 2. 500 buttons with an icon and a caption, in a scrolling grid.
    let content = window(ui, "Build", (760.0, 10.0), (560.0, 560.0));
    let grid = ui.scroll_area(content).layout(UiLayout::fill()).id();
    let cells = ui.panel(grid).layout(UiLayout::grid(4, 40.0).gap(4.0)).id();
    for i in 0..BUTTONS {
        let button = ui.button(cells, "").layout(UiLayout::auto().horizontal().gap(6.0)).id();
        ui.image(button, icon).layout(UiLayout::fixed(24.0, 24.0));
        ui.label(button, format!("Depot {i}")).size(13.0);
    }

    // 3-5. Three charts.
    let content = window(ui, "Output", (1330.0, 10.0), (580.0, 300.0));
    let line = ui
        .line_chart(content)
        .chart_options(UiChartOptions::default().with_capacity(600).with_fill(true))
        .layout(UiLayout::fill())
        .id();
    for (s, name) in ["Coal", "Grain", "Mail"].into_iter().enumerate() {
        let series = ui.add_series(line, name);
        let values: Vec<f64> = (0..600)
            .map(|i| 100.0 + s as f64 * 40.0 + (i as f64 * 0.05 + s as f64).sin() * 30.0)
            .collect();
        ui.set_series(line, series, &values);
    }
    let content = window(ui, "Trade", (1330.0, 320.0), (580.0, 250.0));
    let bars = ui.bar_chart(content).layout(UiLayout::fill()).id();
    ui.set_chart_categories(bars, ["Jan", "Feb", "Mar", "Apr", "May", "Jun"]);
    for (s, name) in ["Bought", "Sold"].into_iter().enumerate() {
        let series = ui.add_series(bars, name);
        let values: Vec<f64> = (0..6).map(|i| 50.0 + ((i * 37 + s * 11) % 60) as f64).collect();
        ui.set_series(bars, series, &values);
    }
    let content = window(ui, "Finances", (10.0, 580.0), (600.0, 240.0));
    let mut options = UiChartOptions::bars();
    options.kind = UiChartKind::StackedBar;
    let stacked = ui
        .bar_chart(content)
        .chart_options(options)
        .layout(UiLayout::fill())
        .id();
    ui.set_chart_categories(stacked, ["Q1", "Q2", "Q3", "Q4"]);
    for (s, name) in ["Fares", "Freight", "Upkeep"].into_iter().enumerate() {
        let series = ui.add_series(stacked, name);
        ui.set_series(
            stacked,
            series,
            &[30.0 + s as f64 * 10.0, 45.0, 25.0, 60.0 - s as f64 * 5.0],
        );
    }

    // 6. Text in five sizes and a wrapped paragraph.
    let content = window(ui, "About", (620.0, 580.0), (420.0, 480.0));
    for (size, line) in [
        (11.0, "Small print: prices update at the end of each day."),
        (14.0, "Body text in the default reading size."),
        (18.0, "A subheading"),
        (24.0, "A heading"),
        (32.0, "Title"),
    ] {
        ui.label(content, line).size(size);
    }
    ui.label(
        content,
        "A paragraph that wraps over several lines, as an encyclopedia entry or a \
         tutorial hint does, so its line breaks depend on the width of the window \
         it sits in and are kept while that width stays the same.",
    )
    .wrap()
    .layout(UiLayout::auto());

    // 7. A status window: key and value labels, one of them a clock.
    let content = window(ui, "Status", (1050.0, 580.0), (360.0, 480.0));
    let clock = ui.label(content, "Day 1 00:00").size(18.0).id();
    for i in 0..30 {
        let row = ui.panel(content).layout(UiLayout::row(14.0).gap(8.0)).id();
        ui.label(row, format!("Statistic {i}")).size(12.0);
        ui.label(row, format!("{}", i * 1234 % 9999)).size(12.0);
    }

    // 8. A log of 200 lines in a scroll area.
    let content = window(ui, "Log", (1420.0, 580.0), (490.0, 480.0));
    let log = ui.scroll_area(content).layout(UiLayout::fill()).id();
    for i in 0..200 {
        ui.label(
            log,
            format!("Day {}: a train arrived at Station {}", 1 + i / 8, i * 37 % 1000),
        )
        .size(12.0);
    }

    Dense { table, clock, grid }
}
