//! Where things are: placing, moving, turning, hanging one on another, and
//! where the view looks from.

use glam::EulerRot;
use ponko::prelude::{Quat, Vec2, Vec3};
use ponko::{d2, d3};
use serde_json::{Value, json};

use super::params::{self, floats, said};
use super::{Does, Method, NO_LEVEL};
use crate::document::{Document, Entity, Id};
use crate::editor::Editor;
use crate::level::{Framing, Level};
use crate::project::{AssetKind, Project};
use crate::stage::Place;
use crate::tools::gizmo::Ray;
use crate::tools::pick;
use crate::view::Kind;
use crate::{arrange, entities, level_view, placing, prefabs, transform};

/// Whether the level is looked at as a 3D one.
pub fn is_solid(level: &Level) -> bool {
    level.camera.kind == Kind::Solid
}

/// How far: `offset`, of two or three numbers.
pub fn offset(params: &Value) -> Result<Option<Vec3>, String> {
    point(params, "offset")
}

/// Two or three numbers.
fn point(params: &Value, name: &str) -> Result<Option<Vec3>, String> {
    if said(params, name)
        .and_then(Value::as_array)
        .is_some_and(|list| list.len() == 2)
    {
        let [x, y] = floats::<2>(params, name)?.unwrap_or_default();
        return Ok(Some(Vec3::new(x, y, 0.0)));
    }
    Ok(floats::<3>(params, name)?.map(Vec3::from))
}

/// The ray through point `at` of the level's view, as it was last drawn.
fn ray(level: &mut Level, at: Vec2) -> Result<Ray, String> {
    let camera = level.camera;
    if camera.kind == Kind::Flat {
        let (_, _, stage) = level.parts();
        stage.ok_or(NOT_DRAWN)?;
        return Ok(Ray::flat(camera.to_world(at, level.size)));
    }
    let stage = level.stage_mut().ok_or(NOT_DRAWN)?;
    Ok(Ray::from_screen(stage.lens(), at))
}

const NOT_DRAWN: &str = "the level isn't drawn, so nothing can be found by a point of its view; use world points";

/// The steps things are put on.
#[derive(Clone, Copy)]
struct Snap {
    step: f32,
    /// In radians.
    angle: f32,
    scale: f32,
}

/// `snap`: true, the step alone, or `{ step, angle, scale }`.
fn snap(params: &Value, solid: bool) -> Result<Option<Snap>, String> {
    let usual = Snap {
        step: if solid { 0.5 } else { 8.0 },
        angle: 15f32.to_radians(),
        scale: 0.1,
    };
    let number = |value: &Value| {
        let number = value.as_f64().filter(|n| *n > 0.0 && n.is_finite());
        number
            .map(|n| n as f32)
            .ok_or("`snap` takes positive numbers".to_string())
    };
    Ok(match said(params, "snap") {
        None | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(usual),
        Some(step @ Value::Number(_)) => Some(Snap {
            step: number(step)?,
            ..usual
        }),
        Some(Value::Object(said)) => {
            let get = |key: &str, or: f32| said.get(key).map_or(Ok(or), number);
            Some(Snap {
                step: get("step", usual.step)?,
                angle: said
                    .get("angle")
                    .map_or(Ok(usual.angle), |v| number(v).map(f32::to_radians))?,
                scale: get("scale", usual.scale)?,
            })
        }
        Some(_) => return Err("`snap` must be true, a step, or { step, angle, scale }".into()),
    })
}

fn round(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}

// Placing ------------------------------------------------------------------

/// Where a new thing goes: `at`, else under point `screen` of the view, else
/// where the view looks.
fn place_of(level: &mut Level, params: &Value) -> Result<Place, String> {
    let solid = is_solid(level);
    let place = if let Some(at) = point(params, "at")? {
        if solid {
            Place::Solid(at)
        } else {
            Place::Flat(at.truncate())
        }
    } else if let Some(at) = floats::<2>(params, "screen")? {
        let ray = ray(level, at.into())?;
        if solid {
            let on = level
                .stage_now()
                .and_then(|stage| pick::surface(&level.doc, stage, &ray, |_| true));
            Place::Solid(on.map_or_else(|| ray.ground(0.0, 10.0), |(at, _)| at))
        } else {
            Place::Flat(ray.from.truncate())
        }
    } else {
        level_view::middle(level)
    };
    Ok(match (place, snap(params, solid)?) {
        (place, None) => place,
        (Place::Flat(at), Some(snap)) => Place::Flat(at.to_array().map(|v| round(v, snap.step)).into()),
        (Place::Solid(at), Some(snap)) => Place::Solid(at.to_array().map(|v| round(v, snap.step)).into()),
    })
}

/// What file `name` becomes where nothing is drawn, so that its size isn't
/// known: a link to the prefab, the picture or the model as it is.
fn undrawn(editor: &Editor, project: &Project, name: &str) -> Result<Entity, String> {
    let with = |component: &str, field: &str| {
        let mut value = editor.catalog.new_value(component);
        value[field] = json!(name);
        Entity::new(json!({ component: value }))
    };
    match project.kind(name) {
        AssetKind::Prefab | AssetKind::Effect => Ok(prefabs::link_to(name)),
        AssetKind::Image => Ok(with("Sprite", "texture")),
        AssetKind::Model => Ok(with("Model", "mesh")),
        kind => Err(format!(
            "{name} ({}) can't be placed where the level isn't drawn",
            kind.name()
        )),
    }
}

inventory::submit! {
    Method::new(
        "editor.place",
        Does::Changes,
        &["path", "at", "screen", "snap", "name", "parent"],
        "Puts a file of the assets into the level as dropping it there does: a prefab, a model, a picture, a sound",
        |editor, params| {
            let path = params::needed_text(params, "path")?;
            let parent = said(params, "parent").map(|_| params::entity(editor, params, "parent")).transpose()?;
            let project = editor.project.as_ref().ok_or("no project is open")?;
            if project.asset(path).is_none() && !path.contains('#') {
                let all: Vec<&str> = project.assets.iter().filter(|a| !a.folder).map(|a| a.name.as_str()).collect();
                return Err(format!("the assets have no file `{path}`{}", super::near(path, &all)));
            }
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            let place = place_of(level, params)?;
            let entity = if level.stage_now().is_some() {
                let (level, project) = editor.level_and_project();
                let (level, project) = (level.ok_or(NO_LEVEL)?, project.ok_or("no project is open")?);
                level.entity_for(project, path, place)?
            } else {
                let project = editor.project.as_ref().ok_or("no project is open")?;
                placing::named(undrawn(editor, project, path)?, path)
            };
            let mut entity = entity;
            if let Some(name) = params::text(params, "name")? {
                entity.components.insert("EntityName".into(), json!(name));
            }
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            // A link says its place itself, whatever its prefab says.
            let id = entities::add(level, entity, place);
            if let Some(parent) = parent {
                hang(level, id, Some(parent))?;
            }
            Ok(json!({ "entity": id, "name": level.doc.label(id) }))
        },
    )
}

inventory::submit! {
    Method::new(
        "editor.add",
        Does::Changes,
        &["what", "at", "screen", "snap", "name"],
        "Adds one of the things of Add Entity, by its name there; without `what` it lists them",
        |editor, params| {
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            let all = entities::presets(level.camera.kind);
            let asks = params.as_object().is_none_or(serde_json::Map::is_empty);
            let Some(what) = (if asks { None } else { Some(params::needed_text(params, "what")?) }) else {
                let list = all.iter().map(|p| json!({ "what": p.name, "group": p.group }));
                return Ok(json!({ "things": list.collect::<Vec<_>>() }));
            };
            let Some(preset) = all.iter().find(|p| p.name.eq_ignore_ascii_case(what)) else {
                let names: Vec<&str> = all.iter().map(|p| p.name).collect();
                return Err(format!("there is no `{what}` to add{}", super::near(what, &names)));
            };
            let place = place_of(level, params)?;
            let (level, catalog, layers) = editor.level_and_layers();
            let level = level.ok_or(NO_LEVEL)?;
            let id = entities::add_preset(level, catalog, preset, place);
            crate::order::settle(level, catalog, layers, id, place);
            if let Some(name) = params::text(params, "name")? {
                entities::rename(level, id, name);
            }
            Ok(json!({ "entity": id, "name": level.doc.label(id) }))
        },
    )
}

// Moving --------------------------------------------------------------------

/// Everything that is moved must be somewhere, in the same kind of world.
fn starts<T>(
    doc: &Document,
    ids: &[Id],
    at: fn(&Document, Id) -> Option<T>,
    name: &str,
) -> Result<Vec<(Id, T)>, String> {
    let of = |&id: &Id| {
        at(doc, id)
            .map(|at| (id, at))
            .ok_or_else(|| format!("`{}` ({id}) has no {name}", doc.label(id)))
    };
    ids.iter().map(of).collect()
}

/// A factor for each axis: `scale`, a number or one for each.
fn factors<const N: usize>(params: &Value) -> Result<Option<[f32; N]>, String> {
    match said(params, "scale") {
        Some(Value::Number(all)) => Ok(Some([all.as_f64().unwrap_or(1.0) as f32; N])),
        _ => floats::<N>(params, "scale"),
    }
}

fn is_local(params: &Value) -> Result<bool, String> {
    match params::text(params, "space")? {
        None | Some("world") => Ok(false),
        Some("local") => Ok(true),
        Some(other) => Err(format!("`space` must be \"world\" or \"local\" (got {other:?})")),
    }
}

fn move_solid(doc: &mut Document, ids: &[Id], params: &Value) -> Result<(), String> {
    let mut all = starts(doc, ids, transform::world_3d, "Transform3D")?;
    let snap = snap(params, true)?;
    let first = all[0].1.rotation;
    let axes = if is_local(params)? { first } else { Quat::IDENTITY };
    if let Some(by) = floats::<3>(params, "translate")? {
        let by = axes * Vec3::from(by);
        for (_, at) in &mut all {
            at.position += by;
            if let Some(snap) = snap {
                at.position = at.position.to_array().map(|v| round(v, snap.step)).into();
            }
        }
    }
    if let Some(by) = floats::<3>(params, "rotate")? {
        let by = by.map(|degrees| {
            let angle = degrees.to_radians();
            snap.map_or(angle, |snap| round(angle, snap.angle))
        });
        // About X, then Y, then Z, of the world or of the first one.
        let turn = axes * Quat::from_euler(EulerRot::ZYX, by[2], by[1], by[0]) * axes.inverse();
        let middle = all.iter().map(|(_, at)| at.position).sum::<Vec3>() / all.len() as f32;
        for (_, at) in &mut all {
            at.position = middle + turn * (at.position - middle);
            at.rotation = (turn * at.rotation).normalize();
        }
    }
    if let Some(by) = factors::<3>(params)? {
        let by = snap.map_or(by, |snap| by.map(|v| round(v, snap.scale)));
        for (_, at) in &mut all {
            at.scale *= Vec3::from(by);
        }
    }
    let whole = |at: &d3::Transform| at.position.is_finite() && at.rotation.is_finite() && at.scale.is_finite();
    if let Some((id, _)) = all.iter().find(|(_, at)| !whole(at)) {
        return Err(format!("{id} would be too far away or too large"));
    }
    doc.edit(format!("Move {}", entities::describe(doc, ids)), |tx| {
        for (id, at) in &all {
            transform::place_3d(tx, *id, at);
        }
    });
    Ok(())
}

fn move_flat(doc: &mut Document, ids: &[Id], params: &Value) -> Result<(), String> {
    let mut all = starts(doc, ids, transform::world_2d, "Transform2D")?;
    let snap = snap(params, false)?;
    let turned = if is_local(params)? { all[0].1.rotation } else { 0.0 };
    if let Some(by) = floats::<2>(params, "translate")? {
        let by = Vec2::from_angle(turned).rotate(by.into());
        for (_, at) in &mut all {
            at.position += by;
            if let Some(snap) = snap {
                at.position = at.position.to_array().map(|v| round(v, snap.step)).into();
            }
        }
    }
    if let Some(by) = said(params, "rotate") {
        let by = by.as_f64().ok_or("in 2D `rotate` is a number of degrees")? as f32;
        let by = snap.map_or(by.to_radians(), |snap| round(by.to_radians(), snap.angle));
        let middle = all.iter().map(|(_, at)| at.position).sum::<Vec2>() / all.len() as f32;
        for (_, at) in &mut all {
            at.position = middle + Vec2::from_angle(by).rotate(at.position - middle);
            at.rotation += by;
        }
    }
    if let Some(by) = factors::<2>(params)? {
        let by = snap.map_or(by, |snap| by.map(|v| round(v, snap.scale)));
        for (_, at) in &mut all {
            at.scale *= Vec2::from(by);
        }
    }
    let whole = |at: &d2::Transform| at.position.is_finite() && at.rotation.is_finite() && at.scale.is_finite();
    if let Some((id, _)) = all.iter().find(|(_, at)| !whole(at)) {
        return Err(format!("{id} would be too far away or too large"));
    }
    doc.edit(format!("Move {}", entities::describe(doc, ids)), |tx| {
        for (id, at) in &all {
            transform::place_2d(tx, *id, at);
        }
    });
    Ok(())
}

inventory::submit! {
    Method::new(
        "editor.transform",
        Does::Changes,
        &["entities", "translate", "rotate", "scale", "space", "snap"],
        "Moves, turns (degrees, about their middle) and scales entities; what hangs off them goes along",
        |editor, params| {
            let ids = params::needed_entities(editor, params)?;
            if ["translate", "rotate", "scale"].iter().all(|name| said(params, name).is_none()) {
                return Err("give at least one of `translate`, `rotate` and `scale`".into());
            }
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            let ids = entities::topmost(&level.doc, &ids);
            let solid = transform::has(&level.doc, ids[0], "Transform3D");
            let (name, moved) = if solid {
                ("Transform3D", move_solid(&mut level.doc, &ids, params))
            } else {
                ("Transform2D", move_flat(&mut level.doc, &ids, params))
            };
            moved?;
            let at = |id: Id| {
                if solid {
                    transform::world_3d(&level.doc, id).map(|at| transform::write_3d(&at))
                } else {
                    transform::world_2d(&level.doc, id).map(|at| transform::write_2d(&at))
                }
            };
            let list = ids.iter().map(|&id| json!({ "entity": id, name: at(id) }));
            Ok(json!({ "entities": list.collect::<Vec<_>>() }))
        },
    )
}

/// Hangs `id` off `parent`, or takes it off what it hangs off.
pub fn hang(level: &mut Level, id: Id, parent: Option<Id>) -> Result<(), String> {
    if let Some(parent) = parent {
        let name = |id| level.doc.label(id);
        if level.doc.is_under(parent, id) {
            return Err(format!("`{}` hangs off `{}` itself", name(parent), name(id)));
        }
        if !transform::can_hang(&level.doc, id, parent) {
            return Err(format!(
                "`{}` and `{}` aren't both in the 2D world or both in the 3D one",
                name(id),
                name(parent)
            ));
        }
    }
    arrange::set_parent(level, &[id], parent);
    Ok(())
}

inventory::submit! {
    Method::new(
        "editor.parent",
        Does::Changes,
        &["entity", "parent"],
        "Has an entity follow another one without moving it, or nothing (`parent: null`)",
        |editor, params| {
            let id = params::entity(editor, params, "entity")?;
            let parent = said(params, "parent").map(|_| params::entity(editor, params, "parent")).transpose()?;
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            hang(level, id, parent)?;
            Ok(json!({ "entity": id, "parent": arrange::parent(&level.doc, id) }))
        },
    )
}

inventory::submit! {
    Method::new(
        "editor.material",
        Does::Changes,
        &["entity", "mesh", "material"],
        "Draws a model with a material of a model file, by its name or number there",
        |editor, params| {
            let id = params::entity(editor, params, "entity")?;
            let mesh = params::needed_text(params, "mesh")?;
            let material = params::needed(params, "material")?;
            if !(material.is_string() || material.is_u64()) {
                return Err("`material` must be a material's name or its number in the file".into());
            }
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            let who = level.doc.label(id);
            if !transform::has(&level.doc, id, "Model") {
                return Err(format!("`{who}` has no Model to paint"));
            }
            let value = json!({ "mesh": mesh, "material": material });
            level.doc.edit(format!("Paint {who}"), |tx| tx.set(id, "ModelMaterial", value.clone()));
            Ok(json!({ "entity": id, "ModelMaterial": value }))
        },
    )
}

// Looking ---------------------------------------------------------------------

inventory::submit! {
    Method::new(
        "editor.camera",
        Does::Acts,
        &["position", "look_at", "turn", "fly", "zoom", "focus"],
        "Where the view looks from, and moves it: `focus` shows an entity; in 2D `position` is the middle, with `zoom`",
        |editor, params| {
            let focus = said(params, "focus").map(|_| params::entity(editor, params, "focus")).transpose()?;
            let level = editor.level_mut().ok_or(NO_LEVEL)?;
            let camera = &mut level.camera;
            if camera.kind == Kind::Flat {
                if let Some(solid) = ["look_at", "turn", "fly"].iter().find(|name| said(params, name).is_some()) {
                    return Err(format!("`{solid}` is for 3D; in 2D there are `position`, `zoom` and `focus`"));
                }
                if let Some(at) = floats::<2>(params, "position")? {
                    camera.center = at.into();
                }
                if let Some(zoom) = said(params, "zoom") {
                    let zoom = zoom.as_f64().filter(|zoom| *zoom > 0.0).ok_or("`zoom` must be a positive number")?;
                    camera.zoom = (zoom as f32).clamp(0.001, 1000.0);
                }
            } else {
                if said(params, "zoom").is_some() {
                    return Err("`zoom` is for 2D; in 3D there is `position`".into());
                }
                if let Some(at) = floats::<3>(params, "position")? {
                    camera.position = at.into();
                }
                if let Some(at) = floats::<3>(params, "look_at")? {
                    let to = Vec3::from(at) - camera.position;
                    if to.length() > 1e-4 {
                        // Forward is -Z, and yaw turns about Y before pitch about X.
                        let dir = to.normalize();
                        camera.yaw = (-dir.x).atan2(-dir.z);
                        camera.pitch = dir.y.asin();
                        camera.distance = to.length();
                    }
                }
                if let Some(by) = floats::<2>(params, "turn")? {
                    camera.turn(by.into());
                }
                if let Some(by) = floats::<3>(params, "fly")? {
                    let turned = camera.rotation();
                    camera.position += turned * Vec3::new(by[0], by[1], -by[2]);
                }
            }
            let camera = *camera;
            if let Some(id) = focus {
                level.selection.set([id]);
                level.framing = Some(Framing::Selection);
            } else if ["position", "look_at", "turn", "fly", "zoom"].iter().any(|name| said(params, name).is_some()) {
                level.framing = None;
            }
            let mut answer = match camera.kind {
                Kind::Flat => json!({ "kind": "2d", "position": camera.center.to_array(), "zoom": camera.zoom }),
                Kind::Solid => json!({
                    "kind": "3d",
                    "position": camera.position.to_array(),
                    "forward": camera.forward().to_array(),
                }),
            };
            answer["viewport"] = json!(level.size.to_array());
            Ok(answer)
        },
    )
}

/// The first thing under point `at` of the view, and where it is met.
fn under(level: &mut Level, at: Vec2) -> Result<Value, String> {
    let ray = ray(level, at)?;
    let solid = is_solid(level);
    let stage = level.stage_now().ok_or(NOT_DRAWN)?;
    let shown = |id: Id| !level.hidden.contains(&id);
    if solid {
        let ground = ray.ground(0.0, 10.0).to_array();
        return Ok(match pick::hit(&level.doc, stage, &ray, shown) {
            Some((id, hit)) => json!({
                "entity": id,
                "name": level.doc.label(id),
                "distance": hit.distance,
                "point": ray.at(hit.distance).to_array(),
                "ground": ground,
            }),
            None => json!({ "entity": null, "ground": ground }),
        });
    }
    let point = ray.from.truncate();
    let mut found: Option<(f32, Id)> = None;
    for &id in level.doc.ids().iter().filter(|&&id| shown(id)) {
        for quad in stage.shown([id]).filter_map(|spot| spot.quad.as_ref()) {
            // Of two that are as high the later is drawn over the other.
            if found.is_none_or(|(z, _)| quad.z >= z) && is_in(&quad.corners, point) {
                found = Some((quad.z, id));
            }
        }
    }
    Ok(json!({
        "entity": found.map(|(_, id)| id),
        "name": found.map(|(_, id)| level.doc.label(id)),
        "point": point.to_array(),
    }))
}

/// Whether `point` is inside four corners that go around.
fn is_in(corners: &[Vec2; 4], point: Vec2) -> bool {
    let side = |i: usize| (corners[(i + 1) % 4] - corners[i]).perp_dot(point - corners[i]);
    (0..4).all(|i| side(i) >= 0.0) || (0..4).all(|i| side(i) <= 0.0)
}

inventory::submit! {
    Method::new(
        "editor.pick",
        Does::Reads,
        &["at"],
        "What is under a point of the level's view, counted from its top left corner",
        |editor, params| {
            let at = floats::<2>(params, "at")?.ok_or("missing param `at`")?;
            under(editor.level_mut().ok_or(NO_LEVEL)?, at.into())
        },
    )
}
