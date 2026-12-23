//! The Hierarchy panel: the entities of the level in front, as a tree.
//! Only the rows in sight are laid out, so a level of tens of thousands
//! scrolls as smoothly as a small one.

use std::collections::HashSet;

use eframe::egui::{
    self, Align2, CornerRadius, CursorIcon, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};

use super::{Panel, PanelDef, Place};
use crate::document::{Document, Id, Tree};
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::theme::{self, size, space, theme};
use crate::{entities, icons, widgets};

inventory::submit! {
    PanelDef {
        id: "hierarchy",
        title: "Hierarchy",
        icon: icons::TREE_VIEW,
        place: Place::Left,
        order: 0,
        open_by_default: true,
        make: || Box::new(Hierarchy::default()),
    }
}

/// One line of the tree.
#[derive(Clone, Copy)]
struct Row {
    id: Id,
    depth: u16,
    parent: bool,
}

#[derive(Default)]
struct Hierarchy {
    search: String,
    /// Entities whose children are not listed.
    closed: HashSet<Id>,
    rows: Vec<Row>,
    /// What the rows were made from.
    made: Option<(String, u64, String, usize)>,
    /// Goes up when a branch is opened or closed.
    folds: usize,
    /// The name being typed for `editor.renaming`.
    name: String,
    named: Option<Id>,
    /// Where a range picked with Shift begins.
    anchor: Option<Id>,
    /// The primary selection last scrolled to.
    shown: Option<Id>,
}

/// What is dragged from the hierarchy.
pub struct Dragged(pub Vec<Id>);

const ROW: f32 = 23.0;
const STEP: f32 = 14.0;

impl Hierarchy {
    fn list(&mut self, level: &Level) {
        let doc = &level.doc;
        let now = (
            level.name.clone(),
            doc.revision(),
            self.search.to_lowercase(),
            self.folds,
        );
        if self.made.as_ref() == Some(&now) {
            return;
        }
        let tree = doc.tree();
        self.rows.clear();
        let typed = now.2.clone();
        // The names and components that match, with everything above them.
        let found: Option<HashSet<Id>> = (!typed.is_empty()).then(|| {
            let mut found = HashSet::new();
            for &id in doc.ids() {
                if matches(doc, id, &typed) {
                    let mut up = Some(id);
                    while let Some(id) = up.filter(|&id| found.insert(id)) {
                        up = doc.entity(id).and_then(|e| e.parent());
                    }
                }
            }
            found
        });
        let mut open: Vec<(Id, u16)> = tree.roots.iter().rev().map(|&id| (id, 0)).collect();
        while let Some((id, depth)) = open.pop() {
            if found.as_ref().is_some_and(|f| !f.contains(&id)) {
                continue;
            }
            let children = tree.children(id);
            self.rows.push(Row {
                id,
                depth,
                parent: !children.is_empty(),
            });
            if found.is_some() || !self.closed.contains(&id) {
                open.extend(children.iter().rev().map(|&child| (child, depth + 1)));
            }
        }
        self.made = Some(now);
    }

    /// Opens every branch above `id`.
    fn uncover(&mut self, doc: &Document, id: Id) {
        let mut up = doc.entity(id).and_then(|e| e.parent());
        for _ in 0..256 {
            let Some(parent) = up else { return };
            if self.closed.remove(&parent) {
                self.folds += 1;
            }
            up = doc.entity(parent).and_then(|e| e.parent());
        }
    }

    fn click(&mut self, level: &mut Level, id: Id, keys: Modifiers) {
        if keys.shift
            && let Some(anchor) = self.anchor
        {
            let at = |id: Id| self.rows.iter().position(|r| r.id == id);
            if let (Some(a), Some(b)) = (at(anchor), at(id)) {
                let range = self.rows[a.min(b)..=a.max(b)].iter().map(|r| r.id);
                let mut range: Vec<Id> = range.filter(|&other| other != id).collect();
                range.push(id);
                level.selection.set(range);
                return;
            }
        }
        if keys.command {
            level.selection.toggle(id);
        } else {
            level.selection.set([id]);
        }
        self.anchor = Some(id);
    }

    /// The arrow keys, while the pointer or the focus is here.
    fn keys(&mut self, ui: &Ui, level: &mut Level) {
        let Some(id) = level.selection.primary() else { return };
        let Some(at) = self.rows.iter().position(|r| r.id == id) else {
            return;
        };
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let to = if pressed(Key::ArrowDown) {
            (at + 1).min(self.rows.len() - 1)
        } else if pressed(Key::ArrowUp) {
            at.saturating_sub(1)
        } else {
            if self.rows[at].parent {
                let open = pressed(Key::ArrowRight) && self.closed.remove(&id);
                if open || (pressed(Key::ArrowLeft) && self.closed.insert(id)) {
                    self.folds += 1;
                }
            }
            return;
        };
        self.anchor = Some(self.rows[to].id);
        level.selection.set([self.rows[to].id]);
    }
}

fn matches(doc: &Document, id: Id, typed: &str) -> bool {
    let Some(entity) = doc.entity(id) else { return false };
    entity.label().to_lowercase().contains(typed)
        || entity.components.keys().any(|name| name.to_lowercase().contains(typed))
}

impl Panel for Hierarchy {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let Some(name) = editor.level().map(|l| l.name.clone()) else {
            let text = "Open a level to see what is in it.";
            widgets::empty(ui, icons::TREE_VIEW, "No level open", text, |_| {});
            return;
        };
        widgets::toolbar(ui, |ui| {
            if widgets::icon_button(ui, icons::PLUS, false, "Add an entity").clicked() {
                editor.request(Request::Command("entity.add"));
            }
            let width = ui.available_width();
            widgets::search(ui, &mut self.search, "Search", width);
        });
        let problems = editor.problems();
        let Some(mut level) = editor.take_level(&name) else {
            return;
        };
        self.list(&level);
        let body = ui.available_rect_before_wrap();
        let over = ui.rect_contains_pointer(body);
        if over && !ui.ctx().text_edit_focused() && editor.palette.is_none() {
            self.keys(ui, &mut level);
        }
        let mut dropped: Option<(Vec<Id>, Option<Id>)> = None;
        if level.doc.is_empty() {
            widgets::empty(
                ui,
                icons::SHAPES,
                "An empty level",
                "Add something, or drag a file into the view.",
                |ui| {
                    if widgets::button(ui, icons::PLUS, "Add entity").clicked() {
                        editor.request(Request::Command("entity.add"));
                    }
                },
            );
        } else if self.rows.is_empty() {
            widgets::empty(
                ui,
                icons::MAGNIFYING_GLASS,
                "Nothing found",
                "No entity has this name or component.",
                |_| {},
            );
        }
        // Something picked in the view comes into sight here.
        let primary = level.selection.primary();
        let mut scroll = ScrollArea::vertical().auto_shrink(false);
        if primary != self.shown {
            self.shown = primary;
            if let Some(id) = primary {
                self.uncover(&level.doc, id);
                self.list(&level);
                if let Some(at) = self.rows.iter().position(|r| r.id == id) {
                    let from = ui.data(|d| d.get_temp::<f32>(ui.scope_id().with("offset")).unwrap_or(0.0));
                    let (top, height) = (at as f32 * ROW, body.height() - ROW * 2.0);
                    if top < from || top > from + height {
                        scroll = scroll.vertical_scroll_offset((top - height / 2.0).max(0.0));
                    }
                }
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = std::mem::take(&mut self.rows);
        let tree = level.doc.tree();
        let shown = scroll.show_rows(ui, ROW, rows.len(), |ui, range| {
            for row in &rows[range] {
                self.row(
                    ui,
                    editor,
                    &mut level,
                    &tree,
                    *row,
                    &rows,
                    &mut dropped,
                    problems.get(&row.id),
                );
            }
        });
        ui.data_mut(|d| d.insert_temp(ui.scope_id().with("offset"), shown.state.clamped_offset().y));
        self.rows = rows;
        // Below the last row: nothing is selected, and things are detached.
        let used = shown.inner_rect.top() + self.rows.len() as f32 * ROW - shown.state.clamped_offset().y;
        if used < body.bottom() {
            let rest = Rect::from_min_max(egui::pos2(body.left(), used), body.max);
            let rest = ui.interact(rest, ui.scope_id().with("rest"), Sense::click());
            if rest.clicked() {
                level.selection.clear();
            }
            if let Some(ids) = rest.dnd_release_payload::<Dragged>() {
                dropped = Some((ids.0.clone(), None));
            } else if rest.dnd_hover_payload::<Dragged>().is_some() {
                ui.painter().hline(body.x_range(), used, Stroke::new(1.5, t.accent));
            }
            rest.context_menu(|ui| widgets::command_item(ui, editor, "entity.add"));
        }
        if let Some((ids, parent)) = dropped {
            entities::set_parent(&mut level, &ids, parent);
            if let Some(parent) = parent.filter(|p| self.closed.contains(p)) {
                self.closed.remove(&parent);
                self.folds += 1;
            }
        }
        editor.put_level(level);
    }
}

impl Hierarchy {
    #[expect(
        clippy::too_many_arguments,
        reason = "one row of the panel's list, drawn in one place"
    )]
    fn row(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        level: &mut Level,
        tree: &Tree,
        row: Row,
        rows: &[Row],
        dropped: &mut Option<(Vec<Id>, Option<Id>)>,
        problem: Option<&String>,
    ) {
        let t = theme(ui);
        let Row { id, depth, parent } = row;
        let Some(entity) = level.doc.entity(id).cloned() else {
            return;
        };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click_and_drag());
        let label = entity.label();
        let on = level.selection.contains(id);
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &label);
        response.widget_info(|| info.clone());
        let hot = response.hovered();
        let inner = rect.shrink2(Vec2::new(4.0, 0.5));
        let round = CornerRadius::same(space::ROUND);
        if on {
            ui.painter().rect_filled(inner, round, t.selected);
        } else if hot {
            ui.painter().rect_filled(inner, round, t.raised);
        }
        let y = rect.center().y;
        let left = rect.left() + 10.0 + f32::from(depth) * STEP;
        // Faint lines lead from the parents down to their children.
        for step in 0..depth {
            let x = rect.left() + 16.0 + f32::from(step) * STEP;
            ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, t.line));
        }
        if parent {
            let at = Rect::from_center_size(egui::pos2(left + 6.0, y), Vec2::splat(18.0));
            let fold = ui.interact(at, response.id.with("fold"), Sense::click());
            let closed = self.closed.contains(&id) && self.search.is_empty();
            let icon = if closed { icons::CARET_RIGHT } else { icons::CARET_DOWN };
            let color = if fold.hovered() { t.text } else { t.text_faint };
            ui.painter().text(
                at.center(),
                Align2::CENTER_CENTER,
                icon,
                theme::regular(size::SMALL),
                color,
            );
            if fold.clicked() {
                if !self.closed.remove(&id) {
                    self.closed.insert(id);
                }
                self.folds += 1;
            }
        }
        let hidden = level.hidden.contains(&id);
        let (icon, look) = entities::icon(&entity);
        let color = if hidden { t.text_faint } else { look.color(&t) };
        ui.painter().text(
            egui::pos2(left + 22.0, y),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::ICON),
            color,
        );
        let text_left = left + 34.0;

        if editor.renaming == Some(id) {
            self.rename(
                ui,
                editor,
                level,
                id,
                Rect::from_min_max(egui::pos2(text_left - 4.0, rect.top()), rect.max),
            );
            return;
        }

        let right = if hidden || hot {
            rect.right() - 28.0
        } else {
            rect.right() - 6.0
        };
        let named = entity.has("EntityName");
        let color = match (hidden, named) {
            (true, _) => t.text_faint,
            (false, true) => t.text,
            (false, false) => t.text_dim,
        };
        let clip = Rect::from_min_max(egui::pos2(text_left, rect.top()), egui::pos2(right, rect.bottom()));
        let shown = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(
            egui::pos2(text_left, y),
            Align2::LEFT_CENTER,
            &label,
            theme::regular(size::BODY),
            color,
        );
        if let Some(problem) = problem {
            let at = Rect::from_center_size(
                egui::pos2((shown.right() + 12.0).min(right - 8.0), y),
                Vec2::splat(16.0),
            );
            ui.painter().text(
                at.center(),
                Align2::CENTER_CENTER,
                icons::WARNING,
                theme::regular(size::SMALL),
                t.warn,
            );
            ui.interact(at, response.id.with("problem"), Sense::hover())
                .on_hover_text(problem);
        }
        if hidden || hot {
            let at = Rect::from_center_size(egui::pos2(rect.right() - 18.0, y), Vec2::splat(18.0));
            let eye = ui.interact(at, response.id.with("eye"), Sense::click());
            let icon = if hidden { icons::EYE_SLASH } else { icons::EYE };
            let color = if eye.hovered() { t.text } else { t.text_faint };
            ui.painter().text(
                at.center(),
                Align2::CENTER_CENTER,
                icon,
                theme::regular(size::BODY),
                color,
            );
            if eye
                .on_hover_text("Hide or show in the view; the game isn't changed")
                .clicked()
            {
                level.hide(&tree.with_descendants(id), !hidden);
            }
        }

        if response.clicked() {
            self.click(level, id, ui.input(|i| i.modifiers));
        }
        if response.double_clicked() {
            level.framing = Some(crate::level::Framing::Selection);
        }
        if response.secondary_clicked() && !on {
            level.selection.set([id]);
        }
        response.context_menu(|ui| menu(ui, editor));

        response.dnd_set_drag_payload(Dragged(if on { level.selection.ids().to_vec() } else { vec![id] }));
        if response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let count = if on { level.selection.len() } else { 1 };
            let text = if count == 1 { label } else { format!("{count} entities") };
            let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
            let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("dragged"));
            let painter = ui.ctx().layer_painter(layer);
            painter.text(
                at + Vec2::new(14.0, 4.0),
                Align2::LEFT_TOP,
                text,
                theme::medium(size::BODY),
                t.text,
            );
        }
        if let Some(over) = response.dnd_hover_payload::<Dragged>()
            && !over.0.contains(&id)
            && rows.len() > 1
        {
            ui.painter()
                .rect_stroke(inner, round, Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
        }
        if let Some(ids) = response.dnd_release_payload::<Dragged>()
            && !ids.0.contains(&id)
        {
            *dropped = Some((ids.0.clone(), Some(id)));
        }
    }

    fn rename(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, id: Id, at: Rect) {
        let start = self.named != Some(id);
        if start {
            self.named = Some(id);
            self.name = level.doc.label(id);
        }
        let edit = TextEdit::singleline(&mut self.name).font(theme::regular(size::BODY));
        let edit = ui.put(at.shrink2(Vec2::new(0.0, 1.0)), edit);
        if start {
            edit.request_focus();
        } else if edit.lost_focus() {
            if !ui.input(|i| i.key_pressed(Key::Escape)) && self.name != level.doc.label(id) {
                entities::rename(level, id, &self.name);
            }
            editor.renaming = None;
            self.named = None;
        }
    }
}

/// What can be done with the selected entities, for a right click on them.
pub fn menu(ui: &mut Ui, editor: &mut Editor) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let groups: [&[&str]; 4] = [
        &["entity.add", "entity.add_component"],
        &["edit.cut", "edit.copy", "edit.paste", "edit.duplicate", "edit.delete"],
        &["entity.rename", "entity.group", "entity.attach", "entity.detach"],
        &["view.frame", "entity.hide"],
    ];
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for id in *group {
            widgets::command_item(ui, editor, id);
        }
    }
}
