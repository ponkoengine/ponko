//! Who a track is about: the names below the entity that a timeline plays
//! on, as the engine finds them, among the entities of a level and the parts
//! of its prefabs.

use ponko::timeline::Property;
use serde_json::{Map, Value, json};

use crate::document::{Document, Id, words};
use crate::prefabs;
use crate::transform;

/// An entity of the level, or a part of an instance in it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Who {
    Own(Id),
    /// Of this link, by the name its prefab has for it: `2`, or `2/3`.
    Part(Id, String),
}

impl Who {
    /// The entity of the level it is, or is in.
    pub fn id(&self) -> Id {
        match self {
            Self::Own(id) | Self::Part(id, _) => *id,
        }
    }
}

/// The components of `who`, as they are shown now.
pub fn component(doc: &Document, who: &Who, name: &str) -> Option<Value> {
    match who {
        Who::Own(id) => transform::whole(doc, *id, name).map(std::borrow::Cow::into_owned),
        Who::Part(link, part) => {
            let given = doc.given_parts(*link)?.get(part)?.get(name);
            let here = change_of(doc, *link, part);
            let gone = here.and_then(|c| c.get("remove")).and_then(Value::as_array);
            let given = given.filter(|_| !gone.is_some_and(|gone| gone.iter().any(|g| g == name)));
            match (given, here.and_then(|c| c.get("components")?.get(name))) {
                (Some(given), Some(own)) => Some(prefabs::with_changes(given, own)),
                (given, own) => own.or(given).cloned(),
            }
        }
    }
}

/// What link `link` says of its part `part`.
pub fn change_of<'d>(doc: &'d Document, link: Id, part: &str) -> Option<&'d Map<String, Value>> {
    doc.entity(link)?.extra.get("parts")?.get(part)?.as_object()
}

/// The names of the components `who` has.
pub fn components(doc: &Document, who: &Who) -> Vec<String> {
    let mut names: Vec<String> = match who {
        Who::Own(id) => crate::components::names(doc, *id).map(str::to_string).collect(),
        Who::Part(link, part) => {
            let given = doc.given_parts(*link).and_then(|parts| parts.get(part));
            given.into_iter().flat_map(Map::keys).cloned().collect()
        }
    };
    names.sort();
    names.dedup();
    names
}

/// Component `name` of `who` with its full name: `PointLight` is
/// `PointLight2D` or `PointLight3D`.
pub fn full_name(doc: &Document, who: &Who, name: &str) -> Option<String> {
    [name.to_string(), format!("{name}3D"), format!("{name}2D")]
        .into_iter()
        .find(|name| component(doc, who, name).is_some())
}

fn name(doc: &Document, who: &Who) -> Option<String> {
    component(doc, who, "EntityName")?.as_str().map(str::to_string)
}

/// What stands for `who` in lists: its name, or what it is.
pub fn label(doc: &Document, who: &Who) -> String {
    match who {
        Who::Own(id) => doc.label(*id),
        Who::Part(_, part) => name(doc, who).unwrap_or_else(|| format!("Part {part}")),
    }
}

fn children(doc: &Document, who: &Who) -> Vec<Who> {
    let (link, on) = match who {
        Who::Own(id) => (*id, ""),
        Who::Part(link, part) => (*link, part.as_str()),
    };
    let mut out: Vec<Who> = match who {
        Who::Own(id) => doc.tree().children(*id).iter().map(|id| Who::Own(*id)).collect(),
        Who::Part(..) => Vec::new(),
    };
    let parts = doc.parts_on(link, on);
    out.extend(parts.into_iter().map(|part| Who::Part(link, part)));
    out
}

/// Everybody below `who`, the nearest first.
pub fn below(doc: &Document, who: &Who) -> Vec<Who> {
    let mut all = children(doc, who);
    let mut at = 0;
    while at < all.len() {
        let more = children(doc, &all[at]);
        all.extend(more);
        at += 1;
    }
    all
}

/// Everybody of a level.
pub fn everybody(doc: &Document) -> impl Iterator<Item = Who> {
    doc.ids().iter().flat_map(|&id| {
        let parts = doc.given_parts(id).into_iter().flat_map(|parts| parts.keys());
        std::iter::once(Who::Own(id)).chain(parts.map(move |part| Who::Part(id, part.clone())))
    })
}

/// Who `part` of a timeline is that plays on `root`.
pub fn find(doc: &Document, root: &Who, part: &str) -> Option<Who> {
    if part.is_empty() {
        return Some(root.clone());
    }
    if let Some(anywhere) = part.strip_prefix('/') {
        let (first, below) = anywhere.split_once('/').map_or((anywhere, None), |(a, b)| (a, Some(b)));
        let found = everybody(doc).find(|who| name(doc, who).as_deref() == Some(first))?;
        return match below {
            Some(below) => find(doc, &found, below),
            None => Some(found),
        };
    }
    let mut at = root.clone();
    for word in part.split('/') {
        let named = |who: &Who| name(doc, who).as_deref() == Some(word);
        let next = children(doc, &at).into_iter().find(named);
        at = next.or_else(|| below(doc, &at).into_iter().find(named))?;
    }
    Some(at)
}

/// What a timeline on `root` calls `who`: as short as it can be. `None` if
/// it has no name, or another one has the same.
pub fn path(doc: &Document, root: &Who, who: &Who) -> Option<String> {
    if who == root {
        return Some(String::new());
    }
    let own = name(doc, who).filter(|name| !name.is_empty() && !name.contains('/'))?;
    let all = below(doc, root);
    if !all.contains(who) {
        let anywhere = format!("/{own}");
        return (find(doc, root, &anywhere).as_ref() == Some(who)).then_some(anywhere);
    }
    let mut path = own;
    let mut at = who.clone();
    loop {
        if find(doc, root, &path).as_ref() == Some(who) {
            return Some(path);
        }
        // Said with what it is in, too.
        let above = all
            .iter()
            .chain([root])
            .find(|up| children(doc, up).contains(&at))?
            .clone();
        if above == *root {
            return None;
        }
        if let Some(name) = name(doc, &above) {
            path = format!("{name}/{path}");
        }
        at = above;
    }
}

/// The same, giving `who` a name of its own first if it needs one. That is a
/// change of the level.
pub fn named(doc: &mut Document, root: &Who, who: &Who) -> Option<String> {
    if let Some(path) = path(doc, root, who) {
        return Some(path);
    }
    let Who::Own(id) = *who else { return None };
    let label = doc.label(id).replace('/', " ");
    let taken = |doc: &Document, name: &str| everybody(doc).any(|who| self::name(doc, &who).as_deref() == Some(name));
    let free = std::iter::once(label.clone())
        .chain((2..).map(|n| format!("{label} {n}")))
        .find(|name| !taken(doc, name))?;
    doc.edit(format!("Name {free}"), |tx| tx.set(id, "EntityName", json!(free)));
    path(doc, root, who)
}

/// A value as people call it.
pub fn title(value: &Property) -> String {
    match value {
        Property::Position => "Position".into(),
        Property::Rotation => "Rotation".into(),
        Property::Scale => "Scale".into(),
        Property::Color => "Color".into(),
        Property::Alpha => "Opacity".into(),
        Property::Shown => "Shown".into(),
        Property::On => "Switched on".into(),
        Property::Material(field) => format!("Material: {}", words(field).to_lowercase()),
        Property::Field(path) => {
            let (component, field) = path.split_once('.').unwrap_or((path, ""));
            let field = field
                .rsplit('.')
                .find(|part| part.parse::<usize>().is_err())
                .unwrap_or(field);
            format!("{}: {}", crate::about::title(component), words(field).to_lowercase())
        }
    }
}

/// The value that the inspector has at `path` of `component`.
pub fn property(component: &str, path: &str) -> Option<Property> {
    let field = path.split('.').next().unwrap_or("");
    Some(match (component, field) {
        ("Transform2D" | "Transform3D", "position") => Property::Position,
        ("Transform2D" | "Transform3D", "rotation") => Property::Rotation,
        ("Transform2D" | "Transform3D", "scale") => Property::Scale,
        ("Transform2D" | "Transform3D", _) => return None,
        ("Hidden", _) => Property::Shown,
        ("Disabled", _) => Property::On,
        ("EntityName" | "Timelines", _) => return None,
        _ if path.is_empty() => return None,
        _ => Property::Field(format!("{component}.{path}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Entity, Given};

    fn named_entity(name: &str, on: Option<Id>) -> Entity {
        let mut entity = Entity::new(json!({ "EntityName": name, "Transform2D": {} }));
        if let Some(on) = on {
            entity.components.insert("Attached".into(), json!({ "to": on }));
        }
        entity
    }

    #[test]
    fn parts_go_by_the_shortest_name_that_finds_them() {
        let mut doc = Document::new();
        let ids = doc.edit("Add", |tx| {
            let door = tx.spawn(named_entity("Door", None));
            let left = tx.spawn(named_entity("Left", Some(door)));
            let right = tx.spawn(named_entity("Right", Some(door)));
            let a = tx.spawn(named_entity("Bolt", Some(left)));
            let b = tx.spawn(named_entity("Bolt", Some(right)));
            let hero = tx.spawn(named_entity("Hero", None));
            [door, left, right, a, b, hero].map(Who::Own)
        });
        let [door, left, _, a, b, hero] = &ids;
        let is = |who: &Who| path(&doc, door, who).unwrap();
        assert_eq!(
            [is(door), is(left), is(a), is(b), is(hero)],
            ["", "Left", "Bolt", "Right/Bolt", "/Hero"]
        );
        for who in &ids {
            assert_eq!(find(&doc, door, &is(who)).as_ref(), Some(who));
        }
        assert_eq!(find(&doc, door, "Handle"), None);
        // One without a name of its own gets one.
        let twin = Who::Own(doc.edit("Add", |tx| tx.spawn(named_entity("Hero", None))));
        assert_eq!(path(&doc, door, &twin), None);
        assert_eq!(named(&mut doc, door, &twin).as_deref(), Some("/Hero 2"));
    }

    #[test]
    fn the_parts_of_an_instance_are_found_too() {
        let mut doc = Document::new();
        let link = doc.edit("Add", |tx| tx.spawn(prefabs::link_to("door.json")));
        let part = |name: &str, light: Value| match json!({ "EntityName": name, "Light": light }) {
            Value::Object(map) => map,
            _ => unreachable!(),
        };
        let given = Given {
            root: part("Door", json!({})),
            parts: [
                ("1".to_string(), part("Hinge", json!({}))),
                ("2".into(), part("Lamp", json!({ "power": 1 }))),
            ]
            .into(),
            on: [("1".to_string(), String::new()), ("2".into(), "1".into())].into(),
        };
        doc.give("door.json", Some(given));
        let root = Who::Own(link);
        let lamp = Who::Part(link, "2".into());
        assert_eq!(find(&doc, &root, "Hinge/Lamp").as_ref(), Some(&lamp));
        assert_eq!(path(&doc, &root, &lamp).as_deref(), Some("Lamp"));
        assert_eq!(component(&doc, &lamp, "Light"), Some(json!({ "power": 1 })));
        doc.edit("Change", |tx| {
            tx.update(link, |e| {
                e.extra.insert(
                    "parts".into(),
                    json!({ "2": { "components": { "Light": { "power": 4 } } } }),
                );
            });
        });
        assert_eq!(component(&doc, &lamp, "Light"), Some(json!({ "power": 4 })));
    }

    #[test]
    fn the_inspector_and_a_timeline_mean_the_same_values() {
        let of = |component: &str, path: &str| property(component, path).map(|p| p.to_string());
        assert_eq!(of("Transform3D", "position").as_deref(), Some("position"));
        assert_eq!(
            of("PointLight3D", "intensity").as_deref(),
            Some("PointLight3D.intensity")
        );
        assert_eq!(of("Timelines", "0.name"), None);
        assert_eq!(
            title(&Property::Field("PointLight3D.intensity".into())),
            format!("{}: intensity", crate::about::title("PointLight3D"))
        );
    }
}
