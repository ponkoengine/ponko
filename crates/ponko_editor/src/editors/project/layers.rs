//! The collision layers and which of them touch: a square for every pair.

use std::collections::BTreeSet;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
    pos2,
};
use ponko::collision::CollisionLayers;
use serde_json::{Value, json};

use super::{Change, On, beside, put};
use crate::fields;
use crate::log::Level as Weight;
use crate::panels::sections::hint;
use crate::theme::{self, size, space, theme};
use crate::{icons, rearrange, widgets};

/// The layer of all that isn't on another; the engine has it by itself.
const DEFAULT: &str = "default";
const CELL: f32 = 22.0;

#[derive(Default)]
pub struct Grid {
    /// The layer whose name is typed, that name, and whether the box is still
    /// to get the keys.
    renaming: Option<(usize, String, bool)>,
    /// The name of a new layer, while it is typed.
    new: Option<(String, bool)>,
}

/// What a click asks for.
enum Do {
    Touch(usize, usize, bool),
    All(usize, bool),
    Remove(usize),
}

/// The layers of a project and the pairs that pass through each other.
struct Layers {
    names: Vec<String>,
    apart: BTreeSet<(String, String)>,
}

fn pair(a: &str, b: &str) -> (String, String) {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    (a.to_string(), b.to_string())
}

impl Layers {
    fn read(physics: &Value) -> Self {
        let text = |value: &Value| value.as_str().map(String::from);
        let listed = physics["layers"].as_array().into_iter().flatten();
        let mut names: Vec<String> = listed.filter_map(text).filter(|name| name != DEFAULT).collect();
        names.push(DEFAULT.into());
        let pairs = physics["apart"].as_array().into_iter().flatten();
        let apart = pairs.filter_map(|p| Some(pair(p[0].as_str()?, p[1].as_str()?)));
        let apart = apart.collect();
        Self { names, apart }
    }

    /// The file `said` with these layers.
    fn write(&self, said: &Value) -> Value {
        let mut out = said.clone();
        let mut physics = out["physics"]
            .as_object()
            .cloned()
            .map_or_else(|| json!({}), Value::Object);
        let names: Vec<&String> = self.names.iter().filter(|name| *name != DEFAULT).collect();
        put(&mut physics, "layers", (!names.is_empty()).then(|| json!(names)));
        // In the order of the layers, so that a click changes one place.
        let at = |name: &String| self.names.iter().position(|n| n == name).unwrap_or(usize::MAX);
        let mut apart: Vec<[&String; 2]> = self
            .apart
            .iter()
            .map(|(a, b)| if at(a) <= at(b) { [a, b] } else { [b, a] })
            .collect();
        apart.sort_by_key(|[a, b]| (at(a), at(b)));
        put(&mut physics, "apart", (!apart.is_empty()).then(|| json!(apart)));
        let empty = physics.as_object().is_none_or(serde_json::Map::is_empty);
        put(&mut out, "physics", (!empty).then_some(physics));
        out
    }

    fn touch(&self, a: usize, b: usize) -> bool {
        !self.apart.contains(&pair(&self.names[a], &self.names[b]))
    }

    fn set(&mut self, a: usize, b: usize, touch: bool) {
        let pair = pair(&self.names[a], &self.names[b]);
        if touch {
            self.apart.remove(&pair);
        } else {
            self.apart.insert(pair);
        }
    }

    fn remove(&mut self, at: usize) {
        let name = self.names.remove(at);
        self.apart.retain(|(a, b)| *a != name && *b != name);
    }

    /// Why no layer can be called `name`, but for the one at `own`.
    fn refuses(&self, name: &str, own: Option<usize>) -> Option<String> {
        let mut names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        names.pop();
        match own {
            Some(own) => names[own] = name,
            None => names.push(name),
        }
        CollisionLayers::from_names(names).err()
    }
}

impl Grid {
    pub fn ui(&mut self, ui: &mut Ui, on: &mut On) -> Option<Change> {
        let mut layers = Layers::read(&on.values.said["physics"]);
        let help = "Kinds of things, such as player, enemy and wall. A collider says which it is on.";
        ui.add_space(space::S);
        let mut change = None;
        beside(ui, "Collision layers", layers.names.len() > 1, help, |ui| {
            if let Some(name) = self.add(ui, on, &layers) {
                layers.names.insert(layers.names.len() - 1, name.clone());
                change = Some(Change::new(format!("Add Layer {name}"), layers.write(&on.values.said)));
            }
        });
        if layers.names.len() == 1 {
            hint(
                ui,
                "Without layers everything touches everything. With some, such as player, enemy and coin, you tick here \
                 which of them touch, and choose at a collider which it is on.",
            );
            return change;
        }
        hint(ui, "Ticked ones touch, the others pass through each other.");
        ui.add_space(space::S);
        let todo = ScrollArea::horizontal()
            .id_salt("collision layers")
            .show(ui, |ui| self.table(ui, on, &layers))
            .inner;
        let Some(todo) = todo else { return change };
        let label = match todo {
            Do::Touch(a, b, touch) => {
                layers.set(a, b, touch);
                let how = if touch { "touch" } else { "pass through each other" };
                format!("Let {} and {} {how}", layers.names[a], layers.names[b])
            }
            Do::All(at, touch) => {
                (0..layers.names.len()).for_each(|other| layers.set(at, other, touch));
                let what = if touch { "everything" } else { "nothing" };
                format!("Let {} touch {what}", layers.names[at])
            }
            Do::Remove(at) => {
                let name = layers.names[at].clone();
                layers.remove(at);
                let text = format!("What is on {name} counts as “{DEFAULT}” now. Undo brings the layer back");
                on.editor.toast(Weight::Info, text);
                format!("Remove Layer {name}")
            }
        };
        Some(Change::new(label, layers.write(&on.values.said)))
    }

    /// The box for the name of a new layer.
    fn add(&mut self, ui: &mut Ui, on: &mut On, layers: &Layers) -> Option<String> {
        let Some((text, fresh)) = &mut self.new else {
            if widgets::button(ui, icons::PLUS, "Add a Layer").clicked() {
                self.new = Some((String::new(), true));
            }
            return None;
        };
        let edit = TextEdit::singleline(text)
            .hint_text("Its name, such as enemy")
            .desired_width(ui.available_width());
        let edit = ui.add(edit);
        if std::mem::take(fresh) {
            edit.request_focus();
            return None;
        }
        if fields::escaped(ui, &edit) {
            self.new = None;
            return None;
        }
        if !edit.lost_focus() {
            return None;
        }
        let name = text.trim().to_string();
        let entered = ui.input(|i| i.key_pressed(Key::Enter));
        self.new = None;
        if name.is_empty() {
            return None;
        }
        if let Some(why) = layers.refuses(&name, None) {
            on.editor.toast(Weight::Warn, why);
            return None;
        }
        // Often there are several to add.
        self.new = entered.then(|| (String::new(), true));
        Some(name)
    }

    fn table(&mut self, ui: &mut Ui, on: &mut On, layers: &Layers) -> Option<Do> {
        let t = theme(ui);
        let count = layers.names.len();
        let font = theme::regular(size::BODY);
        let measure = |ui: &Ui, text: &str| ui.painter().layout_no_wrap(text.into(), font.clone(), t.text).size().x;
        let widest = layers.names.iter().map(|name| measure(ui, name)).fold(0.0, f32::max);
        let names = (widest + 48.0).clamp(110.0, 220.0);
        let high = (widest + 10.0).min(130.0);
        let left = 14.0;
        let whole = Vec2::new(left + names + CELL * count as f32, high + CELL * count as f32);
        let (rect, _) = ui.allocate_exact_size(whole, Sense::hover());
        let corner = rect.min + Vec2::new(left + names, high);
        let middle = |row: usize, column: usize| corner + Vec2::new(column as f32 + 0.5, row as f32 + 0.5) * CELL;
        // The first row has a square for each layer, the last only its own.
        let layer_at = |column: usize| count - 1 - column;
        let pointer = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| ui.clip_rect().contains(*p) && rect.contains(*p));
        let under = pointer.map(|p| ((p - corner) / CELL).floor());
        let row_under = under
            .filter(|at| at.y >= 0.0)
            .map(|at| at.y as usize)
            .filter(|row| *row < count);
        let column_under = under
            .filter(|at| at.x >= 0.0)
            .map(|at| at.x as usize)
            .filter(|column| row_under.is_some_and(|row| layer_at(*column) >= row && *column < count));
        let painter = ui.painter().clone();
        let lit = CornerRadius::same(space::ROUND);
        if let Some(row) = row_under {
            let to = column_under.map_or(rect.right(), |column| middle(row, column).x + CELL / 2.0);
            let top = corner.y + row as f32 * CELL;
            let band = Rect::from_min_max(pos2(rect.left() + 6.0, top), pos2(to, top + CELL));
            painter.rect_filled(band, lit, t.hover);
        }
        if let (Some(row), Some(column)) = (row_under, column_under) {
            let x = corner.x + column as f32 * CELL;
            let band = Rect::from_min_max(pos2(x, rect.top()), pos2(x + CELL, corner.y + (row + 1) as f32 * CELL));
            painter.rect_filled(band, lit, t.hover);
        }
        for column in 0..count {
            let layer = layer_at(column);
            let color = if column_under == Some(column) {
                t.text
            } else {
                t.text_dim
            };
            let at = pos2(middle(0, column).x, corner.y - 6.0);
            upright(&painter, at, high - 6.0, &layers.names[layer], color);
        }
        let mut todo = None;
        for row in 0..count {
            let y = corner.y + (row as f32 + 0.5) * CELL;
            let place = Rect::from_x_y_ranges(rect.left() + 6.0..=corner.x - 4.0, y - CELL / 2.0..=y + CELL / 2.0);
            todo = self.name(ui, on, layers, row, place, row_under == Some(row)).or(todo);
            for column in 0..count - row {
                let other = layer_at(column);
                let touch = layers.touch(row, other);
                if cell(ui, middle(row, column), &layers.names[row], &layers.names[other], touch) {
                    todo = Some(Do::Touch(row, other, !touch));
                }
            }
        }
        todo
    }

    /// The name of a layer before its row.
    fn name(&mut self, ui: &mut Ui, on: &mut On, layers: &Layers, row: usize, rect: Rect, lit: bool) -> Option<Do> {
        let t = theme(ui);
        let name = &layers.names[row];
        let own = name != DEFAULT;
        if let Some((_, text, fresh)) = self.renaming.as_mut().filter(|(at, ..)| *at == row) {
            let edit = TextEdit::singleline(text).margin(Vec2::new(6.0, 1.0));
            let edit = ui.put(rect.shrink(1.0), edit);
            if std::mem::take(fresh) {
                widgets::go_to(ui, &edit, text);
            } else if fields::escaped(ui, &edit) {
                self.renaming = None;
            } else if edit.lost_focus() {
                let to = text.trim().to_string();
                self.renaming = None;
                if to != *name && !to.is_empty() {
                    match layers.refuses(&to, Some(row)) {
                        Some(why) => on.editor.toast(Weight::Warn, why),
                        None => rearrange::rename_layer(on.editor, name, &to),
                    }
                }
            }
            return None;
        }
        let response = ui.interact(rect, ui.scope_id().with(("layer", row)), Sense::click());
        let info = egui::WidgetInfo::labeled(egui::Role::ListItem, true, name);
        response.widget_info(|| info.clone());
        let mut todo = None;
        let mut right = rect.right();
        if own && lit {
            let mut button = |ui: &mut Ui, icon: &str, hint: &str| {
                let at = Rect::from_center_size(pos2(right - 9.0, rect.center().y), Vec2::splat(18.0));
                right -= 18.0;
                let response = ui.interact(at, ui.scope_id().with((hint, row)), Sense::click());
                let info = egui::WidgetInfo::labeled(egui::Role::Button, true, hint);
                response.widget_info(|| info.clone());
                let color = if response.hovered() { t.text } else { t.text_faint };
                let font = theme::regular(size::BODY);
                ui.painter().text(at.center(), Align2::CENTER_CENTER, icon, font, color);
                response.on_hover_text(hint).clicked()
            };
            if button(ui, icons::TRASH, "Remove the layer") {
                todo = Some(Do::Remove(row));
            }
            if button(
                ui,
                icons::PENCIL_SIMPLE,
                "Rename it, here and wherever something is on it",
            ) {
                self.renaming = Some((row, name.clone(), true));
            }
        }
        let color = if own { t.text } else { t.text_dim };
        let room = Rect::from_min_max(rect.min, pos2(right, rect.bottom()));
        ui.painter().with_clip_rect(room.intersect(ui.clip_rect())).text(
            pos2(rect.left() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::regular(size::BODY),
            color,
        );
        if own && response.double_clicked() {
            self.renaming = Some((row, name.clone(), true));
        }
        response.context_menu(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if widgets::menu_item(ui, icons::CHECK, "Touches Everything", None, true).clicked() {
                todo = Some(Do::All(row, true));
            }
            if widgets::menu_item(ui, icons::X, "Touches Nothing", None, true).clicked() {
                todo = Some(Do::All(row, false));
            }
            if own {
                ui.separator();
                if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Rename…", None, true).clicked() {
                    self.renaming = Some((row, name.clone(), true));
                }
                if widgets::menu_item(ui, icons::TRASH, "Remove", None, true).clicked() {
                    todo = Some(Do::Remove(row));
                }
            }
        });
        if !own {
            response.on_hover_text("Everything that isn't on another layer. It is always there");
        }
        todo
    }
}

/// `text` from the bottom to the top, ending at `at`.
fn upright(painter: &egui::Painter, at: Pos2, room: f32, text: &str, color: Color32) {
    let font = theme::regular(size::BODY);
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let galley = painter.layout_job(job);
    let corner = at - Vec2::new(galley.size().y / 2.0, 0.0);
    let shape = egui::epaint::TextShape::new(corner, galley, color).with_angle(-std::f32::consts::FRAC_PI_2);
    painter.add(shape);
}

/// The square of a pair; whether it was clicked.
fn cell(ui: &Ui, middle: Pos2, a: &str, b: &str, touch: bool) -> bool {
    let t = theme(ui);
    let whole = Rect::from_center_size(middle, Vec2::splat(CELL));
    let response = ui.interact(whole, ui.scope_id().with(("touch", a, b)), Sense::click());
    let how = match (touch, a == b) {
        (true, true) => format!("Those on {a} touch each other"),
        (true, false) => format!("{a} and {b} touch"),
        (false, true) => format!("Those on {a} pass through each other"),
        (false, false) => format!("{a} and {b} pass through each other"),
    };
    let info = egui::WidgetInfo::selected(egui::Role::CheckBox, true, touch, format!("{a}, {b}"));
    response.widget_info(|| info.clone());
    let square = Rect::from_center_size(middle, Vec2::splat(14.0));
    let line = if response.hovered() || response.has_focus() {
        t.accent
    } else {
        t.line
    };
    let fill = if touch { t.accent } else { t.field };
    let round = CornerRadius::same(3);
    ui.painter()
        .rect(square, round, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if touch {
        let font = theme::regular(10.0);
        ui.painter()
            .text(middle, Align2::CENTER_CENTER, icons::CHECK, font, t.on_accent);
    }
    let clicked = response.clicked();
    response.on_hover_text(how);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_is_a_pair_in_the_file() {
        let said = json!({ "title": "a", "physics": {
            "gravity": [0, 980], "layers": ["player", "enemy", "coin"], "apart": [["coin", "enemy"]],
        } });
        let mut layers = Layers::read(&said["physics"]);
        assert_eq!(layers.names, ["player", "enemy", "coin", DEFAULT]);
        assert!(!layers.touch(1, 2) && !layers.touch(2, 1) && layers.touch(0, 1));
        layers.set(3, 0, false);
        layers.set(2, 2, false);
        let physics = layers.write(&said)["physics"].clone();
        let apart = json!([["player", "default"], ["enemy", "coin"], ["coin", "coin"]]);
        assert_eq!(physics["apart"], apart);
        layers.remove(2);
        assert_eq!(layers.write(&said)["physics"]["apart"], json!([["player", "default"]]));
        layers.set(0, 2, true);
        layers.remove(0);
        layers.remove(0);
        assert_eq!(layers.write(&said)["physics"], json!({ "gravity": [0, 980] }));
        assert_eq!(layers.write(&json!({ "title": "a" })), json!({ "title": "a" }));
    }

    #[test]
    fn a_name_that_the_engine_refuses_is_refused_here() {
        let layers = Layers::read(&json!({ "layers": ["a", "b"] }));
        assert!(layers.refuses("c", None).is_none() && layers.refuses("a", Some(0)).is_none());
        assert!(layers.refuses("b", Some(0)).is_some());
        assert!(layers.refuses("a", None).is_some() && layers.refuses(DEFAULT, None).is_some());
    }
}
