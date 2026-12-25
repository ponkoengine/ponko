//! How a value goes from one key to the next: a picture of it whose two
//! handles can be dragged, and the curves that have a name.

use eframe::egui::{Align2, CornerRadius, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use ponko::prelude::Ease;
use serde_json::{Value, json};

use crate::panels::sections;
use crate::theme::{self, size, space, theme};

/// Those that the menus have: their names in a file, and for people.
pub const CURVES: [(&str, &str); 8] = [
    ("smooth", "Smooth"),
    ("linear", "Straight"),
    ("in", "Start Slowly"),
    ("out", "End Slowly"),
    ("in_out", "Start and End Slowly"),
    ("back_out", "Go Too Far, and Back"),
    ("bounce_out", "Bounce"),
    ("hold", "Stay, Then Jump"),
];

const HIGH: f32 = 120.0;

/// The name of a curve in a file; `None` if it has handles of its own.
pub fn name(curve: &Value) -> Option<&str> {
    if curve.is_null() {
        Some("smooth")
    } else {
        curve.as_str()
    }
}

/// The ease that a curve is. Between two keys alone, a smooth one starts and
/// ends slowly.
pub fn ease(curve: &Value) -> Option<Ease> {
    match name(curve) {
        Some("smooth") => Some(Ease::IN_OUT),
        Some("hold") => None,
        _ => serde_json::from_value(curve.clone()).ok(),
    }
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// Shows `curve` to be changed, with `names` to choose from: what it is to
/// be, and whether it is still being dragged.
pub fn ui(ui: &mut Ui, curve: &Value, names: &[(&str, &str)]) -> Option<(Value, bool)> {
    let t = theme(ui);
    let mut new = None;
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::hover());
    let whole = whole.with_min_x(whole.left() + 14.0);
    ui.painter()
        .rect_filled(whole, CornerRadius::same(space::ROUND), t.field);
    // Room for what goes further than the next key.
    let inner = whole.shrink2(vec2(16.0, 26.0));
    let to = |x: f32, y: f32| pos2(inner.left() + x * inner.width(), inner.bottom() - y * inner.height());
    let faint = Stroke::new(1.0, t.line);
    for y in [0.0, 1.0] {
        ui.painter().hline(whole.x_range(), to(0.0, y).y, faint);
    }
    let line = Stroke::new(2.0, t.accent);
    let painter = ui.painter().with_clip_rect(whole.intersect(ui.clip_rect()));
    if let Some(ease) = ease(curve) {
        let many = 80_u8;
        let points: Vec<Pos2> = (0..=many)
            .map(|i| f32::from(i) / f32::from(many))
            .map(|x| to(x, ease.at(x)))
            .collect();
        painter.add(Shape::line(points, line));
        // One that bounces has none: to be dragged it starts as a plain one.
        let handles = ease
            .handles()
            .unwrap_or_else(|| Ease::IN_OUT.handles().expect("it is a bezier"));
        let ends = [[handles.x1, handles.y1], [handles.x2, handles.y2]];
        for (i, end) in ends.into_iter().enumerate() {
            if ease.handles().is_none() {
                break;
            }
            let from = to(i as f32, i as f32);
            let at = to(end[0], end[1]);
            let id = ui.scope_id().with(("handle", i));
            let handle = ui.interact(Rect::from_center_size(at, vec2(18.0, 18.0)), id, Sense::drag());
            painter.line_segment([from, at], Stroke::new(1.0, t.text_dim));
            let hot = handle.hovered() || handle.dragged();
            painter.circle(at, 4.5, if hot { t.text } else { t.panel }, Stroke::new(1.5, t.text));
            if hot {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            if let Some(pointer) = handle.interact_pointer_pos().filter(|_| handle.dragged()) {
                let x = ((pointer.x - inner.left()) / inner.width()).clamp(0.0, 1.0);
                let y = ((inner.bottom() - pointer.y) / inner.height()).clamp(-1.0, 2.0);
                let mut ends = ends;
                ends[i] = [x, y];
                let four = ends.concat().into_iter().map(round).collect::<Vec<_>>();
                new = Some((json!(four), true));
            }
        }
    } else {
        painter.add(Shape::line(vec![to(0.0, 0.0), to(1.0, 0.0), to(1.0, 1.0)], line));
    }
    ui.painter()
        .rect_stroke(whole, CornerRadius::same(space::ROUND), faint, StrokeKind::Inside);
    if name(curve).is_none() {
        let font = theme::regular(size::SMALL);
        let corner = whole.left_top() + vec2(8.0, 6.0);
        ui.painter()
            .text(corner, Align2::LEFT_TOP, "Your own", font, t.text_faint);
    }
    ui.add_space(space::S);
    let list: Vec<(String, String)> = names
        .iter()
        .map(|(word, says)| ((*says).to_string(), format!("`{word}` in the file")))
        .collect();
    let now = names.iter().position(|(word, _)| name(curve) == Some(word));
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.vertical(|ui| {
            if let Some(i) = sections::chips(ui, now, &list) {
                new = Some((json!(names[i].0), false));
            }
        });
    });
    new
}
