//! What a menu changes in a small window, on an upright phone, for a finger
//! or a controller: the rules in its `"when"`. While one is chosen, the page,
//! the hierarchy and the inspector show the menu as it is with the rule, and
//! whatever is changed goes into the rule and leaves the rest alone.

use eframe::egui::{self, Popup, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};

use super::frames::Screen;
use super::tree::{self, Path};
use super::{canvas, state};
use crate::document::words;
use crate::editor::Editor;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// A condition: its key, how it is said, and its first value.
struct Condition {
    key: &'static str,
    /// Before a number, or alone.
    says: &'static str,
    /// The same for `false`.
    not: &'static str,
    /// The usual number; `None` for one that is true or false.
    size: Option<f32>,
    /// What a new rule with it is called.
    new: &'static str,
}

const CONDITIONS: [Condition; 6] = [
    Condition {
        key: "narrower_than",
        says: "Narrower than",
        not: "",
        size: Some(600.0),
        new: "For a Narrow Window",
    },
    Condition {
        key: "wider_than",
        says: "At least as wide as",
        not: "",
        size: Some(1600.0),
        new: "For a Wide Window",
    },
    Condition {
        key: "shorter_than",
        says: "Lower than",
        not: "",
        size: Some(500.0),
        new: "For a Low Window",
    },
    Condition {
        key: "upright",
        says: "Upright",
        not: "Not upright",
        size: None,
        new: "For an Upright Screen",
    },
    Condition {
        key: "touch",
        says: "With fingers",
        not: "Without fingers",
        size: None,
        new: "For Fingers",
    },
    Condition {
        key: "controller",
        says: "With a controller",
        not: "Without a controller",
        size: None,
        new: "For a Controller",
    },
];

/// The rules of a menu.
pub fn all(json: &Value) -> &[Value] {
    json["when"].as_array().map_or(&[], Vec::as_slice)
}

/// What a rule is called: when it applies.
pub fn title(rule: &Value) -> String {
    let said = |c: &Condition| {
        let value = &rule[c.key];
        match (c.size, value.as_f64(), value.as_bool()) {
            (Some(_), Some(n), _) => Some(format!("{} {}", c.says, tree::number(n as f32))),
            (None, _, Some(true)) => Some(c.says.to_string()),
            (None, _, Some(false)) => Some(c.not.to_string()),
            _ => None,
        }
    };
    let all: Vec<String> = CONDITIONS.iter().filter_map(said).collect();
    match all.split_first() {
        Some((first, rest)) => rest
            .iter()
            .fold(first.clone(), |all, one| format!("{all}, {}", one.to_lowercase())),
        None => "Never".to_string(),
    }
}

/// Whether a rule applies on `screen` for this device.
pub fn applies(rule: &Value, size: [f32; 2], touch: bool, controller: bool) -> bool {
    let mut some = false;
    CONDITIONS.iter().all(|c| {
        let value = &rule[c.key];
        if value.is_null() {
            return true;
        }
        some = true;
        let n = value.as_f64().unwrap_or(0.0) as f32;
        let is = |now: bool| value.as_bool() == Some(now);
        match c.key {
            "narrower_than" => size[0] < n,
            "wider_than" => size[0] >= n,
            "shorter_than" => size[1] < n,
            "upright" => is(size[1] > size[0]),
            "touch" => is(touch),
            _ => is(controller),
        }
    }) && some
}

/// The first of `screens` that `rule` applies on, or a size for one.
pub fn screen_for(rule: &Value, screens: &[Screen], text: f32) -> Result<&'static str, [f32; 2]> {
    let fits = |s: &&Screen| {
        let size = s.size.map(|n| n / text);
        applies(rule, size, rule["touch"] == true, rule["controller"] == true)
    };
    // The person's own is changed only if none of the usual ones will do.
    let usual = screens.iter().filter(|s| s.name != super::frames::OWN);
    // For fingers on a phone rather than in a small window.
    let touched = usual.clone().filter(|s| s.touch == (rule["touch"] == true));
    if let Some(screen) = touched.chain(usual).find(fits) {
        return Ok(screen.name);
    }
    let number = |key: &str| rule[key].as_f64().map(|n| n as f32 * text);
    let wide = match (number("narrower_than"), number("wider_than")) {
        (Some(n), _) => (n - 20.0).max(100.0),
        (_, Some(n)) => n + 20.0,
        _ => 1280.0,
    };
    let mut high = number("shorter_than").map_or(wide * 0.625, |n| (n - 20.0).max(100.0));
    if rule["upright"] == true {
        high = high.max(wide * 1.6);
    }
    Err([wide.round(), high.round()])
}

/// The menu as it is with rule `at`: what every part of the editor shows
/// while that is chosen.
pub fn shown(json: &Value, at: usize) -> Value {
    let mut out = json.clone();
    let changes = json["when"][at]["change"].as_object();
    for (name, keys) in changes.into_iter().flatten() {
        let Some(keys) = keys.as_object() else { continue };
        let found = path_of(&out, name).and_then(|path| tree::node_mut(&mut out, &path));
        if let Some(node) = found {
            lay_over(node, keys);
            continue;
        }
        // Something in a part: as if the menu changed it there.
        if let Some((part, inner)) = name.split_once('/')
            && let Some(path) = path_of(&out, part)
            && let Some(node) = tree::node_mut(&mut out, &path)
            && node["kind"] == "part"
        {
            let mut now = node["change"][inner].clone();
            if !now.is_object() {
                now = json!({});
            }
            lay_over(&mut now, keys);
            if !node["change"].is_object() {
                node["change"] = json!({});
            }
            node["change"][inner] = now;
        }
    }
    out
}

fn path_of(json: &Value, name: &str) -> Option<Path> {
    let mut found = None;
    tree::each(json, &mut |path, node| {
        if found.is_none() && node["name"] == name {
            found = Some(path.to_vec());
        }
    });
    found
}

/// Puts `keys` over `node`, as the engine does.
fn lay_over(node: &mut Value, keys: &Map<String, Value>) {
    let Some(node) = node.as_object_mut() else { return };
    for (key, value) in keys {
        match (key.as_str(), value) {
            ("layout", Value::Object(layout)) => {
                let own = node.entry("layout").or_insert_with(|| json!({}));
                for (key, value) in layout {
                    own[key] = value.clone();
                }
                continue;
            }
            ("text", Value::String(_)) => drop(node.remove("text_key")),
            ("text_key", Value::String(_)) => drop(node.remove("text")),
            _ => {}
        }
        node.insert(key.clone(), value.clone());
    }
}

/// Keys of a node that a rule can't have.
const FIXED: [&str; 7] = ["kind", "name", "children", "file", "row", "set", "change"];

/// `base` with rule `at` saying what turns `view`, which is `base` with that
/// rule, into `new`. Says why if a rule can't.
pub fn store(base: &Value, at: usize, view: &Value, new: &Value) -> Result<Value, String> {
    let mut out = base.clone();
    // What isn't about a node is the same everywhere.
    if let (Some(out), Some(new)) = (out.as_object_mut(), new.as_object()) {
        out.retain(|key, _| new.contains_key(key));
        for (key, value) in new.iter().filter(|(key, _)| !matches!(key.as_str(), "root" | "when")) {
            out.insert(key.clone(), value.clone());
        }
    }
    let shape = |json: &Value| {
        let mut all: Vec<(Path, Value)> = Vec::new();
        tree::each(json, &mut |path, node| all.push((path.to_vec(), node["name"].clone())));
        all
    };
    let paths = shape(new);
    if shape(view) != paths {
        return Err("A rule changes what is there. To add, move, name or delete, go back to Always".into());
    }
    for (path, _) in paths {
        let (Some(was), Some(now)) = (tree::node(view, &path), tree::node(new, &path)) else {
            continue;
        };
        if own_keys(was) == own_keys(now) {
            continue;
        }
        node_into(&mut out, at, &path, was, now)?;
    }
    Ok(out)
}

fn own_keys(node: &Value) -> Vec<(&String, &Value)> {
    let keys = node.as_object().into_iter().flatten();
    keys.filter(|(key, _)| *key != "children").collect()
}

/// Writes how `now` differs from `was` into rule `at` for the node at `path`.
fn node_into(out: &mut Value, at: usize, path: &[usize], was: &Value, now: &Value) -> Result<(), String> {
    let name = named(out, path);
    let base = tree::node(out, path).cloned().unwrap_or_default();
    let mut keys: Vec<&String> = was
        .as_object()
        .into_iter()
        .chain(now.as_object())
        .flatten()
        .map(|k| k.0)
        .collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let (before, after) = (&was[key.as_str()], &now[key.as_str()]);
        if key == "children" || before == after {
            continue;
        }
        match key.as_str() {
            // A row that goes down is a column, and stays a row that does.
            "kind" => {
                let flow = after.clone();
                let plain = matches!(after.as_str(), Some("row" | "column" | "grid"));
                if !plain {
                    return Err("A rule can't make another kind of thing of it".into());
                }
                let flow = if base["kind"] == flow { Value::Null } else { flow };
                say(out, at, &name, "layout", Some("flow"), &base, flow);
            }
            "layout" => {
                let both = before.as_object().into_iter().chain(after.as_object()).flatten();
                let mut inner: Vec<&String> = both.map(|k| k.0).collect();
                inner.sort();
                inner.dedup();
                for key in inner {
                    let (before, after) = (&before[key.as_str()], &after[key.as_str()]);
                    let turned = key == "flow" && was["kind"] != now["kind"];
                    if before != after && !turned {
                        say(out, at, &name, "layout", Some(key), &base, after.clone());
                    }
                }
            }
            "change" => {
                let both = before.as_object().into_iter().chain(after.as_object()).flatten();
                for inner in both.map(|k| k.0).collect::<std::collections::BTreeSet<_>>() {
                    let (before, after) = (&before[inner.as_str()], &after[inner.as_str()]);
                    let of = base["change"][inner.as_str()].clone();
                    let whole = format!("{name}/{inner}");
                    let keys = before.as_object().into_iter().chain(after.as_object()).flatten();
                    for key in keys.map(|k| k.0).collect::<std::collections::BTreeSet<_>>() {
                        if before[key.as_str()] != after[key.as_str()] {
                            say(out, at, &whole, key, None, &of, after[key.as_str()].clone());
                        }
                    }
                }
            }
            key if FIXED.contains(&key) => {
                return Err(format!(
                    "\u{201c}{}\u{201d} is the same on every screen. Go back to Always to change it",
                    words(key)
                ));
            }
            key => say(out, at, &name, key, None, &base, after.clone()),
        }
    }
    Ok(())
}

/// The name of the node at `path`, which gets one if it has none: a rule
/// finds it by that.
fn named(json: &mut Value, path: &[usize]) -> String {
    let taken = tree::names(json);
    let Some(node) = tree::node(json, path) else {
        return String::new();
    };
    if let Some(name) = node["name"].as_str().filter(|name| !name.is_empty()) {
        return name.to_string();
    }
    let mut wish = tree::name_of_text(node["text"].as_str().unwrap_or(""));
    if wish.is_empty() {
        wish = tree::kind(node).to_string();
    }
    let name = tree::free(&wish, &taken);
    tree::set(json, path, "name", Some(json!(name)));
    name
}

/// Has rule `at` give `key` (`inner` of it) of node `name` this value.
/// Nothing is said if that is what `base` has anyway.
fn say(json: &mut Value, at: usize, name: &str, key: &str, inner: Option<&str>, base: &Value, value: Value) {
    let usual = match inner {
        Some(inner) => &base[key][inner],
        None => &base[key],
    };
    let same = *usual == value;
    if !json["when"][at]["change"].is_object() {
        json["when"][at]["change"] = json!({});
    }
    let Some(changes) = json["when"][at]["change"].as_object_mut() else {
        return;
    };
    let node = changes.entry(name.to_string()).or_insert_with(|| json!({}));
    let place = match inner {
        Some(_) => {
            if !node[key].is_object() {
                node[key] = json!({});
            }
            &mut node[key]
        }
        None => &mut *node,
    };
    if let Some(place) = place.as_object_mut() {
        let key = inner.unwrap_or(key);
        if same {
            place.remove(key);
        } else {
            place.insert(key.to_string(), value);
        }
    }
    let empty = |value: &Value| value.as_object().is_some_and(Map::is_empty);
    if inner.is_some() && empty(&node[key]) {
        node.as_object_mut().map(|node| node.remove(key));
    }
    if empty(node) {
        changes.remove(name);
    }
}

/// The rules that say `key` (`layout.width`) of node `name`; any key with
/// none.
pub fn that_change(json: &Value, name: &str, key: Option<&str>) -> Vec<usize> {
    let says = |rule: &Value| {
        let change = &rule["change"][name];
        match key.map(|key| key.split_once('.').map_or((key, None), |(a, b)| (a, Some(b)))) {
            None => change.is_object(),
            Some((key, None)) => change.get(key).is_some(),
            Some((key, Some(inner))) => change.get(key).is_some_and(|l| l.get(inner).is_some()),
        }
    };
    let rules = all(json).iter().enumerate();
    rules.filter(|(_, rule)| says(rule)).map(|(i, _)| i).collect()
}

/// What rule `at` changes, one line each: the node, what of it, and its name
/// and key.
fn lines(json: &Value, at: usize) -> Vec<(String, String, String, String)> {
    let mut all = Vec::new();
    for (name, keys) in json["when"][at]["change"].as_object().into_iter().flatten() {
        let node = path_of(json, name).and_then(|path| tree::node(json, &path));
        let title = node.map_or_else(|| words(name), |node| words(&tree::title(node)));
        for (key, value) in keys.as_object().into_iter().flatten() {
            let inner = value.as_object().filter(|_| key == "layout");
            let keys: Vec<String> = match inner {
                Some(layout) => layout.keys().map(|key| format!("layout.{key}")).collect(),
                None => vec![key.clone()],
            };
            for key in keys {
                all.push((title.clone(), super::inspect::label(&key), name.clone(), key));
            }
        }
    }
    all
}

// The page --------------------------------------------------------------

/// Changes the rules of menu `name` themselves.
fn edit(editor: &mut Editor, name: &str, label: &str, joins: Option<u64>, change: impl FnOnce(&mut Vec<Value>)) {
    let Ok(sheet) = editor.sheet(name) else { return };
    let mut json = sheet.value().clone();
    let mut rules = all(&json).to_vec();
    change(&mut rules);
    if rules.is_empty() {
        json.as_object_mut().map(|json| json.remove("when"));
    } else {
        json["when"] = Value::Array(rules);
    }
    if json != *sheet.value() {
        sheet.edit(label, joins, json);
        editor.ctx.request_repaint();
    }
}

/// Takes back what rule `at` says of `key` of node `name`.
pub fn take_back(editor: &mut Editor, name: &str, at: usize, node: &str, key: &str) {
    let Ok(sheet) = editor.sheet(name) else { return };
    let mut json = sheet.value().clone();
    let (outer, inner) = key.split_once('.').map_or((key, None), |(a, b)| (a, Some(b)));
    // As if it were what it is anyway.
    say(&mut json, at, node, outer, inner, &Value::Null, Value::Null);
    let label = format!("{} as Always", super::inspect::label(key));
    if json != *sheet.value() {
        sheet.edit(&label, None, json);
        editor.ctx.request_repaint();
    }
}

/// The button that says where changes go, with all rules and new ones.
/// Whether another one was chosen.
pub fn button(ui: &mut Ui, editor: &mut Editor, name: &str) -> bool {
    let Ok(sheet) = editor.sheet(name) else { return false };
    let rules = all(sheet.value()).to_vec();
    let now = state(editor, name).rule;
    let title_of = |at: Option<usize>| at.and_then(|at| rules.get(at)).map_or("Always".into(), title);
    let icon = icons::ARROWS_OUT_LINE_HORIZONTAL;
    let text = format!("{icon}  {}  {}", title_of(now), icons::CARET_DOWN);
    let button = ui.selectable_label(now.is_some(), text);
    let button = button.on_hover_text(
        "Where changes go: into the menu, or into a rule for small windows, upright screens, fingers or a controller",
    );
    let mut picked = None;
    Popup::menu(&button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let check = |on: bool| if on { icons::CHECK } else { "" };
        if widgets::menu_item(ui, check(now.is_none()), "Always", None, true).clicked() {
            picked = Some(None);
        }
        for (i, rule) in rules.iter().enumerate() {
            if widgets::menu_item(ui, check(now == Some(i)), &title(rule), None, true).clicked() {
                picked = Some(Some(i));
            }
        }
        ui.separator();
        let t = theme(ui);
        ui.horizontal(|ui| {
            ui.add_space(space::M);
            ui.label(RichText::new("New Rule").size(size::SMALL).color(t.text_dim));
        });
        for condition in &CONDITIONS {
            if widgets::menu_item(ui, icons::PLUS, condition.new, None, true).clicked() {
                let value = first_value(condition);
                edit(editor, name, "New Rule", None, |rules| {
                    rules.push(json!({ (condition.key): value, "change": {} }));
                });
                picked = Some(Some(rules.len()));
            }
        }
    });
    let Some(rule) = picked else { return false };
    state(editor, name).rule = rule;
    true
}

fn first_value(condition: &Condition) -> Value {
    condition.size.map_or(json!(true), tree::number)
}

/// The bar over the page while a rule is chosen: when it applies, what it
/// changes. Whether its conditions are others now.
pub fn bar(ui: &mut Ui, editor: &mut Editor, name: &str) -> bool {
    let Some(at) = state(editor, name).rule else {
        return false;
    };
    let Ok(sheet) = editor.sheet(name) else { return false };
    let json = sheet.value().clone();
    let Some(rule) = all(&json).get(at).cloned() else {
        return false;
    };
    let t = theme(ui);
    let whole = ui.available_rect_before_wrap();
    let (rect, _) = ui.allocate_exact_size(vec2(whole.width(), 36.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, t.base);
    ui.painter().rect_filled(rect, 0.0, t.guide.gamma_multiply(0.22));
    let line = Rect::from_min_max(rect.left_bottom() - vec2(0.0, 2.0), rect.right_bottom());
    ui.painter().rect_filled(line, 0.0, t.guide);
    let inner = rect.shrink2(vec2(12.0, 3.0));
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout).id_salt("rule"));
    let ui = &mut bar;
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    ui.spacing_mut().item_spacing.x = space::S;
    let mut new = rule.clone();
    let mut step = None;
    let mut gone = None;
    ui.label(RichText::new("Changes count only when").font(theme::medium(size::BODY)));
    let said = CONDITIONS.iter().filter(|c| !rule[c.key].is_null());
    let count = said.clone().count();
    for (i, condition) in said.enumerate() {
        if i > 0 {
            ui.label(RichText::new("and").color(t.text_dim));
        }
        match (condition.size, rule[condition.key].as_f64()) {
            (Some(_), n) => {
                ui.label(condition.says.to_lowercase());
                let mut n = n.unwrap_or(0.0) as f32;
                let field = egui::DragValue::new(&mut n)
                    .range(0.0..=8000.0)
                    .max_decimals(0)
                    .speed(2.0);
                let field = ui
                    .add(field)
                    .on_hover_text("In points, after the player's size for the text");
                if field.changed() {
                    new[condition.key] = tree::number(n);
                    step = Some(field.id.value());
                }
            }
            _ => {
                let on = rule[condition.key] == true;
                let text = if on { condition.says } else { condition.not };
                let button = widgets::small_button(ui, &text.to_lowercase());
                if button.on_hover_text("Click for the opposite").clicked() {
                    new[condition.key] = json!(!on);
                }
            }
        }
        if count > 1 && widgets::icon_button(ui, icons::X, false, "Without this").clicked() {
            gone = Some(condition.key);
        }
    }
    let more = widgets::icon_button(ui, icons::PLUS, false, "Something else that must be so too");
    Popup::menu(&more).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for condition in CONDITIONS.iter().filter(|c| rule[c.key].is_null()) {
            let text = format!("And {}", condition.says.to_lowercase());
            if widgets::menu_item(ui, "", &text, None, true).clicked() {
                new[condition.key] = first_value(condition);
            }
        }
    });
    if let Some(key) = gone {
        new.as_object_mut().map(|rule| rule.remove(key));
    }
    let mut close = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        close = widgets::small_button(ui, "Done")
            .on_hover_text("Changes go into the menu itself again   Escape")
            .clicked();
        if widgets::icon_button(ui, icons::TRASH, false, "Delete this rule").clicked() {
            edit(editor, name, "Delete Rule", None, |rules| drop(rules.remove(at)));
            close = true;
        }
        if all(&json).len() > 1 {
            order(ui, editor, name, at, all(&json).len());
        }
        changes(ui, editor, name, &json, at);
    });
    if close {
        state(editor, name).rule = None;
        return true;
    }
    let other = new != rule;
    if other {
        edit(editor, name, "Change When", step, |rules| {
            if let Some(rule) = rules.get_mut(at) {
                *rule = new;
            }
        });
    }
    other
}

/// Buttons for its place among the others: of two that say the same, the
/// later one counts.
fn order(ui: &mut Ui, editor: &mut Editor, name: &str, at: usize, count: usize) {
    for (to, icon, hint) in [
        (at + 1, icons::ARROW_DOWN, "After the next rule: later ones win"),
        (at.wrapping_sub(1), icons::ARROW_UP, "Before the rule above it"),
    ] {
        let free = to < count;
        let button = ui.add_enabled_ui(free, |ui| widgets::icon_button(ui, icon, false, hint));
        if button.inner.clicked() {
            edit(editor, name, "Move Rule", None, |rules| rules.swap(at, to));
            state(editor, name).rule = Some(to);
        }
    }
}

/// How much the rule changes, and all of it on demand.
fn changes(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value, at: usize) {
    let lines = lines(json, at);
    let text = match lines.len() {
        0 => {
            let text = RichText::new("Nothing is changed yet").color(theme(ui).text_dim);
            ui.add(egui::Label::new(text).truncate());
            return;
        }
        1 => "1 change".to_string(),
        n => format!("{n} changes"),
    };
    let button = widgets::small_button(ui, &format!("{text}  {}", icons::CARET_DOWN));
    let popup = Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    popup.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_width(260.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (node, what, id, key) in &lines {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), space::ROW), Sense::hover());
                let line = ui.interact(rect, ui.scope_id().with((id, key)), Sense::click());
                let t = theme(ui);
                if line.contains_pointer() {
                    ui.painter().rect_filled(rect, space::ROUND as f32, t.hover);
                }
                let at_left = rect.left_center() + vec2(space::S, 0.0);
                let font = theme::regular(size::BODY);
                let first = ui
                    .painter()
                    .text(at_left, egui::Align2::LEFT_CENTER, node, font.clone(), t.text);
                let next = pos2(first.right() + 8.0, rect.center().y);
                ui.painter()
                    .text(next, egui::Align2::LEFT_CENTER, what, font, t.text_dim);
                let corner = Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), Vec2::splat(22.0));
                let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner).id_salt((id, key, "x")));
                if widgets::icon_button(&mut corner, icons::X, false, "As always").clicked() {
                    take_back(editor, name, at, id, key);
                } else if line.clicked() {
                    let part = id.split('/').next().unwrap_or(id);
                    if let Some(path) = path_of(json, part) {
                        state(editor, name).pick(path);
                    }
                }
            }
        });
    });
}

/// The mark of a value that a rule changes, at the left of a line that began
/// at `top`, like that of what a prefab's instance changes. What a click on
/// it asks for: the rule.
pub fn mark(ui: &Ui, top: f32, left: f32, id: &str, hint: &str) -> bool {
    let t = theme(ui);
    let place = Rect::from_min_size(pos2(left - 5.0, top), vec2(8.0, space::ROW));
    let response = ui.interact(place, ui.scope_id().with(("rule mark", id)), Sense::click());
    let wide = if response.hovered() { 5.0 } else { 3.0 };
    let line = Rect::from_min_size(pos2(left - 4.0, top + 2.0), vec2(wide, space::ROW - 4.0));
    ui.painter().rect_filled(line, 1.5, t.guide);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked()
}

/// The rules that apply to a picture of the menu, in a word.
pub fn on(json: &Value, size: [f32; 2], touch: bool, controller: bool) -> Option<String> {
    let all: Vec<String> = all(json)
        .iter()
        .filter(|rule| applies(rule, size, touch, controller))
        .map(title)
        .collect();
    (!all.is_empty()).then(|| all.join(" + "))
}

/// Says over the picture that the chosen rule doesn't apply on this screen.
pub fn elsewhere(ui: &Ui, whole: Rect) {
    let t = theme(ui);
    let at = pos2(whole.center().x, whole.top() + 18.0);
    canvas::label(ui.painter(), &t, at, "This screen doesn't show the rule", t.guide);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Value {
        json!({ "format": "ponko-ui", "version": 1,
            "when": [{ "narrower_than": 600, "change": { "goods": { "layout": { "columns": 1 } } } }],
            "root": { "kind": "row", "children": [
                { "kind": "grid", "name": "goods", "layout": { "columns": 3, "gap": 8 } },
                { "kind": "button", "text": "Buy it" },
                { "kind": "part", "name": "potion", "file": "ui/card.json" } ] } })
    }

    fn put(json: &Value, path: &[usize], key: &str, value: Option<Value>) -> Result<Value, String> {
        let view = shown(json, 0);
        let mut new = view.clone();
        tree::set(&mut new, path, key, value);
        store(json, 0, &view, &new)
    }

    #[test]
    fn what_is_changed_goes_into_the_rule_and_leaves_the_rest_alone() {
        let json = menu();
        assert_eq!(shown(&json, 0)["root"]["children"][0]["layout"]["columns"], 1);
        let new = put(&json, &[0], "layout.gap", Some(json!(2))).unwrap();
        assert_eq!(new["root"], json["root"]);
        assert_eq!(
            new["when"][0]["change"]["goods"],
            json!({ "layout": { "columns": 1, "gap": 2 } })
        );
        // Back to what it is anyway: nothing is said.
        let new = put(&new, &[0], "layout.gap", Some(json!(8))).unwrap();
        assert_eq!(new, json);
        // What the menu says and the rule doesn't.
        let new = put(&json, &[0], "layout.gap", None).unwrap();
        assert_eq!(new["when"][0]["change"]["goods"]["layout"]["gap"], Value::Null);
        assert!(new["when"][0]["change"]["goods"]["layout"].get("gap").is_some());
        // The engine reads what was written.
        let text = crate::json::write(&new);
        assert!(ponko::ui::UiFile::parse(&text).unwrap().problems().is_empty(), "{text}");
    }

    #[test]
    fn a_node_without_a_name_gets_one_for_its_rule() {
        let new = put(&menu(), &[1], "shown", Some(json!(false))).unwrap();
        assert_eq!(new["root"]["children"][1]["name"], "buy_it");
        assert_eq!(new["when"][0]["change"]["buy_it"], json!({ "shown": false }));
    }

    #[test]
    fn a_row_goes_down_in_a_rule_and_nothing_is_added() {
        let new = put(&menu(), &[], "kind", Some(json!("column"))).unwrap();
        assert_eq!(new["root"]["kind"], "row");
        assert_eq!(
            new["when"][0]["change"]["row"],
            json!({ "layout": { "flow": "column" } })
        );
        let (json, view) = (menu(), shown(&menu(), 0));
        let mut more = view.clone();
        tree::insert(&mut more, &[], 0, json!({ "kind": "label" }));
        assert!(store(&json, 0, &view, &more).unwrap_err().contains("Always"));
        assert!(put(&menu(), &[2], "file", Some(json!("ui/other.json"))).is_err());
    }

    #[test]
    fn a_part_has_what_is_in_it_changed_by_the_rule() {
        let new = put(&menu(), &[2], "change", Some(json!({ "price": { "text": "?" } }))).unwrap();
        assert_eq!(new["when"][0]["change"]["potion/price"], json!({ "text": "?" }));
        assert!(new["root"]["children"][2].get("change").is_none());
        let view = shown(&new, 0);
        assert_eq!(view["root"]["children"][2]["change"]["price"]["text"], "?");
    }

    #[test]
    fn a_rule_finds_a_screen_that_shows_it() {
        let rule = |json: Value| title(&json);
        assert_eq!(
            rule(json!({ "narrower_than": 600, "upright": true })),
            "Narrower than 600, upright"
        );
        let screens = [
            Screen {
                name: "Large",
                size: [1280.0, 800.0],
                touch: false,
                insets: [0.0; 4],
            },
            Screen {
                name: "Phone",
                size: [390.0, 844.0],
                touch: true,
                insets: [0.0; 4],
            },
        ];
        let find = |json: Value| screen_for(&json, &screens, 1.0);
        assert_eq!(find(json!({ "narrower_than": 600 })), Ok("Phone"));
        assert_eq!(find(json!({ "touch": true })), Ok("Phone"));
        assert_eq!(find(json!({ "controller": true })), Ok("Large"));
        let own = find(json!({ "narrower_than": 300 })).unwrap_err();
        assert!(applies(&json!({ "narrower_than": 300 }), own, false, false));
    }
}
