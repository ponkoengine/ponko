//! What the chosen tiles are: whether things stand on them, how often they
//! come, how they move, and what the game reads of them.

use eframe::egui::{
    self, Color32, CornerRadius, Key, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2,
};
use serde_json::{Value, json};

use super::sheet::{self, Tiles};
use crate::document::Document;
use crate::maps;
use crate::maps::sets::{self, Cut, Holds, Set};
use crate::panels::sections;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// Typing in one field, and dragging one point, join.
const FIELD: u64 = 0x7469_6C65_7300_0003;

/// How long a picture of a new animation is seen, in milliseconds.
const LONG: u32 = 150;

/// What is typed, until it is done.
#[derive(Default)]
pub struct Tile {
    /// The new property: its name and what it is.
    name: String,
    value: String,
    /// The point of the shape that is dragged.
    held: Option<usize>,
}

/// Changes all of `ids` in one step.
fn change(doc: &mut Document, set: &Set, ids: &[u32], label: &str, merge: bool, with: impl Fn(&mut Value)) {
    let Some(change) = set.change_tiles(ids, with) else {
        return;
    };
    if merge {
        doc.edit_merged(label, FIELD, |tx| tx.map(change));
    } else {
        doc.edit(label, |tx| tx.map(change));
    }
}

impl Tile {
    /// The part of the panel about tiles `ids` of a set.
    pub fn ui(&mut self, ui: &mut Ui, doc: &mut Document, set: &Set, ids: &[u32]) {
        let Some(&first) = ids.first() else {
            sections::hint(ui, "Choose tiles above to say what they are.");
            return;
        };
        if !set.is_ours() {
            let text = "This tileset is in an older format, or in the map. Make a paintable copy to change its tiles.";
            sections::hint(ui, text);
            return;
        }
        self.holds(ui, doc, set, ids, first);
        ui.add_space(4.0);
        self.numbers(ui, doc, set, ids, first);
        self.animation(ui, doc, set, ids, first);
        self.properties(ui, doc, set, ids, first);
    }

    fn holds(&mut self, ui: &mut Ui, doc: &mut Document, set: &Set, ids: &[u32], first: u32) {
        let (holds, cut) = sets::holds(set.about(first));
        let same = ids.iter().all(|&id| sets::holds(set.about(id)) == (holds, cut));
        let kinds = [Holds::Nothing, Holds::Solid, Holds::OneWay];
        let list = [
            ("Passable", "Things go through"),
            ("Solid", "Things stand on it and bump into it"),
            ("One-Way", "Things jump up through it and stand on it"),
        ]
        .map(|(text, help)| (text.to_string(), help.to_string()));
        let now = kinds.iter().position(|kind| *kind == holds).filter(|_| same);
        let size = set.tile();
        if let Some(i) = sections::chips(ui, now, &list) {
            let to = kinds[i];
            change(doc, set, ids, &format!("Make Tiles {}", list[i].0), false, |about| {
                let (_, cut) = sets::holds(about);
                let cut = if cut == Cut::Drawn { Cut::Whole } else { cut };
                sets::set_holds(about, to, cut, size);
            });
        }
        if holds == Holds::Nothing || !same {
            return;
        }
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(3.0);
            for (to, name) in Cut::ALL {
                if shape_button(ui, to, name, cut == to) {
                    change(doc, set, ids, "Shape Tiles", false, |about| {
                        sets::set_holds(about, holds, to, size)
                    });
                }
            }
            if widgets::icon_button(ui, icons::POLYGON, cut == Cut::Drawn, "Draw the shape").clicked()
                && cut != Cut::Drawn
            {
                let corners: Vec<_> = cut.corners().into_iter().map(|c| c * size.as_vec2()).collect();
                change(doc, set, ids, "Shape Tiles", false, |about| {
                    // One that is solid all over has no shape yet.
                    sets::set_holds(about, holds, Cut::Bottom, size);
                    sets::set_drawn(about, corners.clone());
                });
            }
        });
        if cut == Cut::Drawn {
            self.outline(ui, doc, set, ids, first);
        }
    }

    /// The tile large, with the corners of its shape to drag.
    fn outline(&mut self, ui: &mut Ui, doc: &mut Document, set: &Set, ids: &[u32], first: u32) {
        let t = theme(ui);
        let size = set.tile().as_vec2();
        let scale = (ui.available_width().min(190.0) / size.max_element()).max(1.0);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(size.x, size.y) * scale, Sense::click_and_drag());
        ui.painter().rect_filled(rect, CornerRadius::ZERO, t.field);
        let mut tiles = Tiles::new(ui.ctx(), std::slice::from_ref(set));
        tiles.add(set.first + first, rect, Color32::WHITE);
        tiles.paint(ui.painter());
        let object = &set.about(first)["objectgroup"]["objects"][0];
        let mut corners = sets::outline(object);
        let on = |c: glam::Vec2| pos2(rect.left() + c.x * scale, rect.top() + c.y * scale);
        let points: Vec<_> = corners.iter().map(|c| on(*c)).collect();
        ui.painter().add(sheet::filled(&points, t.guide.gamma_multiply(0.25)));
        ui.painter()
            .add(egui::Shape::closed_line(points.clone(), Stroke::new(1.5, t.guide)));
        let pointer = response.interact_pointer_pos().or(response.hover_pos());
        let near = pointer.and_then(|at| {
            let near = points.iter().enumerate().map(|(i, point)| (point.distance(at), i));
            near.filter(|(far, _)| *far < 10.0)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, i)| i)
        });
        for (i, point) in points.iter().enumerate() {
            let hot = self.held.map_or(near == Some(i), |held| held == i);
            let color = if hot { t.accent } else { t.text };
            ui.painter()
                .circle(*point, 4.0, color, Stroke::new(1.0, Color32::BLACK));
        }
        let place = pointer.map(|at| {
            let at = (at - rect.min) / scale;
            let at = glam::vec2(at.x, at.y).round();
            at.clamp(glam::Vec2::ZERO, size)
        });
        let mut done = false;
        if response.drag_started()
            && let Some(at) = place
        {
            self.held = near.or_else(|| {
                // Between two corners a drag makes a new one.
                let side = |i: usize| {
                    let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
                    let along = ((at - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
                    a.lerp(b, along).distance(at)
                };
                let i = (0..corners.len()).min_by(|a, b| side(*a).total_cmp(&side(*b)))?;
                corners.insert(i + 1, at);
                Some(i + 1)
            });
        }
        if let (Some(held), Some(at)) = (self.held, place)
            && let Some(corner) = corners.get_mut(held)
        {
            *corner = at;
            done = true;
        }
        if response.secondary_clicked()
            && let Some(i) = near.filter(|_| corners.len() > 3)
        {
            corners.remove(i);
            done = true;
        }
        if done && corners != sets::outline(object) {
            change(doc, set, ids, "Shape Tiles", true, |about| {
                sets::set_drawn(about, corners.clone())
            });
        }
        if response.drag_stopped() {
            self.held = None;
            doc.seal();
        }
        sections::hint(
            ui,
            "Drag a corner, or a side for a new one. A right-click takes a corner out.",
        );
    }

    fn numbers(&mut self, ui: &mut Ui, doc: &mut Document, set: &Set, ids: &[u32], first: u32) {
        let about = set.about(first);
        let class = |about: &Value| {
            let class = about["type"].as_str().or(about["class"].as_str());
            class.unwrap_or("").to_string()
        };
        row(ui, "Class", |ui| {
            let mut text = class(about);
            let edit = TextEdit::singleline(&mut text)
                .hint_text(RichText::new("water, ladder, …").color(theme(ui).text_faint))
                .desired_width(f32::INFINITY);
            let response = ui.add(edit).on_hover_text("What the game asks a tile for");
            if response.changed() {
                change(doc, set, ids, "Name Tiles", true, |about| {
                    let Some(about) = about.as_object_mut() else { return };
                    about.remove("class");
                    if text.is_empty() {
                        about.remove("type");
                    } else {
                        about.insert("type".into(), json!(text));
                    }
                });
            }
            if response.lost_focus() {
                doc.seal();
            }
        });
        row(ui, "How Often", |ui| {
            let mut weight = sets::weight(about);
            let field = egui::DragValue::new(&mut weight)
                .speed(0.02)
                .range(0.0..=100.0)
                .max_decimals(2);
            let hint = "With the dice, and among equal tiles of a terrain: 1 as often as most, 0.1 seldom";
            let response = ui.add(field).on_hover_text(hint);
            if response.changed() {
                change(doc, set, ids, "Weigh Tiles", true, |about| {
                    let Some(about) = about.as_object_mut() else { return };
                    if (weight - 1.0).abs() < 1e-4 {
                        about.remove("probability");
                    } else {
                        about.insert("probability".into(), crate::json::num(weight));
                    }
                });
            }
            if response.drag_stopped() || response.lost_focus() {
                doc.seal();
            }
        });
    }

    fn animation(&mut self, ui: &mut Ui, doc: &mut Document, set: &Set, ids: &[u32], first: u32) {
        let frames = set.about(first)["animation"]
            .as_array()
            .filter(|frames| !frames.is_empty());
        row(ui, "Moves", |ui| {
            let Some(frames) = frames else {
                let several = ids.len() > 1;
                let hint = "The first one shows them all in turn";
                let button = egui::Button::new(format!("{}  One after Another", icons::FILM_STRIP));
                if several {
                    if ui.add(button).on_hover_text(hint).clicked() {
                        let frames: Vec<Value> =
                            ids.iter().map(|id| json!({ "tileid": id, "duration": LONG })).collect();
                        change(doc, set, &[first], "Animate a Tile", false, |about| {
                            about["animation"] = json!(frames)
                        });
                    }
                } else {
                    let text = RichText::new("Choose its pictures above, in a row").size(size::SMALL);
                    ui.label(text.color(theme(ui).text_faint));
                }
                return;
            };
            let mut long = frames[0]["duration"].as_f64().unwrap_or(100.0) as u32;
            let field = egui::DragValue::new(&mut long).range(10..=10_000).suffix(" ms");
            let response = ui
                .add(field)
                .on_hover_text(format!("{} pictures, each seen for this long", frames.len()));
            if response.changed() {
                change(doc, set, &[first], "Animate a Tile", true, |about| {
                    for frame in about["animation"].as_array_mut().into_iter().flatten() {
                        frame["duration"] = json!(long);
                    }
                });
            }
            if response.drag_stopped() || response.lost_focus() {
                doc.seal();
            }
            // As it looks.
            let time = (ui.input(|i| i.time) * 1000.0) as u64;
            let which = (time / u64::from(long.max(1))) as usize % frames.len();
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(space::ROW), Sense::hover());
            let mut tiles = Tiles::new(ui.ctx(), std::slice::from_ref(set));
            let id = frames[which]["tileid"].as_u64().unwrap_or(0) as u32;
            tiles.add(set.first + id, rect, Color32::WHITE);
            tiles.paint(ui.painter());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(u64::from(long.max(16))));
            if widgets::icon_button(ui, icons::X, false, "Have it stand still").clicked() {
                change(doc, set, &[first], "Stop a Tile", false, |about| {
                    if let Some(about) = about.as_object_mut() {
                        about.remove("animation");
                    }
                });
            }
        });
    }

    fn properties(&mut self, ui: &mut Ui, doc: &mut Document, set: &Set, ids: &[u32], first: u32) {
        let list = set.about(first)["properties"].as_array().cloned().unwrap_or_default();
        let own = |name: &str| ["solid", "one_way", "collides"].contains(&name);
        for property in &list {
            let Some(name) = property["name"].as_str().filter(|name| !own(name)) else {
                continue;
            };
            row(ui, name, |ui| {
                let value = &property["value"];
                if let Some(on) = value.as_bool() {
                    let mut now = on;
                    if ui.checkbox(&mut now, "").changed() {
                        set_one(doc, set, ids, name, Some(json!(now)));
                    }
                } else {
                    let mut text = value.as_str().map_or_else(|| value.to_string(), str::to_string);
                    let width = (ui.available_width() - 30.0).max(40.0);
                    let response = ui.add(TextEdit::singleline(&mut text).desired_width(width));
                    if response.changed() {
                        let to = if value.is_number() { read(&text) } else { json!(text) };
                        change(doc, set, ids, "Change Tiles", true, |about| {
                            maps::set_property(about, name, Some(to.clone()));
                        });
                    }
                    if response.lost_focus() {
                        doc.seal();
                    }
                }
                if widgets::icon_button(ui, icons::X, false, "Take it off").clicked() {
                    set_one(doc, set, ids, name, None);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(8.0);
            let name = TextEdit::singleline(&mut self.name)
                .hint_text("Property")
                .desired_width(84.0);
            ui.add(name);
            let value = TextEdit::singleline(&mut self.value)
                .hint_text("Value")
                .desired_width(70.0);
            let value = ui.add(value);
            let entered = value.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let ready = !self.name.trim().is_empty();
            let hint = "Something the game reads of the tile: a number, true, false, or words";
            let plus = ui
                .add_enabled_ui(ready, |ui| widgets::icon_button(ui, icons::PLUS, false, hint))
                .inner;
            if ready && (entered || plus.clicked()) {
                let name = std::mem::take(&mut self.name);
                let value = std::mem::take(&mut self.value);
                let value = if value.trim().is_empty() {
                    json!(true)
                } else {
                    read(&value)
                };
                set_one(doc, set, ids, name.trim(), Some(value));
            }
        });
    }
}

fn set_one(doc: &mut Document, set: &Set, ids: &[u32], name: &str, value: Option<Value>) {
    change(doc, set, ids, "Change Tiles", false, |about| {
        maps::set_property(about, name, value.clone())
    });
}

/// What somebody typed: a number, true or false, else words.
fn read(text: &str) -> Value {
    let text = text.trim();
    let known = serde_json::from_str::<Value>(text).ok();
    known
        .filter(|value| value.is_number() || value.is_boolean())
        .unwrap_or_else(|| json!(text))
}

/// A name and its field.
pub fn row(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(88.0, space::ROW), Sense::hover());
        let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let at = pos2(rect.left() + 8.0, rect.center().y);
        clip.text(
            at,
            egui::Align2::LEFT_CENTER,
            name,
            theme::regular(size::BODY),
            t.text_dim,
        );
        add(ui);
    });
}

/// A button with one of the ready shapes on it.
fn shape_button(ui: &mut Ui, cut: Cut, name: &str, on: bool) -> bool {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(space::ROW + 2.0), Sense::click());
    let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, name);
    response.widget_info(|| info.clone());
    let fill = match (on, response.hovered()) {
        (true, _) => t.selected,
        (_, true) => t.hover,
        _ => t.field,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
    let line = Stroke::new(1.0, t.text_faint);
    ui.painter().rect_stroke(inner, 0.0, line, StrokeKind::Inside);
    let corners: Vec<_> = cut
        .corners()
        .into_iter()
        .map(|c| pos2(inner.left() + c.x * inner.width(), inner.top() + c.y * inner.height()))
        .collect();
    let color = if on { t.accent } else { t.text_dim };
    ui.painter()
        .add(egui::Shape::convex_polygon(corners, color, Stroke::NONE));
    response.on_hover_text(name).clicked()
}
