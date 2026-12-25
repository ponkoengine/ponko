//! Lists, which can be sorted, added to and taken from, and maps from
//! names to values. Of ten thousand rows only those in sight are made.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use eframe::egui::{
    self, Align, Align2, CursorIcon, EventFilter, Id, Key, Layout, Modifiers, Rect, RichText, Sense, Stroke, TextEdit,
    Ui, Vec2, pos2,
};
use serde_json::{Map, Value, json};

use super::choice::start;
use super::{Env, Field, FieldDef, field_text, inset, is_own, line, rows, show, show_value};
use crate::document::words;
use crate::many::{self, Ends, How, Row};
use crate::schema::{blank, guess, is_color};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 1,
        fits: |field, value| field.kind() == "array" || (field.kind().is_empty() && value.is_array()),
        own: true,
        show: list,
    }
}

inventory::submit! {
    FieldDef {
        priority: 3,
        fits: |field, _| field.kind() == "object" && field.schema["additionalProperties"].is_object() && !field.schema["properties"].is_object(),
        own: true,
        show: map,
    }
}

/// The name of the number that says how many of the list `name` count:
/// `points` and `count`, `wheels` and `wheel_count`.
pub fn count_of(schema: &Value, name: &str) -> Option<String> {
    let fields = schema["properties"].as_object()?;
    let list = &fields.get(name)?;
    if list["type"] != "array" || list["maxItems"].is_null() || list["minItems"] != list["maxItems"] {
        return None;
    }
    let own = format!("{}_count", name.strip_suffix('s')?);
    let whole = |key: &str| fields.get(key).is_some_and(|s| s["type"] == "integer");
    if whole(&own) {
        return Some(own);
    }
    (name == "points" && whole("count")).then(|| "count".into())
}

/// Whether field `name` is the number of another one's rows.
pub fn counts(schema: &Value, name: &str) -> bool {
    if !name.ends_with("count") {
        return false;
    }
    let fields = schema["properties"].as_object();
    fields.is_some_and(|fields| {
        fields
            .keys()
            .any(|list| count_of(schema, list).as_deref() == Some(name))
    })
}

/// Shows list `name` of `object`, of which only the first `count` rows are
/// used, as a list with that many.
pub fn counted(ui: &mut Ui, field: &mut Field, object: &mut Value, name: &str, count: &str) -> bool {
    let whole = object[name].as_array().cloned().unwrap_or_default();
    let used = object[count].as_u64().unwrap_or(0) as usize;
    let room = field.schema["maxItems"].as_u64().unwrap_or(0) as usize;
    let item = match field.schema["prefixItems"].get(0) {
        Some(item) => item,
        None => &field.schema["items"],
    };
    let mut schema = field.schema.clone();
    if let Some(schema) = schema.as_object_mut() {
        schema.remove("prefixItems");
        schema.remove("minItems");
        schema.insert("items".into(), item.clone());
    }
    let mut shown = Value::Array(whole.iter().take(used).cloned().collect());
    // Rows past the number that counts are there in the file, but not used.
    let beside = field.path.rsplit_once('.').map_or("", |(up, _)| up);
    let own = field.path.clone();
    field.env.mixed.count_by(&own, &many::join(beside, count), used);
    if !show(ui, &mut field.with(&schema), &mut shown) {
        return false;
    }
    if let Some(How::Row(row)) = field.env.how.get(&own).cloned() {
        let how = How::Counted {
            count: count.to_string(),
            row,
            blank: blank(item),
        };
        field.env.how.insert(own, how);
    }
    let mut new = shown.as_array().cloned().unwrap_or_default();
    new.truncate(room);
    let used = new.len();
    for i in used..room {
        // What the unused ones hold is nobody's business: as they were.
        new.push(whole.get(i).cloned().unwrap_or_else(|| blank(item)));
    }
    object[name] = Value::Array(new);
    object[count] = json!(used);
    true
}

fn item_schema<'s>(schema: &'s Value, i: usize, item: &Value) -> Cow<'s, Value> {
    match schema["prefixItems"].get(i) {
        Some(schema) => Cow::Borrowed(schema),
        None if schema["items"].as_object().is_some_and(|s| !s.is_empty()) => Cow::Borrowed(&schema["items"]),
        None => Cow::Owned(guess(item)),
    }
}

/// Whether rows can be added to and taken from it.
fn is_free(schema: &Value) -> bool {
    schema["prefixItems"].is_null() && (schema["maxItems"].is_null() || schema["minItems"] != schema["maxItems"])
}

/// What is open in a list, and how high that is.
#[derive(Clone, Default)]
struct State {
    open: BTreeSet<usize>,
    high: HashMap<usize, f32>,
}

/// What a row asks for.
#[derive(Clone, Copy, PartialEq)]
enum Do {
    Remove(usize),
    Double(usize),
    Move(usize, usize),
}

/// A row being dragged, and the list it is of.
#[derive(Clone, Copy)]
struct Carried(Id, usize);

/// "3 rows"; "2 – 5 rows" for lists that aren't as long.
fn rows_text(field: &Field, n: usize) -> String {
    match field.env.mixed.ends(&field.path) {
        Some(Ends { least, most }) if field.env.many > 1 => format!("{least} – {most} rows"),
        // Of maps only some have the same names.
        _ if field.kinds() || field.env.many > 1 && field.env.mixed.is(&field.path) => super::DIFFER.into(),
        _ => count_text(n),
    }
}

fn count_text(n: usize) -> String {
    match n {
        0 => "Empty".into(),
        1 => "1 row".into(),
        n if n >= 10_000 => format!("{},{:03} rows", n / 1000, n % 1000),
        n => format!("{n} rows"),
    }
}

/// The right side of a list's own line: how many, and one more.
fn head(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let count = value
        .as_array()
        .map_or_else(|| value.as_object().map_or(0, Map::len), Vec::len);
    let most = field.schema["maxItems"].as_u64().map_or(usize::MAX, |n| n as usize);
    let free = is_free(field.schema) && !field.fixed;
    let mut add = false;
    let size = Vec2::new(ui.available_width(), space::ROW);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        if free {
            let hint = if count < most {
                "Add one"
            } else {
                "It has room for no more"
            };
            let button = |ui: &mut Ui| widgets::icon_button(ui, icons::PLUS, false, hint);
            add = ui.add_enabled_ui(count < most, button).inner.clicked();
        }
        let rest = ui.available_rect_before_wrap();
        field_text(ui, rest, &rows_text(field, count), t.text_faint);
    });
    if !add {
        return false;
    }
    if field.schema["type"] == "object" {
        let map = match value {
            Value::Object(map) => map,
            other => {
                *other = json!({});
                let Value::Object(map) = other else { return false };
                map
            }
        };
        let free = (1..).map(|n| if n == 1 { "new".to_string() } else { format!("new {n}") });
        if let Some(name) = free.into_iter().find(|name| !map.contains_key(name)) {
            let new = start(&field.schema["additionalProperties"], field.env);
            if field.env.many > 1 {
                field.env.how.insert(many::join(&field.path, &name), How::Set);
            }
            map.insert(name, new);
        }
    } else {
        let new = value.as_array().and_then(|a| a.last()).cloned();
        let new = new.unwrap_or_else(|| start(&field.schema["items"], field.env));
        field.each(How::Row(Row::Add(new.clone())));
        match value {
            Value::Array(items) => items.push(new),
            other => *other = Value::Array(vec![new]),
        }
    }
    field.set_open(true);
    true
}

pub fn list(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let count = value.as_array().map_or(0, Vec::len);
    let open = field.is_open(count <= 8) && count > 0;
    let head = line(ui, field, value, Some(open), head);
    let mut changed = head.changed;
    let id = ui.scope_id().with("rows");
    if head.changed && value.as_array().map_or(0, Vec::len) > count {
        // The new one is what somebody wants to fill in.
        let mut state = ui.data(|d| d.get_temp::<State>(id)).unwrap_or_default();
        state.open.insert(count);
        ui.data_mut(|d| d.insert_temp(id, state));
    }
    if open && let Value::Array(items) = value {
        changed |= inset(ui, field, |ui, field| {
            if !is_free(field.schema) && items.len() <= 16 {
                named_rows(ui, field, items)
            } else {
                list_rows(ui, id, field, items)
            }
        });
    }
    changed
}

/// What the places of a list of fixed length are called.
fn place_name(field: &Field, i: usize) -> String {
    // The ways a body can move against another.
    const WAYS: [&str; 6] = ["Move X", "Move Y", "Move Z", "Turn X", "Turn Y", "Turn Z"];
    const FLAT_WAYS: [&str; 3] = ["Move along", "Move across", "Turn"];
    if let Some(name) = field.schema["x-ponko-names"][i].as_str() {
        return name.to_string();
    }
    let ways: &[&str] = match field.component.as_ref() {
        "Joint3D" => &WAYS,
        "Joint2D" => &FLAT_WAYS,
        _ => &[],
    };
    ways.get(i)
        .map_or_else(|| (i + 1).to_string(), |way| (*way).to_string())
}

/// The rows of a short list that always has the same number of them: each
/// is a field like any other.
fn named_rows(ui: &mut Ui, field: &mut Field, items: &mut [Value]) -> bool {
    let schema = field.schema;
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = space::S;
    for (i, item) in items.iter_mut().enumerate() {
        let name = place_name(field, i);
        let item_schema = item_schema(schema, i, item);
        let mut part = field.part(&(i + 1).to_string(), &item_schema);
        part.label = Some(name);
        changed |= show(ui, &mut part, item);
    }
    changed
}

fn list_rows(ui: &mut Ui, id: Id, field: &mut Field, items: &mut Vec<Value>) -> bool {
    let t = theme(ui);
    let schema = field.schema;
    let free = is_free(schema) && !field.fixed;
    let mut state = ui.data(|d| d.get_temp::<State>(id)).unwrap_or_default();
    let mut changed = false;
    let mut ask = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    let gap = space::S;
    let clip = ui.clip_rect().expand(40.0);
    let carried = ui
        .data(|d| d.get_temp::<Carried>(Id::unique("carried row")))
        .filter(|c| c.0 == id);
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let first = ui.cursor().top();
    let (mut skipped, mut top) = (0.0, first);
    let mut drop: Option<(usize, f32)> = None;
    let mut near = |at: usize, y: f32| {
        if carried.is_some()
            && let Some(p) = pointer
            && drop.is_none_or(|(_, best)| (p.y - y).abs() < (p.y - best).abs())
        {
            drop = Some((at, y));
        }
    };
    for (i, item) in items.iter_mut().enumerate() {
        if field.env.many > 1
            && field
                .env
                .mixed
                .is_absent(&many::join(&field.path, &(i + 1).to_string()))
        {
            break; // Only what all of them have can be changed in all.
        }
        let is_open = state.open.contains(&i);
        let high = if is_open {
            state.high.get(&i).copied()
        } else {
            Some(space::ROW + gap)
        };
        if let Some(high) = high.filter(|high| top + high < clip.top() || top > clip.bottom()) {
            skipped += high;
            top += high;
            continue;
        }
        if skipped > 0.0 {
            ui.add_space(skipped);
            skipped = 0.0;
        }
        near(i, top);
        let item_schema = item_schema(schema, i, item);
        let mut part = field.part(&(i + 1).to_string(), &item_schema);
        let shown = ui.push_id(i, |ui| row(ui, id, &mut part, i, item, free, is_open, &mut ask));
        let (row_changed, toggled) = shown.inner;
        changed |= row_changed;
        if toggled && !state.open.remove(&i) {
            state.open.insert(i);
        }
        ui.add_space(gap);
        let now = ui.cursor().top();
        if is_open {
            state.high.insert(i, now - top);
        }
        top = now;
        near(i + 1, top);
    }
    if skipped > 0.0 {
        ui.add_space(skipped);
    }
    if let Some(Carried(_, from)) = carried {
        ui.set_cursor_icon(CursorIcon::Grabbing);
        if let Some((to, y)) = drop {
            let y = y - gap / 2.0;
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(2.0, t.accent));
            if ui.input(|i| i.pointer.any_released()) {
                ask = Some(Do::Move(from, if to > from { to - 1 } else { to }));
            }
        }
        if !ui.input(|i| i.pointer.any_down()) || ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.data_mut(|d| d.remove::<Carried>(Id::unique("carried row")));
        }
    }
    if let Some(ask) = ask {
        field.each(How::Row(match ask {
            Do::Remove(at) => Row::Remove(at),
            Do::Double(at) => Row::Double(at),
            Do::Move(from, to) => Row::Move(from, to),
        }));
    }
    // Which rows are open goes with the rows.
    let moved: Option<Box<dyn Fn(usize) -> Option<usize>>> = match ask {
        Some(Do::Remove(at)) => {
            items.remove(at);
            Some(Box::new(move |i| match i.cmp(&at) {
                std::cmp::Ordering::Less => Some(i),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(i - 1),
            }))
        }
        Some(Do::Double(at)) => {
            items.insert(at + 1, items[at].clone());
            Some(Box::new(move |i| Some(if i > at { i + 1 } else { i })))
        }
        Some(Do::Move(from, to)) if from != to && to < items.len() => {
            let item = items.remove(from);
            items.insert(to, item);
            Some(Box::new(move |i| {
                Some(if i == from {
                    to
                } else if from < i && i <= to {
                    i - 1
                } else if to <= i && i < from {
                    i + 1
                } else {
                    i
                })
            }))
        }
        _ => None,
    };
    if let Some(moved) = moved {
        state.open = state.open.iter().filter_map(|&i| moved(i)).collect();
        state.high.clear();
        changed = true;
    }
    ui.data_mut(|d| d.insert_temp(id, state));
    changed
}

/// One row of a list; whether its value changed and whether it was opened
/// or closed.
#[expect(clippy::too_many_arguments, reason = "a row is all of these")]
fn row(
    ui: &mut Ui,
    list: Id,
    field: &mut Field,
    i: usize,
    value: &mut Value,
    free: bool,
    open: bool,
    ask: &mut Option<Do>,
) -> (bool, bool) {
    let t = theme(ui);
    let own = is_own(field, value);
    let (mut changed, mut toggled) = (false, false);
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if free {
            handle(ui, list, i, ask);
        }
        let end = if free { 22.0 } else { 0.0 };
        if own {
            let size = Vec2::new((ui.available_width() - end).max(20.0), space::ROW);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let text = summary(field.env, field.schema, value);
            let info = egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, &text);
            response.widget_info(|| info.clone());
            let hot = response.hovered() || response.has_focus();
            let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
            let at = |x: f32| pos2(rect.left() + x, rect.center().y);
            let small = theme::regular(size::SMALL - 1.0);
            let dim = if hot { t.text } else { t.text_faint };
            ui.painter().text(at(6.0), Align2::CENTER_CENTER, caret, small, dim);
            let inside = Rect::from_min_max(pos2(rect.left() + 16.0, rect.top()), rect.max);
            field_text(ui, inside, &text, if hot || open { t.text } else { t.text_dim });
            toggled = response.clicked();
        } else {
            // Its number, then the value in line with all others.
            let names = (field.env.column - ui.cursor().left() - space::S).clamp(18.0, 400.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(names, space::ROW), Sense::hover());
            field_text(ui, rect, &(i + 1).to_string(), t.text_faint);
            ui.add_space(space::S);
            let size = Vec2::new((ui.available_width() - end).max(30.0), space::ROW);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Min), |ui| {
                if field.fixed {
                    ui.disable();
                }
                ui.set_max_width(size.x);
                changed |= show_value(ui, field, value);
            });
        }
        if free && remove_button(ui, "Take this one out") {
            *ask = Some(Do::Remove(i));
        }
    });
    if free {
        row.response.container_context_menu(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (icon, name, on, what) in [
                (icons::COPY_SIMPLE, "Duplicate", true, Do::Double(i)),
                (icons::CARET_UP, "Move Up", i > 0, Do::Move(i, i.saturating_sub(1))),
                (icons::CARET_DOWN, "Move Down", true, Do::Move(i, i + 1)),
                (icons::TRASH, "Take Out", true, Do::Remove(i)),
            ] {
                if widgets::menu_item(ui, icon, name, None, on).clicked() {
                    *ask = Some(what);
                    ui.close();
                }
            }
        });
    }
    if own && open {
        ui.add_space(space::S);
        changed |= inset(ui, field, |ui, field| {
            ui.spacing_mut().item_spacing.y = space::S;
            if field.schema["properties"].is_object() || value.is_object() {
                rows(ui, field, value)
            } else {
                show(ui, field, value)
            }
        });
    }
    (changed, toggled)
}

/// The dots a row is dragged by. With the focus on them, the arrow keys
/// move it and Delete takes it out.
fn handle(ui: &mut Ui, list: Id, i: usize, ask: &mut Option<Do>) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(14.0, space::ROW), Sense::click_and_drag());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Row {}", i + 1));
    response.widget_info(|| info.clone());
    if response.drag_started() {
        ui.data_mut(|d| d.insert_temp(Id::unique("carried row"), Carried(list, i)));
    }
    if response.has_focus() {
        let keys = EventFilter {
            vertical_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, keys));
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::ArrowUp) && i > 0 {
            *ask = Some(Do::Move(i, i - 1));
        } else if pressed(Key::ArrowDown) {
            *ask = Some(Do::Move(i, i + 1));
        } else if pressed(Key::Delete) || pressed(Key::Backspace) {
            *ask = Some(Do::Remove(i));
        }
    }
    let color = match (response.has_focus(), response.hovered() || response.dragged()) {
        (true, _) => t.accent,
        (_, true) => t.text,
        _ => t.text_faint.gamma_multiply(0.7),
    };
    let font = theme::regular(size::BODY);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icons::DOTS_SIX_VERTICAL,
        font,
        color,
    );
    response
        .on_hover_cursor(CursorIcon::Grab)
        .on_hover_text("Drag to sort. Right click for more.");
}

fn remove_button(ui: &mut Ui, hint: &str) -> bool {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(22.0, space::ROW), Sense::CLICK);
    let color = if response.hovered() { t.text } else { t.text_faint };
    let font = theme::regular(size::SMALL);
    ui.painter().text(
        rect.center() + Vec2::new(2.0, 0.0),
        Align2::CENTER_CENTER,
        icons::X,
        font,
        color,
    );
    response.on_hover_text(hint).clicked()
}

/// A few words for a value that isn't open: its name, or the first of what
/// it has.
pub fn summary(env: &Env, schema: &Value, value: &Value) -> String {
    fn short(env: &Env, schema: &Value, value: &Value, depth: usize) -> Option<String> {
        let schema = super::optional(schema).unwrap_or(schema);
        let text = match value {
            Value::Null | Value::Bool(_) => return None,
            Value::Number(n) if schema["format"] == "entity" => env.doc?.label(n.as_u64()?),
            Value::Number(n) => super::number::short(n.as_f64()?),
            Value::String(text) if text.is_empty() => return None,
            Value::String(text) if schema["enum"].is_array() => words(text),
            Value::String(text) => text.rsplit('/').next().unwrap_or(text).to_string(),
            Value::Array(items) if items.len() <= 4 && depth < 3 => {
                let parts: Vec<String> = items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| short(env, &item_schema(schema, i, item), item, depth + 1))
                    .collect();
                if parts.is_empty() {
                    return None;
                }
                let parts = parts.join(", ");
                if depth == 0 { parts } else { format!("({parts})") }
            }
            Value::Array(items) => count_text(items.len()).to_lowercase(),
            Value::Object(_) if is_color(schema) => return None,
            Value::Object(map) => {
                let named = ["name", "title", "id"].iter().find_map(|key| map.get(*key)?.as_str());
                if let Some(name) = named.filter(|name| !name.is_empty()) {
                    return Some(name.to_string());
                }
                // The light of an hour of the day.
                if let Some(hour) = map.get("hour").and_then(Value::as_f64) {
                    let minutes = (hour * 60.0).round();
                    return Some(format!("{:02}:{:02}", (minutes / 60.0).floor(), minutes % 60.0));
                }
                // Enums: `{ "Circle": { .. } }`.
                if map.len() == 1
                    && let Some((key, inner)) = map.iter().next()
                    && inner.is_object()
                {
                    return Some(words(key));
                }
                let part = |key: &String, value: &Value| {
                    let schema = &schema["properties"][key.as_str()];
                    let text = short(env, schema, value, depth + 1)?;
                    Some(if value.is_string() || schema["format"] == "entity" {
                        text
                    } else {
                        format!("{} {text}", words(key).to_lowercase())
                    })
                };
                let texts = map.iter().filter(|(_, v)| v.is_string());
                let rest = map.iter().filter(|(_, v)| !v.is_string());
                return texts.chain(rest).find_map(|(key, value)| part(key, value));
            }
        };
        Some(text)
    }
    short(env, schema, value, 0).unwrap_or_else(|| "…".into())
}

/// A map from names to values of one kind.
fn map(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let count = value.as_object().map_or(0, Map::len);
    let open = field.is_open(count <= 8) && count > 0;
    let mut changed = line(ui, field, value, Some(open), head).changed;
    let Some(entries) = value.as_object_mut().filter(|_| open) else {
        return changed;
    };
    let schema = &field.schema["additionalProperties"];
    let mut rename: Option<(String, String)> = None;
    let mut gone = None;
    changed |= inset(ui, field, |ui, field| {
        let t = theme(ui);
        let mut changed = false;
        let taken: Vec<String> = entries.keys().cloned().collect();
        for (key, value) in entries.iter_mut() {
            if field.env.many > 1 && field.env.mixed.is_absent(&many::join(&field.path, key)) {
                continue;
            }
            ui.push_id(key, |ui| {
                let mut part = field.part(key, schema);
                let own = is_own(&part, value);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let left = ui.cursor().left();
                    let end = if part.fixed { 0.0 } else { 22.0 };
                    let names = if own {
                        ui.available_width() - end
                    } else {
                        part.env.column - left - space::S
                    };
                    let id = ui.scope_id().with("key");
                    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| key.clone());
                    let clash = text.is_empty() || (text != *key && taken.contains(&text));
                    let edit = TextEdit::singleline(&mut text)
                        .desired_width(names.max(40.0))
                        .min_size(Vec2::new(0.0, space::ROW))
                        .margin(egui::Margin::symmetric(6, 0))
                        .align(Align2::LEFT_CENTER)
                        .text_color(if clash { t.error } else { t.text })
                        .interactive(!part.fixed)
                        .event_filter(super::text::KEYS);
                    let edit = ui.add(edit);
                    if super::text::escaped(ui, &edit) {
                        ui.data_mut(|d| d.remove::<String>(id));
                    } else if edit.lost_focus() {
                        ui.data_mut(|d| d.remove::<String>(id));
                        if !clash && text != *key {
                            rename = Some((key.clone(), text));
                        }
                    } else if edit.changed() {
                        ui.data_mut(|d| d.insert_temp(id, text));
                    }
                    if clash {
                        edit.on_hover_text("Another one has this name already");
                    }
                    if !own {
                        ui.add_space(space::S);
                        let size = Vec2::new((ui.available_width() - end).max(30.0), space::ROW);
                        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Min), |ui| {
                            ui.set_max_width(size.x);
                            changed |= show_value(ui, &mut part, value);
                        });
                    }
                    if !part.fixed && remove_button(ui, "Take this one out") {
                        gone = Some(key.clone());
                    }
                });
                if own {
                    changed |= inset(ui, &mut part, |ui, part| {
                        if part.schema["properties"].is_object() {
                            rows(ui, part, value)
                        } else {
                            show(ui, part, value)
                        }
                    });
                }
            });
        }
        if entries.is_empty() {
            ui.label(RichText::new("Empty").color(t.text_faint));
        }
        changed
    });
    let change = gone
        .map(|key| (key, None))
        .or(rename.map(|(from, to)| (from, Some(to))));
    if let Some((from, to)) = change
        && let Some(value) = entries.remove(&from)
    {
        if let Some(to) = &to {
            entries.insert(to.clone(), value);
        }
        field.each(How::Key { from, to });
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::Kept;
    use crate::thumbnails::Thumbnails;

    #[test]
    fn a_row_is_called_after_what_is_in_it() {
        let (mut thumbnails, mut kept) = (Thumbnails::default(), Kept::default());
        let env = Env::new(None, None, &mut thumbnails, &mut kept);
        let say = |value: Value| summary(&env, &guess(&value), &value);
        assert_eq!(say(json!({ "amount": 3, "name": "Gold" })), "Gold");
        assert_eq!(say(json!({ "amount": 3, "file": "a/coin.png" })), "coin.png");
        assert_eq!(say(json!({ "amount": 3.5 })), "amount 3.5");
        assert_eq!(say(json!([[0, 1], [2, 3]])), "(0, 1), (2, 3)");
        assert_eq!(say(json!({ "Circle": { "radius": 1 } })), "Circle");
        assert_eq!(say(json!({})), "…");
    }

    #[test]
    fn the_number_of_a_list_is_found_beside_it() {
        let list = json!({ "type": "array", "minItems": 8, "maxItems": 8 });
        let schema = json!({ "properties": {
            "wheels": list, "wheel_count": { "type": "integer" },
            "points": list, "count": { "type": "integer" },
            "spare": list,
        } });
        assert_eq!(count_of(&schema, "wheels").as_deref(), Some("wheel_count"));
        assert_eq!(count_of(&schema, "points").as_deref(), Some("count"));
        assert_eq!(count_of(&schema, "spare"), None);
        assert!(counts(&schema, "count") && !counts(&schema, "wheels"));
    }
}
