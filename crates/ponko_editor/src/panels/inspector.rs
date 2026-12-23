//! The Inspector panel: the components of the selected entities and their
//! fields. The widgets are in `fields/`; this file only lists them and
//! writes what they change into the document.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{
    self, Align2, CornerRadius, Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};
use serde_json::{Map, Value};

use super::{Panel, PanelDef, Place};
use crate::document::{Id, words};
use crate::editor::{Editor, Request};
use crate::fields::{self, Field};
use crate::level::Level;
use crate::schema::{INTERNAL, guess};
use crate::theme::{self, size, space, theme};
use crate::{entities, icons, transform, widgets};

inventory::submit! {
    PanelDef {
        id: "inspector",
        title: "Inspector",
        icon: icons::SLIDERS_HORIZONTAL,
        place: Place::Right,
        order: 0,
        open_by_default: true,
        make: || Box::new(Inspector::default()),
    }
}

#[derive(Default)]
struct Inspector {
    /// The name while it is being typed, and whose it is.
    name: Option<(Id, String)>,
}

/// What a click in a component's menu asks for.
enum Ask {
    Remove(String),
    Reset(String),
}

impl Panel for Inspector {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(name) = editor.level().map(|l| l.name.clone()) else {
            widgets::empty(ui, icons::SLIDERS_HORIZONTAL, "No level open", "", |_| {});
            return;
        };
        let Some(mut level) = editor.take_level(&name) else {
            return;
        };
        match level.selection.primary() {
            Some(id) => self.entity(ui, editor, &mut level, id),
            None => {
                let text = "Click an entity in the view or in the hierarchy to change it here.";
                widgets::empty(ui, icons::CURSOR_CLICK, "Nothing selected", text, |_| {});
            }
        }
        editor.put_level(level);
    }
}

impl Inspector {
    fn entity(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, id: Id) {
        let Some(entity) = level.doc.entity(id).cloned() else {
            return;
        };
        self.head(ui, level, id);
        let ids = level.selection.ids().to_vec();
        let mut ask = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut names: Vec<&String> = entity
                .components
                .keys()
                .filter(|name| !INTERNAL.contains(&name.as_str()))
                // Those all selected entities have.
                .filter(|name| ids.iter().all(|&other| level.doc.component(other, name).is_some()))
                .collect();
            names.sort_by_key(|name| (rank(editor, name), (*name).clone()));
            for name in names {
                section(ui, editor, level, &ids, id, name, &mut ask);
            }
            ui.add_space(space::L);
            ui.vertical_centered(|ui| {
                if widgets::button(ui, icons::PLUS, "Add component").clicked() {
                    editor.request(Request::Command("entity.add_component"));
                }
            });
            ui.add_space(space::XL);
        });
        match ask {
            Some(Ask::Remove(name)) => {
                level.doc.edit(format!("Remove {}", words(&name)), |tx| {
                    for &id in &ids {
                        tx.remove(id, &name);
                    }
                });
            }
            Some(Ask::Reset(name)) => {
                let value = editor.catalog.new_value(&name);
                level.doc.edit(format!("Reset {}", words(&name)), |tx| {
                    for &id in &ids {
                        write(tx, id, &name, value.clone());
                    }
                });
            }
            None => {}
        }
    }

    /// The name of the entity, or how many are selected.
    fn head(&mut self, ui: &mut Ui, level: &mut Level, id: Id) {
        let t = theme(ui);
        let Some(entity) = level.doc.entity(id).cloned() else {
            return;
        };
        let count = level.selection.len();
        Frame::new().inner_margin(Margin::symmetric(10, 9)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon, look) = entities::icon(&entity);
                ui.label(RichText::new(icon).size(20.0).color(look.color(&t)));
                if count > 1 {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(format!("{count} entities")).font(theme::medium(14.0)));
                        let text = "Changes go to all of them";
                        ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
                    });
                    return;
                }
                if self.name.as_ref().is_none_or(|(of, _)| *of != id) {
                    self.name = Some((id, level.doc.label(id)));
                }
                let Some((_, name)) = &mut self.name else { return };
                let edit = TextEdit::singleline(name)
                    .font(theme::medium(14.0))
                    .margin(Margin::symmetric(8, 5))
                    .desired_width(ui.available_width());
                let edit = ui.add(edit);
                if edit.lost_focus() && *name != level.doc.label(id) {
                    entities::rename(level, id, &name.clone());
                }
                if !edit.has_focus() {
                    self.name = None;
                }
            });
        });
        ui.painter()
            .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.line));
    }
}

/// Where a component comes in the list: where the entity is, what it
/// shows, the game's own, the rest.
fn rank(editor: &Editor, name: &str) -> usize {
    match name {
        "Transform2D" | "Transform3D" => 0,
        "Sprite" | "Model" => 1,
        _ if editor.catalog.get(name).is_some_and(|c| c.from_game) => 2,
        _ => 3,
    }
}

fn title(name: &str) -> String {
    match name {
        "Transform2D" | "Transform3D" => "Transform".to_string(),
        name => words(name),
    }
}

fn icon(editor: &Editor, name: &str) -> &'static str {
    match name {
        "Transform2D" | "Transform3D" => icons::ARROWS_OUT_CARDINAL,
        "Sprite" => icons::IMAGE,
        "Model" => icons::CUBE,
        _ if name.contains("Light") => icons::LIGHTBULB,
        _ if name.contains("Particle") => icons::SPARKLE,
        _ if name.contains("Collider") => icons::BOUNDING_BOX,
        _ if name.contains("Animation") => icons::FILM_STRIP,
        _ if editor.catalog.get(name).is_some_and(|c| c.from_game) => icons::GAME_CONTROLLER,
        _ => icons::PUZZLE_PIECE,
    }
}

fn section(ui: &mut Ui, editor: &mut Editor, level: &mut Level, ids: &[Id], id: Id, name: &str, ask: &mut Option<Ask>) {
    let t = theme(ui);
    let state = ui.make_persistent_id(("section", name));
    let mut open = ui.data(|d| d.get_temp::<bool>(state).unwrap_or(true));
    let (rect, head) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    let heading = title(name);
    let info = egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, &heading);
    head.widget_info(|| info.clone());
    let fill = if head.hovered() { t.hover } else { t.raised };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.panel));
    let at = |x: f32| egui::pos2(rect.left() + x, rect.center().y);
    let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    ui.painter().text(
        at(14.0),
        Align2::CENTER_CENTER,
        caret,
        theme::regular(size::SMALL),
        t.text_faint,
    );
    let from_game = editor.catalog.get(name).is_some_and(|c| c.from_game);
    let color = if from_game { t.accent } else { t.text_dim };
    ui.painter().text(
        at(33.0),
        Align2::CENTER_CENTER,
        icon(editor, name),
        theme::regular(size::ICON),
        color,
    );
    let text = ui.painter().text(
        at(48.0),
        Align2::LEFT_CENTER,
        &heading,
        theme::medium(size::BODY),
        t.text,
    );
    let known = editor.catalog.get(name).is_some();
    let problem = level.stage_now().and_then(|s| s.problem(id, name)).map(str::to_string);
    let problem =
        problem.or_else(|| (!known).then(|| "Neither the engine nor the game knows this component.".to_string()));
    if let Some(problem) = problem {
        let mark = Rect::from_center_size(egui::pos2(text.right() + 14.0, rect.center().y), Vec2::splat(18.0));
        ui.painter().text(
            mark.center(),
            Align2::CENTER_CENTER,
            icons::WARNING,
            theme::regular(size::BODY),
            t.warn,
        );
        ui.interact(mark, state.with("problem"), Sense::hover())
            .on_hover_text(problem);
    }
    let menu = Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), Vec2::splat(24.0));
    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(menu));
    let dots = widgets::icon_button(&mut corner, icons::DOTS_THREE, false, "");
    let fixed = name.starts_with("Transform");
    egui::Popup::menu(&dots).show(|ui| {
        if widgets::menu_item(ui, icons::ARROW_COUNTER_CLOCKWISE, "Reset", None, true).clicked() {
            *ask = Some(Ask::Reset(name.to_string()));
            ui.close();
        }
        if widgets::menu_item(ui, icons::COPY, "Copy as Text", None, true).clicked() {
            if let Some(value) = level.doc.component(id, name) {
                ui.ctx().copy_text(crate::json::write(value));
            }
            ui.close();
        }
        if widgets::menu_item(ui, icons::TRASH, "Remove", None, !fixed).clicked() {
            *ask = Some(Ask::Remove(name.to_string()));
            ui.close();
        }
    });
    if head.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(state, open));
    }
    if open {
        Frame::new()
            .inner_margin(Margin {
                left: 12,
                right: 10,
                top: 7,
                bottom: 9,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = space::S;
                ui.set_width(ui.available_width());
                body(ui, editor, level, ids, id, name);
            });
    }
}

/// The whole value of a component: what the file says over what the
/// engine makes of the rest.
fn whole(editor: &Editor, level: &mut Level, id: Id, name: &str) -> Value {
    let saved = level.doc.component(id, name).cloned().unwrap_or(Value::Null);
    if name == "Transform2D"
        && let Some(at) = transform::world_2d(&level.doc, id)
    {
        return transform::write_2d(&at);
    }
    if name == "Transform3D"
        && let Some(at) = transform::world_3d(&level.doc, id)
    {
        return transform::write_3d(&at);
    }
    let (_, _, stage) = level.parts();
    match stage.and_then(|stage| stage.value(id, name)) {
        Some(whole) => over(whole, &saved),
        None => editor.catalog.filled(name, &saved),
    }
}

fn over(mut base: Value, top: &Value) -> Value {
    match (&mut base, top) {
        (Value::Object(base), Value::Object(top)) => {
            for (key, value) in top {
                let merged = match base.remove(key) {
                    Some(below) => over(below, value),
                    None => value.clone(),
                };
                base.insert(key.clone(), merged);
            }
        }
        (_, Value::Null) => {}
        (base, top) => *base = top.clone(),
    }
    base
}

fn body(ui: &mut Ui, editor: &mut Editor, level: &mut Level, ids: &[Id], id: Id, name: &str) {
    let t = theme(ui);
    let before = whole(editor, level, id, name);
    let schema = match editor.catalog.get(name).and_then(|c| c.schema.clone()) {
        Some(schema) => schema,
        None => guess(&before),
    };
    let mut value = before.clone();
    let mut field = Field {
        component: name,
        path: String::new(),
        schema: &schema,
        doc: &level.doc,
        project: editor.project.as_ref(),
        thumbnails: &mut editor.thumbnails,
    };
    let mut changed = false;
    if schema["properties"].is_object() || value.is_object() {
        for (part, schema) in fields::parts(&schema, &value) {
            let mut inside = value.get(&part).cloned().unwrap_or(Value::Null);
            let saved = |id: Id| level.doc.component(id, name).and_then(|v| v.get(&part));
            let mixed = ids.iter().any(|&other| saved(other) != saved(id));
            if fields::show(ui, &mut field.part(&part, &schema), &mut inside, mixed) {
                value[part.as_str()] = inside;
                changed = true;
            }
        }
    } else if value.is_null() || schema["type"] == "null" {
        ui.label(
            RichText::new("Nothing to set: having it is enough.")
                .size(size::SMALL)
                .color(t.text_faint),
        );
    } else {
        // A component that is a single value, such as a number.
        let mut only = field.part("value", &schema);
        changed = fields::show(ui, &mut only, &mut value, false);
    }
    if changed {
        change(level, ids, name, &before, &value);
    }
}

/// Makes the change from `before` to `after` in every entity of `ids`,
/// leaving alone what it didn't touch.
fn change(level: &mut Level, ids: &[Id], name: &str, before: &Value, after: &Value) {
    let mut key = DefaultHasher::new();
    let what = differing(before, after);
    (ids, name, what.first().map(|(path, ..)| path)).hash(&mut key);
    let label = match what.first() {
        Some((path, ..)) if !path.is_empty() => format!("Set {}", words(&path[0]).to_lowercase()),
        _ => format!("Change {}", title(name)),
    };
    let world = name.starts_with("Transform");
    level.doc.edit_merged(label, key.finish(), |tx| {
        for &id in ids {
            // Of an attached entity, the place in the world is shown.
            let mut value = match name {
                "Transform2D" => transform::world_2d(tx.doc(), id).map(|at| transform::write_2d(&at)),
                "Transform3D" => transform::world_3d(tx.doc(), id).map(|at| transform::write_3d(&at)),
                _ => tx.doc().component(id, name).cloned(),
            }
            .unwrap_or(Value::Null);
            for (path, from, to) in &what {
                put(&mut value, path, from, to);
            }
            if world {
                write(tx, id, name, value);
            } else {
                tx.set(id, name, value);
            }
        }
    });
}

/// Sets component `name`; a transform through the entity's attachment.
fn write(tx: &mut crate::document::Tx, id: Id, name: &str, value: Value) {
    match name {
        "Transform2D" => transform::place_2d(tx, id, &transform::read_2d(&value)),
        "Transform3D" => transform::place_3d(tx, id, &transform::read_3d(&value)),
        _ => tx.set(id, name, value),
    }
}

/// One change: where, what was there, and what is there now.
type Part = (Vec<String>, Value, Value);

/// The smallest parts in which two values differ.
fn differing(before: &Value, after: &Value) -> Vec<Part> {
    fn go(path: &mut Vec<String>, before: &Value, after: &Value, out: &mut Vec<Part>) {
        match (before, after) {
            (a, b) if a == b => {}
            (Value::Object(a), Value::Object(b)) if a.keys().all(|k| b.contains_key(k)) => {
                for (key, value) in b {
                    path.push(key.clone());
                    go(path, a.get(key).unwrap_or(&Value::Null), value, out);
                    path.pop();
                }
            }
            (a, b) => out.push((path.clone(), a.clone(), b.clone())),
        }
    }
    let mut out = Vec::new();
    go(&mut Vec::new(), before, after, &mut out);
    out
}

/// Puts `to` at `path` in `value`. Of a short list of numbers only those
/// that changed are set: moving several entities to one X keeps their Ys.
fn put(value: &mut Value, path: &[String], from: &Value, to: &Value) {
    if let Some((key, rest)) = path.split_first() {
        if !value.is_object() {
            *value = Value::Object(Map::new());
        }
        return put(&mut value[key.as_str()], rest, from, to);
    }
    match (value, from, to) {
        (Value::Array(value), Value::Array(from), Value::Array(to))
            if value.len() == to.len() && from.len() == to.len() && to.len() <= 3 =>
        {
            for (i, slot) in value.iter_mut().enumerate().filter(|(i, _)| from[*i] != to[*i]) {
                *slot = to[i].clone();
            }
        }
        (value, _, to) => *value = to.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_touches_only_what_it_is_about() {
        let before = json!({ "position": [1.0, 2.0], "color": { "r": 1.0, "g": 0.5 }, "z": 0.0 });
        let mut after = before.clone();
        after["position"][0] = json!(9.0);
        after["color"]["g"] = json!(0.1);
        let what = differing(&before, &after);
        let mut other = json!({ "position": [5.0, 6.0], "mine": true });
        for (path, from, to) in &what {
            put(&mut other, path, from, to);
        }
        assert_eq!(
            other,
            json!({ "position": [9.0, 6.0], "color": { "g": 0.1 }, "mine": true })
        );
    }
}
