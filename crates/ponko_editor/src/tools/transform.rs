//! The move, rotate and scale tools: handles in the middle of the
//! selection to drag. The maths is in `gizmo2d.rs` and `gizmo3d.rs`.

use eframe::egui::{Align2, Color32, CornerRadius, CursorIcon, Key, PointerButton, Rect, Shape, Stroke, Ui};
use ponko::prelude::*;
use ponko::{d2, d3};

use super::gizmo2d::{Mode, Space};
use super::select::Select;
use super::{Tool, ToolDef, View, gizmo2d, gizmo3d, pick};
use crate::document::Id;
use crate::editor::Editor;
use crate::theme::{self, size};
use crate::{entities, icons, transform, widgets};

macro_rules! tool {
    ($id:literal $name:literal $icon:ident $key:ident $order:literal $mode:ident) => {
        inventory::submit! {
            ToolDef {
                id: $id,
                name: $name,
                icon: icons::$icon,
                key: Key::$key,
                order: $order,
                basic: true,
                make: || Box::new(Transform { mode: Mode::$mode, drag: Drag::None, select: Select::default() }),
            }
        }
    };
}

tool!("move" "Move" ARROWS_OUT_CARDINAL W 1 Translate);
tool!("rotate" "Rotate" ARROWS_CLOCKWISE E 2 Rotate);
tool!("scale" "Scale" RESIZE R 3 Scale);

struct Transform {
    mode: Mode,
    drag: Drag,
    select: Select,
}

#[derive(Default)]
enum Drag {
    #[default]
    None,
    Flat(gizmo2d::Drag),
    Solid(gizmo3d::Drag),
}

/// The selected entities that move, and where they are in the 2D world:
/// the primary first, those that hang off another one left out.
pub fn starts_2d(view: &View) -> Vec<(Id, d2::Transform)> {
    let ids = entities::topmost(view.doc, view.selection.ids());
    let place = |id: Id| Some((id, transform::world_2d(view.doc, id)?));
    ids.into_iter().rev().filter_map(place).collect()
}

fn starts_3d(view: &View) -> Vec<(Id, d3::Transform)> {
    let ids = entities::topmost(view.doc, view.selection.ids());
    let place = |id: Id| Some((id, transform::world_3d(view.doc, id)?));
    ids.into_iter().rev().filter_map(place).collect()
}

/// Joins the changes of one drag into one step.
const DRAG: u64 = 0x6769_7a6d;

impl Tool for Transform {
    fn ui(&mut self, view: &mut View) {
        let busy = if view.is_solid() {
            self.solid(view)
        } else {
            self.flat(view) || self.by_hand(view)
        };
        if busy {
            *view.hover = None;
        } else {
            self.select.ui(view);
        }
        if view.response.drag_stopped() {
            self.drag = Drag::None;
        }
    }

    fn is_busy(&self) -> bool {
        !matches!(self.drag, Drag::None) || self.select.is_busy()
    }

    fn cancel(&mut self, view: &mut View) {
        self.select.cancel(view);
        if self.is_busy() {
            self.drag = Drag::None;
            view.doc.take_back(DRAG);
        }
    }

    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let options = editor.workspace.options;
        widgets::command_button(ui, editor, "view.snap", options.snap);
        widgets::command_button(ui, editor, "view.local", options.own_axes);
    }
}

impl Transform {
    fn label(&self, view: &View, count: usize) -> String {
        let verb = match self.mode {
            Mode::Translate => "Move",
            Mode::Rotate => "Rotate",
            Mode::Scale => "Scale",
        };
        match (count, view.selection.primary()) {
            (1, Some(id)) => format!("{verb} {}", view.doc.label(id)),
            (n, _) => format!("{verb} {n} entities"),
        }
    }

    /// In 2D the move tool also takes hold of things themselves; whether it
    /// did.
    fn by_hand(&mut self, view: &mut View) -> bool {
        let adding = view.ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if self.mode != Mode::Translate || adding || !view.response.drag_started_by(PointerButton::Primary) {
            return false;
        }
        let Some(at) = view.pressed_at() else { return false };
        let under = pick::under(view, at);
        let under = pick::wholes(view, under);
        let Some(&first) = under.first() else { return false };
        if !under.iter().any(|&id| view.selection.contains(id)) {
            // A background fills the view: over it one draws a rectangle.
            let quad = view.stage.spot(first).and_then(|s| s.quad.as_ref());
            let large = quad.is_some_and(|quad| {
                let [min, max] = quad.bounds();
                ((max - min) * view.camera.zoom).cmpgt(view.size() * 0.6).any()
            });
            if large {
                return false;
            }
            view.selection.set([first]);
        }
        let (starts, at) = (starts_2d(view), view.world_2d(at));
        let hold = gizmo2d::Handle::Center;
        match gizmo2d::Drag::begin(Mode::Translate, hold, Space::World, starts, at, 1.0) {
            Some(drag) => {
                self.drag = Drag::Flat(drag);
                true
            }
            None => false,
        }
    }

    /// Draws and drives the 2D gizmo; whether it has the pointer.
    fn flat(&mut self, view: &mut View) -> bool {
        let starts = starts_2d(view);
        let Some(first) = starts.first().map(|(_, at)| *at) else {
            return false;
        };
        let pivot = match &self.drag {
            Drag::Flat(drag) if self.mode != Mode::Translate => drag.pivot,
            _ => starts.iter().map(|(_, at)| at.position).sum::<Vec2>() / starts.len() as f32,
        };
        let space = if self.mode == Mode::Scale {
            Space::Local
        } else {
            view.space()
        };
        let axes = gizmo2d::axes(space, first.rotation);
        let layout = gizmo2d::layout(view.camera.to_view(pivot, view.size()), axes);
        let pointer = view.pointer();
        let hot = match &self.drag {
            Drag::Flat(drag) => Some(drag.handle),
            _ => pointer.and_then(|at| gizmo2d::hit(&layout, self.mode, at)),
        };
        if view.response.drag_started_by(PointerButton::Primary)
            && let Some(at) = view.pressed_at()
            && let Some(handle) = gizmo2d::hit(&layout, self.mode, at)
        {
            let length = gizmo2d::GIZMO_PIXELS / view.camera.zoom;
            let at = view.world_2d(at);
            if let Some(drag) = gizmo2d::Drag::begin(self.mode, handle, view.space(), starts.clone(), at, length) {
                self.drag = Drag::Flat(drag);
            }
        }
        if let (Drag::Flat(drag), Some(at)) = (&self.drag, pointer) {
            let moved = drag.update(view.world_2d(at), view.snap());
            let label = self.label(view, moved.len());
            view.doc.edit_merged(label, DRAG, |tx| {
                for (id, at) in &moved {
                    transform::place_2d(tx, *id, at);
                }
            });
            if let (Some((_, from)), Some((_, to))) = (drag.starts.first(), moved.first()) {
                let text = match self.mode {
                    Mode::Translate => {
                        let by = to.position - from.position;
                        format!("{:+.1}, {:+.1}", by.x, by.y)
                    }
                    Mode::Rotate => format!("{:+.1}°", (to.rotation - from.rotation).to_degrees()),
                    Mode::Scale => format!("× {:.2}, {:.2}", to.scale.x / from.scale.x, to.scale.y / from.scale.y),
                };
                readout(view, at, &text);
            }
        }
        draw_flat(view, &layout, self.mode, hot);
        if hot.is_some() {
            view.ui.ctx().set_cursor_icon(self.cursor());
        }
        matches!(self.drag, Drag::Flat(_)) || (hot.is_some() && view.response.is_pointer_button_down_on())
    }

    fn solid(&mut self, view: &mut View) -> bool {
        let starts = starts_3d(view);
        let Some(first) = starts.first().map(|(_, at)| *at) else {
            return false;
        };
        let pivot = match &self.drag {
            Drag::Solid(drag) if self.mode != Mode::Translate => drag.pivot,
            _ => starts.iter().map(|(_, at)| at.position).sum::<Vec3>() / starts.len() as f32,
        };
        let space = if self.mode == Mode::Scale {
            Space::Local
        } else {
            view.space()
        };
        let axes = gizmo3d::axes(space, first.rotation);
        let Some(layout) = gizmo3d::layout(&view.lens, self.mode, pivot, axes) else {
            return false;
        };
        let pointer = view.pointer();
        let hot = match &self.drag {
            Drag::Solid(drag) => Some(drag.handle),
            _ => pointer.and_then(|at| gizmo3d::hit(&layout, self.mode, at)),
        };
        if view.response.drag_started_by(PointerButton::Primary)
            && let Some(at) = view.pressed_at()
            && let Some(handle) = gizmo3d::hit(&layout, self.mode, at)
        {
            let (ray, forward) = (view.ray(at), view.camera.forward());
            if let Some(drag) = gizmo3d::Drag::begin(self.mode, handle, view.space(), starts.clone(), forward, &ray) {
                self.drag = Drag::Solid(drag);
            }
        }
        if let (Drag::Solid(drag), Some(at)) = (&self.drag, pointer)
            && let Some(moved) = drag.update(&view.ray(at), view.snap())
        {
            let label = self.label(view, moved.len());
            view.doc.edit_merged(label, DRAG, |tx| {
                for (id, at) in &moved {
                    transform::place_3d(tx, *id, at);
                }
            });
            if let (Some((_, from)), Some((_, to))) = (drag.starts.first(), moved.first()) {
                let text = match self.mode {
                    Mode::Translate => {
                        let by = to.position - from.position;
                        format!("{:+.2}, {:+.2}, {:+.2}", by.x, by.y, by.z)
                    }
                    Mode::Rotate => format!("{:.1}°", from.rotation.angle_between(to.rotation).to_degrees()),
                    Mode::Scale => {
                        let by = to.scale / from.scale;
                        format!("× {:.2}, {:.2}, {:.2}", by.x, by.y, by.z)
                    }
                };
                readout(view, at, &text);
            }
        }
        draw_solid(view, &layout, self.mode, hot);
        if hot.is_some() {
            view.ui.ctx().set_cursor_icon(self.cursor());
        }
        matches!(self.drag, Drag::Solid(_)) || (hot.is_some() && view.response.is_pointer_button_down_on())
    }

    fn cursor(&self) -> CursorIcon {
        match (&self.drag, self.mode) {
            (Drag::None, _) => CursorIcon::Grab,
            (_, Mode::Translate | Mode::Rotate) => CursorIcon::Grabbing,
            (_, Mode::Scale) => CursorIcon::ResizeNwSe,
        }
    }
}

/// How far the drag has come, beside the pointer.
fn readout(view: &View, at: Vec2, text: &str) {
    let t = view.theme;
    let painter = view.painter();
    let galley = painter.layout_no_wrap(text.to_string(), theme::mono(size::SMALL), t.text);
    let card = Rect::from_min_size(
        view.on_screen(at + vec2(18.0, 16.0)),
        galley.size() + eframe::egui::vec2(12.0, 6.0),
    );
    painter.rect_filled(card, CornerRadius::same(4), t.raised);
    painter.galley(card.min + eframe::egui::vec2(6.0, 3.0), galley, t.text);
}

const LINE: f32 = 2.5;

fn color(view: &View, axis: usize, hot: bool) -> Color32 {
    if hot {
        Color32::from_rgb(255, 220, 90)
    } else {
        view.theme.axes[axis]
    }
}

/// The end of an axis: an arrow head to move, a square to scale.
fn tip(view: &View, mode: Mode, center: Vec2, end: Vec2, color: Color32) {
    let painter = view.painter();
    let along = (end - center).normalize_or_zero();
    painter.line_segment(
        [view.on_screen(center + along * 9.0), view.on_screen(end)],
        Stroke::new(LINE, color),
    );
    if mode == Mode::Scale {
        let square = Rect::from_center_size(view.on_screen(end), eframe::egui::Vec2::splat(10.0));
        painter.rect_filled(square, CornerRadius::same(2), color);
    } else {
        let side = along.perp() * 5.5;
        let points = [end + along * 12.0, end + side, end - side].map(|p| view.on_screen(p));
        painter.add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
    }
}

fn draw_flat(view: &View, layout: &gizmo2d::Layout, mode: Mode, hot: Option<gizmo2d::Handle>) {
    use gizmo2d::Handle;
    let painter = view.painter();
    let center = view.on_screen(layout.center);
    let middle = if hot == Some(Handle::Center) {
        Color32::from_rgb(255, 220, 90)
    } else {
        view.theme.text
    };
    if mode == Mode::Rotate {
        let ring = color(view, 2, hot == Some(Handle::Ring));
        painter.circle_stroke(center, layout.radius, Stroke::new(LINE, ring));
        // From the middle to where the entity's own X points.
        painter.line_segment(
            [center, view.on_screen(layout.tips[0])],
            Stroke::new(1.0, ring.gamma_multiply(0.6)),
        );
        painter.circle_filled(center, 3.0, ring);
        return;
    }
    for (i, end) in layout.tips.iter().enumerate() {
        tip(
            view,
            mode,
            layout.center,
            *end,
            color(view, i, hot == Some(Handle::Axis(i))),
        );
    }
    let square = Rect::from_center_size(center, eframe::egui::Vec2::splat(11.0));
    painter.rect_filled(square, CornerRadius::same(3), middle);
}

fn draw_solid(view: &View, layout: &gizmo3d::Layout, mode: Mode, hot: Option<gizmo3d::Handle>) {
    use gizmo3d::Handle;
    let painter = view.painter();
    if mode == Mode::Rotate {
        for (i, ring) in layout.rings.iter().enumerate() {
            let color = color(view, i, hot == Some(Handle::Axis(i)));
            let points = ring.iter().map(|p| view.on_screen(*p)).collect();
            painter.add(Shape::line(points, Stroke::new(LINE, color)));
        }
        return;
    }
    for (n, at) in layout.planes.iter().enumerate() {
        if let Some(at) = at {
            let color = color(view, n, hot == Some(Handle::Plane(n)));
            let square = Rect::from_center_size(view.on_screen(*at), eframe::egui::Vec2::splat(12.0));
            painter.rect_filled(square, CornerRadius::same(2), color.gamma_multiply(0.55));
        }
    }
    for (i, end) in layout.tips.iter().enumerate() {
        // An axis seen from its end can't be dragged; it isn't drawn.
        if let Some(end) = end.filter(|end| end.distance(layout.center) > 14.0) {
            let color = color(view, i, hot == Some(Handle::Axis(i)));
            tip(view, mode, layout.center, end, color);
            if mode == Mode::Translate {
                let along = (end - layout.center).normalize_or_zero();
                let name = ["X", "Y", "Z"][i];
                let at = view.on_screen(end + along * 21.0);
                painter.text(at, Align2::CENTER_CENTER, name, theme::semibold(size::SMALL), color);
            }
        }
    }
    let hot_middle = hot == Some(Handle::Center);
    let middle = if hot_middle {
        Color32::from_rgb(255, 220, 90)
    } else {
        view.theme.text
    };
    painter.circle_filled(view.on_screen(layout.center), 5.5, middle);
}
