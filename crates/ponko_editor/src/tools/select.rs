//! Click to select, click again for what is behind, double click to go into
//! a prefab, drag to select what is in a rectangle. This tool never moves
//! anything. The other basic tools pass on to it what they don't use.

use eframe::egui::{CornerRadius, Key, PointerButton, Rect, Shape, Stroke, StrokeKind};
use ponko::prelude::*;

use super::{Tool, ToolDef, View, pick};
use crate::icons;

inventory::submit! {
    ToolDef {
        id: "select",
        name: "Select",
        icon: icons::CURSOR,
        key: Key::Q,
        order: 0,
        basic: true,
        make: || Box::new(Select::default()),
    }
}

#[derive(Default)]
pub struct Select {
    /// The corner a rectangle was begun at.
    from: Option<Vec2>,
    /// Where the last click was, to go through what is under it.
    last: Option<Vec2>,
}

/// What selecting does with what is selected already.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Instead,
    Add,
    Remove,
}

fn how(view: &View) -> How {
    view.ui.input(|i| match (i.modifiers.command, i.modifiers.shift) {
        (true, _) => How::Remove,
        (_, true) => How::Add,
        _ => How::Instead,
    })
}

impl Tool for Select {
    fn ui(&mut self, view: &mut View) {
        let how = how(view);
        let pointer = view.pointer();
        if view.response.double_clicked_by(PointerButton::Primary)
            && let Some(at) = pointer
            && enter(view, at)
        {
            self.last = None;
        } else if view.response.clicked_by(PointerButton::Primary)
            && let Some(at) = pointer
        {
            self.click(view, at, how);
        }
        if view.response.drag_started_by(PointerButton::Primary) {
            self.from = view.pressed_at();
        }
        if let (Some(from), Some(now)) = (self.from, pointer) {
            // As in drawing programs: to the right takes what is all in it,
            // to the left what it touches.
            let touching = now.x < from.x;
            draw(view, from, now, touching, how);
            if view.response.drag_stopped() {
                let found = pick::in_rect(view, from, now, touching);
                let found = pick::wholes(view, found);
                match how {
                    How::Instead => view.selection.set(found),
                    How::Add => view.selection.add(found),
                    How::Remove => {
                        for id in found {
                            if view.selection.contains(id) {
                                view.selection.toggle(id);
                            }
                        }
                    }
                }
                self.from = None;
            }
        }
        let resting = view.response.contains_pointer() && !view.ui.input(|i| i.pointer.any_down());
        *view.hover = pointer.filter(|_| resting).and_then(|at| {
            let first = *pick::under(view, at).first()?;
            Some(view.prefabs.whole(view.doc, first, *view.inside))
        });
    }

    fn is_busy(&self) -> bool {
        self.from.is_some()
    }

    fn cancel(&mut self, _view: &mut View) {
        self.from = None;
    }
}

/// Goes into the prefab under `at`, to the part there.
fn enter(view: &mut View, at: Vec2) -> bool {
    let Some(&part) = pick::under(view, at).first() else {
        return false;
    };
    let whole = view.prefabs.whole(view.doc, part, *view.inside);
    if whole == part {
        return false;
    }
    *view.inside = Some(whole);
    let part = view.prefabs.whole(view.doc, part, *view.inside);
    view.selection.set([part]);
    true
}

impl Select {
    fn click(&mut self, view: &mut View, at: Vec2, how: How) {
        // Clicking again in the same place goes to what is behind.
        let again = self.last.is_some_and(|last| last.distance(at) < 3.0);
        self.last = Some(at);
        let heap = pick::mark(view, at).filter(|m| m.ids.len() > 1);
        if let Some(ids) = heap.map(|m| m.ids.clone()) {
            match how {
                How::Instead => view.selection.set(ids),
                _ => view.selection.add(ids),
            }
            return;
        }
        let mut under = pick::under(view, at);
        if let (Some(prefab), Some(&first)) = (*view.inside, under.first())
            && !view.prefabs.is_in(view.doc, first, prefab)
        {
            *view.inside = None;
        }
        under = pick::wholes(view, under);
        let now = view.selection.primary();
        let next = under.iter().position(|id| Some(*id) == now).filter(|_| again);
        let hit = next
            .and_then(|i| under.get((i + 1) % under.len()))
            .or(under.first())
            .copied();
        match (hit, how) {
            (Some(id), How::Instead) => view.selection.set([id]),
            (Some(id), _) => view.selection.toggle(id),
            (None, _) => {
                if !pick::under_that(view, at, |id| view.locked.contains(&id)).is_empty() {
                    *view.caught = Some((at, view.ui.input(|i| i.time)));
                }
                if how == How::Instead {
                    view.selection.clear();
                }
            }
        }
    }
}

fn draw(view: &View, from: Vec2, now: Vec2, touching: bool, how: How) {
    let t = view.theme;
    let color = if how == How::Remove { t.error } else { t.accent };
    let rect = Rect::from_two_pos(view.on_screen(from), view.on_screen(now));
    let line = Stroke::new(1.0, color);
    let painter = view.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, color.gamma_multiply(0.1));
    if touching {
        let around = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
            rect.left_top(),
        ];
        painter.extend(Shape::dashed_line(&around, line, 5.0, 4.0));
    } else {
        painter.rect_stroke(rect, CornerRadius::ZERO, line, StrokeKind::Inside);
    }
}
