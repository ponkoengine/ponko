//! Floating windows and colour pickers over a game: a canvas to paint dots
//! on, with tool windows above it.
//!
//!   `cargo run --example ui_windows`
//!
//! "Brush" holds an inline colour picker, "Canvas" a colour button that
//! opens a compact picker for the background. Drag a window by its title
//! bar, resize it from its edges and its lower corner, collapse or close
//! it; the one pressed comes to the front. A click beside the windows
//! paints a dot: the UI says whether the pointer is over it. F6 and Shift+F6
//! (or the bumpers) move between windows; Enter on a title bar picks the
//! window up to move it with the arrows (Shift resizes); Escape closes it.
//! F2 saves the layout, F3 brings it back, F4 opens the closed windows.

use ponko::prelude::*;
use ponko::ui::{Ui, UiColorPickerOptions, UiEvent, UiId, UiWindowLayout, UiWindowOptions};

/// The example's nodes.
pub struct Studio {
    pub brush: UiId,
    pub brush_color: UiId,
    pub canvas: UiId,
    pub background: UiId,
    pub status: UiId,
}

/// Builds the desk with its two windows.
pub fn build(ui: &mut Ui) -> Studio {
    // ANCHOR: windows
    // A desk fills the screen and lets the pointer and the keys through to
    // the game wherever no window is.
    let desk = ui.desk();
    let brush = ui
        .window(
            desk,
            "Brush",
            UiWindowOptions::default()
                .with_position(vec2(20.0, 20.0))
                .with_size(vec2(280.0, 390.0))
                .with_min_size(vec2(200.0, 120.0)),
        )
        .id();
    let canvas = ui
        .window(
            desk,
            "Canvas",
            UiWindowOptions::default()
                .with_position(vec2(330.0, 20.0))
                .with_size(vec2(220.0, 120.0))
                .with_resizable(false),
        )
        .id();
    // ANCHOR_END: windows

    // ANCHOR: picker
    // An inline picker: a square for saturation and value, a hue strip,
    // hex, RGB and HSV fields, a palette and the recent colours.
    let content = ui.window_content(brush).expect("a window has content");
    let brush_color = ui
        .color_picker(
            content,
            Color::hex(0xe0803a),
            UiColorPickerOptions::default()
                .with_width(250.0)
                .with_palette([0x1d2b53, 0x7e2553, 0x008751, 0xab5236, 0xffec27].map(Color::hex)),
        )
        .id();
    // A swatch button that opens a compact picker below it.
    let content = ui.window_content(canvas).expect("a window has content");
    ui.label(content, "Background");
    let background = ui
        .color_button(
            content,
            Color::hex(0x2f4f6f),
            UiColorPickerOptions::default().with_fields(false),
        )
        .id();
    // ANCHOR_END: picker
    let status = ui.label(content, "").id();
    Studio {
        brush,
        brush_color,
        canvas,
        background,
        status,
    }
}

/// What the example does with one UI event.
// ANCHOR: events
pub fn react(ui: &mut Ui, s: &Studio, event: UiEvent, background: &mut Color) {
    match event {
        // While a colour is dragged: show it at once.
        UiEvent::ColorChanged(id) if id == s.background => {
            *background = ui.color(id).unwrap_or(*background);
        }
        // On release, a typed value or a palette swatch: the one to keep
        // (an undo step, a saved setting).
        UiEvent::ColorCommitted(id) => {
            ui.set_text(
                s.status,
                if id == s.brush_color {
                    "Brush set"
                } else {
                    "Background set"
                },
            );
        }
        UiEvent::Closed(id) if id == s.brush => ui.set_text(s.status, "Brush closed (F4)"),
        _ => {}
    }
}
// ANCHOR_END: events

/// The windows' places, kept between runs as text.
// ANCHOR: layout
pub fn save_layout(ui: &Ui, s: &Studio) -> String {
    let layouts: Vec<UiWindowLayout> = [s.brush, s.canvas]
        .iter()
        .filter_map(|&w| ui.window_layout(w))
        .collect();
    serde_json::to_string(&layouts).unwrap_or_default()
}

pub fn restore_layout(ui: &mut Ui, s: &Studio, saved: &str) {
    let Ok(layouts) = serde_json::from_str::<Vec<UiWindowLayout>>(saved) else {
        return;
    };
    for (window, layout) in [s.brush, s.canvas].into_iter().zip(layouts) {
        // Kept on screen even if the window has shrunk since.
        ui.set_window_layout(window, layout);
    }
}
// ANCHOR_END: layout

/// The game: dots on a background.
struct Painting {
    studio: Studio,
    dots: Vec<(Vec2, Color)>,
    background: Color,
    saved: String,
}

fn setup(ctx: &mut Ctx) {
    let studio = build(&mut ctx.ui);
    let background = ctx.ui.color(studio.background).unwrap_or(Color::BLACK);
    ctx.world.insert_resource(Painting {
        studio,
        dots: Vec::new(),
        background,
        saved: String::new(),
    });
}

fn update(ctx: &mut Ctx) {
    let mut p = ctx
        .world
        .remove_resource::<Painting>()
        .expect("setup made the painting");
    while let Some(event) = ctx.ui.next_event() {
        react(&mut ctx.ui, &p.studio, event, &mut p.background);
    }
    // ANCHOR: pointer
    // A press on a window is the UI's; one beside the windows is the game's.
    if ctx.input.mouse_pressed(MouseButton::Left) && !ctx.ui.wants_pointer() {
        let color = ctx.ui.color(p.studio.brush_color).unwrap_or(Color::WHITE);
        p.dots.push((ctx.mouse_world(), color));
    }
    // ANCHOR_END: pointer
    // Function keys type nothing: they work even with a window focused.
    if ctx.input.key_pressed(Key::F2) {
        p.saved = save_layout(&ctx.ui, &p.studio);
    }
    if ctx.input.key_pressed(Key::F3) {
        restore_layout(&mut ctx.ui, &p.studio, &p.saved.clone());
    }
    if ctx.input.key_pressed(Key::F4) {
        ctx.ui.set_window_open(p.studio.brush, true);
        ctx.ui.set_window_open(p.studio.canvas, true);
    }
    let view = ctx.window_size();
    ctx.gfx
        .draw_rect(Rect::new(-view.x, -view.y, view.x * 2.0, view.y * 2.0), p.background);
    for &(at, color) in &p.dots {
        ctx.gfx.draw_rect(Rect::new(at.x - 6.0, at.y - 6.0, 12.0, 12.0), color);
    }
    ctx.world.insert_resource(p);
}

fn main() {
    Game::new("Windows", 800, 600).setup(setup).system(update).run();
}
