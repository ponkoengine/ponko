//! Puts files into a level: what is dragged over its view stands there as
//! it will be before it is let go. The wheel turns it, Escape takes it
//! back, and with Alt held every click puts down another.
//!
//! What stands there is a real entity of the document, in an undo step that
//! goes on until the drop, so it is drawn like all others.

use std::collections::HashMap;

use eframe::egui::{
    Align2, CornerRadius, CursorIcon, Event, Key, MouseWheelSource, MouseWheelUnit, Stroke, StrokeKind,
};
use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::{Value, json};

use crate::document::{Entity, Id, words};
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::panels::files::DraggedFile;
use crate::pieces::{self, Piece};
use crate::project::{AssetKind, Project};
use crate::stage::{Place, Stage};
use crate::theme::{self, size, space};
use crate::tools::gizmo::Ray;
use crate::tools::motion::round_to;
use crate::tools::{View, pick};
use crate::view::{Camera, Kind};
use crate::{entities, order, transform};

/// Joins the edits of one drag.
const DRAG: u64 = 0x91ac_1e5d;
/// Further down than this, what a thing stands on is another floor.
const STEP_DOWN: f32 = 2.0;

/// A point to put something on, and which way the surface faces.
type On = (Vec3, Vec3);

/// What is over a view and not put down yet.
struct Held {
    /// All that were dragged: each time any one of them is put down.
    names: Vec<String>,
    name: String,
    thing: Result<Thing, String>,
    id: Option<Id>,
    /// By the wheel, in radians, and what is left of its last notch.
    turn: f32,
    wheel: f32,
    /// Alt was held at the drop: it goes on without the button.
    more: bool,
    /// Of a material: what shows it now.
    painted: Option<Painted>,
    /// The `z` it has of itself, one or those of its parts.
    order: Option<Vec<f32>>,
}

/// An entity with a material held over it: the part of it, or all.
#[derive(Clone, PartialEq)]
struct Painted {
    id: Id,
    part: Option<Value>,
    all: bool,
    /// The rest of the selection, if it is one of that.
    along: Vec<Id>,
}

/// A file as an entity.
struct Thing {
    entity: Entity,
    /// How it stands before it is turned.
    base: d3::Transform,
    /// From where it is to its middle.
    middle: Vec3,
    kind: AssetKind,
}

/// Put down before its model was there: it is moved to stand on the ground
/// once that is known.
struct Landed {
    level: String,
    id: Id,
    on: On,
    at: Vec3,
}

#[derive(Default)]
pub struct Placer {
    /// By level: two views can be side by side.
    held: HashMap<String, Held>,
    landed: Vec<Landed>,
    count: usize,
}

impl Placer {
    /// Whether the pointer and the wheel are for what is held over `level`.
    pub fn is_busy(&self, level: &str) -> bool {
        self.held.contains_key(level)
    }

    /// Whether something in `level` waits for its model, to stand on the
    /// ground. It goes on when the level is looked at.
    pub fn is_landing(&self, level: &str) -> bool {
        self.landed.iter().any(|landed| landed.level == level)
    }
}

/// Takes what is dragged over the view of `level`; once a frame.
pub fn ui(view: &mut View, editor: &mut Editor, level: &str) {
    let mut placer = std::mem::take(&mut editor.placer);
    placer.settle(view, level);
    placer.take_arrived(view, editor, level);
    placer.hold(view, editor, level);
    editor.placer = placer;
}

impl Placer {
    fn hold(&mut self, view: &mut View, editor: &mut Editor, level: &str) {
        let over = view.response.dnd_hover_payload::<DraggedFile>();
        // Only folders: nothing to see in a level.
        let over = over.filter(|files| !files.1.is_empty());
        let dropped = over.is_some() && view.response.dnd_release_payload::<DraggedFile>().is_some();
        let (alt, escape, pressed, at) = view.ui.input(|i| {
            let escape = i.key_pressed(Key::Escape);
            (
                i.modifiers.alt,
                escape,
                i.pointer.primary_pressed(),
                i.pointer.hover_pos(),
            )
        });
        let mut held = self.held.remove(level);
        if let Some(old) = &mut held {
            let other = over.as_ref().is_some_and(|o| o.1 != old.names);
            let ends = if old.more {
                over.is_none() && (!alt || escape)
            } else {
                over.is_none()
            };
            if other || ends {
                view.doc.take_back(DRAG);
                held = None;
            }
        }
        let held = match (held, over) {
            (Some(held), _) => Some(held),
            (None, Some(over)) => self.pick(view, editor, &over.1, 0.0),
            (None, None) => None,
        };
        let Some(mut held) = held else { return };
        let Some(pointer) = at.filter(|_| view.response.contains_pointer()) else {
            // Out of the view, but Alt is still held.
            view.doc.take_back(DRAG);
            held.painted = None;
            held.id = None;
            self.held.insert(level.to_string(), held);
            return;
        };
        let pointer = view.local(pointer);
        held.wheel(view);
        if let Some((id, text)) = held.take_part(view, pointer) {
            *view.hover = Some(id);
            view.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            note(view, &text, true);
            if dropped {
                view.doc.seal();
                view.response.request_focus();
                editor.set_active(level);
                editor.drawer = false;
                view.selection.set([held.id.unwrap_or(id)]);
                return;
            }
            self.held.insert(level.to_string(), held);
            return;
        }
        match &held.thing {
            Ok(thing) if thing.kind == AssetKind::Level => {
                note(view, &format!("Let go to open {}", title(&held.name)), true);
                if dropped {
                    editor.request(Request::Open(held.name));
                    return;
                }
            }
            Ok(thing) if thing.kind == AssetKind::Material => {
                match paint(view, &held.name, pointer, &mut held.painted) {
                    Ok((id, text)) => {
                        *view.hover = Some(id);
                        view.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                        note(view, &text, true);
                        if dropped || (held.more && pressed) {
                            view.doc.seal();
                            held.painted = None;
                            view.response.request_focus();
                            editor.set_active(level);
                            editor.workspace.files.used(&held.name);
                            editor.drawer = false;
                            held.more = alt;
                            if !alt {
                                // Several that were painted stay selected.
                                if !view.selection.ids().contains(&id) {
                                    view.selection.set([id]);
                                }
                                return;
                            }
                        }
                    }
                    Err(why) => {
                        note(view, &why, false);
                        if dropped {
                            return;
                        }
                    }
                }
            }
            Ok(thing) if thing.kind == AssetKind::Timeline => {
                let on = pick::under(view, pointer).first().copied();
                *view.hover = on;
                let text = on.map_or_else(
                    || "Drag it onto what it is to move".to_string(),
                    |id| format!("Have {} play {}", view.doc.label(id), title(&held.name)),
                );
                note(view, &text, on.is_some());
                if dropped {
                    if let Some(id) = on {
                        crate::timelines::dropped_on(view.doc, id, &held.name);
                        view.selection.set([id]);
                        editor.set_active(level);
                        editor.drawer = false;
                        editor.request(Request::Open(held.name));
                    }
                    return;
                }
            }
            Ok(_) => {
                let on = held.show(view, editor, pointer);
                *view.hover = held.id;
                view.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let hint = if held.more {
                    format!("{}: click to place another, scroll to turn", title(&held.name))
                } else {
                    "Scroll to turn, hold Alt to place more, Esc to cancel".to_string()
                };
                note(view, &hint, true);
                if dropped || (held.more && pressed) {
                    self.land(view, editor, level, &held, on);
                    if alt && let Some(mut next) = self.pick(view, editor, &held.names, held.turn) {
                        next.more = true;
                        self.held.insert(level.to_string(), next);
                    }
                    view.ui.ctx().request_repaint();
                    return;
                }
            }
            Err(why) => {
                note(view, why, false);
                view.ui.ctx().set_cursor_icon(CursorIcon::NoDrop);
                if dropped {
                    return;
                }
            }
        }
        self.held.insert(level.to_string(), held);
    }

    /// Takes one of `names` that can be in this view, any one.
    fn pick(&mut self, view: &mut View, editor: &Editor, names: &[String], turn: f32) -> Option<Held> {
        let project = editor.project.as_ref()?;
        let mut fitting: Vec<(String, Thing)> = Vec::new();
        let mut why = None;
        for name in names {
            match thing(view.stage, &view.camera, project, name) {
                Ok(thing) => fitting.push((name.clone(), thing)),
                Err(error) => drop(why.get_or_insert(error)),
            }
        }
        self.count += 1;
        let (name, thing) = if fitting.is_empty() {
            (names.first()?.clone(), Err(why?))
        } else {
            let time = view.ui.input(|i| i.time).to_bits();
            let mixed = (time ^ self.count as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 33;
            let (name, thing) = fitting.swap_remove(mixed as usize % fitting.len());
            (name, Ok(thing))
        };
        Some(Held {
            names: names.to_vec(),
            name,
            thing,
            id: None,
            turn,
            wheel: 0.0,
            more: false,
            painted: None,
            order: None,
        })
    }

    /// Leaves it where it is.
    fn land(&mut self, view: &mut View, editor: &mut Editor, level: &str, held: &Held, on: On) {
        let Some(id) = held.id else { return };
        view.doc.seal();
        view.selection.set([id]);
        view.response.request_focus();
        editor.set_active(level);
        editor.workspace.files.used(&held.name);
        editor.drawer = false;
        self.await_model(view, level, id, on);
    }

    fn await_model(&mut self, view: &View, level: &str, id: Id, on: On) {
        if let Some(at) = transform::world_3d(view.doc, id)
            && corners(view, id).is_none()
        {
            self.landed.push(Landed {
                level: level.to_string(),
                id,
                on,
                at: at.position,
            });
        }
    }

    /// Has what came down before its model was there stand on the ground.
    fn settle(&mut self, view: &mut View, level: &str) {
        self.landed.retain(|landed| {
            if landed.level != level {
                return true;
            }
            let Some(mut at) = transform::world_3d(view.doc, landed.id) else {
                return false;
            };
            // Moved since: then it is where it is meant to be.
            if at.position.distance(landed.at) > 1e-4 {
                return false;
            }
            let Some(corners) = corners(view, landed.id) else {
                view.ui.ctx().request_repaint();
                return view.stage.is_busy();
            };
            at.position += out_of(&corners, landed.on.1);
            let value = transform::write_3d(&at);
            let value = transform::different(view.doc, landed.id, "Transform3D", value);
            view.doc.amend(landed.id, |entity| {
                entity.components.insert("Transform3D".into(), value.clone());
            });
            false
        });
    }

    /// Puts down the files that came from outside for this view.
    fn take_arrived(&mut self, view: &mut View, editor: &mut Editor, level: &str) {
        let Some(at) = editor.import.arrived.iter().position(|a| a.level == level) else {
            return;
        };
        let arrived = editor.import.arrived.remove(at);
        let Some(project) = &editor.project else { return };
        let mut things = Vec::new();
        let mut why = None;
        for name in &arrived.names {
            match thing(view.stage, &view.camera, project, name) {
                Ok(thing) if !matches!(thing.kind, AssetKind::Level | AssetKind::Material | AssetKind::Timeline) => {
                    things.push((name, thing))
                }
                Ok(_) => {}
                Err(error) => drop(why.get_or_insert(error)),
            }
        }
        let first = arrived.at - egui_vec(things.len().saturating_sub(1) as f32 * SPREAD / 2.0);
        let label = match things.as_slice() {
            [(_, one)] => format!("Add {}", one.entity.label()),
            many => format!("Add {} files", many.len()),
        };
        let mut added = Vec::new();
        for (i, (name, thing)) in things.into_iter().enumerate() {
            let mut held = Held {
                names: Vec::new(),
                name: name.clone(),
                thing: Ok(thing),
                id: None,
                turn: 0.0,
                wheel: 0.0,
                more: false,
                painted: None,
                order: None,
            };
            let pointer = view.local(first + egui_vec(i as f32 * SPREAD));
            let on = held.show_as(view, editor, pointer, &label);
            added.extend(held.id.map(|id| (id, on)));
        }
        view.doc.seal();
        if !added.is_empty() {
            view.selection.set(added.iter().map(|(id, _)| *id));
            editor.set_active(level);
        }
        for (id, on) in added {
            self.await_model(view, level, id, on);
        }
        if let Some(why) = why {
            editor.toast(Weight::Info, why);
        }
    }
}

/// The entity under the pointer that shows model `file`.
fn shows(view: &mut View, file: &str, pointer: Vec2, not: Option<Id>) -> Option<Id> {
    if !view.is_solid() {
        return None;
    }
    let ray = view.ray(pointer);
    let locked = view.locked;
    let may = |id| !locked.contains(&id) && Some(id) != not;
    let (id, _) = pick::hit(view.doc, view.stage, &ray, may)?;
    let model = value_of(view, id, "Model")?;
    (pieces::file(model["mesh"].as_str()?) == file).then_some(id)
}

/// Has what is under the pointer show material `file`: the part of a model,
/// or with Shift all of it. Joined into one edit until the drop. What it was
/// put on, and what to say.
///
/// # Errors
/// Says why it can't be put there.
fn paint(view: &mut View, file: &str, pointer: Vec2, painted: &mut Option<Painted>) -> Result<(Id, String), String> {
    let found = paintable(view, file, pointer);
    let to = found.as_ref().ok().map(|(to, _)| to);
    if to != painted.as_ref() {
        view.doc.take_back(DRAG);
        *painted = to.cloned();
        if let Some(to) = to {
            put_material(view, file, to);
        }
    }
    found.map(|(to, text)| (to.id, text))
}

/// What under the pointer would show material `file`, and how to say it.
fn paintable(view: &mut View, file: &str, pointer: Vec2) -> Result<(Painted, String), String> {
    let title = title(file).strip_suffix(".json").unwrap_or(title(file));
    let solid = view.is_solid();
    let (id, face) = if solid {
        let locked = view.locked;
        let hit = pick::hit(view.doc, view.stage, &view.ray(pointer), |id| !locked.contains(&id));
        hit.map(|(id, hit)| (id, hit.face))
    } else {
        pick::under(view, pointer).first().map(|&id| (id, 0))
    }
    .ok_or_else(|| format!("Drop {title} onto something"))?;
    let name = view.doc.label(id);
    let Some(shown) = value_of(view, id, if solid { "Model" } else { "Sprite" }) else {
        return Err(match view.doc.entity(id).and_then(|e| e.prefab().map(str::to_string)) {
            Some(prefab) => format!("That is inside the prefab {prefab}: open it to paint its parts"),
            None => format!("{name} has nothing that shows a material"),
        });
    };
    let all = view.ui.input(|i| i.modifiers.shift);
    let mesh = shown["mesh"].as_str().unwrap_or_default();
    let part = if solid && !all {
        view.stage.part_of(mesh, face)
    } else {
        None
    };
    let text = match &part {
        Some(Value::String(part)) => format!("Paint “{part}” of {name} with {title}. Shift: all of it"),
        Some(part) => format!("Paint part {part} of {name} with {title}. Shift: all of it"),
        None => format!("Paint {name} with {title}"),
    };
    let shows = if solid { "Model" } else { "Sprite" };
    let along: Vec<Id> = match view.selection.ids() {
        ids if part.is_none() && ids.contains(&id) => {
            let others = ids.iter().copied().filter(|other| *other != id);
            others.filter(|&other| value_of(view, other, shows).is_some()).collect()
        }
        _ => Vec::new(),
    };
    let text = match along.len() {
        0 => text,
        more => format!("Paint all {} that are selected with {title}", more + 1),
    };
    Ok((Painted { id, part, all, along }, text))
}

/// A component of an entity, or what its prefab gives it.
fn value_of(view: &View, id: Id, component: &str) -> Option<Value> {
    let own = view.doc.component(id, component);
    own.or_else(|| view.doc.given(id)?.get(component)).cloned()
}

fn put_material(view: &mut View, file: &str, to: &Painted) {
    let id = to.id;
    let Some(part) = &to.part else {
        let component = if view.is_solid() {
            "ModelMaterial"
        } else {
            "SpriteMaterial"
        };
        let ids: Vec<Id> = std::iter::once(id).chain(to.along.iter().copied()).collect();
        let in_parts = |id: &Id| value_of(view, *id, "ModelMaterials").is_some();
        let in_parts: Vec<bool> = ids.iter().map(in_parts).collect();
        let label = format!("Paint {}", entities::describe(view.doc, &ids));
        view.doc.edit_merged(label, DRAG, |tx| {
            for (id, in_parts) in ids.into_iter().zip(in_parts) {
                tx.set(id, component, material(file));
                // The materials of its parts would still be seen.
                if to.all && in_parts {
                    tx.remove(id, "ModelMaterials");
                }
            }
        });
        return;
    };
    let label = format!("Paint {}", view.doc.label(id));
    let parts = value_of(view, id, "ModelMaterials");
    let mut materials = parts.unwrap_or_else(|| json!({ "parts": [] }));
    if let Some(parts) = materials["parts"].as_array_mut() {
        let mut new = material(file);
        new["part"] = part.clone();
        match parts.iter_mut().find(|p| p["part"] == *part) {
            Some(old) => *old = new,
            None => parts.push(new),
        }
    }
    view.doc
        .edit_merged(label, DRAG, |tx| tx.set(id, "ModelMaterials", materials));
}

/// How a level names material `name`: a file, or one in a model.
fn material(name: &str) -> Value {
    match pieces::split(name) {
        (file, Some(Piece::Material(material))) => json!({ "mesh": file, "material": material }),
        _ => json!({ "file": name }),
    }
}

/// How far apart several files are put down, in points.
const SPREAD: f32 = 70.0;

fn egui_vec(x: f32) -> eframe::egui::Vec2 {
    eframe::egui::vec2(x, 0.0)
}

impl Held {
    /// Has the entity under the pointer play the clip that is held, or makes
    /// one that follows the joint, if it shows their model. That one, and
    /// what to say.
    fn take_part(&mut self, view: &mut View, pointer: Vec2) -> Option<(Id, String)> {
        let name = self.name.clone();
        let (file, Some(piece @ (Piece::Clip(_) | Piece::Joint(_)))) = pieces::split(&name) else {
            return None;
        };
        let on = shows(view, file, pointer, self.id);
        let before = self.painted.as_ref().map(|p| p.id);
        if on != before {
            view.doc.take_back(DRAG);
            self.id = None;
            self.painted = on.map(|id| Painted {
                id,
                part: None,
                all: false,
                along: Vec::new(),
            });
        }
        let id = on?;
        let label = view.doc.label(id);
        let text = match piece {
            Piece::Clip(clip) => format!("Have {label} play {clip}"),
            _ => format!("Add something that follows {} of {label}", title(&name)),
        };
        if on == before {
            return Some((id, text));
        }
        match piece {
            Piece::Clip(clip) => {
                let old = value_of(view, id, "CharacterAnimator").filter(|a| a["file"] == file);
                let mut value = old.unwrap_or_else(|| json!({ "file": file }));
                value["play"] = json!(clip);
                view.doc
                    .edit_merged(text.clone(), DRAG, |tx| tx.set(id, "CharacterAnimator", value));
            }
            Piece::Joint(joint) => {
                let skeleton = view.stage.engine().gfx.try_load_skeleton(file);
                let index = skeleton.ok().and_then(|s| s.find(joint))?;
                let mut entity = Entity::new(json!({
                    "EntityName": words(&joint.replace(['-', ' ', '.', ':'], "_")),
                    "Transform3D": {},
                    "AttachToJoint": { "skeleton": id, "joint": index },
                }));
                entities::Names::of(view.doc).give(&mut entity);
                self.id = Some(view.doc.edit_merged(text.clone(), DRAG, |tx| tx.spawn(entity)));
            }
            _ => {}
        }
        Some((id, text))
    }

    /// Has it stand at the pointer; on what.
    fn show(&mut self, view: &mut View, editor: &Editor, pointer: Vec2) -> On {
        let label = self.thing.as_ref().map(|t| format!("Add {}", t.entity.label()));
        self.show_as(view, editor, pointer, &label.unwrap_or_default())
    }

    fn show_as(&mut self, view: &mut View, editor: &Editor, pointer: Vec2, label: &str) -> On {
        let nowhere = (Vec3::ZERO, Vec3::Y);
        let Ok(thing) = &self.thing else { return nowhere };
        let id = match self.id.filter(|&id| view.doc.entity(id).is_some()) {
            Some(id) => id,
            None => {
                let mut entity = thing.entity.clone();
                entities::Names::of(view.doc).give(&mut entity);
                view.doc.edit_merged(label, DRAG, |tx| tx.spawn(entity))
            }
        };
        self.id = Some(id);
        let given = |name: &str| view.doc.given(id).and_then(|given| given.get(name)).cloned();
        if !view.is_solid() {
            let at = view.world_2d(pointer);
            let mut place = given("Transform2D").map_or_else(d2::Transform::default, |v| transform::read_2d(&v));
            place.position = match view.steps() {
                Some(steps) => at.map(|v| round_to(v, steps.length)),
                None => at.round(),
            };
            place.rotation += self.turn;
            let value = transform::write_2d(&place);
            let (stage, was) = (&*view.stage, &mut self.order);
            view.doc.edit_merged(label, DRAG, |tx| {
                transform::set(tx, id, "Transform2D", value);
                order::place_new(tx, &editor.catalog, stage, &editor.layers, id, at, was);
            });
            return nowhere;
        }
        let (point, normal) = surface(view, pointer, thing.kind == AssetKind::Terrain, id);
        let mut place = given("Transform3D").map_or(thing.base, |v| transform::read_3d(&v));
        let picture = thing.kind == AssetKind::Image;
        let turn = if picture && normal.y.abs() < 0.5 {
            // On a wall as a painting is, a little in front of it.
            place.position = normal * 0.01;
            self.turn + normal.x.atan2(normal.z)
        } else {
            place.position = Vec3::ZERO;
            self.turn
        };
        place.rotation = Quat::from_rotation_y(turn) * place.rotation;
        if view.options.lean && !picture && thing.kind != AssetKind::Terrain && normal.y > 0.0 {
            place.rotation = Quat::from_rotation_arc(Vec3::Y, normal) * place.rotation;
        }
        place.position += point - thing.middle;
        if let Some(corners) = corners(view, id) {
            place.position += out_of(&corners, normal);
        }
        // The corners come with the noise of floats: 0.50000006 m.
        place.position = place.position.map(|v| round_to(v, 0.0001));
        let value = transform::write_3d(&place);
        view.doc
            .edit_merged(label, DRAG, |tx| transform::set(tx, id, "Transform3D", value));
        (point, normal)
    }

    /// Turns it a step for every notch of the wheel.
    fn wheel(&mut self, view: &View) {
        let by: f32 = view.ui.input(|i| {
            let wheel = i.events.iter().filter_map(|event| match event {
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta,
                    source,
                    ..
                } => Some(delta.y / if *source == MouseWheelSource::Wheel { 20.0 } else { 36.0 }),
                Event::MouseWheel { delta, .. } => Some(delta.y),
                _ => None,
            });
            wheel.sum()
        });
        self.wheel += by;
        let notches = self.wheel.trunc();
        self.wheel -= notches;
        let angle = view.options.angle;
        self.turn += notches * if angle > 0.0 { angle } else { 15.0 }.to_radians();
    }
}

/// The surface under the pointer, else the ground, snapped as the move tool
/// does it.
fn surface(view: &View, pointer: Vec2, ground: bool, own: Id) -> On {
    let ray = view.ray(pointer);
    let hit = pick::surface(view.doc, view.stage, &ray, |id| id != own).filter(|_| !ground);
    let (mut point, mut normal) = hit.unwrap_or_else(|| (ray.ground(0.0, view.camera.distance), Vec3::Y));
    if normal.dot(ray.dir) > 0.0 {
        normal = -normal;
    }
    let Some(steps) = view.steps() else {
        return (point, normal);
    };
    let whole = point.map(|v| round_to(v, steps.length));
    if normal.y > 0.5 {
        (point.x, point.z) = (whole.x, whole.z);
        // It may be higher or lower there.
        let down = Ray::new(point + Vec3::Y * STEP_DOWN, Vec3::NEG_Y);
        let there = pick::surface(view.doc, view.stage, &down, |id| id != own).filter(|_| hit.is_some());
        if let Some((there, _)) = there.filter(|(p, _)| (p.y - point.y).abs() <= STEP_DOWN) {
            point.y = there.y;
        }
    } else {
        point = whole - normal * (whole - point).dot(normal);
    }
    (point, normal)
}

/// The corners of what `id` shows, from where it is; `None` until all of it
/// is loaded.
pub fn corners(view: &View, id: Id) -> Option<Vec<Vec3>> {
    let at = view.stage.spot(id)?.solid?.position;
    let bodies = view.stage.shown([id]).filter_map(|spot| spot.body.as_ref());
    let corners: Vec<Vec3> = bodies
        .flat_map(|body| body.shape.box_corners(&body.at))
        .map(|corner| corner - at)
        .collect();
    (!corners.is_empty() && view.stage.progress().is_none()).then_some(corners)
}

/// How far something with these `corners` has to go so that it touches a
/// surface facing `normal` and isn't in it.
fn out_of(corners: &[Vec3], normal: Vec3) -> Vec3 {
    if normal.y > 0.5 {
        let low = corners.iter().map(|c| c.y).fold(f32::INFINITY, f32::min);
        let high = corners.iter().map(|c| c.y).fold(f32::NEG_INFINITY, f32::max);
        // Made to stand on its zero: roots go into the ground, wheels sink
        // in a little.
        if low.abs() <= (high - low) * 0.12 {
            return Vec3::ZERO;
        }
        return Vec3::Y * -low;
    }
    let deepest = corners.iter().map(|c| c.dot(normal)).fold(f32::INFINITY, f32::min);
    normal * -deepest
}

/// File `name` as an entity of this view.
///
/// # Errors
/// Says why it can't be one.
fn thing(stage: &mut Stage, camera: &Camera, project: &Project, name: &str) -> Result<Thing, String> {
    let title = title(name);
    let solid = camera.kind == Kind::Solid;
    if project.asset(name).is_some_and(|a| a.folder) {
        return Err(format!("{title} is a folder: drag the files in it"));
    }
    let facts = project.index.facts(name);
    if let Some(why) = facts.and_then(|f| f.broken.as_ref()) {
        return Err(format!("{title} can't be read: {why}"));
    }
    let (file, piece) = pieces::split(name);
    let kind = match piece {
        Some(Piece::Material(_)) => AssetKind::Material,
        _ => project.kind(name),
    };
    let only_3d = |what: &str| Err(format!("{what} needs a 3D view"));
    let only_2d = |what: &str| Err(format!("{what} needs a 2D view"));
    let mut base = d3::Transform::default();
    let mut middle = Vec3::ZERO;
    let components = match kind {
        AssetKind::Image if solid => {
            // Upright, one unit high, towards who looks.
            let [w, h] = facts.and_then(|f| f.pixels).unwrap_or([1, 1]);
            base.scale.x = w as f32 / h.max(1) as f32;
            let quarter = std::f32::consts::FRAC_PI_2;
            let yaw = (camera.yaw / quarter).round() * quarter;
            base.rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(quarter);
            json!({ "Model": { "mesh": "shape:plane" }, "ModelMaterial": { "texture": name } })
        }
        AssetKind::Image => match first_clip(project, name) {
            Some(clip) => json!({
                "Sprite": { "texture": name },
                "SpriteAnimator": { "file": name, "clip": clip },
            }),
            None => json!({ "Sprite": { "texture": name } }),
        },
        AssetKind::Other if !solid && crate::editors::is_aseprite(name) => {
            json!({ "SpriteAnimator": { "file": name } })
        }
        AssetKind::Model if solid => match piece {
            Some(Piece::Clip(clip)) => json!({
                "Model": { "mesh": file },
                "CharacterAnimator": { "file": file, "play": clip },
            }),
            Some(Piece::Joint(_)) => {
                return Err(format!("Drop {title} onto something that shows {}", short(file)));
            }
            _ => json!({ "Model": { "mesh": name } }),
        },
        AssetKind::Model => return only_3d("A model"),
        AssetKind::Sound if solid => json!({ "AudioSource3D": { "sound": name } }),
        AssetKind::Sound => json!({ "AudioSource2D": { "sound": name } }),
        AssetKind::Terrain if solid => {
            let about = std::fs::read(project.file(name)).unwrap_or_default();
            let about: Value = serde_json::from_slice(&about).unwrap_or_default();
            let half = about["size"].as_f64().unwrap_or(0.0) as f32 / 2.0;
            middle = vec3(half, 0.0, half);
            json!({ "TerrainFile": { "path": name }, "TerrainCollider": {} })
        }
        AssetKind::Terrain => return only_3d("A terrain"),
        AssetKind::Scatter if solid => json!({ "ScatterFile": { "path": name } }),
        AssetKind::Scatter => return only_3d("A forest"),
        AssetKind::Prefab | AssetKind::Effect => {
            let (own, other) = (Place::Solid(Vec3::ZERO), Place::Flat(Vec2::ZERO));
            let (own, other) = if solid { (own, other) } else { (other, own) };
            let entity = match stage.link_for(name, own) {
                Some(entity) => entity,
                None if stage.link_for(name, other).is_some() => {
                    let of = if solid { "2D" } else { "3D" };
                    return Err(format!("{title} is a {of} prefab: it needs a {of} view"));
                }
                None => return Err(format!("{title} has no place: its root needs a transform")),
            };
            return Ok(Thing {
                entity: named(entity, name),
                base,
                middle,
                kind,
            });
        }
        AssetKind::Level | AssetKind::Timeline => json!({}),
        AssetKind::Material => {
            let flat = piece.is_none() && crate::studio::is_for_sprites(&project.file(name));
            if flat && solid {
                return Err(format!("{title} is a material for sprites: it needs a 2D view"));
            } else if !flat && !solid {
                return Err(format!("{title} is a material for models: it needs a 3D view"));
            }
            json!({})
        }
        AssetKind::Graph | AssetKind::Skeleton => {
            let text = crate::live::read(&project.file(name)).unwrap_or_default();
            let json: Value = serde_json::from_slice(&text).unwrap_or_default();
            match (crate::graphs::entity(name, &json), crate::graphs::is_flat(&json)) {
                (None, _) => return Err(format!("Open {title} and choose its character first")),
                (Some(_), true) if solid => return only_2d("This character"),
                (Some(_), false) if !solid => return only_3d("This character"),
                (Some(components), _) => components,
            }
        }
        AssetKind::Tilemap if solid => return only_2d("A tilemap"),
        AssetKind::Tilemap if [".tsj", ".tsx"].iter().any(|ending| name.ends_with(ending)) => {
            return Err(format!("{title} is a set of tiles: drop it on the Tiles panel"));
        }
        AssetKind::Tilemap => json!({ "TileMapFile": { "path": name } }),
        _ => return Err(format!("{title} can't be in a level")),
    };
    // Somebody is called what the model is, not what the graph is.
    let of = components["CharacterAnimator"]["file"]
        .as_str()
        .unwrap_or(name)
        .to_string();
    Ok(Thing {
        entity: named(Entity::new(components), &of),
        base,
        middle,
        kind,
    })
}

/// File `name` as an entity at a place of a level seen through `camera`.
///
/// # Errors
/// Says why it can't be one.
pub fn entity(stage: &mut Stage, camera: &Camera, project: &Project, name: &str, at: Place) -> Result<Entity, String> {
    if let (_, Some(Piece::Material(_))) = pieces::split(name) {
        return Err(format!("Drag {} onto something in the view", title(name)));
    }
    match project.kind(name) {
        AssetKind::Level => return Err(format!("{} is a level: open it instead", title(name))),
        AssetKind::Material | AssetKind::Timeline => {
            return Err(format!("Drag {} onto something in the view", title(name)));
        }
        _ => {}
    }
    let thing = thing(stage, camera, project, name)?;
    let mut entity = thing.entity;
    let (component, place) = match at {
        Place::Flat(at) => ("Transform2D", transform::write_2d(&d2::Transform::at(at))),
        Place::Solid(at) => {
            let position = at - thing.middle;
            (
                "Transform3D",
                transform::write_3d(&d3::Transform { position, ..thing.base }),
            )
        }
    };
    entity.components.insert(component.into(), place);
    Ok(entity)
}

/// The clip a sheet begins with: how it stands, else the first.
fn first_clip(project: &Project, name: &str) -> Option<String> {
    let read = |file: &str| std::fs::read_to_string(project.file(file)).ok();
    let said = ponko::import::settings_of(name, read).ok()?;
    let clips = said.get("sheet")?.get("clips")?.as_object()?;
    let idle = clips.keys().find(|name| name.to_lowercase().contains("idle"));
    // Else the one the picture begins with, not the first by its name.
    let begins = |name: &&String| clips[*name]["frames"][0].as_u64().unwrap_or(u64::MAX);
    idle.or_else(|| clips.keys().min_by_key(begins)).cloned()
}

/// Names it after its file.
pub fn named(mut entity: Entity, name: &str) -> Entity {
    let name = match pieces::split(name) {
        // Who plays it is the model.
        (file, Some(Piece::Clip(_))) => file,
        _ => name,
    };
    let title = title(name).rsplit(':').next().unwrap_or_default();
    let stem = title.split('.').next().unwrap_or_default();
    let name = words(&stem.replace(['-', ' ', '.'], "_"));
    if !name.is_empty() {
        entity.components.insert("EntityName".into(), json!(name));
    }
    entity
}

/// What a file is called, or something in a model.
fn title(name: &str) -> &str {
    match pieces::split(name).1 {
        Some(Piece::Object(name) | Piece::Material(name) | Piece::Clip(name) | Piece::Joint(name)) => name,
        None => short(name),
    }
}

fn short(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// Says something over the top of the view.
pub fn note(view: &View, text: &str, good: bool) {
    let t = view.theme;
    let color = if good { t.text } else { t.warn };
    let most = (view.rect.width() - 60.0).max(80.0);
    let font = theme::medium(size::BODY);
    let galley = view.painter().layout(text.to_string(), font, color, most);
    // Under the buttons, which are in several rows in a narrow view.
    let bars: Option<f32> = view.ui.data(|data| data.get_temp(crate::overlay::under_bars()));
    let top = bars.map_or(0.0, |bars| bars + 6.0).max(view.rect.top() + 43.0);
    let rect = Align2::CENTER_TOP.anchor_size(
        eframe::egui::pos2(view.rect.center().x, top),
        galley.size() + eframe::egui::vec2(24.0, 12.0),
    );
    let line = Stroke::new(1.0, if good { t.accent } else { t.warn });
    let round = CornerRadius::same(space::ROUND);
    view.painter().rect(rect, round, t.raised, line, StrokeKind::Inside);
    view.painter()
        .galley(rect.min + eframe::egui::vec2(12.0, 6.0), galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_stands_on_the_ground_and_against_a_wall() {
        let ball = [vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, 1.0)];
        assert_eq!(out_of(&ball, Vec3::Y), Vec3::Y);
        assert_eq!(out_of(&ball, Vec3::X), Vec3::X);
        assert_eq!(out_of(&ball, Vec3::NEG_Y), Vec3::NEG_Y, "under a ceiling");
        let tree = [vec3(-1.0, -0.3, -1.0), vec3(1.0, 5.0, 1.0)];
        assert_eq!(out_of(&tree, Vec3::Y), Vec3::ZERO, "with its roots in the ground");
    }

    #[test]
    fn it_is_named_after_its_file() {
        let name = |file: &str| named(Entity::new(json!({})), file).label();
        assert_eq!(name("art/old-crab.png"), "Old crab");
        assert_eq!(name("shape:cube"), "Cube");
        assert_eq!(name("palm_tree.glb"), "Palm tree");
    }
}
