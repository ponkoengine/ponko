//! A UI in which nothing happens costs no work per node, and whatever does
//! happen shows. In these builds the engine also does the work it leaves
//! out, and panics when that would have changed something.
#![cfg(feature = "bench-internals")]

use ponko::prelude::*;
use ponko::ui::{
    UiAxis, UiColorPickerOptions, UiColumn, UiId, UiLayout, UiTheme, UiTransition, UiTween, UiWindowOptions,
};

const DT: f32 = 1.0 / 60.0;

/// A frame of the UI as a window's: input, layout, events, drawing.
fn frame(ctx: &mut Ctx) -> Vec<u8> {
    ctx.bench_ui_frame(DT);
    drawn(ctx)
}

fn drawn(ctx: &mut Ctx) -> Vec<u8> {
    ctx.bench_ui_draw_list();
    ctx.bench_ui_finish().0.to_vec()
}

/// Runs frames, a second of them at most, until one does nothing.
fn settle(ctx: &mut Ctx) {
    for _ in 0..60 {
        let before = ctx.bench_ui_walks();
        frame(ctx);
        if ctx.bench_ui_walks() == before {
            return;
        }
    }
    panic!("the UI never rests");
}

fn point_at(ctx: &mut Ctx, at: Vec2) {
    ctx.input.feed(ponko::actions::InputEvent::MouseMove(at));
}

/// One of everything.
struct Everything {
    root: UiId,
    score: UiId,
    play: UiId,
    volume: UiId,
    list: UiId,
    hidden: UiId,
}

fn everything(ctx: &mut Ctx) -> Everything {
    let ui = &mut ctx.ui;
    let hud = ui.root().layout(UiLayout::fill()).id();
    let score = ui.label(hud, "Score: 0").id();
    ui.label(hud, "[b]Rich[/b] text").rich();
    ui.show_hud(hud);
    let root = ui.root().layout(UiLayout::fill()).id();
    let play = ui.button(root, "Play").layout(UiLayout::fixed(120.0, 40.0)).id();
    let volume = ui.slider(root).id();
    ui.toggle(root, "Music");
    ui.text_input(root).text("Ada");
    let row = ui.panel(root).layout(UiLayout::row(160.0).gap(8.0)).id();
    let list = ui.list(row, 24.0).layout(UiLayout::auto().grow(1.0)).id();
    ui.set_items(list, (0..100).map(|i| format!("Item {i}")));
    let columns = [UiColumn::new("Name").with_flex(1.0), UiColumn::new("Gold")];
    let table = ui.table(row, columns).layout(UiLayout::auto().grow(1.0)).id();
    ui.set_table_len(table, 50);
    let chart = ui.line_chart(row).layout(UiLayout::fixed(200.0, 150.0)).id();
    let gold = ui.add_series(chart, "Gold");
    ui.set_series(chart, gold, &[1.0, 3.0, 2.0]);
    ui.split(row, UiAxis::Horizontal).layout(UiLayout::fixed(200.0, 150.0));
    let tabs = ui.tabs(root).layout(UiLayout::row(80.0)).id();
    ui.tab(tabs, "One");
    ui.tab(tabs, "Two");
    ui.color_picker(root, Color::RED, UiColorPickerOptions::default());
    ui.window(root, "Notes", UiWindowOptions::default());
    ui.push_modeless(root);
    // Built, not shown.
    let hidden = ui.root().layout(UiLayout::fill()).id();
    for i in 0..50 {
        ui.button(hidden, format!("Hidden {i}"));
    }
    Everything {
        root,
        score,
        play,
        volume,
        list,
        hidden,
    }
}

fn with_everything(check: impl FnOnce(&mut Ctx, Everything) + 'static) {
    let _ = Game::new("still ui", 1280, 720).run_headless_with(0, move |ctx| {
        let all = everything(ctx);
        // The picker makes its textures headless, before glyphs are drawn
        // as with a GPU.
        frame(ctx);
        ctx.bench_ui_glyphs();
        // Out of the way.
        point_at(ctx, vec2(1279.0, 719.0));
        check(ctx, all);
    });
}

#[test]
fn a_still_ui_does_no_work_and_draws_the_same() {
    with_everything(|ctx, all| {
        // A game's system tells its HUD what to show, in every frame.
        let paint = ctx.ui.paint(all.play).unwrap();
        let tell = move |ctx: &mut Ctx| {
            ctx.ui.set_text(all.score, "Score: 0");
            ctx.ui.set_value(all.volume, 0.0);
            ctx.ui.set_enabled(all.play, true);
            ctx.ui.set_paint(all.play, paint);
        };
        tell(ctx);
        settle(ctx);
        let (walks, picture) = (ctx.bench_ui_walks(), frame(ctx));
        for i in 0..100 {
            tell(ctx);
            assert!(frame(ctx) == picture, "frame {i}");
        }
        assert_eq!(ctx.bench_ui_walks(), walks);
    });
}

#[test]
fn whatever_changes_shows_in_the_same_frame_and_then_rests() {
    type Change = (&'static str, fn(&mut Ctx, &Everything));
    let changes: [Change; 16] = [
        ("text", |ctx, all| ctx.ui.set_text(all.score, "Score: 1")),
        ("value", |ctx, all| ctx.ui.set_value(all.volume, 0.5)),
        ("disabled", |ctx, all| ctx.ui.set_enabled(all.play, false)),
        ("enabled", |ctx, all| ctx.ui.set_enabled(all.play, true)),
        ("focus", |ctx, all| {
            ctx.ui.set_focus(all.play);
        }),
        ("no focus", |ctx, _| ctx.ui.clear_focus()),
        ("scroll", |ctx, all| ctx.ui.set_scroll(all.list, vec2(0.0, 240.0))),
        ("items", |ctx, all| ctx.ui.set_items(all.list, ["Only one"])),
        ("paint", |ctx, all| {
            let mut paint = ctx.ui.paint(all.play).unwrap();
            paint.background = Color::RED;
            ctx.ui.set_paint(all.play, paint);
        }),
        ("layout", |ctx, all| {
            ctx.ui.set_layout(all.play, UiLayout::fixed(200.0, 60.0))
        }),
        ("rotation", |ctx, all| ctx.ui.set_rotation(all.score, 0.3)),
        ("scale", |ctx, _| ctx.ui.set_scale(1.25)),
        ("theme", |ctx, _| {
            let theme = UiTheme {
                radius: 11.0,
                ..*ctx.ui.theme()
            };
            ctx.ui.set_theme(theme);
        }),
        ("screen", |ctx, all| ctx.ui.push_modal(all.hidden)),
        ("no screen", |ctx, _| {
            ctx.ui.pop_screen();
        }),
        ("removed", |ctx, all| ctx.ui.remove(all.play)),
    ];
    with_everything(move |ctx, all| {
        let theme = UiTheme {
            transition: UiTransition::NONE,
            ..*ctx.ui.theme()
        };
        ctx.ui.set_theme(theme);
        settle(ctx);
        for (name, change) in changes {
            let before = drawn(ctx);
            change(ctx, &all);
            assert!(drawn(ctx) != before, "{name} doesn't show");
            settle(ctx);
        }
        assert!(ctx.ui.is_screen(all.root));
    });
}

#[test]
fn what_moves_by_itself_goes_on_until_it_ends() {
    with_everything(|ctx, all| {
        let theme = UiTheme {
            transition: UiTransition::new(0.2),
            ..*ctx.ui.theme()
        };
        ctx.ui.set_theme(theme);
        settle(ctx);
        // A state's transition: only the clock moves it.
        ctx.ui.set_enabled(all.play, false);
        let mut pictures = vec![frame(ctx)];
        pictures.extend((0..6).map(|_| frame(ctx)));
        assert!(pictures.windows(2).all(|p| p[0] != p[1]), "it fades frame by frame");
        settle(ctx);
        // An animation.
        ctx.ui.animate(all.score, UiTween::opacity(0.2).seconds(0.1));
        let first = frame(ctx);
        assert!(frame(ctx) != first);
        settle(ctx);
        // One that never ends, out of sight.
        ctx.ui.play(
            all.hidden,
            &ponko::ui::UiTimeline::new()
                .then(UiTween::opacity(0.0).seconds(0.5))
                .repeat(ponko::ui::UiRepeat::PingPong),
        );
        settle(ctx);
    });
}

/// A tooltip comes after its delay though nothing happens until then.
#[test]
fn a_tooltip_comes_on_a_still_ui() {
    with_everything(|ctx, all| {
        ctx.ui.set_tooltip(all.play, "Starts the game");
        settle(ctx);
        let at = ctx.ui.rect(all.play).unwrap().center();
        point_at(ctx, at);
        frame(ctx);
        assert!(ctx.ui.shown_tooltip().is_none());
        settle(ctx);
        assert_eq!(ctx.ui.shown_tooltip().map(|t| t.0), Some(all.play));
    });
}
