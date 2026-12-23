//! Drags the sun of a 3D level around, wherever the pointer is: sideways
//! turns it, up and down it rises and sets, and the shadows follow.

use eframe::egui::{CursorIcon, Key, PointerButton, Rect, Stroke};

use super::{Tool, ToolDef, View};
use crate::mood::{self, LOOK};
use crate::sun::{self, Sun};
use crate::{icons, marks, placing, view};

inventory::submit! {
    ToolDef {
        id: "sun",
        name: "Sun",
        icon: icons::SUN,
        key: Key::O,
        order: 60,
        basic: false,
        make: || Box::new(DragSun::default()),
    }
}

/// Joins the moves of one drag into one step.
const DRAG: u64 = 0x73_756e;
/// Degrees for each point of the mouse.
const SPEED: f32 = 0.3;

#[derive(Default)]
struct DragSun {
    drags: bool,
}

impl Tool for DragSun {
    fn ui(&mut self, view: &mut View) {
        if !view.is_solid() {
            placing::note(view, "The sun shines in 3D only", true);
            return;
        }
        let mood = view.stage.mood();
        let of = |name: &str| mood.whole["sun"][name].as_f64().unwrap_or(0.0) as f32;
        let mut sun = Sun {
            height: of("height"),
            turn: of("turn"),
        };
        view.ui.set_cursor_icon(CursorIcon::Grab);
        self.drags = view.response.dragged_by(PointerButton::Primary);
        if self.drags {
            view.ui.set_cursor_icon(CursorIcon::Grabbing);
            let by = view.response.drag_delta();
            if by != eframe::egui::Vec2::ZERO {
                // Fine steps would be lost in rounding to whole degrees.
                sun = sun.moved(-by.y * SPEED, by.x * SPEED);
                put(view, sun);
            }
        }
        draw(view, sun);
    }

    fn is_busy(&self) -> bool {
        self.drags
    }

    fn cancel(&mut self, view: &mut View) {
        view.doc.cancel();
        self.drags = false;
    }
}

fn put(view: &mut View, sun: Sun) {
    let base = &view.stage.mood().base;
    let mut said = view.doc.resources().get(LOOK).cloned().unwrap_or_default();
    for (name, value) in [("height", sun.height), ("turn", sun.turn)] {
        let value = crate::json::num((value * 10.0).round() / 10.0);
        said = mood::with(&said, base, "sun", name, &value);
    }
    view.doc
        .edit_merged("Move the Sun", DRAG, |tx| tx.set_resource(LOOK, Some(said)));
}

/// The sun in the sky, if that is in the view, and the dial with it.
fn draw(view: &View, sun: Sun) {
    let t = view.theme;
    let painter = view.painter();
    let there = view.camera.eye() + sun.way() * 1.0e4;
    if let Some(at) = view::project(&view.lens, there) {
        let at = view.on_screen(at);
        painter.circle_stroke(at, 16.0, Stroke::new(2.0, t.kind_light));
        painter.circle_stroke(at, 17.5, Stroke::new(1.0, t.panel.gamma_multiply(0.6)));
    }
    let size_ = 84.0;
    let middle = view.rect.center_bottom() - eframe::egui::vec2(0.0, size_ / 2.0 + 44.0);
    let rect = Rect::from_center_size(middle, eframe::egui::Vec2::splat(size_));
    sun::paint(&painter, &t, rect, sun, view.ui.input(|i| i.pointer.primary_down()));
    let under = view.local(rect.center_bottom()) + ponko::prelude::vec2(0.0, 5.0);
    marks::name(view, under, &format!("Drag anywhere  ·  {}", sun.in_words()), t.text);
}
