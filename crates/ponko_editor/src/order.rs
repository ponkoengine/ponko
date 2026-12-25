//! What is in front of what in 2D. Higher `z` is drawn over lower; here it
//! is found for a thing that goes one further to the front or the back,
//! into a layer, or in front of what it is dropped on.

use std::collections::HashSet;

use ponko::prelude::*;
use serde_json::Value;

use crate::document::{Document, Id, Tx};
use crate::entities;
use crate::json::num;
use crate::layers::Layers;
use crate::level::Level;
use crate::overrides;
use crate::places::Spot;
use crate::prefabs::with_changes;
use crate::schema::Catalog;
use crate::stage::{Place, Stage};
use crate::{components, transform};

/// The components with a `z`.
const WITH_Z: [&str; 4] = ["Sprite", "Text2D", "Skeleton2D", "ParticleEmitter2D"];

/// How far around its place something without a picture counts, in pixels.
const AROUND: f32 = 8.0;

/// One `z` of an entity: of a component of its own, or of a part of the
/// prefab it is made of.
#[derive(Clone, Debug, PartialEq)]
struct Leaf {
    part: Option<String>,
    component: &'static str,
    z: f32,
}

fn z_of(value: &Value) -> f32 {
    value.get("z").and_then(Value::as_f64).unwrap_or(0.0) as f32
}

fn leaves(doc: &Document, id: Id) -> Vec<Leaf> {
    let own = WITH_Z.iter().filter_map(|&component| {
        let z = z_of(&*transform::whole(doc, id, component)?);
        Some(Leaf {
            part: None,
            component,
            z,
        })
    });
    let mut out: Vec<Leaf> = own.collect();
    let Some(parts) = doc.given_parts(id) else { return out };
    let changes = doc.entity(id).and_then(|e| e.extra.get("parts"));
    for (name, given) in parts {
        let change = changes.and_then(|all| all.get(name)).unwrap_or(&Value::Null);
        if change["gone"] == true {
            continue;
        }
        for component in WITH_Z.into_iter().filter(|&c| given.contains_key(c)) {
            if change["remove"]
                .as_array()
                .is_some_and(|list| list.iter().any(|c| c == component))
            {
                continue;
            }
            let given = &given[component];
            let z = match &change["components"][component] {
                Value::Null => z_of(given),
                change => z_of(&with_changes(given, change)),
            };
            let part = Some(name.clone());
            out.push(Leaf { part, component, z });
        }
    }
    out
}

/// The `z` to say of `id`: its own, or the highest of its parts.
pub fn of(doc: &Document, id: Id) -> Option<f32> {
    let leaves = leaves(doc, id);
    let own = leaves.iter().find(|leaf| leaf.part.is_none()).map(|leaf| leaf.z);
    own.or_else(|| leaves.iter().map(|leaf| leaf.z).reduce(f32::max))
}

/// Writes `z` for one of them, or nothing where the prefab says the same.
fn write(tx: &mut Tx, catalog: &Catalog, id: Id, leaf: &Leaf, z: f32) {
    let z = num(z);
    let Some(part) = &leaf.part else {
        let mut value = components::value(catalog, tx.doc(), id, leaf.component, false);
        if value["z"].as_f64() != z.as_f64() {
            value["z"] = z;
            components::put(tx, catalog, id, leaf.component, value);
        }
        return;
    };
    let given = tx
        .doc()
        .given_parts(id)
        .and_then(|parts| parts.get(part)?.get(leaf.component));
    let same = given.is_some_and(|given| Some(z_of(given)) == z.as_f64().map(|z| z as f32));
    overrides::set_in_part(tx, id, part, leaf.component, "z", (!same).then_some(z));
}

/// The way through the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Front,
    Back,
}

/// The roundest number between two others, the lower one first; the second
/// may be infinite. Near the lower one if there are several.
fn between(low: f32, high: f32) -> f32 {
    let (low, high) = (f64::from(low), f64::from(high));
    let next = low.floor() + 1.0;
    if next < high {
        return next as f32;
    }
    for parts in [2.0, 10.0, 20.0, 100.0, 1000.0, 10000.0] {
        // In whole parts, so that 0.1 is that and not 0.10000000000000009.
        let first = (low * parts + 1e-6).floor() + 1.0;
        let last = (high * parts - 1e-6).ceil() - 1.0;
        if first <= last {
            // In the middle, to leave room on both sides.
            return ((first + ((last - first) / 2.0).floor()) / parts) as f32;
        }
    }
    f64::midpoint(low, high) as f32
}

/// The numbers of `moving` on the other side of `low`, but below `high`: as
/// far apart as they were if there is room, in the same order in any case.
fn above(moving: &[f32], low: f32, high: f32) -> Vec<f32> {
    let least = moving.iter().copied().fold(f32::INFINITY, f32::min);
    let most = moving.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let first = between(low, high);
    if first + (most - least) < high {
        // Rounded, so that 0.1 and 0.2 aren't 0.3000001 afterwards.
        let tidy = |z: f32| ((f64::from(z) * 1e4).round() / 1e4) as f32;
        return moving.iter().map(|z| tidy(first + (z - least))).collect();
    }
    let mut steps: Vec<f32> = moving.to_vec();
    steps.sort_by(f32::total_cmp);
    steps.dedup();
    let mut at = low;
    let mut places = Vec::new();
    for _ in &steps {
        at = between(at, high);
        places.push(at);
    }
    let place = |z: &f32| steps.iter().position(|step| step == z).map_or(first, |i| places[i]);
    moving.iter().map(place).collect()
}

/// Where `moving` go to be past the next of those they overlap, or past
/// `all` others with `end`. `None` if nothing is there.
fn past(moving: &[f32], overlapping: &[f32], all: &[f32], way: Way, end: bool) -> Option<Vec<f32>> {
    if way == Way::Back {
        // The same seen from behind.
        let turned = |list: &[f32]| list.iter().map(|z| -z).collect::<Vec<f32>>();
        let to = past(&turned(moving), &turned(overlapping), &turned(all), Way::Front, end)?;
        // Without a zero that is less than nothing.
        return Some(to.iter().map(|z| 0.0 - z).collect());
    }
    let least = moving.iter().copied().reduce(f32::min)?;
    if end {
        let most = all.iter().copied().reduce(f32::max)?;
        return (most >= least).then(|| above(moving, most, f32::INFINITY));
    }
    let next = overlapping.iter().copied().filter(|z| *z >= least).reduce(f32::min)?;
    let behind = all.iter().copied().filter(|z| *z > next).fold(f32::INFINITY, f32::min);
    Some(above(moving, next, behind))
}

/// Four corners in the world.
type Area = [Vec2; 4];

/// Whether two rectangles, turned as they are, have a point in common.
fn overlap(a: &Area, b: &Area) -> bool {
    let apart = |a: &Area, b: &Area| {
        (0..4).any(|i| {
            let way = (a[(i + 1) % 4] - a[i]).perp();
            let ends = |area: &Area| {
                let along = area.map(|p| p.dot(way));
                let low = along.into_iter().fold(f32::INFINITY, f32::min);
                (low, along.into_iter().fold(f32::NEG_INFINITY, f32::max))
            };
            let ((a_low, a_high), (b_low, b_high)) = (ends(a), ends(b));
            way != Vec2::ZERO && (a_high <= b_low || b_high <= a_low)
        })
    };
    !apart(a, b) && !apart(b, a)
}

fn area(spot: &Spot) -> Option<Area> {
    if let Some(quad) = &spot.quad {
        return Some(quad.corners);
    }
    let at = spot.flat?.position;
    Some([vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)].map(|c| at + c * AROUND))
}

/// Each `z` of `id` with where that lies.
fn seen(doc: &Document, stage: &Stage, id: Id) -> Vec<(f32, Area)> {
    let named: Vec<(&str, &Spot)> = stage.named_parts(id).collect();
    let spot = |leaf: &Leaf| match &leaf.part {
        None => stage.spot(id),
        Some(part) => named.iter().find(|(name, _)| name == part).map(|(_, spot)| *spot),
    };
    let leaves = leaves(doc, id);
    leaves
        .iter()
        .filter_map(|leaf| Some((leaf.z, area(spot(leaf)?)?)))
        .collect()
}

/// What of the selection moves, with what hangs off it.
fn moving(level: &Level) -> Vec<Id> {
    let tree = level.doc.tree();
    let tops = entities::topmost(&level.doc, level.selection.ids());
    let free = tops.into_iter().filter(|id| !level.locked.contains(id));
    free.flat_map(|id| tree.with_descendants(id)).collect()
}

/// Moves the selection past the next thing it overlaps, or past everything
/// in the level with `end`.
///
/// # Errors
/// Says why nothing changed.
pub fn bring(level: &mut Level, catalog: &Catalog, way: Way, end: bool) -> Result<(), String> {
    let ids = moving(level);
    let own: Vec<(Id, Leaf)> = ids
        .iter()
        .flat_map(|&id| leaves(&level.doc, id).into_iter().map(move |leaf| (id, leaf)))
        .collect();
    if own.is_empty() {
        let shown = level.selection.ids().iter().any(|id| level.locked.contains(id));
        return Err(if shown {
            "It is locked: unlock it to bring it to the front or the back".into()
        } else {
            "Only pictures and particles are in front or behind".into()
        });
    }
    let zs: Vec<f32> = own.iter().map(|(_, leaf)| leaf.z).collect();
    let stage = level.stage_now().ok_or("The level isn't loaded yet")?;
    let set: HashSet<Id> = ids.iter().copied().collect();
    let mine: Vec<(f32, Area)> = ids.iter().flat_map(|&id| seen(&level.doc, stage, id)).collect();
    let (mut all, mut overlapping) = (Vec::new(), Vec::new());
    for &id in level
        .doc
        .ids()
        .iter()
        .filter(|id| !set.contains(id) && !level.hidden.contains(id))
    {
        for (z, area) in seen(&level.doc, stage, id) {
            all.push(z);
            if mine.iter().any(|(_, own)| overlap(own, &area)) {
                overlapping.push(z);
            }
        }
    }
    let Some(to) = past(&zs, &overlapping, &all, way, end) else {
        return Err(match (way, end) {
            (Way::Front, true) => "It is in front of everything already".into(),
            (Way::Back, true) => "It is behind everything already".into(),
            (Way::Front, false) => "Nothing it overlaps is in front of it".into(),
            (Way::Back, false) => "Nothing it overlaps is behind it".into(),
        });
    };
    let label = match (way, end) {
        (Way::Front, false) => "Bring Forward",
        (Way::Back, false) => "Send Back",
        (Way::Front, true) => "Bring to Front",
        (Way::Back, true) => "Send to Back",
    };
    level.doc.edit(label, |tx| {
        for ((id, leaf), z) in own.iter().zip(to) {
            write(tx, catalog, *id, leaf, z);
        }
    });
    Ok(())
}

/// Puts `ids`, with what hangs off them, between two others: right in front
/// of `low`, or right behind `high` if there is no `low`. They stay within
/// `ends`, those of a layer.
pub fn put_between(
    level: &mut Level,
    catalog: &Catalog,
    ids: &[Id],
    low: Option<f32>,
    high: Option<f32>,
    ends: (f32, f32),
) {
    let tree = level.doc.tree();
    let ids = entities::topmost(&level.doc, ids);
    let own: Vec<(Id, Leaf)> = ids
        .iter()
        .flat_map(|&id| tree.with_descendants(id))
        .flat_map(|id| leaves(&level.doc, id).into_iter().map(move |leaf| (id, leaf)))
        .collect();
    let zs: Vec<f32> = own.iter().map(|(_, leaf)| leaf.z).collect();
    let to: Vec<f32> = match (low, high) {
        (Some(low), high) => above(&zs, low, high.unwrap_or(ends.1)),
        (None, Some(high)) => {
            let turned: Vec<f32> = zs.iter().map(|z| -z).collect();
            above(&turned, -high, -ends.0).iter().map(|z| 0.0 - z).collect()
        }
        (None, None) => return,
    };
    let label = format!("Change Order of {}", entities::describe(&level.doc, &ids));
    level.doc.edit(label, |tx| {
        for ((id, leaf), z) in own.iter().zip(to) {
            write(tx, catalog, *id, leaf, z);
        }
    });
}

/// Puts `ids` into layer `at`, in front of what is there.
pub fn put_into(level: &mut Level, catalog: &Catalog, layers: &Layers, ids: &[Id], at: usize) {
    let set: HashSet<Id> = ids.iter().copied().collect();
    let others = level.doc.ids().iter().filter(|id| !set.contains(id));
    let there = others
        .filter_map(|&id| of(&level.doc, id))
        .filter(|z| layers.at(*z) == Some(at));
    let ends = layers.range(at);
    // The first has the number of the layer.
    let below = there.reduce(f32::max).unwrap_or(layers.list[at].z - 1.0).max(ends.0);
    put_between(level, catalog, ids, Some(below), None, ends);
}

/// Has `id`, which is new, be in the layer chosen last, and in front of
/// what of that is seen at `at`. `was` keeps what it had itself, for one
/// that is still dragged around.
pub fn place_new(
    tx: &mut Tx,
    catalog: &Catalog,
    stage: &Stage,
    layers: &Layers,
    id: Id,
    at: Vec2,
    was: &mut Option<Vec<f32>>,
) {
    let mut own = leaves(tx.doc(), id);
    match was {
        Some(was) if was.len() == own.len() => own.iter_mut().zip(was).for_each(|(leaf, z)| leaf.z = *z),
        // Also when the prefab it is made of was read only now.
        _ => *was = Some(own.iter().map(|leaf| leaf.z).collect()),
    }
    let Some(least) = own.iter().map(|leaf| leaf.z).reduce(f32::min) else {
        return;
    };
    let chosen = layers.chosen();
    let inside = |z: f32| chosen.is_none_or(|chosen| layers.at(z) == Some(chosen));
    let others = tx.doc().ids().iter().copied().filter(|&other| other != id);
    let there = stage.shown(others.collect::<Vec<Id>>());
    let quads = there.filter_map(|spot| spot.quad.as_ref()).filter(|q| q.hit(at));
    let top = quads.map(|q| q.z).filter(|z| inside(*z)).reduce(f32::max);
    let (start, end) = chosen.map_or((0.0, f32::INFINITY), |i| (layers.list[i].z, layers.range(i).1));
    let zs: Vec<f32> = own.iter().map(|leaf| leaf.z).collect();
    let to = match top {
        Some(top) if top >= least || !inside(least) => above(&zs, top, end),
        _ if inside(least) => zs,
        _ => zs.iter().map(|z| start + (z - least)).collect(),
    };
    for (leaf, z) in own.iter().zip(to) {
        write(tx, catalog, id, leaf, z);
    }
}

/// The same for one that is there already, without a drag.
pub fn settle(level: &mut Level, catalog: &Catalog, layers: &Layers, id: Id, place: Place) {
    let (doc, _, stage) = level.parts();
    if let (Place::Flat(at), Some(stage)) = (place, stage) {
        doc.edit("Add", |tx| place_new(tx, catalog, stage, layers, id, at, &mut None));
    }
}

/// The rows of a list from front to back: each entity with a `z`.
pub fn rows(doc: &Document) -> Vec<(Id, f32)> {
    let mut list: Vec<(Id, f32)> = doc.ids().iter().filter_map(|&id| Some((id, of(doc, id)?))).collect();
    // Of the same number the later one in the level is drawn later.
    list.reverse();
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Entity;
    use serde_json::json;

    #[test]
    fn a_free_number_is_round_and_nothing_else_moves() {
        assert_eq!(between(0.0, f32::INFINITY), 1.0);
        assert_eq!(between(0.0, 10.0), 1.0);
        assert_eq!(between(0.0, 1.0), 0.5);
        assert_eq!(between(0.5, 1.0), 0.7);
        assert_eq!(between(0.7, 0.8), 0.75);
        assert_eq!(between(-1.0, 0.0), -0.5);
        let mut high = 1.0;
        for _ in 0..12 {
            let next = between(0.0, high);
            assert!(next > 0.0 && next < high, "{next} below {high}");
            high = next;
        }
    }

    #[test]
    fn one_press_goes_past_the_next_that_overlaps() {
        // The bush at 0, the player at 0, a sign at 3 beside them.
        let to = |z: f32, way| past(&[z], &[0.0], &[0.0, 3.0], way, false).map(|to| to[0]);
        assert_eq!(to(0.0, Way::Front), Some(1.0));
        assert_eq!(to(1.0, Way::Front), None);
        assert_eq!(to(1.0, Way::Back), Some(-1.0));
        assert_eq!(past(&[0.0], &[], &[0.0, 3.0], Way::Front, true), Some(vec![4.0]));
        assert_eq!(past(&[5.0], &[], &[0.0, 3.0], Way::Front, true), None);
        // Several keep their distances, and squeeze in where they must.
        assert_eq!(
            past(&[0.0, 2.0], &[1.0], &[1.0], Way::Front, false),
            Some(vec![2.0, 4.0])
        );
        assert_eq!(
            past(&[0.0, 2.0], &[1.0], &[1.0, 2.0], Way::Front, false),
            Some(vec![1.5, 1.7])
        );
    }

    #[test]
    fn turned_things_overlap_where_they_are() {
        let square = [vec2(0.0, 0.0), vec2(10.0, 0.0), vec2(10.0, 10.0), vec2(0.0, 10.0)];
        let by = |x: f32, y: f32| square.map(|p| p + vec2(x, y));
        assert!(overlap(&square, &by(9.0, 9.0)));
        assert!(!overlap(&square, &by(10.0, 0.0)), "side by side");
        // The box around the diamond reaches the corner, the diamond doesn't.
        let diamond = [vec2(18.0, 8.0), vec2(28.0, 18.0), vec2(18.0, 28.0), vec2(8.0, 18.0)];
        assert!(!overlap(&square, &diamond));
    }

    #[test]
    fn parts_of_a_prefab_go_along_as_changes_of_the_instance() {
        let mut level = Level::new("a.json", std::path::Path::new("a.json"), Document::default());
        let mut link = Entity::new(json!({}));
        link.extra.insert("prefab".into(), "tree.json".into());
        let id = level.doc.edit("Add", |tx| tx.spawn(link));
        let sprite = |z: f32| json!({ "Sprite": { "texture": "t.png", "z": z } });
        let map = |value: Value| value.as_object().unwrap().clone();
        let given = crate::document::Given {
            root: map(sprite(0.0)),
            parts: [("2".to_string(), map(sprite(1.0)))].into(),
            ..Default::default()
        };
        level.doc.give("tree.json", Some(given));
        assert_eq!(of(&level.doc, id), Some(0.0));
        let all = (f32::NEG_INFINITY, f32::INFINITY);
        put_between(&mut level, &Catalog::default(), &[id], Some(4.0), None, all);
        let entity = level.doc.entity(id).unwrap();
        assert_eq!(entity.components["Sprite"], json!({ "z": 5.0 }));
        assert_eq!(
            entity.extra["parts"]["2"]["components"],
            json!({ "Sprite": { "z": 6.0 } })
        );
        put_between(&mut level, &Catalog::default(), &[id], Some(-1.0), None, all);
        let entity = level.doc.entity(id).unwrap();
        assert!(entity.components.is_empty() && !entity.extra.contains_key("parts"));
    }
}
