//! Finding entities of a level by typing: words that match names and
//! components, and filters such as `has:Light` or `is:hidden`.

use serde_json::Value;

use crate::document::{Document, Id};
use crate::entities;
use crate::level::Level;

/// What the search box says about itself.
pub const HELP: &str = "Words find names and components. Narrow it with\n\
    has:Light   a component\n\
    uses:crab.png   a file\n\
    is:prefab  is:hidden  is:off  is:locked\n\
    missing   whose file is missing or that has a problem";

/// One word of a search. An entity is found if all of them fit it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Word {
    /// Part of its name or of a component's.
    Any(String),
    Has(String),
    Uses(String),
    Prefab,
    /// In the view, or in the game.
    Hidden,
    Off,
    Locked,
    Missing,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Search(Vec<Word>);

impl Search {
    pub fn new(text: &str) -> Self {
        let word = |word: &str| {
            let word = word.to_lowercase();
            Some(match word.split_once(':') {
                // Still being typed: nothing is narrowed yet.
                Some(("has" | "is" | "uses", "")) => return None,
                Some(("has", name)) => Word::Has(name.into()),
                Some(("uses", file)) => Word::Uses(file.into()),
                Some(("is", "prefab")) => Word::Prefab,
                Some(("is", "hidden")) => Word::Hidden,
                Some(("is", "off" | "disabled")) => Word::Off,
                Some(("is", "locked")) => Word::Locked,
                _ if word == "missing" => Word::Missing,
                _ => Word::Any(word),
            })
        };
        Self(text.split_whitespace().filter_map(word).collect())
    }

    /// Whether everything fits.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a folder called `name` fits.
    pub fn fits_folder(&self, name: &str) -> bool {
        self.0.iter().all(|word| match word {
            Word::Any(word) => contains(name, word),
            _ => false,
        })
    }

    pub fn fits(&self, level: &Level, id: Id) -> bool {
        let doc = &level.doc;
        let Some(entity) = doc.entity(id) else { return false };
        self.0.iter().all(|word| match word {
            Word::Any(word) => contains(&entity.label(), word) || has(doc, id, word),
            Word::Has(word) => has(doc, id, word),
            Word::Uses(word) => {
                entity.prefab().is_some_and(|file| contains(file, word))
                    || components(doc, id).any(|(_, value)| uses(value, word))
            }
            Word::Prefab => entity.prefab().is_some(),
            Word::Hidden => {
                let off = entities::off(doc, id, "Hidden");
                level.hidden.contains(&id) || off.itself || off.above
            }
            Word::Off => {
                let off = entities::off(doc, id, "Disabled");
                off.itself || off.above
            }
            Word::Locked => level.locked.contains(&id),
            Word::Missing => {
                let stage = level.stage_now();
                stage.is_some_and(|stage| stage.trouble(id)) || contains(&entity.label(), "missing")
            }
        })
    }
}

/// The components of `id`, its own and those it has from its prefab.
fn components(doc: &Document, id: Id) -> impl Iterator<Item = (&String, &Value)> {
    let own = doc.entity(id).into_iter().flat_map(|entity| &entity.components);
    own.chain(doc.given(id).into_iter().flatten())
}

/// Whether `id` has a component whose name has `word` in it.
fn has(doc: &Document, id: Id, word: &str) -> bool {
    components(doc, id).any(|(name, _)| contains(name, word))
}

/// Whether a text somewhere in `value` has `word` in it.
fn uses(value: &Value, word: &str) -> bool {
    match value {
        Value::String(text) => contains(text, word),
        Value::Array(list) => list.iter().any(|value| uses(value, word)),
        Value::Object(map) => map.values().any(|value| uses(value, word)),
        _ => false,
    }
}

/// Whether `text` has `word`, which is in small letters, in it.
fn contains(text: &str, word: &str) -> bool {
    if word.is_empty() {
        return true;
    }
    if text.is_ascii() {
        let mut parts = text.as_bytes().windows(word.len());
        return parts.any(|part| part.eq_ignore_ascii_case(word.as_bytes()));
    }
    text.to_lowercase().contains(word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Entity, Given};
    use serde_json::json;

    #[test]
    fn words_and_filters_narrow_the_search_together() {
        let mut level = Level::new("a.json", std::path::Path::new("a.json"), Document::new());
        let ids: Vec<Id> = level.doc.edit("Add", |tx| {
            let list = [
                json!({ "EntityName": "Crab", "Sprite": { "texture": "art/crab.png" }, "Transform2D": {} }),
                json!({ "EntityName": "Laterne Ä", "PointLight2D": {}, "Attached": { "to": 0 } }),
                json!({ "EntityName": "Crab light", "PointLight2D": {}, "Disabled": { "itself": true } }),
            ];
            list.map(|value| tx.spawn(Entity::new(value))).to_vec()
        });
        level.hide(&[ids[2]], true);
        level.locked.insert(ids[1]);
        let found = |text: &str| {
            let search = Search::new(text);
            let fits = ids.iter().enumerate().filter(|(_, id)| search.fits(&level, **id));
            fits.map(|(i, _)| i).collect::<Vec<_>>()
        };
        assert_eq!(found("crab"), [0, 2]);
        assert_eq!(found("LIGHT crab"), [2]);
        assert_eq!(found("has:light"), [1, 2]);
        assert_eq!(found("uses:crab.png"), [0]);
        assert_eq!(found("laterne ä"), [1]);
        assert_eq!(found("is:hidden"), [2]);
        assert_eq!(found("is:off crab"), [2]);
        assert_eq!(found("is:locked"), [1]);
        assert!(found("is:prefab").is_empty());
        assert_eq!(found("has:"), [0, 1, 2]);
        assert!(Search::new("ene").fits_folder("Enemies"));
        assert!(!Search::new("has:ene").fits_folder("Enemies"));
        let link = json!("prefabs/lamp.json");
        level.doc.edit("Link", |tx| {
            tx.update(ids[0], |e| drop(e.extra.insert("prefab".into(), link)))
        });
        let root = json!({ "SpotLight2D": {} }).as_object().cloned().unwrap();
        let given = Given {
            root,
            ..Given::default()
        };
        level.doc.give("prefabs/lamp.json", Some(given));
        let lamp = |text: &str| Search::new(text).fits(&level, ids[0]);
        assert!(lamp("is:prefab") && lamp("uses:lamp.json") && lamp("has:spot") && !lamp("has:point"));
    }
}
