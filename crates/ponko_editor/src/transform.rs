//! Where entities are: their transforms in the document, and in the world
//! once their parents are counted in.

use std::borrow::Cow;

use ponko::d2;
use ponko::d3;
use ponko::prelude::{Quat, Vec2, Vec3};
use serde_json::{Value, json};

use crate::document::{Document, Id, Tx};
use crate::json::{num, nums};
use crate::prefabs;

/// A list of numbers from a saved vector.
fn floats<const N: usize>(value: Option<&Value>, default: [f32; N]) -> [f32; N] {
    let mut out = default;
    if let Some(list) = value.and_then(Value::as_array) {
        for (slot, item) in out.iter_mut().zip(list) {
            *slot = item.as_f64().map_or(*slot, |v| v as f32);
        }
    }
    out
}

pub fn read_2d(value: &Value) -> d2::Transform {
    d2::Transform {
        position: floats(value.get("position"), [0.0; 2]).into(),
        rotation: value.get("rotation").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        scale: floats(value.get("scale"), [1.0; 2]).into(),
    }
}

pub fn write_2d(t: &d2::Transform) -> Value {
    json!({
        "position": nums(&t.position.to_array()),
        "rotation": num(t.rotation),
        "scale": nums(&t.scale.to_array()),
    })
}

pub fn read_3d(value: &Value) -> d3::Transform {
    d3::Transform {
        position: Vec3::from(floats(value.get("position"), [0.0; 3])),
        rotation: Quat::from_array(floats(value.get("rotation"), [0.0, 0.0, 0.0, 1.0])).normalize(),
        scale: Vec3::from(floats(value.get("scale"), [1.0; 3])),
    }
}

pub fn write_3d(t: &d3::Transform) -> Value {
    json!({
        "position": nums(&t.position.to_array()),
        "rotation": nums(&t.rotation.to_array()),
        "scale": nums(&t.scale.to_array()),
    })
}

/// Component `name` of an entity as it is: for a link to a prefab, what
/// that gives with what is different here.
pub fn whole<'d>(doc: &'d Document, id: Id, name: &str) -> Option<Cow<'d, Value>> {
    let entity = doc.entity(id)?;
    let own = entity.get(name);
    let given = doc.given(id).and_then(|given| given.get(name));
    match (own, given.filter(|_| !entity.is_removed(name))) {
        (Some(own), Some(given)) => Some(Cow::Owned(prefabs::with_changes(given, own))),
        (own, given) => own.or(given).map(Cow::Borrowed),
    }
}

/// `value` without what a link has from its prefab anyway. The position is
/// always the link's own.
pub fn different(doc: &Document, id: Id, name: &str, mut value: Value) -> Value {
    let Some(prefab) = doc.entity(id).and_then(|e| e.prefab()) else {
        return value;
    };
    let given = doc.given(id).and_then(|given| given.get(name)).unwrap_or(&Value::Null);
    let plain = match name {
        "Transform2D" => write_2d(&read_2d(given)),
        _ => write_3d(&read_3d(given)),
    };
    // Of a prefab that can't be read nothing is known: what the link says
    // itself stays.
    let own = doc.component(id, name).filter(|_| !doc.is_given(prefab));
    let own = |field: &str| own.is_some_and(|own| own.get(field).is_some());
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|field, value| field == "position" || plain.get(field) != Some(value) || own(field));
    }
    value
}

/// Sets the transform `name` of `id` itself, whatever it hangs off.
pub fn set(tx: &mut Tx, id: Id, name: &str, value: Value) {
    let value = different(tx.doc(), id, name, value);
    tx.set(id, name, value);
}

/// Whether `id` has component `name`, itself or from its prefab.
pub fn has(doc: &Document, id: Id, name: &str) -> bool {
    whole(doc, id, name).is_some()
}

/// The transform `name` that a link to a prefab has on its own, with every
/// field: the prefab's where the link says nothing.
pub fn of_link(doc: &Document, id: Id, name: &str) -> Option<Value> {
    doc.entity(id)?.prefab()?;
    let whole = whole(doc, id, name)?;
    match name {
        "Transform2D" => Some(write_2d(&read_2d(&whole))),
        "Transform3D" => Some(write_3d(&read_3d(&whole))),
        _ => None,
    }
}

/// What hangs off `parent` by `link`, in 2D.
pub fn hang_2d(parent: &d2::Transform, link: &Value, own: &d2::Transform) -> d2::Transform {
    let offset = Vec2::from(floats(link.get("offset"), [0.0; 2]));
    let turn = link.get("rotation").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    d2::Transform {
        scale: own.scale,
        ..parent.to_world(&d2::Transform::at(offset).rotated(turn))
    }
}

/// What hangs off `parent` by `link`, in 3D.
pub fn hang_3d(parent: &d3::Transform, link: &Value) -> d3::Transform {
    let local = link.get("offset").map_or_else(d3::Transform::default, read_3d);
    parent.to_world(&local)
}

/// Where the eyes of somebody who stands at `at` are. They look the way
/// models do.
fn eyes(at: &d3::Transform) -> d3::Transform {
    let eyes = d3::Transform::at(Vec3::new(0.0, 1.6, 0.0));
    at.to_world(&eyes.rotated(Quat::from_rotation_y(std::f32::consts::PI)))
}

/// Where `held` (a `HeldItem`) is when who holds it stands at `on`. The game
/// has it before the camera, which looks around freely here.
pub fn in_hand(on: &d3::Transform, held: &Value) -> d3::Transform {
    let offset = held.get("offset").map_or_else(d3::Transform::default, read_3d);
    eyes(on).to_world(&offset)
}

/// How deep parents are followed; deeper is a loop.
const DEPTH: usize = 256;

/// Where `id` is in the 2D world, if it is there.
pub fn world_2d(doc: &Document, id: Id) -> Option<d2::Transform> {
    fn at(doc: &Document, id: Id, own: Option<d2::Transform>, depth: usize) -> Option<d2::Transform> {
        let entity = doc.entity(id)?;
        let own = own.or_else(|| Some(read_2d(&*whole(doc, id, "Transform2D")?)));
        let Some(link) = entity.get("Attached") else {
            return own;
        };
        let parent = link.get("to").and_then(Value::as_u64).filter(|_| depth < DEPTH);
        let Some(parent) = parent.and_then(|parent| at(doc, parent, None, depth + 1)) else {
            return own;
        };
        // One without a transform hands on where it would be.
        Some(hang_2d(&parent, link, &own.unwrap_or_default()))
    }
    let own = read_2d(&*whole(doc, id, "Transform2D")?);
    at(doc, id, Some(own), 0)
}

/// Where `id` is in the 3D world, if it is there.
pub fn world_3d(doc: &Document, id: Id) -> Option<d3::Transform> {
    fn at(doc: &Document, id: Id, own: Option<d3::Transform>, depth: usize) -> Option<d3::Transform> {
        let entity = doc.entity(id)?;
        let own = own.or_else(|| Some(read_3d(&*whole(doc, id, "Transform3D")?)));
        if let Some(held) = entity.get("HeldItem") {
            return own.map(|own| in_hand(&own, held));
        }
        let Some(link) = entity.get("Attached3D") else {
            return own;
        };
        let parent = link.get("to").and_then(Value::as_u64).filter(|_| depth < DEPTH);
        let Some(parent) = parent.and_then(|parent| at(doc, parent, None, depth + 1)) else {
            return own;
        };
        // One without a transform hands on where it would be.
        Some(hang_3d(&parent, link))
    }
    let own = read_3d(&*whole(doc, id, "Transform3D")?);
    at(doc, id, Some(own), 0)
}

/// A thousandth is finer than a hand on the mouse, and shorter to read.
fn neat(v: f32) -> f32 {
    if v.abs() < 1000.0 {
        (v * 1000.0).round() / 1000.0
    } else {
        v
    }
}

/// Puts `id` at `to` in the 2D world: through its attachment if it has one.
pub fn place_2d(tx: &mut Tx, id: Id, to: &d2::Transform) {
    let mut to = *to;
    to.position = to.position.to_array().map(neat).into();
    let to = &to;
    let parent = tx.doc().entity(id).and_then(|e| e.get("Attached")?.get("to")?.as_u64());
    if let Some((up, parent)) = parent.and_then(|up| Some((up, world_2d(tx.doc(), up)?))) {
        let local = parent.to_local(to);
        let link = json!({ "to": up, "offset": nums(&local.position.to_array()), "rotation": num(local.rotation) });
        tx.set(id, "Attached", link);
    }
    set(tx, id, "Transform2D", write_2d(to));
}

/// Puts `id` at `to` in the 3D world: through its attachment if it has one.
pub fn place_3d(tx: &mut Tx, id: Id, to: &d3::Transform) {
    let mut to = *to;
    to.position = to.position.to_array().map(neat).into();
    let to = &to;
    if let Some(mut held) = tx.doc().component(id, "HeldItem").cloned()
        && let Some(own) = whole(tx.doc(), id, "Transform3D").map(|own| read_3d(&own))
    {
        held["offset"] = write_3d(&eyes(&own).to_local(to));
        tx.set(id, "HeldItem", held);
        return;
    }
    let parent = tx
        .doc()
        .entity(id)
        .and_then(|e| e.get("Attached3D")?.get("to")?.as_u64());
    if let Some((up, parent)) = parent.and_then(|up| Some((up, world_3d(tx.doc(), up)?))) {
        let offset = parent.to_local(to);
        tx.set(id, "Attached3D", json!({ "to": up, "offset": write_3d(&offset) }));
    }
    set(tx, id, "Transform3D", write_3d(to));
}

/// Where `id` is as seen from what it hangs off, if it hangs off anything.
/// In 2D its size is its own.
pub fn local_2d(doc: &Document, id: Id) -> Option<d2::Transform> {
    let link = doc.component(id, "Attached")?;
    Some(d2::Transform {
        position: floats(link.get("offset"), [0.0; 2]).into(),
        rotation: link.get("rotation").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        scale: read_2d(&*whole(doc, id, "Transform2D")?).scale,
    })
}

/// As [`local_2d`], in 3D.
pub fn local_3d(doc: &Document, id: Id) -> Option<d3::Transform> {
    whole(doc, id, "Transform3D")?;
    let link = doc
        .component(id, "HeldItem")
        .or_else(|| doc.component(id, "Attached3D"))?;
    Some(link.get("offset").map_or_else(d3::Transform::default, read_3d))
}

/// Puts `id` at `to` as seen from what it hangs off.
pub fn place_local_2d(tx: &mut Tx, id: Id, to: &d2::Transform) {
    let Some(mut link) = tx.doc().component(id, "Attached").cloned() else {
        return place_2d(tx, id, to);
    };
    link["offset"] = nums(&to.position.to_array());
    link["rotation"] = num(to.rotation);
    tx.set(id, "Attached", link);
    if let Some(mut at) = world_2d(tx.doc(), id) {
        at.scale = to.scale;
        set(tx, id, "Transform2D", write_2d(&at));
    }
}

pub fn place_local_3d(tx: &mut Tx, id: Id, to: &d3::Transform) {
    if let Some(mut held) = tx.doc().component(id, "HeldItem").cloned() {
        held["offset"] = write_3d(to);
        return tx.set(id, "HeldItem", held);
    }
    let Some(mut link) = tx.doc().component(id, "Attached3D").cloned() else {
        return place_3d(tx, id, to);
    };
    link["offset"] = write_3d(to);
    tx.set(id, "Attached3D", link);
    if let Some(at) = world_3d(tx.doc(), id) {
        set(tx, id, "Transform3D", write_3d(&at));
    }
}

/// Hangs `id` off `parent` (or off nothing), leaving it where it is.
pub fn set_parent(tx: &mut Tx, id: Id, parent: Option<Id>) {
    if parent.is_some_and(|parent| tx.doc().is_under(parent, id)) {
        return; // It would hang off itself.
    }
    let (flat, solid) = (world_2d(tx.doc(), id), world_3d(tx.doc(), id));
    for link in crate::document::LINKS {
        if tx.doc().component(id, link).is_some() {
            tx.remove(id, link);
        }
    }
    if let Some(at) = solid {
        if let Some(parent) = parent.filter(|&parent| has(tx.doc(), parent, "Transform3D")) {
            tx.set(id, "Attached3D", json!({ "to": parent }));
        }
        place_3d(tx, id, &at);
    } else if let Some(at) = flat {
        if let Some(parent) = parent.filter(|&parent| has(tx.doc(), parent, "Transform2D")) {
            tx.set(id, "Attached", json!({ "to": parent }));
        }
        place_2d(tx, id, &at);
    }
}

/// Whether `child` could hang off `parent`: both flat, or both solid.
pub fn can_hang(doc: &Document, child: Id, parent: Id) -> bool {
    ["Transform2D", "Transform3D"]
        .iter()
        .any(|name| has(doc, child, name) && has(doc, parent, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Entity, Given};

    #[test]
    fn a_held_item_is_before_the_eyes_and_moving_it_changes_how_it_is_held() {
        let mut doc = Document::new();
        let held = json!({ "Transform3D": { "position": [5.0, 0.0, 2.0] }, "HeldItem": { "offset": { "position": [0.5, -0.5, -1.0] } } });
        let id = doc.edit("Add", |tx| tx.spawn(Entity::new(held)));
        let at = world_3d(&doc, id).unwrap().position;
        // Models look along +Z, so what is before them is there too.
        assert!((at - Vec3::new(4.5, 1.1, 3.0)).length() < 1e-4, "{at}");
        doc.edit("Move", |tx| {
            place_3d(tx, id, &d3::Transform::at(Vec3::new(5.0, 1.6, 4.0)))
        });
        let offset = local_3d(&doc, id).unwrap().position;
        assert!((offset - Vec3::new(0.0, 0.0, -2.0)).length() < 1e-3, "{offset}");
        let own = doc.component(id, "Transform3D").unwrap();
        assert_eq!(own["position"], json!([5.0, 0.0, 2.0]), "who holds it stays");
    }

    #[test]
    fn moving_a_child_moves_its_attachment_and_unparenting_leaves_it_in_place() {
        let mut doc = Document::new();
        let spawn = |doc: &mut Document, value: Value| doc.edit("Add", |tx| tx.spawn(Entity::new(value)));
        let cart = json!({ "Transform2D": { "position": [10.0, 0.0], "rotation": 1.0, "scale": [2.0, 2.0] } });
        let cart = spawn(&mut doc, cart);
        let wheel = spawn(&mut doc, json!({ "Transform2D": { "position": [14.0, 3.0] } }));
        doc.edit("Attach", |tx| set_parent(tx, wheel, Some(cart)));
        let at = world_2d(&doc, wheel).unwrap();
        assert!((at.position - Vec2::new(14.0, 3.0)).length() < 1e-4, "it stays: {at:?}");
        let mut to = at;
        to.position = Vec2::new(-5.0, 7.0);
        doc.edit("Move", |tx| place_2d(tx, wheel, &to));
        assert!((world_2d(&doc, wheel).unwrap().position - to.position).length() < 1e-4);
        doc.edit("Loop", |tx| set_parent(tx, cart, Some(wheel)));
        assert_eq!(doc.entity(cart).unwrap().parent(), None, "a loop is refused");
        doc.edit("Detach", |tx| set_parent(tx, wheel, None));
        assert_eq!(doc.entity(wheel).unwrap().parent(), None);
        assert!((world_2d(&doc, wheel).unwrap().position - to.position).length() < 1e-4);
    }

    #[test]
    fn hanging_a_link_off_something_and_taking_it_away_leaves_its_size_to_the_prefab() {
        let mut doc = Document::new();
        for (kind, turned) in [
            ("Transform2D", json!({ "rotation": 0.5, "scale": [2.0, 2.0] })),
            (
                "Transform3D",
                json!({ "rotation": [0.0, 1.0, 0.0, 0.0], "scale": [2.0, 2.0, 2.0] }),
            ),
        ] {
            let file = format!("{kind}.json");
            let at = &[1.0, 2.0, 3.0][..if kind == "Transform2D" { 2 } else { 3 }];
            let own = json!({ kind: { "position": at } });
            let base = doc.edit("Add", |tx| tx.spawn(Entity::new(own.clone())));
            let mut palm = Entity::new(own.clone());
            palm.extra.insert("prefab".into(), file.clone().into());
            let palm = doc.edit("Add", |tx| tx.spawn(palm));
            // Not read yet: nothing is made up for it.
            doc.edit("Set", |tx| set(tx, palm, kind, of_link(tx.doc(), palm, kind).unwrap()));
            assert_eq!(doc.component(palm, kind), Some(&own[kind]));
            let given = Given {
                root: json!({ kind: turned }).as_object().unwrap().clone(),
                ..Given::default()
            };
            doc.give(&file, Some(given));
            assert!(can_hang(&doc, palm, base));
            let before = of_link(&doc, palm, kind).unwrap();
            assert_eq!(before["scale"], turned["scale"]);
            for parent in [Some(base), None] {
                doc.edit("Attach", |tx| set_parent(tx, palm, parent));
                assert_eq!(of_link(&doc, palm, kind).unwrap(), before);
                assert_eq!(doc.component(palm, kind), Some(&own[kind]), "only where it is");
            }
        }
    }

    #[test]
    fn a_link_to_a_prefab_says_only_what_is_different() {
        let mut doc = Document::new();
        let mut crab = Entity::new(json!({ "Transform2D": { "position": [3.0, 4.0] } }));
        crab.extra.insert("prefab".into(), "crab.json".into());
        let crab = doc.edit("Add", |tx| tx.spawn(crab));
        let given = json!({ "Transform2D": { "scale": [2.0, 2.0] }, "Crab": {} });
        let given = Given {
            root: given.as_object().unwrap().clone(),
            ..Given::default()
        };
        doc.give("crab.json", Some(given));
        let mut at = world_2d(&doc, crab).unwrap();
        assert_eq!((at.position, at.scale), (Vec2::new(3.0, 4.0), Vec2::splat(2.0)));
        at.position.x = 5.0;
        doc.edit("Move", |tx| place_2d(tx, crab, &at));
        assert_eq!(
            doc.component(crab, "Transform2D"),
            Some(&json!({ "position": [5.0, 4.0] }))
        );
        at.scale.x = 3.0;
        doc.edit("Scale", |tx| place_2d(tx, crab, &at));
        assert_eq!(world_2d(&doc, crab).unwrap().scale, Vec2::new(3.0, 2.0));
    }

    #[test]
    fn a_child_in_3d_goes_where_it_is_put() {
        let mut doc = Document::new();
        let turned = d3::Transform {
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation: Quat::from_rotation_y(0.7),
            scale: Vec3::splat(2.0),
        };
        let house = Entity::new(json!({ "Transform3D": write_3d(&turned) }));
        let house = doc.edit("Add", |tx| tx.spawn(house));
        let lamp = Entity::new(json!({ "Transform3D": {}, "Attached3D": { "to": house } }));
        let lamp = doc.edit("Add", |tx| tx.spawn(lamp));
        let mut to = turned;
        to.position = Vec3::new(4.0, 0.5, -1.0);
        doc.edit("Move", |tx| place_3d(tx, lamp, &to));
        let at = world_3d(&doc, lamp).unwrap();
        assert!((at.position - to.position).length() < 1e-4);
        assert!(at.rotation.angle_between(to.rotation) < 1e-3);
    }
}
