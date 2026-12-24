//! How the handles of the move, turn and scale tools look, and what a drag
//! draws: guide lines, the axis it is held to, the amount.

use eframe::egui::{Align2, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind};
use ponko::prelude::*;

use super::View;
use super::drag::Lock;
use super::gizmo::{Grip, Handles, Mode};
use super::guides::Guide;
use super::motion::Pose;
use crate::icons;
use crate::theme::{self, size};

const LINE: f32 = 2.5;
/// The handle under the pointer, in both themes: it lies on the level.
pub const HOT: Color32 = Color32::from_rgb(255, 220, 90);

fn color(view: &View, axis: usize, hot: bool) -> Color32 {
    if hot { HOT } else { view.theme.axes[axis] }
}

pub fn draw(view: &View, handles: &Handles, hot: Option<Grip>) {
    if handles.frame.len() >= 4 {
        let corners = std::array::from_fn(|i| handles.frame[i].1);
        frame_at(view, corners, hot);
        return;
    }
    let painter = view.painter();
    if handles.mode == Mode::Turn {
        for (i, ring) in handles.rings.iter().enumerate().filter(|(_, r)| r.len() > 1) {
            let points = ring.iter().map(|p| view.on_screen(*p)).collect();
            let line = Stroke::new(LINE, color(view, i, hot == Some(Grip::Axis(i))));
            painter.add(Shape::line(points, line));
        }
        painter.circle_filled(view.on_screen(handles.center), 3.0, view.theme.text);
        return;
    }
    for (i, at) in handles.planes.iter().enumerate() {
        if let Some(at) = at {
            let square = Rect::from_center_size(view.on_screen(*at), eframe::egui::Vec2::splat(12.0));
            let color = color(view, i, hot == Some(Grip::Plane(i)));
            painter.rect_filled(square, CornerRadius::same(2), color.gamma_multiply(0.6));
        }
    }
    for (i, tip) in handles.tips.iter().enumerate() {
        if let Some(tip) = *tip {
            let color = color(view, i, hot == Some(Grip::Axis(i)));
            axis(view, handles, tip, color);
            let along = (tip - handles.center).normalize_or_zero();
            let at = view.on_screen(tip + along * 21.0);
            let font = theme::semibold(size::SMALL);
            painter.text(at, Align2::CENTER_CENTER, ["X", "Y", "Z"][i], font, color);
        }
    }
    let middle = if hot == Some(Grip::Middle) {
        HOT
    } else {
        view.theme.text
    };
    let center = view.on_screen(handles.center);
    painter.circle(center, 5.5, middle, Stroke::new(1.0, view.theme.panel));
}

/// An axis with its end: an arrow head to move, a square to scale.
fn axis(view: &View, handles: &Handles, tip: Vec2, color: Color32) {
    let painter = view.painter();
    let along = (tip - handles.center).normalize_or_zero();
    let from = view.on_screen(handles.center + along * 9.0);
    painter.line_segment([from, view.on_screen(tip)], Stroke::new(LINE, color));
    if handles.mode == Mode::Scale {
        let square = Rect::from_center_size(view.on_screen(tip), eframe::egui::Vec2::splat(10.0));
        painter.rect_filled(square, CornerRadius::same(2), color);
    } else {
        let side = along.perp() * 5.5;
        let points = [tip + along * 12.0, tip + side, tip - side].map(|p| view.on_screen(p));
        painter.add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
    }
}

/// A frame with its eight handles around points of a 2D level.
pub fn frame(view: &View, corners: &[Vec3; 4], hot: Option<Grip>) {
    frame_at(view, corners.map(|p| view.project_point(p).unwrap_or_default()), hot);
}

fn frame_at(view: &View, corners: [Vec2; 4], hot: Option<Grip>) {
    let (painter, t) = (view.painter(), view.theme);
    let turns = hot == Some(Grip::Outside);
    let line = Stroke::new(1.5, if turns { HOT } else { t.accent });
    let points: Vec<Pos2> = corners.iter().map(|p| view.on_screen(*p)).collect();
    painter.add(Shape::closed_line(points, line));
    let next = |i: usize| corners[(i + 1) % 4];
    let sides = super::gizmo::CORNERS.iter().zip(corners).map(|(side, p)| (*side, p));
    // The sides follow the corners around: their names add up.
    let middles = (0..4).map(|i| {
        let (a, b) = (super::gizmo::CORNERS[i], super::gizmo::CORNERS[(i + 1) % 4]);
        ([(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], (corners[i] + next(i)) / 2.0)
    });
    for (side, at) in sides.chain(middles) {
        let on = hot == Some(Grip::Frame(side));
        let square = Rect::from_center_size(view.on_screen(at), eframe::egui::Vec2::splat(9.0));
        painter.rect(
            square,
            CornerRadius::same(2),
            if on { HOT } else { t.panel },
            Stroke::new(1.5, t.accent),
            StrokeKind::Middle,
        );
    }
}

/// The corner that will be laid on another, or was.
pub fn corner(view: &View, at: Vec3) {
    if let Some(at) = view.project_point(at) {
        let at = view.on_screen(at);
        view.painter().circle(at, 5.0, HOT, Stroke::new(1.5, Color32::BLACK));
        view.painter().circle_stroke(at, 10.0, Stroke::new(1.5, HOT));
    }
}

/// Everything selected is locked: a padlock where the handles would be.
pub fn locked(view: &View) {
    let locked = |id: &u64| view.locked.contains(id);
    let Some(id) = view.selection.primary().filter(locked) else {
        return;
    };
    let at = Pose::of(view.doc, id, view.is_solid()).and_then(|at| view.project_point(at.position()));
    if let Some(at) = at {
        let (at, t) = (view.on_screen(at), view.theme);
        view.painter().circle_filled(at, 12.0, t.raised);
        let font = theme::regular(size::ICON);
        view.painter()
            .text(at, Align2::CENTER_CENTER, icons::LOCK, font, t.warn);
    }
}

/// The lines through `pivot` the drag is held to.
pub fn held_to(view: &View, pivot: Vec3, axes: &[Vec3; 3], lock: Lock, solid: bool) {
    let shown = |i: usize| (i == lock.axis) != lock.out && (solid || i < 2);
    for i in (0..3).filter(|&i| shown(i)) {
        let ends = [through(view, pivot, axes[i]), through(view, pivot, -axes[i])];
        if let [Some(a), Some(b)] = ends {
            let line = Stroke::new(1.5, view.theme.axes[i].gamma_multiply(0.8));
            view.painter().line_segment([a, b].map(|p| view.on_screen(p)), line);
        }
    }
}

/// Where a line from `from` leaves the view, or goes out of sight.
fn through(view: &View, from: Vec3, way: Vec3) -> Option<Vec2> {
    let mut length = if view.is_solid() {
        1000.0
    } else {
        4000.0 / view.camera.zoom
    };
    // Shorter until its end is in front of the camera.
    for _ in 0..24 {
        if let Some(at) = view.project_point(from + way * length) {
            return Some(at);
        }
        length /= 2.0;
    }
    None
}

/// What it lines up with.
pub fn guides(view: &View, guides: &[Guide]) {
    let painter = view.painter();
    let line = Stroke::new(1.0, view.theme.guide);
    let point = |axis: usize, along: f32, across: f32| {
        let mut at = Vec2::ZERO;
        (at[axis], at[1 - axis]) = (along, across);
        view.on_screen(view.camera.to_view(at, view.size()))
    };
    for guide in guides {
        match *guide {
            Guide::Line { axis, at, from, to } => {
                painter.line_segment([point(axis, at, from), point(axis, at, to)], line);
            }
            Guide::Gaps { axis, gaps, across } => {
                for [from, to] in gaps {
                    let ends = [point(axis, from, across), point(axis, to, across)];
                    painter.line_segment(ends, line);
                    let tick = if axis == 0 {
                        eframe::egui::vec2(0.0, 4.0)
                    } else {
                        eframe::egui::vec2(4.0, 0.0)
                    };
                    for end in ends {
                        painter.line_segment([end - tick, end + tick], line);
                    }
                }
            }
        }
    }
}

/// How far the drag has come, beside the pointer, with a `note` under it.
pub fn readout(view: &View, at: Vec2, text: &str, note: Option<&str>) {
    let (t, painter) = (view.theme, view.painter());
    let amount = painter.layout_no_wrap(text.to_string(), theme::mono(size::SMALL), t.text);
    let note = note.map(|note| painter.layout_no_wrap(note.to_string(), theme::regular(size::SMALL), t.warn));
    let mut size = amount.size();
    if let Some(note) = &note {
        size.x = size.x.max(note.size().x);
        size.y += note.size().y + 2.0;
    }
    let card = Rect::from_min_size(
        view.on_screen(at + vec2(18.0, 16.0)),
        size + eframe::egui::vec2(12.0, 6.0),
    );
    // Beside the edge of the view it goes to the other side.
    let over = (card.max - view.rect.max).max(eframe::egui::Vec2::ZERO);
    let card = card.translate(-over);
    painter.rect_filled(card, CornerRadius::same(4), t.raised);
    let inner = card.min + eframe::egui::vec2(6.0, 3.0);
    let below = inner + eframe::egui::vec2(0.0, amount.size().y + 2.0);
    painter.galley(inner, amount, t.text);
    if let Some(note) = note {
        painter.galley(below, note, t.warn);
    }
}
