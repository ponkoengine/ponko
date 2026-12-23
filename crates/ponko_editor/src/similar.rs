//! Finding what is like something: made from the same prefab, called the
//! same but for its number, showing the same, or with the same component.

use crate::about;
use crate::components;
use crate::document::{Document, Entity, Id};
use crate::editor::Editor;
use crate::fields::asset;
use crate::icons;
use crate::log::Level as Weight;

/// What two entities can have in common.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Way {
    /// The prefab in this file.
    Prefab(String),
    /// The name without its number.
    Name(String),
    /// The image or model they show.
    Look(String),
    Component(String),
}

impl Way {
    pub fn text(&self) -> String {
        let file = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
        match self {
            Self::Prefab(name) => format!("Same prefab: {}", file(name).trim_end_matches(".json")),
            Self::Name(name) => format!("Same name: {name}"),
            Self::Look(name) => format!("Same look: {}", asset::title(name)),
            Self::Component(name) => format!("With {}", about::title(name)),
        }
    }

    pub fn icon(&self, editor: &Editor) -> &'static str {
        match self {
            Self::Prefab(_) => icons::PACKAGE,
            Self::Name(_) => icons::TEXT_T,
            Self::Look(_) => icons::IMAGE,
            Self::Component(name) => about::icon(name, editor.catalog.get(name).is_some_and(|c| c.from_game)),
        }
    }
}

/// `Lamp` of `Lamp (3)`, `Lamp 3` or `Lamp_03`.
pub fn plain_name(name: &str) -> &str {
    let digits = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    if let Some((plain, number)) = name.strip_suffix(')').and_then(|s| s.rsplit_once(" ("))
        && digits(number)
    {
        return plain;
    }
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let plain = plain.trim_end_matches([' ', '_', '-', '.']);
    if plain.is_empty() { name } else { plain }
}

fn look(entity: &Entity) -> Option<&str> {
    let of = |component: &str, field: &str| entity.get(component)?.get(field)?.as_str();
    of("Model", "mesh").or_else(|| of("Sprite", "texture"))
}

/// What others can have in common with `id`, the plainest first.
pub fn ways(doc: &Document, id: Id) -> Vec<Way> {
    let Some(entity) = doc.entity(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    out.extend(entity.prefab().map(|file| Way::Prefab(file.to_string())));
    let name = entity.get("EntityName").and_then(|name| name.as_str());
    out.extend(name.map(|name| Way::Name(plain_name(name).to_string())));
    out.extend(look(entity).map(|look| Way::Look(look.to_string())));
    let mut parts: Vec<&str> = components::names(doc, id)
        .filter(|name| !name.starts_with("Transform") && !matches!(*name, "Sprite" | "Model"))
        .collect();
    parts.sort_unstable();
    out.extend(parts.into_iter().map(|name| Way::Component(name.to_string())));
    out
}

/// The entities that have `way` in common, in the order of the list.
pub fn find(doc: &Document, way: &Way) -> Vec<Id> {
    let is = |id: &Id| {
        doc.entity(*id).is_some_and(|entity| match way {
            Way::Prefab(file) => entity.prefab() == Some(file),
            Way::Name(name) => entity
                .get("EntityName")
                .and_then(|own| own.as_str())
                .is_some_and(|own| plain_name(own) == name),
            Way::Look(name) => look(entity) == Some(name),
            Way::Component(name) => components::has(doc, *id, name),
        })
    };
    doc.ids().iter().copied().filter(is).collect()
}

/// Selects what is like the entity selected last, in the first way that
/// finds others.
pub fn select(editor: &mut Editor) {
    let Some(level) = editor.level_mut() else { return };
    let Some(id) = level.selection.primary() else { return };
    let ways = ways(&level.doc, id);
    let mut found = ways.iter().map(|way| (way, find(&level.doc, way)));
    let Some((way, ids)) = found.find(|(_, ids)| ids.len() > 1) else {
        let label = level.doc.label(id);
        editor.toast(Weight::Info, format!("Nothing else is like {label}"));
        return;
    };
    let text = format!("{} selected. {}", ids.len(), way.text());
    select_all(level, id, ids);
    editor.toast(Weight::Info, text);
}

/// Selects `ids`, of which `id` stays the one that is shown.
pub fn select_all(level: &mut crate::level::Level, id: Id, ids: Vec<Id>) {
    level.selection.set(ids);
    if level.selection.contains(id) {
        level.selection.add([id]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_number_is_no_part_of_a_name() {
        for name in ["Lamp", "Lamp (3)", "Lamp 12", "Lamp_03", "Lamp3"] {
            assert_eq!(plain_name(name), "Lamp", "{name}");
        }
        assert_eq!(plain_name("42"), "42");
        assert_eq!(plain_name("Lamp (old)"), "Lamp (old)");
    }

    #[test]
    fn the_other_lamps_are_found() {
        let mut doc = Document::new();
        let mut add = |value| doc.edit("Add", |tx| tx.spawn(Entity::new(value)));
        let lamp = add(json!({ "EntityName": "Lamp", "Sprite": { "texture": "lamp.png" }, "Light": {} }));
        let second = add(json!({ "EntityName": "Lamp (2)", "Light": {} }));
        let torch = add(json!({ "EntityName": "Torch", "Sprite": { "texture": "lamp.png" } }));
        let ways = ways(&doc, lamp);
        let found: Vec<Vec<Id>> = ways.iter().map(|way| find(&doc, way)).collect();
        assert_eq!(found, [vec![lamp, second], vec![lamp, torch], vec![lamp, second]]);
    }
}
