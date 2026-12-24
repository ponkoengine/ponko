//! The Layers panel: what is in front of what in a 2D level, the front at
//! the top, under the names of the project's layers. Dragging a row
//! changes the order; the eye and the padlock of a layer are for all in it.

use std::collections::HashSet;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, DragAndDrop, Key, Pos2, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use super::hierarchy::{self, Dragged};
use super::{Panel, PanelDef, Place};
use crate::document::Id;
use crate::editor::Editor;
use crate::level::{Framing, Level};
use crate::log::Level as Weight;
use crate::theme::{self, size, space, theme};
use crate::view::Kind;
use crate::{entities, icons, order, widgets};

inventory::submit! {
    PanelDef {
        id: "layers",
        title: "Layers",
        icon: icons::STACK,
        place: Place::Left,
        order: 1,
        open_by_default: true,
        make: || Box::new(LayersPanel::default()),
    }
}

const ROW: f32 = 23.0;
/// The middles of the columns, from the right.
const EYE: f32 = 34.0;
const LOCK: f32 = 14.0;

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Layer(usize),
    Entity(Id, f32),
}

#[derive(Default)]
struct LayersPanel {
    rows: Vec<Row>,
    /// The level, its revision and the layers the rows are of.
    made: Option<(String, u64, usize)>,
    /// How many are in each layer.
    counts: Vec<usize>,
    /// The names of those whose rows aren't listed.
    closed: HashSet<String>,
    /// The layer whose name is typed, and that name so far.
    renaming: Option<(usize, String, bool)>,
    /// Where a range picked with Shift begins.
    anchor: Option<Id>,
    /// The primary selection last scrolled to.
    shown: Option<Id>,
}

/// What a click on a layer asks for, done when the rows are drawn.
enum Do {
    Begin,
    Add(Option<usize>),
    Rename(usize, String),
    Remove(usize),
}

impl Panel for LayersPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some((name, kind)) = editor.level().map(|l| (l.name.clone(), l.camera.kind)) else {
            let text = "Open a level to see what is in front of what in it.";
            widgets::empty(ui, icons::STACK, "No level open", text, |_| {});
            return;
        };
        if kind == Kind::Solid {
            let text = "In 3D, what is nearer is in front. This list is for 2D levels.";
            widgets::empty(ui, icons::STACK, "Layers are for 2D", text, |_| {});
            return;
        }
        let mut todo = None;
        self.bar(ui, editor, &mut todo);
        let Some(mut level) = editor.take_level(&name) else {
            return;
        };
        // A drag in the view changes no order, but the document each frame.
        let busy = ui.input(|i| i.pointer.any_down());
        let now = (level.name.clone(), level.doc.revision(), editor.layers.version);
        let same = self
            .made
            .as_ref()
            .is_some_and(|made| made.0 == now.0 && made.2 == now.2 && (made.1 == now.1 || busy));
        if !same {
            self.list(&level, editor);
            self.made = Some(now);
        }
        let responses = if self.rows.is_empty() {
            let text = "Pictures and particles are listed here, the front at the top.";
            widgets::empty(ui, icons::STACK, "Nothing to order yet", text, |_| {});
            Vec::new()
        } else {
            self.tree(ui, editor, &mut level, &mut todo)
        };
        editor.put_level(level);
        for row in responses {
            row.context_menu(|ui| hierarchy::menu(ui, editor, None));
        }
        if let Some(todo) = todo {
            self.act(editor, todo);
        }
    }
}

impl LayersPanel {
    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor, todo: &mut Option<Do>) {
        let t = theme(ui);
        widgets::toolbar(ui, |ui| {
            if editor.layers.is_empty() {
                let hint = "Background, Ground, Things and Front, to put things into";
                if widgets::button(ui, icons::STACK, "Add layers")
                    .on_hover_text(hint)
                    .clicked()
                {
                    *todo = Some(Do::Begin);
                }
                return;
            }
            let chosen = editor.layers.chosen();
            if widgets::icon_button(ui, icons::PLUS, false, "Add a layer in front of the chosen one").clicked() {
                *todo = Some(Do::Add(chosen.or(editor.layers.list.len().checked_sub(1))));
            }
            let text = match chosen {
                Some(i) => format!("New things go into {}", editor.layers.list[i].name),
                None => "Click a layer to add things to it".into(),
            };
            let text = RichText::new(text).size(size::SMALL).color(t.text_dim);
            ui.add(egui::Label::new(text).truncate());
        });
    }

    fn act(&mut self, editor: &mut Editor, todo: Do) {
        let Some(root) = editor.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let layers = &mut editor.layers;
        let done = match todo {
            Do::Begin => layers.begin(&root),
            Do::Add(after) => layers.add(&root, after).map(|name| {
                let at = layers.list.iter().position(|layer| layer.name == name);
                self.renaming = at.map(|at| (at, name, true));
            }),
            Do::Rename(at, name) => layers.rename(&root, at, &name),
            Do::Remove(at) => layers.remove(&root, at),
        };
        editor.workspace.layer.clone_from(&editor.layers.chosen);
        if let Err(why) = done {
            editor.toast(Weight::Warn, why);
        }
    }

    fn list(&mut self, level: &Level, editor: &Editor) {
        let layers = &editor.layers;
        self.rows.clear();
        self.counts = vec![0; layers.list.len()];
        let mut left: Vec<usize> = (0..layers.list.len()).collect();
        for (id, z) in order::rows(&level.doc) {
            let at = layers.at(z);
            while let Some(next) = left.last().copied().filter(|&next| Some(next) >= at) {
                self.rows.push(Row::Layer(next));
                left.pop();
            }
            if let Some(at) = at {
                self.counts[at] += 1;
                if self.closed.contains(&layers.list[at].name) {
                    continue;
                }
            }
            self.rows.push(Row::Entity(id, z));
        }
        self.rows.extend(left.into_iter().rev().map(Row::Layer));
    }

    fn tree(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, todo: &mut Option<Do>) -> Vec<Response> {
        let body = ui.available_rect_before_wrap();
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = ScrollArea::vertical().auto_shrink(false);
        // Something picked in the view comes into sight here.
        let primary = level.selection.primary();
        if primary != self.shown {
            self.shown = primary;
            let at = self
                .rows
                .iter()
                .position(|row| matches!(row, Row::Entity(id, _) if Some(*id) == primary));
            if let Some(at) = at.filter(|_| !ui.rect_contains_pointer(body)) {
                scroll = scroll.vertical_scroll_offset((at as f32 * ROW - body.height() / 2.0).max(0.0));
            }
        }
        let rows = std::mem::take(&mut self.rows);
        let mut responses = Vec::new();
        let shown = scroll.show_rows(ui, ROW, rows.len(), |ui, range| {
            for row in &rows[range] {
                match *row {
                    Row::Layer(at) => self.layer(ui, editor, level, at, todo),
                    Row::Entity(id, z) => responses.push(self.entity(ui, editor, level, &rows, id, z)),
                }
            }
        });
        self.rows = rows;
        let top = shown.inner_rect.top() - shown.state.clamped_offset().y;
        self.drop_here(ui, editor, level, body, top);
        let used = top + self.rows.len() as f32 * ROW;
        if used < body.bottom() {
            let rest = Rect::from_min_max(egui::pos2(body.left(), used.max(body.top())), body.max);
            if ui.interact(rest, ui.scope_id().with("rest"), Sense::click()).clicked() {
                level.selection.clear();
            }
        }
        responses
    }

    /// The heading of a layer.
    fn layer(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, at: usize, todo: &mut Option<Do>) {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
        let layer = editor.layers.list[at].clone();
        let chosen = editor.layers.chosen() == Some(at);
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, &layer.name);
        response.widget_info(|| info.clone());
        let inner = rect.shrink2(Vec2::new(4.0, 0.5));
        let fill = if response.hovered() { t.hover } else { t.raised };
        ui.painter().rect_filled(inner, CornerRadius::same(space::ROUND), fill);
        let y = rect.center().y;
        let closed = self.closed.contains(&layer.name);
        let left = rect.left() + 10.0;
        let fold_at = Rect::from_center_size(egui::pos2(left + 6.0, y), Vec2::splat(18.0));
        let fold = ui.interact(fold_at, response.id.with("fold"), Sense::click());
        let caret = if closed { icons::CARET_RIGHT } else { icons::CARET_DOWN };
        sign(
            ui,
            fold_at.center(),
            caret,
            size::SMALL,
            if fold.hovered() { t.text } else { t.text_faint },
        );
        if fold.clicked() {
            if closed {
                self.closed.remove(&layer.name);
            } else {
                self.closed.insert(layer.name.clone());
            }
            self.made = None;
        }
        let color = if chosen { t.accent } else { t.text_dim };
        sign(ui, egui::pos2(left + 22.0, y), icons::STACK, size::ICON, color);
        self.columns(ui, editor, level, rect, at, &response);
        let text_left = left + 34.0;
        if self.renaming.as_ref().is_some_and(|(row, ..)| *row == at) {
            let area = Rect::from_x_y_ranges(text_left - 4.0..=rect.right() - 46.0, rect.y_range());
            if let Some(name) = self.rename(ui, area) {
                *todo = Some(Do::Rename(at, name));
            }
            return;
        }
        let clip = Rect::from_x_y_ranges(text_left..=rect.right() - 46.0, rect.y_range());
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let font = theme::medium(size::BODY);
        let end = painter.text(egui::pos2(text_left, y), Align2::LEFT_CENTER, &layer.name, font, t.text);
        let count = self.counts.get(at).copied().unwrap_or(0).to_string();
        let place = egui::pos2(end.right() + 8.0, y);
        painter.text(
            place,
            Align2::LEFT_CENTER,
            count,
            theme::regular(size::SMALL),
            t.text_faint,
        );
        if response.double_clicked() {
            self.renaming = Some((at, layer.name.clone(), true));
        } else if response.clicked() {
            editor.layers.chosen = Some(layer.name.clone());
            editor.workspace.layer.clone_from(&editor.layers.chosen);
        }
        let response = response.on_hover_text(format!(
            "Around z {}. Click to add new things to it, double-click to rename it.",
            number(layer.z)
        ));
        response.context_menu(|ui| {
            if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Rename", None, true).clicked() {
                self.renaming = Some((at, layer.name.clone(), true));
            }
            if widgets::menu_item(ui, icons::SELECTION_ALL, "Select All in It", None, true).clicked() {
                level.selection.set(in_layer(level, editor, at));
            }
            ui.separator();
            if widgets::menu_item(ui, icons::PLUS, "Add Layer in Front", None, true).clicked() {
                *todo = Some(Do::Add(Some(at)));
            }
            if widgets::menu_item(ui, icons::PLUS, "Add Layer Behind", None, true).clicked() {
                *todo = Some(Do::Add(at.checked_sub(1)));
            }
            ui.separator();
            if widgets::menu_item(ui, icons::TRASH, "Remove Layer, Keep Its Things", None, true).clicked() {
                *todo = Some(Do::Remove(at));
            }
        });
    }

    /// The eye and the padlock of a layer.
    fn columns(&self, ui: &Ui, editor: &Editor, level: &mut Level, rect: Rect, at: usize, row: &Response) {
        if self.counts.get(at).is_none_or(|count| *count == 0) {
            return;
        }
        let t = theme(ui);
        for (from_right, icons, hint) in [
            (
                EYE,
                [icons::EYE, icons::EYE_SLASH],
                "Hide or show all in it in the view; the game isn't changed",
            ),
            (
                LOCK,
                [icons::LOCK_OPEN, icons::LOCK],
                "Lock all in it, so clicks in the view go through",
            ),
        ] {
            let set = if from_right == EYE {
                &level.hidden
            } else {
                &level.locked
            };
            // Only few layers are in sight, and only these are asked.
            let on = !set.is_empty() && in_layer(level, editor, at).iter().all(|id| set.contains(id));
            let place = Rect::from_center_size(
                egui::pos2(rect.right() - from_right, rect.center().y),
                Vec2::new(20.0, ROW),
            );
            let button = ui.interact(place, row.id.with(from_right as u32), Sense::click());
            let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, hint);
            button.widget_info(|| info.clone());
            let color = match (button.hovered(), on) {
                (true, _) => t.text,
                (false, true) => t.text_dim,
                (false, false) => t.text_faint,
            };
            sign(ui, place.center(), icons[usize::from(on)], size::BODY, color);
            if button.clicked() {
                let ids = in_layer(level, editor, at);
                if from_right == EYE {
                    level.hide_these(&ids, !on);
                } else if on {
                    level.locked.retain(|id| !ids.contains(id));
                } else {
                    level.locked.extend(ids);
                }
            }
            button.on_hover_text(hint);
        }
    }

    /// The box a name is typed in; returns it when that is done.
    fn rename(&mut self, ui: &mut Ui, at: Rect) -> Option<String> {
        let (_, name, start) = self.renaming.as_mut()?;
        let edit = TextEdit::singleline(name)
            .font(theme::regular(size::BODY))
            .align(Align2::LEFT_CENTER)
            .margin(egui::Margin::symmetric(4, 1));
        let edit = ui
            .new_child(egui::UiBuilder::new().max_rect(at))
            .put(at.shrink2(Vec2::new(0.0, 1.0)), edit);
        if std::mem::take(start) {
            widgets::go_to(ui, &edit, name);
            return None;
        }
        if !edit.lost_focus() {
            return None;
        }
        let kept = !ui.input(|i| i.key_pressed(Key::Escape));
        self.renaming.take().filter(|_| kept).map(|(_, name, _)| name)
    }

    fn entity(&mut self, ui: &mut Ui, editor: &Editor, level: &mut Level, rows: &[Row], id: Id, z: f32) -> Response {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click_and_drag());
        let Some(entity) = level.doc.entity(id).cloned() else {
            return response;
        };
        let label = entity.label();
        let on = level.selection.contains(id);
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &label);
        response.widget_info(|| info.clone());
        let hot = response.hovered() && !DragAndDrop::has_any_payload(ui.ctx());
        let inner = rect.shrink2(Vec2::new(4.0, 0.5));
        if on || hot {
            let fill = if on { t.selected } else { t.raised };
            ui.painter().rect_filled(inner, CornerRadius::same(space::ROUND), fill);
        }
        if hot {
            level.hover = Some(id);
        }
        let faint = level.hidden.contains(&id);
        let left = rect.left() + if editor.layers.is_empty() { 0.0 } else { 14.0 };
        let y = rect.center().y;
        let (icon, look) = entities::icon(&entity);
        let color = if faint { t.text_faint } else { look.color(&t) };
        sign(ui, egui::pos2(left + 18.0, y), icon, size::ICON, color);
        let small = theme::regular(size::SMALL);
        let right = egui::pos2(rect.right() - 10.0, y);
        let number = ui
            .painter()
            .text(right, Align2::RIGHT_CENTER, number(z), small, t.text_faint);
        let mut end = number.left() - 6.0;
        if level.locked.contains(&id) {
            sign(ui, egui::pos2(end - 6.0, y), icons::LOCK, size::SMALL, t.text_faint);
            end -= 16.0;
        }
        let clip = Rect::from_x_y_ranges(left + 30.0..=end.max(left + 30.0), rect.y_range());
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let color = if faint { t.text_faint } else { t.text };
        painter.text(
            egui::pos2(left + 30.0, y),
            Align2::LEFT_CENTER,
            &label,
            theme::regular(size::BODY),
            color,
        );
        if response.clicked() {
            let keys = ui.input(|i| i.modifiers);
            if keys.shift && self.anchor.is_some() {
                level.selection.set(range(rows, self.anchor, id));
            } else {
                if keys.command {
                    level.selection.toggle(id);
                } else {
                    level.selection.set([id]);
                }
                self.anchor = Some(id);
            }
        }
        if response.double_clicked() {
            level.framing = Some(Framing::Selection);
        }
        if response.secondary_clicked() && !on {
            level.selection.set([id]);
        }
        if response.drag_started() {
            let ids = if on { level.selection.ids().to_vec() } else { vec![id] };
            response.dnd_set_drag_payload(Dragged(ids));
        }
        if response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let count = if on { level.selection.len() } else { 1 };
            let text = if count == 1 { label } else { format!("{count} entities") };
            hierarchy::beside_pointer(ui, rect, text);
        }
        response
    }

    /// Shows where what is held would go, and puts it there.
    fn drop_here(&self, ui: &Ui, editor: &Editor, level: &mut Level, body: Rect, top: f32) {
        let Some(held) = DragAndDrop::payload::<Dragged>(ui.ctx()) else {
            return;
        };
        let at = ui.input(|i| i.pointer.interact_pos());
        let Some(at) = at.filter(|_| ui.rect_contains_pointer(body)) else {
            return;
        };
        let t = theme(ui);
        let painter = ui.painter().with_clip_rect(body);
        let line = |y: f32| {
            let x = body.left() + 8.0;
            painter.circle_filled(egui::pos2(x, y), 3.0, t.accent);
            painter.hline(x..=body.right() - 6.0, y, Stroke::new(2.0, t.accent));
        };
        let released = ui.input(|i| i.pointer.any_released());
        let row = ((at.y - top) / ROW).max(0.0);
        let index = (row as usize).min(self.rows.len() - 1);
        let row_top = top + index as f32 * ROW;
        let catalog = &editor.catalog;
        let is_other = |id: &Id| !held.0.contains(id);
        match self.rows[index] {
            Row::Layer(layer) => {
                let rect = Rect::from_min_size(egui::pos2(body.left(), row_top), Vec2::new(body.width(), ROW));
                let rect = rect.shrink2(Vec2::new(4.0, 0.5));
                let stroke = Stroke::new(1.5, t.accent);
                painter.rect_stroke(rect, CornerRadius::same(space::ROUND), stroke, StrokeKind::Inside);
                if released {
                    order::put_into(level, catalog, &editor.layers, &held.0, layer);
                }
            }
            Row::Entity(_, z) => {
                let behind = row - index as f32 > 0.5;
                line(row_top + if behind { ROW } else { 0.0 });
                if !released {
                    return;
                }
                let ends = editor.layers.at(z).map(|layer| editor.layers.range(layer));
                let ends = ends.unwrap_or((f32::NEG_INFINITY, f32::INFINITY));
                let (from, to) = ends;
                let other = |row: &Row| match row {
                    Row::Entity(id, z) if is_other(id) => Some(*z),
                    _ => None,
                };
                let split = index + usize::from(behind);
                let below = self.rows[split..].iter().find_map(other).filter(|z| *z >= from);
                let above = self.rows[..split].iter().rev().find_map(other).filter(|z| *z < to);
                // Between two of the same number there is no other: it goes
                // in front of both.
                let above = match (below, above) {
                    (Some(low), Some(high)) if high <= low => {
                        let higher = self.rows[..split].iter().filter_map(other).filter(|z| *z > low);
                        higher.reduce(f32::min).filter(|z| *z < to)
                    }
                    _ => above,
                };
                order::put_between(level, catalog, &held.0, below, above, ends);
            }
        }
        if released {
            DragAndDrop::clear_payload(ui.ctx());
        }
    }
}

/// The rows from `anchor` to `id`, which is the last of them.
fn range(rows: &[Row], anchor: Option<Id>, id: Id) -> Vec<Id> {
    let at = |id: Id| {
        rows.iter()
            .position(|row| matches!(row, Row::Entity(other, _) if *other == id))
    };
    let (Some(from), Some(to)) = (anchor.and_then(at), at(id)) else {
        return vec![id];
    };
    let ids = rows[from.min(to)..=from.max(to)].iter().filter_map(|row| match row {
        Row::Entity(other, _) if *other != id => Some(*other),
        _ => None,
    });
    ids.chain([id]).collect()
}

/// What is in layer `at` of the level.
fn in_layer(level: &Level, editor: &Editor, at: usize) -> Vec<Id> {
    let there = |id: &Id| order::of(&level.doc, *id).is_some_and(|z| editor.layers.at(z) == Some(at));
    level.doc.ids().iter().copied().filter(there).collect()
}

/// `12`, `0.5`.
pub fn number(z: f32) -> String {
    let text = format!("{z:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

fn sign(ui: &Ui, at: Pos2, icon: &str, size: f32, color: Color32) {
    ui.painter()
        .text(at, Align2::CENTER_CENTER, icon, theme::regular(size), color);
}
