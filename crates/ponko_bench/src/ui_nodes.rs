//! What each node of a UI costs per frame (`ui/nodes-...`): rows of a panel
//! with four short labels, all of them on screen at 1920 x 1080, 1,000 and
//! 10,000 nodes of them. One timed frame is what a window's frame runs for
//! the UI on the CPU: its frame (input, layout, events), its draw list and
//! that ordered and batched. Text is drawn as with a GPU (each glyph pushed).
//!
//! - `ui/nodes-<count>-still`: nothing changes.
//! - `ui/nodes-<count>-label`: one label's text changes every frame.
//! - `ui/nodes-<count>-hidden`: the rows belong to a screen that isn't shown,
//!   and one label of a small HUD changes every frame.
use std::hint::black_box;
use std::time::{Duration, Instant};

use ponko::prelude::*;
use ponko::ui::{UiId, UiLayout};

use crate::{Bench, report};

const WARMUP: usize = 10;
const FRAMES: usize = 200;
const DT: f32 = 1.0 / 60.0;
/// A panel and the labels in it.
const ROW: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Still,
    Label,
    Hidden,
}

struct Times(Vec<Duration>);

pub fn run(b: &mut Bench) {
    for nodes in [1_000, 10_000] {
        for (case, name) in [(Case::Still, "still"), (Case::Label, "label"), (Case::Hidden, "hidden")] {
            let name = format!("ui/nodes-{nodes}-{name}");
            if b.skips(&name) {
                continue;
            }
            let mut world = Game::new("ui nodes bench", 1920, 1080).run_headless_with(0, move |ctx| {
                ctx.bench_ui_glyphs();
                let first = rows(ctx, nodes);
                let changing = match case {
                    Case::Still => None,
                    Case::Label => Some(first),
                    Case::Hidden => {
                        ctx.ui.pop_screen();
                        let hud = ctx.ui.root().id();
                        ctx.ui.show_hud(hud);
                        Some(ctx.ui.label(hud, "").id())
                    }
                };
                let mut times = Vec::with_capacity(FRAMES);
                for frame in 0..WARMUP + FRAMES {
                    let start = Instant::now();
                    if let Some(label) = changing {
                        ctx.ui.set_text(label, ["12", "34"][frame % 2]);
                    }
                    ctx.bench_ui_frame(DT);
                    ctx.bench_ui_draw_list();
                    black_box(ctx.bench_ui_finish());
                    if frame >= WARMUP {
                        times.push(start.elapsed());
                    }
                }
                ctx.world.insert_resource(Times(times));
            });
            let mut times = world.remove_resource::<Times>().expect("the times").0;
            b.report(report::Record::new(&name, report::Kind::Steady, WARMUP, &mut times));
        }
    }
}

/// A screen of `nodes` nodes in rows that fill it; its first label.
fn rows(ctx: &mut Ctx, nodes: usize) -> UiId {
    let count = nodes / ROW;
    let columns = if count > 400 { 25 } else { 10 };
    let (width, height) = (1920.0 / columns as f32, 1080.0 / count.div_ceil(columns) as f32);
    let ui = &mut ctx.ui;
    let root = ui.root().layout(UiLayout::fill()).id();
    let mut first = None;
    for i in 0..count {
        let at = vec2((i % columns) as f32 * width, (i / columns) as f32 * height);
        let row = UiLayout::fixed(width, height).left(at.x).top(at.y).horizontal();
        let row = ui.panel(root).layout(row).id();
        for k in 0..ROW - 1 {
            let label = ui
                .label(row, format!("{}", (i * 7 + k) % 100))
                .size(9.0)
                .layout(UiLayout::fixed(width / 4.0, height))
                .id();
            first.get_or_insert(label);
        }
    }
    ui.push_modeless(root);
    first.expect("a row")
}
