//! Click to select, drag to select what is inside a rectangle; in 2D,
//! dragging a selected entity moves it. The other tools pass on to this
//! one what they don't use themselves.

use eframe::egui::{CornerRadius, Key, PointerButton, Rect, Stroke, StrokeKind};
use ponko::prelude::*;

use super::gizmo2d::{self, Mode};
use super::{Tool, ToolDef, View, pick};
use crate::{entities, icons, transform};

inventory::submit! {
    ToolDef {
        id: "select",
        name: "Select",
        icon: icons::CURSOR,
        key: Key::Q,
        order: 0,
        make: || Box::new(Select::default()),
    }
}

#[derive(Default)]
pub struct Select {
    /// The corner a rectangle was begun at.
    from: Option<Vec2>,
    /// Entities being moved by hand in 2D.
    moving: Option<gizmo2d::Drag>,
    /// Where the last click was, to go through what is under it.
    last: Option<Vec2>,
}

impl Tool for Select {
    fn ui(&mut self, view: &mut View) {
        let shift = view.ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if view.response.clicked_by(PointerButton::Primary)
            && let Some(at) = view.pointer()
        {
            self.click(view, at, shift);
        }
        if view.response.drag_started_by(PointerButton::Primary)
            && let Some(at) = view.pressed_at()
        {
            self.moving = if view.is_solid() || shift { None } else { grab(view, at) };
            self.from = self.moving.is_none().then_some(at);
        }
        let Some(now) = view.pointer() else { return };
        let dragged = view.response.dragged_by(PointerButton::Primary);
        if let Some(drag) = &self.moving
            && dragged
        {
            let moved = drag.update(view.world_2d(now), view.snap);
            let ids: Vec<u64> = moved.iter().map(|(id, _)| *id).collect();
            let label = format!("Move {}", entities::describe(view.doc, &ids));
            view.doc.edit_merged(label, MOVE, |tx| {
                for (id, at) in &moved {
                    transform::place_2d(tx, *id, at);
                }
            });
        }
        if let Some(from) = self.from {
            let rect = Rect::from_two_pos(view.on_screen(from), view.on_screen(now));
            let t = view.theme;
            let (fill, line) = (t.accent.gamma_multiply(0.12), Stroke::new(1.0, t.accent));
            view.painter()
                .rect(rect, CornerRadius::ZERO, fill, line, StrokeKind::Inside);
            if view.response.drag_stopped() {
                let found = pick::in_rect(view, from, now);
                if shift {
                    view.selection.add(found);
                } else {
                    view.selection.set(found);
                }
            }
        }
        if view.response.drag_stopped() {
            self.from = None;
            self.moving = None;
        }
    }
}

/// Joins the moves of one drag into one step.
const MOVE: u64 = 0x6d6f_7665;

/// Takes hold of the selection, or of what is under `at`, to move it.
fn grab(view: &mut View, at: Vec2) -> Option<gizmo2d::Drag> {
    let under = pick::under(view, at);
    let first = under.first().copied()?;
    if !under.iter().any(|&id| view.selection.contains(id)) {
        view.selection.set([first]);
    }
    let starts = super::transform::starts_2d(view);
    let handle = gizmo2d::Handle::Center;
    let world = view.world_2d(at);
    gizmo2d::Drag::begin(Mode::Translate, handle, gizmo2d::Space::World, starts, world, 1.0)
}

impl Select {
    pub fn click(&mut self, view: &mut View, at: Vec2, add: bool) {
        let under = pick::under(view, at);
        // Clicking again in the same place goes to what is behind.
        let again = self.last.is_some_and(|last| last.distance(at) < 3.0);
        self.last = Some(at);
        let now = view.selection.primary();
        let next = under.iter().position(|id| Some(*id) == now).filter(|_| again);
        let hit = next
            .and_then(|i| under.get((i + 1) % under.len()))
            .or(under.first())
            .copied();
        match (hit, add) {
            (Some(id), true) => view.selection.toggle(id),
            (Some(id), false) => view.selection.set([id]),
            (None, true) => {}
            (None, false) => view.selection.clear(),
        }
    }
}
