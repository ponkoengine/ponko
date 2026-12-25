//! The menu that adds a track: for a part, one of its values, or something
//! that happens.

use eframe::egui::{RichText, ScrollArea, Ui, containers::menu::SubMenu};
use ponko::timeline::{KeyValue, Property};
use serde_json::{Value, json};

use super::parts::{self, Who};
use super::{Open, file, rows, values};
use crate::document::Document;
use crate::editor::Editor;
use crate::schema::Catalog;
use crate::widgets;

/// What was chosen.
#[derive(Debug, Clone, PartialEq)]
pub enum Add {
    Value(Property),
    /// A track of this list.
    List(&'static str),
}

/// Values that keys can be for, by the paths of the component's fields.
pub fn fields(value: &Value) -> Vec<String> {
    fn walk(value: &Value, at: &str, deep: usize, out: &mut Vec<String>) {
        let plain = matches!(value, Value::Bool(_) | Value::String(_));
        if !at.is_empty() && (plain || matches!(KeyValue::from(value.clone()), KeyValue::Numbers(_))) {
            out.push(at.to_string());
            return;
        }
        if deep == 0 {
            return;
        }
        let inner = |key: &str| {
            if at.is_empty() {
                key.to_string()
            } else {
                format!("{at}.{key}")
            }
        };
        match value {
            Value::Object(map) => map
                .iter()
                .for_each(|(key, value)| walk(value, &inner(key), deep - 1, out)),
            Value::Array(list) if list.len() <= 16 => {
                let rows = list.iter().enumerate();
                rows.for_each(|(i, value)| walk(value, &inner(&i.to_string()), deep - 1, out));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(value, "", 4, &mut out);
    out
}

/// The menu for `who`, with one beside it for everybody else below `root`;
/// what was chosen, and for whom.
pub fn menu(ui: &mut Ui, catalog: &Catalog, doc: &Document, root: &Who, who: &Who) -> Option<(Who, Add)> {
    let t = crate::theme::theme(ui);
    let name = RichText::new(parts::label(doc, who)).size(crate::theme::size::SMALL);
    ui.label(name.color(t.text_dim));
    let mut chosen = lines(ui, catalog, doc, who).map(|add| (who.clone(), add));
    let mut others: Vec<Who> = parts::below(doc, root);
    others.insert(0, root.clone());
    others.retain(|other| other != who);
    if others.is_empty() {
        return chosen;
    }
    ui.separator();
    let line = widgets::sub_menu(ui, crate::icons::TREE_VIEW, "For Another Part");
    SubMenu::new().show(ui, &line, |ui| {
        ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for other in others.into_iter().take(200) {
                let line = widgets::sub_menu(ui, crate::icons::CUBE, &parts::label(doc, &other));
                SubMenu::new().show(ui, &line, |ui| {
                    if let Some(add) = lines(ui, catalog, doc, &other) {
                        chosen = Some((other, add));
                    }
                });
            }
        });
    });
    chosen
}

/// What can be added for `who`.
fn lines(ui: &mut Ui, catalog: &Catalog, doc: &Document, who: &Who) -> Option<Add> {
    let mut chosen = None;
    let common = [
        Property::Position,
        Property::Rotation,
        Property::Scale,
        Property::Color,
        Property::Alpha,
        Property::Shown,
        Property::On,
    ];
    for value in common {
        if values::read(catalog, doc, who, &value).is_some() {
            let icon = match value {
                Property::Position => crate::icons::ARROWS_OUT_CARDINAL,
                Property::Rotation => crate::icons::ARROWS_CLOCKWISE,
                Property::Scale => crate::icons::RESIZE,
                Property::Color | Property::Alpha => crate::icons::PALETTE,
                Property::Shown => crate::icons::EYE,
                _ => crate::icons::POWER,
            };
            if widgets::menu_item(ui, icon, &parts::title(&value), None, true).clicked() {
                chosen = Some(Add::Value(value));
            }
        }
    }
    for name in parts::components(doc, who) {
        let whole = parts::component(doc, who, &name).map(|own| catalog.filled(&name, &own));
        let fields = whole.as_ref().map(fields).unwrap_or_default();
        let fields: Vec<_> = fields
            .into_iter()
            .filter_map(|path| Some((parts::property(&name, &path)?, path)))
            .filter(|(value, _)| matches!(value, Property::Field(_)))
            .collect();
        if fields.is_empty() {
            continue;
        }
        let icon = crate::about::icon(&name, catalog.get(&name).is_some_and(|c| c.from_game));
        let line = widgets::sub_menu(ui, icon, &crate::about::title(&name));
        SubMenu::new().show(ui, &line, |ui| {
            ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (value, path) in fields {
                    let title = path
                        .split('.')
                        .map(crate::document::words)
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if widgets::menu_item(ui, "", &title, None, true).clicked() {
                        chosen = Some(Add::Value(value));
                    }
                }
            });
        });
    }
    ui.separator();
    for list in ["sounds", "clips", "captions", "shots", "events", "timelines"] {
        let plays = ["CharacterAnimator", "SpriteAnimator", "Skeleton2D"];
        if list == "clips" && !plays.iter().any(|name| parts::component(doc, who, name).is_some()) {
            continue;
        }
        if widgets::menu_item(ui, rows::icon_of(list), rows::title_of(list), None, true).clicked() {
            chosen = Some(Add::List(list));
        }
    }
    chosen
}

/// What a new cue of `list` has besides its time.
pub fn blank(list: &str) -> Value {
    match list {
        "sounds" => json!({ "file": "" }),
        "clips" => json!({ "clip": "" }),
        "shots" => json!({ "blend": 0.0 }),
        "events" => json!({ "name": "event" }),
        "captions" => json!({ "seconds": 2.0, "text": "" }),
        _ => json!({ "play": "" }),
    }
}

/// Adds what was chosen for `who`, at the cursor.
pub fn add(editor: &mut Editor, who: &Who, add: &Add) {
    let Some((root, time)) = editor
        .timelines
        .open
        .as_ref()
        .and_then(|open: &Open| Some((open.root.clone()?, open.time)))
    else {
        return;
    };
    super::lift(editor);
    let (Some(level), catalog) = editor.level_and_catalog() else {
        return;
    };
    let Some(part) = parts::named(&mut level.doc, &root, who) else {
        let text = "It needs a name of its own first: another one is called the same";
        editor.toast(crate::log::Level::Warn, text);
        return;
    };
    match add {
        Add::Value(value) => {
            let Some(mut now) = values::read(catalog, &level.doc, who, value) else {
                return;
            };
            if *who == root
                && values::places(value)
                && let Some(home) = values::Stand::of(&level.doc, who)
            {
                now = home.from_here(value, &now);
            }
            super::edit(editor, format!("Add {}", parts::title(value)), None, |json, _| {
                if file::track_of(json, &part, value).is_some() {
                    return file::Picks::new();
                }
                [file::set_key(json, &part, value, time, &now, Some(&now))].into()
            });
        }
        Add::List(list) => {
            super::edit(editor, format!("Add {}", rows::title_of(list)), None, |json, _| {
                let track = file::add_track(json, &part, list);
                file::add_cue(json, track, time, blank(list)).into_iter().collect()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatever_a_key_can_say_is_offered() {
        let value = json!({ "color": { "r": 1, "g": 1, "b": 1, "a": 1 }, "shape": { "radius": 1.0 }, "on": true,
            "name": "a", "nothing": null, "path": [[0, 0], [1, 1]] });
        assert_eq!(
            fields(&value),
            ["color", "name", "on", "path.0", "path.1", "shape.radius"]
        );
    }
}
