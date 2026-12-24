//! One of a few names; values that may be missing; and values that are one
//! of several shapes, with the fields of the one chosen below it.

use eframe::egui::{
    self, Align2, CornerRadius, EventFilter, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use serde_json::{Map, Value, json};

use super::pick::{self, List};
use super::{DIFFER, Env, Field, FieldDef, field_text, inset, line, optional, rows, show, show_value, text::tick};
use crate::document::words;
use crate::json::{num, nums};
use crate::many::How;
use crate::schema::{accepts, blank};
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| field.schema["enum"].is_array(),
        own: false,
        show: names,
    }
}

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| optional(field.schema).is_some_and(|inner| !takes_rows(field, inner)),
        own: false,
        show: maybe,
    }
}

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, value| value.is_string() && collision_layer(field.schema).is_some(),
        own: false,
        show: layers,
    }
}

inventory::submit! {
    FieldDef {
        priority: 5,
        fits: |field, _| optional(field.schema).is_some_and(|inner| takes_rows(field, inner)),
        own: true,
        show: maybe_rows,
    }
}

inventory::submit! {
    FieldDef {
        priority: 4,
        fits: |field, _| field.schema["anyOf"].is_array(),
        own: true,
        show: shapes,
    }
}

/// Whether values of `schema` take more than the one line.
fn takes_rows(field: &Field, schema: &Value) -> bool {
    schema["anyOf"].is_array()
        || (schema["properties"].is_object() && !crate::schema::is_color(schema))
        || (schema["type"] == "array" && super::vector::length(schema).is_none() && !super::keys::is_keys(schema))
        || (schema.as_object().is_none_or(Map::is_empty) && field.kind().is_empty())
}

fn option_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), words)
}

fn names(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let options = field.schema["enum"].as_array().map_or(&[][..], Vec::as_slice);
    let texts: Vec<String> = options.iter().map(option_text).collect();
    let helps = |i: usize| {
        let text = field.schema["enumDescriptions"][i].as_str().unwrap_or("");
        text.lines().next().unwrap_or("").to_string()
    };
    let mixed = field.mixed();
    let now = options.iter().position(|o| o == value).filter(|_| !mixed);
    let other = if mixed { DIFFER.into() } else { option_text(value) };
    let picked = one_of(ui, &texts, now, &other, &helps);
    if let Some(i) = picked {
        *value = options[i].clone();
    }
    picked.is_some()
}

/// Lets one of `texts` be chosen: side by side if there are few short ones,
/// else from a list. Without one that is chosen `other` is shown, for which
/// [`DIFFER`] says that there are several. Returns a new choice.
pub fn one_of(
    ui: &mut Ui,
    texts: &[String],
    now: Option<usize>,
    other: &str,
    help: &dyn Fn(usize) -> String,
) -> Option<usize> {
    let width = ui.available_width();
    let font = theme::regular(size::BODY);
    let wide = |text: &String| {
        ui.painter()
            .layout_no_wrap(text.clone(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
            + 14.0
    };
    let few = (2..=4).contains(&texts.len()) && (now.is_some() || other == DIFFER);
    if few && texts.iter().map(wide).fold(0.0, f32::max) * texts.len() as f32 <= width {
        return beside(ui, texts, now, help);
    }
    let shown = now.map_or(other, |i| texts[i].as_str());
    let response = pick::head(ui, width, shown, false);
    let list = List {
        count: texts.len(),
        now,
        name: &|i| texts[i].clone(),
        about: help,
        icon: None,
    };
    pick::list(ui, &response, list).filter(|i| Some(*i) != now)
}

/// Choices side by side, one of them lit; the arrow keys go through them.
fn beside(ui: &mut Ui, texts: &[String], now: Option<usize>, help: &dyn Fn(usize) -> String) -> Option<usize> {
    let t = theme(ui);
    let size = Vec2::new(ui.available_width(), space::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let shown = now.map_or("", |i| texts[i].as_str());
    let info = egui::WidgetInfo::labeled(egui::Role::RadioGroup, ui.is_enabled(), shown);
    response.widget_info(|| info.clone());
    let each = rect.width() / texts.len() as f32;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let under = pointer.map(|p| ((p.x - rect.left()) / each).clamp(0.0, texts.len() as f32 - 1.0) as usize);
    let mut to = now;
    if response.clicked()
        && let Some(under) = under.filter(|_| pointer.is_some_and(|p| rect.contains(p)))
    {
        to = Some(under);
        response.request_focus();
    }
    if response.has_focus() {
        let keys = EventFilter {
            horizontal_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, keys));
        let step = ui.input_mut(|i| {
            let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
            count(Key::ArrowRight) - count(Key::ArrowLeft)
        });
        if step != 0 {
            let at = now.map_or(0, |i| i as isize) + step;
            to = Some(at.rem_euclid(texts.len() as isize) as usize);
        }
    }
    let round = CornerRadius::same(space::ROUND);
    let line = if response.has_focus() { t.accent } else { t.line };
    ui.painter()
        .rect(rect, round, t.field, Stroke::new(1.0, line), StrokeKind::Inside);
    for (i, text) in texts.iter().enumerate() {
        let part = Rect::from_min_size(
            pos2(rect.left() + each * i as f32, rect.top()),
            Vec2::new(each, rect.height()),
        );
        let on = now == Some(i);
        if on {
            ui.painter()
                .rect_filled(part.shrink(2.0), CornerRadius::same(space::ROUND - 1), t.active);
        }
        let hot = response.hovered() && under == Some(i);
        let color = if on || hot { t.text } else { t.text_dim };
        ui.painter().text(
            part.center(),
            Align2::CENTER_CENTER,
            text,
            theme::regular(size::BODY),
            color,
        );
    }
    if let Some(help) = under.map(help).filter(|h| !h.is_empty()) {
        response.on_hover_text(help);
    }
    to.filter(|to| Some(*to) != now)
}

/// The name in the schema of a collision layer, which can also be groups by
/// hand. `None` if `schema` isn't one.
fn collision_layer(schema: &Value) -> Option<&Value> {
    let name = schema["anyOf"].get(0)?;
    (name["format"] == "collision-layer").then_some(name)
}

/// The game's collision layers, spelled as in its code; a name to type until
/// the game told them.
fn layers(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(schema) = collision_layer(field.schema) else {
        return false;
    };
    let names = schema["enum"].as_array().into_iter().flatten();
    let names: Vec<String> = names.filter_map(Value::as_str).map(str::to_string).collect();
    if names.is_empty() {
        return show_value(ui, &mut field.with(schema), value);
    }
    let name = value.as_str().unwrap_or("");
    let mixed = field.mixed();
    let now = names.iter().position(|n| n == name).filter(|_| !mixed);
    let other = if mixed { DIFFER } else { name };
    let picked = one_of(ui, &names, now, other, &|_| String::new());
    if let Some(i) = picked {
        *value = json!(names[i]);
    }
    picked.is_some()
}

/// A tick for whether there is a value, and the value beside it.
fn maybe(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(schema) = optional(field.schema) else {
        return false;
    };
    if schema["type"] == "boolean" {
        // Three states for a yes or no would only puzzle.
        let mut on = value.as_bool().unwrap_or(false);
        if tick(ui, &mut on, field.mixed()) {
            // Off is written the way it was when nobody had touched it.
            let missing = field.base.is_some_and(Value::is_null);
            *value = if !on && missing { Value::Null } else { Value::Bool(on) };
            return true;
        }
        return false;
    }
    let mut changed = there(ui, field, schema, value);
    if value.is_null() || field.kinds() {
        let t = theme(ui);
        let rect = ui.available_rect_before_wrap();
        let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), space::ROW));
        field_text(ui, rect, not_set(field), t.text_faint);
        return changed;
    }
    // What the numbers are in is said of the field, not of the value it has.
    let unit = &field.schema["x-ponko-unit"];
    let mut said = None;
    if !unit.is_null() && schema["x-ponko-unit"].is_null() {
        let schema = said.insert(schema.clone());
        schema["x-ponko-unit"] = unit.clone();
    }
    changed |= show_value(ui, &mut field.with(said.as_ref().unwrap_or(schema)), value);
    changed
}

fn not_set(field: &Field) -> &'static str {
    if field.kinds() { "Only some have it" } else { "Not set" }
}

/// The tick of an optional value. Off and on again brings back what it was.
fn there(ui: &mut Ui, field: &mut Field, schema: &Value, value: &mut Value) -> bool {
    let kept = ui.scope_id().with("before it was off");
    let mut there = !value.is_null();
    ui.spacing_mut().item_spacing.x = space::S;
    let some = field.kinds();
    if !tick(ui, &mut there, some) {
        return false;
    }
    if there && some {
        // Those that have it keep theirs.
        if value.is_null() {
            *value = start(schema, field.env);
        }
        field.each(How::Fill);
    } else if there {
        let before = ui.data(|d| d.get_temp::<Value>(kept));
        *value = before.unwrap_or_else(|| start(schema, field.env));
    } else {
        ui.data_mut(|d| d.insert_temp(kept, value.take()));
    }
    true
}

/// An optional value with fields of its own: the tick in the line of the
/// name, the fields below.
fn maybe_rows(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(schema) = optional(field.schema) else {
        return false;
    };
    let line = line(ui, field, value, None, |ui, field, value| {
        let changed = optional(field.schema).is_some_and(|schema| there(ui, field, schema, value));
        if value.is_null() || field.kinds() {
            let t = theme(ui);
            let rect = ui.available_rect_before_wrap();
            field_text(ui, rect, not_set(field), t.text_faint);
        }
        changed
    });
    let mut changed = line.changed;
    if !value.is_null() && !field.kinds() {
        let mut inner = field.with(schema);
        if schema["properties"].is_object() {
            changed |= inset(ui, &mut inner, |ui, inner| rows(ui, inner, value));
        } else {
            changed |= inset(ui, &mut inner, |ui, inner| show(ui, inner, value));
        }
    }
    changed
}

/// One of the shapes a value can have.
struct Shape<'s> {
    title: String,
    help: String,
    /// `{ "Circle": .. }`: the name its fields are under.
    key: Option<&'s str>,
    schema: &'s Value,
    /// A plain name: the whole value.
    name: Option<&'s Value>,
}

impl Shape<'_> {
    fn is(&self, value: &Value) -> bool {
        match (self.name, self.key) {
            (Some(name), _) => name == value,
            (_, Some(key)) => value.as_object().is_some_and(|map| map.contains_key(key)),
            _ => accepts(self.schema, value),
        }
    }

    fn start(&self, env: &Env) -> Value {
        match self.name {
            Some(name) => name.clone(),
            None => start(self.schema, env),
        }
    }
}

fn shapes_of(schema: &Value) -> Vec<Shape<'_>> {
    let mut out = Vec::new();
    for option in schema["anyOf"].as_array().into_iter().flatten() {
        let help = option["description"].as_str().unwrap_or("");
        let help = |more: &Value| more.as_str().unwrap_or(help).lines().next().unwrap_or("").to_string();
        if let Some(names) = option["enum"].as_array() {
            for (i, name) in names.iter().enumerate() {
                out.push(Shape {
                    title: option_text(name),
                    help: help(&option["enumDescriptions"][i]),
                    key: None,
                    schema: option,
                    name: Some(name),
                });
            }
            continue;
        }
        let fields = option["properties"].as_object();
        let key = fields.filter(|f| f.len() == 1).and_then(|f| f.keys().next());
        let title = option["title"].as_str().map(str::to_string);
        let title = title.unwrap_or_else(|| match (key, fields, option["type"].as_str()) {
            (Some(key), ..) => words(key),
            (None, Some(fields), _) if !fields.is_empty() => {
                let names: Vec<String> = fields.keys().map(|k| words(k)).collect();
                names.join(" and ")
            }
            (.., Some("string")) => "Name".into(),
            (.., Some("integer" | "number")) => "Number".into(),
            (.., Some("null")) => "Nothing".into(),
            (.., Some(kind)) => words(kind),
            _ => "Something else".into(),
        });
        out.push(Shape {
            title,
            help: help(&Value::Null),
            key: key.map(String::as_str),
            schema: option,
            name: None,
        });
    }
    out
}

fn shapes(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let mut changed = line(ui, field, value, None, |ui, field, value| {
        let shapes = shapes_of(field.schema);
        let now = shapes.iter().position(|shape| shape.is(value));
        let now = now.filter(|&i| !(field.kinds() || field.mixed() && shapes[i].name.is_some()));
        let texts: Vec<String> = shapes.iter().map(|s| s.title.clone()).collect();
        let help = |i: usize| shapes[i].help.clone();
        let other = if field.mixed() { DIFFER } else { "Something else" };
        let Some(to) = one_of(ui, &texts, now, other, &help) else {
            return false;
        };
        // What was set in the other shapes is there again when somebody
        // comes back to them.
        let memory = |i: usize| ui.scope_id().with(("shape", texts[i].as_str()));
        if let Some(now) = now {
            let old = value.clone();
            ui.data_mut(|d| d.insert_temp(memory(now), old));
        }
        let before: Option<Value> = ui.data(|d| d.get_temp(memory(to)));
        *value = before.unwrap_or_else(|| shapes[to].start(field.env));
        true
    })
    .changed;
    if field.kinds() {
        // Of a circle and a box only the choice between them is the same.
        return changed;
    }
    let shapes = shapes_of(field.schema);
    let Some(shape) = shapes.iter().find(|shape| shape.is(value) && shape.name.is_none()) else {
        return changed;
    };
    let Some(key) = shape.key else {
        // One without a name of its own: a text, a number, several fields.
        if shape.schema["type"] != "null" {
            let mut inner = field.with(shape.schema);
            // Under "Material: Name", not another "Material".
            inner.label = Some(shape.title.clone());
            changed |= inset(ui, &mut inner, |ui, inner| {
                if inner.schema["properties"].is_object() {
                    rows(ui, inner, value)
                } else {
                    show(ui, inner, value)
                }
            });
        }
        return changed;
    };
    let schema = &shape.schema["properties"][key];
    let mut whole = field.with(shape.schema);
    let mut inner = whole.part(key, schema);
    let slot = &mut value[key];
    if schema["properties"].is_object() && !crate::schema::is_color(schema) {
        changed |= inset(ui, &mut inner, |ui, inner| rows(ui, inner, slot));
    } else if schema["type"] != "null" {
        changed |= inset(ui, &mut inner, |ui, inner| show(ui, inner, slot));
    }
    changed
}

/// What a value that wasn't there starts as: the plainest its schema
/// allows, but with sizes that can be seen, those of what the entity shows.
pub fn start(schema: &Value, env: &Env) -> Value {
    let mut value = blank_there(schema);
    // A material has a file too, but not a model.
    let material = schema["properties"]["file"]["x-ponko-asset"] == "material";
    fit(&mut value, env.size, env.model.as_deref().filter(|_| !material));
    value
}

/// As [`blank`], but an optional value is there.
fn blank_there(schema: &Value) -> Value {
    optional(schema).map_or_else(|| blank(schema), blank)
}

/// Gives the sizes in `value` that are zero those of what the entity shows.
pub fn fit(value: &mut Value, size: [f32; 3], model: Option<&str>) {
    let Value::Object(map) = value else { return };
    let [w, h, d] = size;
    let zero = |value: Option<&Value>| match value {
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::Array(list)) => !list.is_empty() && list.iter().all(|n| n.as_f64() == Some(0.0)),
        _ => false,
    };
    let upright = map.contains_key("height");
    let radius = if upright { w.max(d) / 2.0 } else { w.max(h).max(d) / 2.0 };
    if zero(map.get("radius")) {
        map.insert("radius".into(), num(radius));
    }
    if zero(map.get("height")) {
        map.insert("height".into(), num(h));
    }
    for (key, sizes) in [("size", [w, h, d]), ("scale", [1.0; 3])] {
        let long = map.get(key).and_then(Value::as_array).map(Vec::len);
        if zero(map.get(key))
            && let Some(long @ 2..=3) = long
        {
            map.insert(key.into(), nums(&sizes[..long]));
        }
    }
    let counted = map.get("count").is_some_and(Value::is_number);
    if let Some(Value::Array(points)) = map.get_mut("points").filter(|_| counted) {
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for (point, (x, y)) in points.iter_mut().zip(corners) {
            *point = nums(&[x * w / 2.0, y * h / 2.0]);
        }
        map.insert("count".into(), json!(4));
    }
    if let (Some(Value::String(file)), Some(model)) = (map.get_mut("file"), model)
        && file.is_empty()
    {
        *file = model.to_string();
    }
    for inner in map.values_mut() {
        fit(inner, size, model);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::Kept;
    use crate::thumbnails::Thumbnails;

    #[test]
    fn plain_names_beside_shapes_with_values_are_choices_of_their_own() {
        let schema = json!({ "anyOf": [
            { "type": "string", "enum": ["Free", "Locked"] },
            { "type": "object", "properties": { "Limited": { "type": "object", "properties": { "radius": { "type": "number" } } } } },
            { "type": "string" },
        ] });
        let shapes = shapes_of(&schema);
        let titles: Vec<&str> = shapes.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Free", "Locked", "Limited", "Name"]);
        let is = |value: &Value| shapes.iter().position(|s| s.is(value));
        assert_eq!(is(&json!("Locked")), Some(1));
        assert_eq!(is(&json!({ "Limited": { "radius": 1 } })), Some(2));
        assert_eq!(is(&json!("mine")), Some(3));
        assert_eq!(is(&json!(4)), None);
    }

    #[test]
    fn a_new_shape_is_as_large_as_what_is_shown() {
        let (mut thumbnails, mut kept) = (Thumbnails::default(), Kept::default());
        let mut env = Env::new(None, None, &mut thumbnails, &mut kept);
        env.size = [40.0, 100.0, 0.0];
        let number = json!({ "type": "number" });
        let capsule = json!({ "type": "object", "properties": { "height": number, "radius": number } });
        assert_eq!(start(&capsule, &env), json!({ "height": 100.0, "radius": 20.0 }));
        let two = json!({ "type": "array", "items": number, "minItems": 2, "maxItems": 2 });
        let rect =
            json!({ "type": "object", "properties": { "Rect": { "type": "object", "properties": { "size": two } } } });
        assert_eq!(start(&rect, &env), json!({ "Rect": { "size": [40.0, 100.0] } }));
    }
}
