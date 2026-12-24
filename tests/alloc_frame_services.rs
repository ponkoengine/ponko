//! A frame's allocation count covers the whole frame, the engine's work
//! before the systems included: the retained UI's layout runs at the start
//! of a frame, before the first system, and what it allocates is the
//! frame's. This file has its own process (and a single test), so nothing
//! else allocates while it counts.

use ponko::perf::CountingAllocator;
use ponko::prelude::*;
use ponko::ui::{UiId, UiLayout};
use std::fmt::Write as _;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Score {
    label: UiId,
    line: String,
}

/// Writes a new number into the label every frame, into a string it keeps:
/// the system allocates nothing, and the next frame lays the label out
/// again.
fn score(ctx: &mut Ctx) {
    let frame = ctx.time.frame();
    let ui = &mut ctx.ui;
    ctx.world.resource_scope::<Score, _>(|_, score| {
        score.line.clear();
        let _ = write!(score.line, "Score {frame}");
        ui.set_text(score.label, &score.line);
    });
}

#[test]
fn the_ui_layout_before_the_systems_counts_in_the_frame() {
    let game = Game::new("t", 320, 240).headless_frames(true).system(score);
    let (_world, report) = game.profile_headless_with(30, 60, |ctx| {
        let root = ctx.ui.root().layout(UiLayout::fill()).id();
        let label = ctx.ui.label(root, "Score 0").id();
        ctx.ui.push_modeless(root);
        ctx.world.insert_resource(Score {
            label,
            line: String::with_capacity(32),
        });
    });
    let allocs = report.allocs.expect("the counting allocator is installed");
    assert_eq!(report.system("score").unwrap().allocs_per_frame, 0.0, "{report}");
    // The layout of the changed label: taffy's scratch vectors, every frame.
    assert!(
        allocs.per_frame >= 1.0,
        "the layout at the start of the frame is counted: {report}"
    );
}
