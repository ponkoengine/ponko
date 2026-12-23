//! Where entities are: their transforms in the document, and in the world
//! once their parents are counted in.

use std::borrow::Cow;

use ponko::d2;
use ponko::d3;
use ponko::prelude::{Quat, Vec2, Vec3};
use serde_json::{Value, json};

use crate::document::{Document, Entity, Id, Tx};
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
fn whole<'d>(doc: &'d Document, id: Id, name: &str) -> Option<Cow<'d, Value>> {
    let own = doc.component(id, name);
    match (own, doc.given(id).and_then(|given| given.get(name))) {
        (Some(own), Some(given)) => Some(Cow::Owned(prefabs::with_changes(given, own))),
        (own, given) => own.or(given).map(Cow::Borrowed),
    }
}

/// `value` without what a link has from its prefab anyway. The position is
/// always the link's own.
fn different(doc: &Document, id: Id, name: &str, mut value: Value) -> Value {
    let given = doc.given(id).and_then(|given| given.get(name));
    if let (Some(given), Some(fields)) = (given, value.as_object_mut()) {
        let plain = match name {
            "Transform2D" => write_2d(&read_2d(given)),
            _ => write_3d(&read_3d(given)),
        };
        fields.retain(|field, value| field == "position" || plain.get(field) != Some(value));
    }
    value
}

/// What hangs off `parent` by `link`, in 2D.
pub fn hang_2d(parent: &d2::Transform, link: &Value, own: &d2::Transform) -> d2::Transform {
    let offset = Vec2::from(floats(link.get("offset"), [0.0; 2]));
    let turn = link.get("rotation").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    d2::Transform {
        position: parent.position + Vec2::from_angle(parent.rotation).rotate(offset * parent.scale),
        rotation: parent.rotation + turn,
        scale: own.scale,
    }
}

/// `own`, which is relative to `root`, in the world.
pub fn under_2d(root: &d2::Transform, own: &d2::Transform) -> d2::Transform {
    d2::Transform {
        position: root.position + Vec2::from_angle(root.rotation).rotate(own.position * root.scale),
        rotation: root.rotation + own.rotation,
        scale: root.scale * own.scale,
    }
}

/// `own`, which is relative to `root`, in the world.
pub fn under_3d(root: &d3::Transform, own: &d3::Transform) -> d3::Transform {
    d3::Transform {
        position: root.position + root.rotation * (root.scale * own.position),
        rotation: (root.rotation * own.rotation).normalize(),
        scale: root.scale * own.scale,
    }
}

/// What hangs off `parent` by `link`, in 3D.
pub fn hang_3d(parent: &d3::Transform, link: &Value) -> d3::Transform {
    let local = link.get("offset").map_or_else(d3::Transform::default, read_3d);
    under_3d(parent, &local)
}

/// How deep parents are followed; deeper is a loop.
const DEPTH: usize = 256;

/// Where `id` is in the 2D world, if it is there.
pub fn world_2d(doc: &Document, id: Id) -> Option<d2::Transform> {
    fn at(doc: &Document, id: Id, depth: usize) -> Option<d2::Transform> {
        let entity = doc.entity(id)?;
        let own = read_2d(&*whole(doc, id, "Transform2D")?);
        let Some(link) = entity.get("Attached") else {
            return Some(own);
        };
        let parent = link.get("to").and_then(Value::as_u64).filter(|_| depth < DEPTH);
        let Some(parent) = parent.and_then(|parent| at(doc, parent, depth + 1)) else {
            return Some(own);
        };
        Some(hang_2d(&parent, link, &own))
    }
    at(doc, id, 0)
}

/// Where `id` is in the 3D world, if it is there.
pub fn world_3d(doc: &Document, id: Id) -> Option<d3::Transform> {
    fn at(doc: &Document, id: Id, depth: usize) -> Option<d3::Transform> {
        let entity = doc.entity(id)?;
        let own = read_3d(&*whole(doc, id, "Transform3D")?);
        let Some(link) = entity.get("Attached3D") else {
            return Some(own);
        };
        let parent = link.get("to").and_then(Value::as_u64).filter(|_| depth < DEPTH);
        let Some(parent) = parent.and_then(|parent| at(doc, parent, depth + 1)) else {
            return Some(own);
        };
        Some(hang_3d(&parent, link))
    }
    at(doc, id, 0)
}

fn divide(a: f32, b: f32) -> f32 {
    if b == 0.0 { a } else { a / b }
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
        let offset = Vec2::from_angle(-parent.rotation).rotate(to.position - parent.position);
        let offset = [divide(offset.x, parent.scale.x), divide(offset.y, parent.scale.y)];
        let link = json!({ "to": up, "offset": nums(&offset), "rotation": num(to.rotation - parent.rotation) });
        tx.set(id, "Attached", link);
    }
    let value = different(tx.doc(), id, "Transform2D", write_2d(to));
    tx.set(id, "Transform2D", value);
}

/// Puts `id` at `to` in the 3D world: through its attachment if it has one.
pub fn place_3d(tx: &mut Tx, id: Id, to: &d3::Transform) {
    let mut to = *to;
    to.position = to.position.to_array().map(neat).into();
    let to = &to;
    let parent = tx
        .doc()
        .entity(id)
        .and_then(|e| e.get("Attached3D")?.get("to")?.as_u64());
    if let Some((up, parent)) = parent.and_then(|up| Some((up, world_3d(tx.doc(), up)?))) {
        let inverse = parent.rotation.inverse();
        let by = |v: Vec3| {
            let s = parent.scale;
            Vec3::new(divide(v.x, s.x), divide(v.y, s.y), divide(v.z, s.z))
        };
        let offset = d3::Transform {
            position: by(inverse * (to.position - parent.position)),
            rotation: (inverse * to.rotation).normalize(),
            scale: by(to.scale),
        };
        tx.set(id, "Attached3D", json!({ "to": up, "offset": write_3d(&offset) }));
    }
    let value = different(tx.doc(), id, "Transform3D", write_3d(to));
    tx.set(id, "Transform3D", value);
}

/// Hangs `id` off `parent` (or off nothing), leaving it where it is.
pub fn set_parent(tx: &mut Tx, id: Id, parent: Option<Id>) {
    if parent.is_some_and(|parent| tx.doc().is_under(parent, id)) {
        return; // It would hang off itself.
    }
    let (flat, solid) = (world_2d(tx.doc(), id), world_3d(tx.doc(), id));
    tx.unlist_child(id);
    for link in crate::document::LINKS {
        if tx.doc().component(id, link).is_some() {
            tx.remove(id, link);
        }
    }
    let has = |tx: &Tx, id: Id, name: &str| whole(tx.doc(), id, name).is_some();
    if let Some(at) = solid {
        if let Some(parent) = parent.filter(|&parent| has(tx, parent, "Transform3D")) {
            tx.set(id, "Attached3D", json!({ "to": parent }));
        }
        place_3d(tx, id, &at);
    } else if let Some(at) = flat {
        if let Some(parent) = parent.filter(|&parent| has(tx, parent, "Transform2D")) {
            tx.set(id, "Attached", json!({ "to": parent }));
        }
        place_2d(tx, id, &at);
    }
}

/// Whether `child` could hang off `parent`: both flat, or both solid.
pub fn can_hang(child: &Entity, parent: &Entity) -> bool {
    ["Transform2D", "Transform3D"]
        .iter()
        .any(|name| child.has(name) && parent.has(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_child_moves_its_attachment_and_unparenting_leaves_it_in_place() {
        let mut doc = Document::new();
        let spawn = |doc: &mut Document, value: Value| doc.edit("Add", |tx| tx.spawn(Entity::new(value), None));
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
    fn a_link_to_a_prefab_says_only_what_is_different() {
        let mut doc = Document::new();
        let mut crab = Entity::new(json!({ "Transform2D": { "position": [3.0, 4.0] } }));
        crab.extra.insert("prefab".into(), "crab.json".into());
        let crab = doc.edit("Add", |tx| tx.spawn(crab, None));
        let given = json!({ "Transform2D": { "scale": [2.0, 2.0] }, "Crab": {} });
        doc.give("crab.json", given.as_object().cloned());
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
        let house = doc.edit("Add", |tx| tx.spawn(house, None));
        let lamp = Entity::new(json!({ "Transform3D": {}, "Attached3D": { "to": house } }));
        let lamp = doc.edit("Add", |tx| tx.spawn(lamp, None));
        let mut to = turned;
        to.position = Vec3::new(4.0, 0.5, -1.0);
        doc.edit("Move", |tx| place_3d(tx, lamp, &to));
        let at = world_3d(&doc, lamp).unwrap();
        assert!((at.position - to.position).length() < 1e-4);
        assert!(at.rotation.angle_between(to.rotation) < 1e-3);
    }
}
