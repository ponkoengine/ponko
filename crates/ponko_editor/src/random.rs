//! Edits levels at random and checks what must always hold: undoing
//! everything gives the level as it was, a saved level opens as the same
//! one, what the editor doesn't know stays, and the stage that follows the
//! document looks like one made fresh from it.
//!
//! It runs a few seconds with fixed seeds. For longer, or for one seed again:
//!
//! ```sh
//! PONKO_RANDOM_SECS=60 cargo test -p ponko_editor random
//! PONKO_RANDOM_SEED=17 cargo test -p ponko_editor random
//! ```
//!
//! What fails is shortened to the fewest steps that still fail, and printed.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_wgpu::wgpu;
use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::{Map, Value, json};

use crate::document::{Document, Entity, Id};
use crate::ids::Ids;
use crate::level::Level;
use crate::many::Began;
use crate::options::Options;
use crate::schema::{Catalog, INTERNAL};
use crate::stage::{self, Gpu, Place, Stage};
use crate::view::{Camera, Kind};
use crate::{components, entities, many, transform};

/// Numbers that look random and are the same in every run (SplitMix64).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        list.get(self.below(list.len())).cloned()
    }

    fn number(&mut self) -> f32 {
        match self.below(8) {
            0 => 0.0,
            1 => 1.0,
            2 => -1.0,
            3 => 0.1,
            _ => (self.below(4001) as f32 - 2000.0) / 8.0,
        }
    }

    fn factor(&mut self) -> f32 {
        self.pick(&[1.0, 1.0, 1.0, 0.5, 2.0, 3.0, -1.0, 0.0]).unwrap_or(1.0)
    }

    fn flat(&mut self) -> d2::Transform {
        d2::Transform {
            position: vec2(self.number(), self.number()),
            rotation: self.pick(&[0.0, 0.0, 0.5, 3.0, -1.25]).unwrap_or(0.0),
            scale: vec2(self.factor(), self.factor()),
        }
    }

    fn solid(&mut self) -> d3::Transform {
        let turn = self.pick(&[0.0, 0.0, 0.5, 3.0]).unwrap_or(0.0);
        let axis = vec3(1.0, self.number(), 0.5).normalize();
        d3::Transform {
            position: vec3(self.number(), self.number(), self.number()) / 8.0,
            rotation: Quat::from_axis_angle(axis, turn),
            scale: vec3(self.factor(), self.factor(), self.factor()),
        }
    }
}

/// A value that fits `schema`, as a person could enter it.
fn value_for(dice: &mut Dice, schema: &Value, ids: &[Id], depth: usize) -> Value {
    if let Some(options) = schema["anyOf"].as_array().or(schema["oneOf"].as_array()) {
        return dice
            .pick(options)
            .map_or(Value::Null, |s| value_for(dice, &s, ids, depth + 1));
    }
    if let Some(names) = schema["enum"].as_array() {
        return dice.pick(names).unwrap_or(Value::Null);
    }
    if schema["format"] == "entity" {
        return json!(dice.pick(ids).unwrap_or(ponko::prelude::Entity::NOBODY.to_bits()));
    }
    let range = schema["x-ponko-range"].as_array();
    let end = |i: usize| range.and_then(|r| r.get(i)?.as_f64());
    match schema["type"].as_str() {
        Some("boolean") => json!(dice.one_in(2)),
        Some("integer") => {
            let least = end(0).or(schema["minimum"].as_f64()).unwrap_or(-3.0) as i64;
            let most = end(1)
                .or(schema["maximum"].as_f64())
                .unwrap_or(9.0)
                .min(least as f64 + 12.0) as i64;
            json!(least + dice.below((most - least + 1).max(1) as usize) as i64)
        }
        Some("number") => {
            let x = dice
                .number()
                .clamp(end(0).unwrap_or(-1e9) as f32, end(1).unwrap_or(1e9) as f32);
            crate::json::num(x)
        }
        Some("string") => {
            let texts = [
                "",
                "a",
                "Köln 7",
                "crab.png",
                "gone.png",
                "shape:circle",
                "shape:sphere",
                "prefabs/crab.json",
            ];
            json!(dice.pick(&texts))
        }
        Some("array") => {
            if let Some(items) = schema["prefixItems"].as_array() {
                return items.iter().map(|s| value_for(dice, s, ids, depth + 1)).collect();
            }
            let least = schema["minItems"].as_u64().unwrap_or(0) as usize;
            let most = schema["maxItems"].as_u64().unwrap_or(least as u64 + 3).min(16) as usize;
            let n = least + dice.below(most.saturating_sub(least) + 1);
            (0..n)
                .map(|_| value_for(dice, &schema["items"], ids, depth + 1))
                .collect()
        }
        Some("object") if depth < 8 => {
            let fields = schema["properties"].as_object();
            let needed = |name: &String| schema["required"].as_array().is_some_and(|r| r.contains(&json!(name)));
            let mut out = Map::new();
            for (name, schema) in fields.into_iter().flatten() {
                if needed(name) || !dice.one_in(4) {
                    out.insert(name.clone(), value_for(dice, schema, ids, depth + 1));
                }
            }
            Value::Object(out)
        }
        _ => Value::Null,
    }
}

/// Another value for one field of `value`, or for all of it.
fn change_somewhere(dice: &mut Dice, schema: &Value, value: &mut Value, ids: &[Id]) {
    let fields: Vec<String> = schema["properties"]
        .as_object()
        .map_or_else(Vec::new, |f| f.keys().cloned().collect());
    match dice.pick(&fields) {
        Some(name) if value.is_object() && !(schema["required"].is_array() && fields.len() == 1) => {
            let schema = &schema["properties"][name.as_str()];
            if dice.one_in(2) && value[name.as_str()].is_object() {
                change_somewhere(dice, schema, &mut value[name.as_str()], ids);
            } else {
                value[name.as_str()] = value_for(dice, schema, ids, 0);
            }
        }
        _ => *value = value_for(dice, schema, ids, 0),
    }
}

/// What everything is drawn with, or why nothing can be.
pub fn gpu() -> &'static Result<Gpu, String> {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    GPU.get_or_init(|| {
        let instance = wgpu::Instance::default();
        let wanted = wgpu::RequestAdapterOptions::default();
        let adapter = pollster::block_on(instance.request_adapter(&wanted)).map_err(|e| e.to_string())?;
        let descriptor = ponko::embed::device_descriptor(&adapter);
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(|e| e.to_string())?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        Ok(Gpu::new(
            adapter,
            device,
            queue,
            Arc::new(egui::mutex::RwLock::new(renderer)),
            format,
        ))
    })
}

/// The assets of a project for test `of`: the engine's prefabs, which steps
/// change.
fn assets(of: &str) -> PathBuf {
    let folder = root().join(format!("target/tmp/{of}_{}", std::process::id()));
    for name in PREFABS.iter().chain(&["crab.png"]) {
        if let Ok(bytes) = std::fs::read(root().join("assets").join(name)) {
            std::fs::create_dir_all(folder.join("prefabs")).unwrap();
            std::fs::write(folder.join(name), bytes).unwrap();
        }
    }
    folder
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The levels to start from, by their files; the first one is empty.
const LEVELS: [&str; 7] = [
    "",
    "crates/ponko_cli/templates/2d/assets/levels/main.json",
    "crates/ponko_cli/templates/3d/assets/levels/main.json",
    "assets/levels/beach.json",
    "crates/ponko_mcp/tests/suite/tasks/tough-bats/files/assets/levels/cave.json",
    "crates/ponko_mcp/tests/suite/tasks/lost-points/files/assets/levels/run.json",
    "assets/ember_hop/scenes/title.json",
];

const PREFABS: [&str; 5] = [
    "prefabs/cart.json",
    "prefabs/crab.json",
    "prefabs/wheel.json",
    "prefabs/palm.json",
    "prefabs/gone.json",
];

/// A component of a game the editor was told nothing about.
const STRANGE: &str = "Strange";

struct Desk {
    levels: Vec<Level>,
    /// Each level as it was opened, and as it was last saved.
    first: Vec<String>,
    saved: Vec<String>,
    at: usize,
    clip: Option<String>,
    catalog: Catalog,
    assets: PathBuf,
}

fn catalog() -> Catalog {
    static LIST: OnceLock<Value> = OnceLock::new();
    let mut catalog = Catalog::default();
    catalog.add(LIST.get_or_init(stage::components), false);
    let schema = json!({ "type": "object", "properties": {
        "target": { "anyOf": [{ "type": "integer", "format": "entity" }, { "type": "null" }] },
        "speed": { "type": "number" },
    } });
    let game =
        json!({ "components": [{ "name": "Chase", "schema": schema, "default": { "target": null, "speed": 2.0 } }] });
    catalog.add(&game, true);
    catalog
}

impl Desk {
    fn new(seed: u64) -> Self {
        let mut dice = Dice(seed);
        let mut levels = Vec::new();
        let first = (seed % LEVELS.len() as u64) as usize;
        for (i, file) in [LEVELS[first], LEVELS[(first + 1) % LEVELS.len()]]
            .into_iter()
            .enumerate()
        {
            let mut value = match file {
                "" => json!({ "format": "ponko-world", "version": 1, "entities": [] }),
                file => serde_json::from_slice(&std::fs::read(root().join(file)).unwrap()).unwrap(),
            };
            value["mine"] = json!({ "kept": [1, 2.5] });
            for entity in value["entities"].as_array_mut().unwrap() {
                if dice.one_in(2) {
                    entity["note"] = json!("hi");
                    entity["components"][STRANGE] = json!({ "of": [1, { "a": null }] });
                }
            }
            let name = format!("levels/random_{i}.json");
            let path = root().join("target/tmp").join(&name);
            levels.push(Level::new(&name, &path, Document::parse(&value.to_string()).unwrap()));
        }
        let first: Vec<String> = levels.iter().map(|l| l.doc.text()).collect();
        Self {
            levels,
            saved: first.clone(),
            first,
            at: 0,
            clip: None,
            catalog: catalog(),
            assets: assets("random"),
        }
    }

    /// One random step; its name, for the report.
    fn step(&mut self, seed: u64) -> Result<String, String> {
        let dice = &mut Dice(seed);
        let gpu = gpu().as_ref()?;
        let (level, catalog) = (&mut self.levels[self.at], &self.catalog);
        level.stage(gpu, Some(&self.assets));
        let ids = level.doc.ids().to_vec();
        let some = dice.pick(&ids);
        let chosen = level.selection.ids().to_vec();
        let solid = level.camera.kind == Kind::Solid;
        let place = |dice: &mut Dice| match solid {
            true => Place::Solid(dice.solid().position),
            false => Place::Flat(dice.flat().position),
        };
        let strange = |level: &Level| -> Vec<(Id, Option<Value>, Option<Value>)> {
            let of = |&id: &Id| {
                let entity = level.doc.entity(id)?;
                Some((id, entity.get(STRANGE).cloned(), entity.extra.get("note").cloned()))
            };
            ids.iter().filter_map(of).collect()
        };
        let before = strange(level);
        let mut keeps = true;
        let name = match dice.below(36) {
            0..=2 => {
                let presets = entities::presets(level.camera.kind);
                let preset = dice.pick(&presets).ok_or("no presets")?;
                entities::add_preset(level, catalog, preset, place(dice));
                format!("add {}", preset.name)
            }
            3 => {
                entities::delete(level);
                format!("delete {chosen:?}")
            }
            4..=7 => {
                let Some(id) = some else { return Ok("nothing".into()) };
                match dice.below(3) {
                    0 => level.selection.add([id]),
                    _ => level.selection.set([id]),
                }
                format!("select {:?}", level.selection.ids())
            }
            8 => {
                level.selection.set(ids.iter().copied());
                "select all".into()
            }
            9..=11 => {
                // A drag, let go now and then.
                let (flat, solid) = (dice.flat(), dice.solid());
                level.doc.edit_merged("Move", 1, |tx| {
                    for &id in &chosen {
                        if transform::has(tx.doc(), id, "Transform2D") {
                            transform::place_2d(tx, id, &flat);
                        }
                        if transform::has(tx.doc(), id, "Transform3D") {
                            transform::place_3d(tx, id, &solid);
                        }
                    }
                });
                if dice.one_in(2) {
                    level.doc.seal();
                }
                format!("move {chosen:?} to {flat:?} or {solid:?}")
            }
            12 => {
                level.doc.cancel();
                "cancel".into()
            }
            13..=15 => {
                let parent = some.filter(|_| !dice.one_in(4));
                crate::arrange::set_parent(level, &chosen, parent);
                format!("hang {chosen:?} off {parent:?}")
            }
            16 => {
                crate::arrange::group(level);
                format!("group {chosen:?}")
            }
            17 => {
                self.clip = entities::copy(level);
                format!("copy {chosen:?}")
            }
            18 => {
                if let Some(clip) = &self.clip {
                    entities::paste(level, catalog, clip, None);
                }
                "paste".into()
            }
            19 => {
                entities::duplicate(level, catalog);
                format!("duplicate {chosen:?}")
            }
            20 => {
                let Some(id) = some else { return Ok("nothing".into()) };
                let name = dice.pick(&["", " ", "Crab", "Crab 2", "7", "Ж"]).unwrap_or("");
                if dice.one_in(2) {
                    entities::rename_live(level, id, name);
                } else {
                    entities::rename(level, id, name);
                }
                format!("rename {id} to {name:?}")
            }
            21 | 22 => {
                let names: Vec<&str> = catalog.iter().map(|c| c.name.as_str()).collect();
                let names: Vec<&str> = names.into_iter().filter(|n| !INTERNAL.contains(n)).collect();
                let name = dice.pick(&names).ok_or("no components")?;
                entities::add_component(level, catalog, &chosen, name);
                format!("give {chosen:?} {name}")
            }
            23 | 24 => {
                let of = some.and_then(|id| level.doc.entity(id));
                let names: Vec<String> = of.map_or_else(Vec::new, |e| e.components.keys().cloned().collect());
                let Some(name) = dice.pick(&names).filter(|n| !INTERNAL.contains(&n.as_str())) else {
                    return Ok("nothing".into());
                };
                keeps = name != STRANGE;
                match dice.below(4) {
                    0 => components::remove(level, some.as_slice(), &name),
                    1 => {
                        self.clip = some.and_then(|id| entities::copy_component(&level.doc, id, &name));
                        return Ok(format!("copy {name} of {some:?}"));
                    }
                    n => entities::switch_component(level, some.as_slice(), &name, n == 2),
                }
                format!("remove or switch {name} of {some:?}")
            }
            25..=28 => {
                let of = some.and_then(|id| level.doc.entity(id));
                let names: Vec<String> = of.map_or_else(Vec::new, |e| e.components.keys().cloned().collect());
                let (Some(id), Some(name)) = (some, dice.pick(&names)) else {
                    return Ok("nothing".into());
                };
                let schema = catalog.get(&name).and_then(|c| c.schema.clone());
                let Some(schema) = schema.filter(|_| !INTERNAL.contains(&name.as_str())) else {
                    return Ok("nothing".into());
                };
                let world = dice.one_in(2);
                let before = components::drawn(catalog, level, id, &name, world);
                let mut after = before.clone();
                change_somewhere(dice, &schema, &mut after, &ids);
                let edit = components::Edit {
                    catalog,
                    ids: &[id],
                    name: &name,
                    shown: Some((id, &before)),
                    world,
                    key: dice.next(),
                    label: "Change".into(),
                };
                let changes = many::changes(&before, &after, &BTreeMap::new());
                if let Err((_, why)) = edit.make(level, &changes, &mut Began::default()) {
                    return Err(format!("changing {name} of {id} was refused: {why}"));
                }
                format!("change {name} of {id} from {before} to {after}")
            }
            29 => {
                let switch = dice.pick(&["Hidden", "Disabled"]).unwrap_or("Hidden");
                let off = dice.one_in(2);
                entities::set_off(level, &chosen, switch, off);
                format!("{switch} {off} for {chosen:?}")
            }
            30 => {
                let hide = dice.one_in(2);
                if dice.one_in(4) {
                    level.show_everything();
                } else {
                    level.hide(&chosen, hide);
                }
                format!("hide {hide} {chosen:?} in the view")
            }
            31 => {
                keeps = false;
                let was = level.doc.text();
                let n = (0..1 + dice.below(6))
                    .take_while(|_| level.doc.undo().is_some())
                    .count();
                let back = level.doc.text();
                for _ in 0..n {
                    level.doc.redo();
                }
                same("undoing and redoing", &was, &level.doc.text())?;
                for _ in 0..n {
                    let touched = level.doc.undo();
                    level.select_touched(touched);
                }
                same("undoing twice", &back, &level.doc.text())?;
                format!("undo {n}")
            }
            32 => {
                let file = dice.pick(&PREFABS).unwrap_or("");
                let at = place(dice);
                let link = level.parts().2.and_then(|stage| stage.link_for(file, at));
                let mut link = link.unwrap_or_else(|| {
                    let mut link = Entity::new(json!({ "Transform2D": {} }));
                    link.extra.insert("prefab".into(), json!(file));
                    link
                });
                if dice.one_in(3) {
                    let change = json!({ "2": { "components": { "Sprite": { "z": 7.0 } } }, "1": { "gone": true } });
                    link.extra.insert("parts".into(), change);
                }
                if dice.one_in(3) {
                    link.extra.insert("remove".into(), json!(["Sprite"]));
                }
                let id = level.doc.edit("Add", |tx| tx.spawn(link));
                level.selection.set([id]);
                format!("add prefab {file} as {id}")
            }
            33 => {
                // Another program wrote the file.
                let mut value: Value = serde_json::from_str(&level.doc.text()).map_err(|e| e.to_string())?;
                value["mine"] = json!(dice.below(3));
                value["resources"] = json!({ "Score": dice.below(3) });
                if let Some(list) = value["entities"].as_array_mut() {
                    list.retain(|entity| !dice.one_in(4) || !entity["components"][STRANGE].is_null());
                }
                let other = Document::parse(&value.to_string())?;
                // Links to what is gone are its own affair.
                if sound(&other).is_err() {
                    return Ok("nothing".into());
                }
                level.doc.replace("Take", other);
                "another program changes the file".into()
            }
            34 => {
                let file = PREFABS[dice.below(4)];
                let path = self.assets.join(file);
                let mut value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                let root = if value["entities"].is_array() {
                    &mut value["entities"][0]
                } else {
                    &mut value
                };
                let components = &mut root["components"];
                match dice.below(3) {
                    0 => components["Transform2D"] = json!({ "scale": [dice.factor(), 1.5], "rotation": 0.5 }),
                    1 => components["Sprite"] = json!({ "texture": "shape:circle", "z": dice.below(5) as f32 }),
                    _ => drop(components.as_object_mut().unwrap().remove("Sprite")),
                }
                let text = format!("prefab {file} becomes {value}");
                std::fs::write(path, value.to_string()).unwrap();
                self.levels.iter_mut().for_each(|level| level.file_changed(file));
                text
            }
            _ => {
                if dice.one_in(2) {
                    level.doc.mark_saved();
                    self.saved[self.at] = level.doc.text();
                    return Ok("save".into());
                }
                self.at = 1 - self.at;
                return Ok("the other level".into());
            }
        };
        let level = &self.levels[self.at];
        if keeps {
            let after = strange(level);
            for old in before {
                let new = after.iter().find(|new| new.0 == old.0);
                if new.is_some_and(|new| (old.1.is_some() && old.1 != new.1) || old.2 != new.2) {
                    return Err(format!(
                        "something the editor doesn't know was lost or changed: {old:?} {new:?} by {name}"
                    ));
                }
            }
        }
        sound(&level.doc).map_err(|e| format!("{e}, after: {name}"))?;
        if !level.doc.is_dirty() {
            same(
                "not dirty, but not what was saved",
                &self.saved[self.at],
                &level.doc.text(),
            )?;
        }
        Ok(name)
    }

    /// The slower rules.
    fn check(&mut self) -> Result<(), String> {
        let gpu = gpu().as_ref()?;
        let level = &mut self.levels[self.at];
        let text = level.doc.text();
        let again = Document::parse(&text)?;
        same("saving and opening", &text, &again.text())?;
        let hidden = level.hidden.clone();
        level.stage(gpu, Some(&self.assets)).ok_or("no stage")?;
        let (doc, _, stage) = level.parts();
        let stage = stage.ok_or("no stage")?;
        like_a_fresh_one(stage, doc, &hidden, &self.assets)
    }

    /// At the end: everything undone and redone, in both levels.
    fn finish(&mut self) -> Result<(), String> {
        for at in 0..self.levels.len() {
            self.at = at;
            self.check()?;
            let doc = &mut self.levels[at].doc;
            let last = doc.text();
            let steps = std::iter::from_fn(|| doc.undo()).count();
            same("undoing everything", &self.first[at], &doc.text())?;
            self.check().map_err(|e| format!("after undoing everything, {e}"))?;
            let doc = &mut self.levels[at].doc;
            (0..steps).for_each(|_| drop(doc.redo()));
            same("redoing everything", &last, &doc.text())?;
            self.check().map_err(|e| format!("after redoing everything, {e}"))?;
        }
        Ok(())
    }
}

/// The stage shows what one made anew from the same document does, and
/// things are where a click finds them.
fn like_a_fresh_one(stage: &mut Stage, doc: &mut Document, hidden: &Ids, assets: &Path) -> Result<(), String> {
    let gpu = gpu().as_ref()?;
    let mut again = Document::parse(&doc.text())?;
    settle(stage, doc, hidden)?;
    let mut fresh = Stage::new(gpu, Some(assets))?;
    again.touch_all();
    settle(&mut fresh, &mut again, hidden)?;
    let (mine, theirs) = (stage.contents(doc), fresh.contents(&again));
    for (which, all) in [("the stage", &mine), ("a fresh stage", &theirs)] {
        for (key, drawn) in all {
            let Some(name) = key.strip_suffix(" is drawn") else {
                continue;
            };
            let at = &all[&format!("{name} is at")];
            for kind in ["flat", "solid"] {
                if !drawn[kind].is_null() && !placed_alike(&drawn[kind], &at[kind]) {
                    return Err(format!(
                        "{which} draws {name} at {}, a click finds it at {}",
                        drawn[kind], at[kind]
                    ));
                }
            }
        }
    }
    for (key, value) in &theirs {
        let place = key.ends_with(" is drawn") || key.ends_with(" is at");
        let like = |mine: &Value| match place && value["solid"].is_object() {
            true => placed_alike(&mine["solid"], &value["solid"]) && alike(&mine["flat"], &value["flat"]),
            false => alike(mine, value),
        };
        if !mine.get(key).is_some_and(like) {
            return Err(format!(
                "the stage shows {key} as {:?}, a fresh one as {value}",
                mine.get(key).map(Value::to_string)
            ));
        }
    }
    if let Some((key, value)) = mine.iter().find(|(key, _)| !theirs.contains_key(*key)) {
        return Err(format!("the stage shows {key} as {value}, a fresh one doesn't"));
    }
    Ok(())
}

/// Goes on until everything is loaded, drawing as a window does.
fn settle(stage: &mut Stage, doc: &mut Document, hidden: &Ids) -> Result<(), String> {
    let look = stage::Look {
        background: Color::BLACK,
        night: false,
        lamp: false,
        options: Options::default(),
        line: Color::WHITE,
        axes: [Color::RED; 3],
        inset: Default::default(),
    };
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        stage.sync(doc, hidden);
        stage.draw(&Camera::default(), [64, 64], 1.0, &look, Vec::new());
        if stage.progress().is_none() {
            stage.sync(doc, hidden);
            return Ok(());
        }
        if Instant::now() > end {
            return Err(format!("loading never ends: {:?}", stage.busy_with()));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The same place, whichever way a turn is written. One that is mirrored or
/// has no size on some side can be turned in several ways.
fn placed_alike(a: &Value, b: &Value) -> bool {
    let odd = |v: &Value| {
        let sides = v["scale"].as_array().into_iter().flatten();
        v["rotation"].is_array() && sides.filter_map(Value::as_f64).any(|side| side <= 0.0)
    };
    if odd(a) || odd(b) {
        return alike(&a["position"], &b["position"]);
    }
    let turned = |v: &Value| match &v["rotation"] {
        Value::Array(q) => q
            .iter()
            .map(|x| x.as_f64().unwrap_or(0.0).abs())
            .map(|x| json!(x))
            .collect(),
        other => other.clone(),
    };
    alike(&a["position"], &b["position"]) && alike(&a["scale"], &b["scale"]) && alike(&turned(a), &turned(b))
}

/// The same but for the last digits of numbers.
fn alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
            (a - b).abs() <= 1e-3_f64.max(a.abs() * 1e-5)
        }
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(key, a)| b.get(key).is_some_and(|b| alike(a, b)))
        }
        (a, b) => a == b,
    }
}

fn same(what: &str, wanted: &str, got: &str) -> Result<(), String> {
    if wanted == got {
        return Ok(());
    }
    let mut lines = wanted.lines().zip(got.lines()).filter(|(a, b)| a != b);
    let (a, b) = lines.next().unwrap_or(("(shorter)", "(longer)"));
    Err(format!("{what}:\n  wanted {a}\n  got    {b}"))
}

/// The lists of a document agree with each other.
fn sound(doc: &Document) -> Result<(), String> {
    let tree = doc.tree();
    let mut listed: Vec<Id> = tree.roots.iter().flat_map(|&id| tree.with_descendants(id)).collect();
    listed.sort_unstable();
    let mut ids = doc.ids().to_vec();
    ids.sort_unstable();
    if listed != ids {
        return Err(format!("the hierarchy lists {listed:?} of {ids:?}"));
    }
    for &id in doc.ids() {
        let numbers = [
            transform::world_2d(doc, id).map(|t| t.position.is_finite() && t.scale.is_finite()),
            transform::world_3d(doc, id).map(|t| t.position.is_finite() && t.rotation.is_finite()),
        ];
        if numbers.contains(&Some(false)) {
            return Err(format!("{id} is nowhere: {:?}", doc.entity(id)));
        }
        if let Some(up) = doc.entity(id).and_then(|e| e.parent())
            && doc.entity(up).is_none()
        {
            return Err(format!("{id} hangs off {up}, which is gone"));
        }
    }
    Ok(())
}

/// Plays `steps` after each other. What went wrong, and what was done.
fn play(seed: u64, steps: &[u64]) -> Result<(), (String, Vec<String>)> {
    let mut done = Vec::new();
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut desk = Desk::new(seed);
        for (i, &step) in steps.iter().enumerate() {
            done.push(desk.step(step)?);
            if i % 40 == 39 {
                desk.check()?;
            }
        }
        desk.finish()
    }));
    match result {
        Ok(result) => result.map_err(|why| (why, done)),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(ToString::to_string));
            Err((format!("panic: {}", text.unwrap_or_default()), done))
        }
    }
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// The fewest of `steps` that still fail.
fn shorten(seed: u64, mut steps: Vec<u64>) -> Vec<u64> {
    let mut size = steps.len().div_ceil(2);
    let end = Instant::now() + Duration::from_secs(number("PONKO_RANDOM_SHORTEN").unwrap_or(25));
    loop {
        let mut at = 0;
        let before = steps.len();
        while at < steps.len() {
            if Instant::now() > end {
                return steps;
            }
            let mut fewer = steps.clone();
            fewer.drain(at..(at + size).min(steps.len()));
            if play(seed, &fewer).is_err() {
                steps = fewer;
            } else {
                at += size;
            }
        }
        if size == 1 && steps.len() == before {
            return steps;
        }
        size = size.div_ceil(2);
    }
}

#[test]
fn random_edits_can_be_undone_saved_and_drawn() {
    if let Err(why) = gpu() {
        eprintln!("not checked, there is nothing to draw with: {why}");
        return;
    }
    let (secs, only) = (number("PONKO_RANDOM_SECS"), number("PONKO_RANDOM_SEED"));
    let length = number("PONKO_RANDOM_STEPS").unwrap_or(120);
    let end = secs.map(|secs| Instant::now() + Duration::from_secs(secs));
    let first = only.unwrap_or(0);
    let mut failures: BTreeMap<String, String> = BTreeMap::new();
    let mut played = 0;
    for seed in first.. {
        let more = match end {
            Some(end) => Instant::now() < end,
            None => seed < first + if only.is_some() { 1 } else { 7 },
        };
        if !more {
            break;
        }
        played += 1;
        let mut dice = Dice(seed ^ 0x5eed);
        let steps: Vec<u64> = (0..length).map(|_| dice.next()).collect();
        let Err((why, _)) = play(seed, &steps) else { continue };
        // One of each kind.
        let kind: String = why
            .chars()
            .filter(|c| c.is_alphabetic() || *c == ' ')
            .take(70)
            .collect();
        eprintln!("seed {seed}: {why}");
        if failures.contains_key(&kind) || failures.len() > 12 {
            continue;
        }
        let fewest = shorten(seed, steps);
        let (why, done) = play(seed, &fewest).expect_err("it failed just now");
        let text = format!(
            "seed {seed}, start {}: {why}\n  {}",
            LEVELS[seed as usize % LEVELS.len()],
            done.join("\n  ")
        );
        eprintln!("--- {text}\n");
        failures.insert(kind, text);
    }
    eprintln!("{played} levels with {length} edits each");
    let _ = std::fs::remove_dir_all(assets("random"));
    let texts: Vec<String> = failures.into_values().collect();
    assert!(texts.is_empty(), "{}", texts.join("\n\n"));
}

/// What was given to something is gone from the view once it is undone.
#[test]
fn what_is_undone_leaves_nothing_in_the_view() {
    let Ok(gpu) = gpu() else { return };
    let assets = assets("undone");
    let flat = json!({ "Transform2D": { "position": [5.0, 400.0] }, "Sprite": { "texture": "crab.png" } });
    let solid = json!({ "Transform3D": { "position": [1.0, 2.0, 3.0] }, "Model": { "mesh": "shape:cube" } });
    let run = json!({ "texture": "crab.png", "frame_size": [4.0, 4.0], "frames": 2, "fps": 5.0 });
    let ground = json!({ "path": "crab.png" });
    for (what, start, more) in [
        ("an item in the hand", &solid, json!({ "HeldItem": {} })),
        ("an animation", &flat, json!({ "Animation": run })),
        ("a car with its body", &solid, json!({ "Car": {} })),
        (
            "ground that is none",
            &flat,
            json!({ "TerrainFile": ground, "Transform3D": {} }),
        ),
    ] {
        let mut doc = Document::new();
        let id = doc.edit("Add", |tx| tx.spawn(Entity::new(start.clone())));
        let mut stage = Stage::new(gpu, Some(&assets)).unwrap();
        let none = Ids::default();
        settle(&mut stage, &mut doc, &none).unwrap();
        doc.edit("Give", |tx| {
            for (name, value) in more.as_object().unwrap() {
                tx.set(id, name, value.clone());
            }
        });
        settle(&mut stage, &mut doc, &none).unwrap();
        let bad = more.get("TerrainFile").is_some();
        assert_eq!(stage.problem(id, "TerrainFile").is_some(), bad, "{what}");
        doc.undo();
        let same = like_a_fresh_one(&mut stage, &mut doc, &none, &assets);
        assert_eq!(same, Ok(()), "{what}");
    }
    let _ = std::fs::remove_dir_all(assets);
}

/// Ground with layers that don't go together says so. The engine takes the
/// entity out of its world, and there would be nothing to see and no word.
#[test]
fn ground_says_what_is_wrong_with_its_layers() {
    let Ok(gpu) = gpu() else { return };
    let assets = assets("layers");
    let terrain = root().join("assets/terrain");
    std::fs::copy(terrain.join("bump-heights.png"), assets.join("bump-heights.png")).unwrap();
    let bump = std::fs::read(terrain.join("bump.json")).unwrap();
    let mut bump: Value = serde_json::from_slice(&bump).unwrap();
    bump["weights"] = json!(["bump-heights.png"]);
    let write = |bump: &Value| std::fs::write(assets.join("ground.json"), bump.to_string()).unwrap();
    bump["layers"] = json!([{ "texture": "gone.png", "size": 4.0 }]);
    write(&bump);
    let mut doc = Document::new();
    let ground = json!({ "Transform3D": {}, "TerrainFile": { "path": "ground.json" } });
    let id = doc.edit("Add", |tx| tx.spawn(Entity::new(ground)));
    let mut stage = Stage::new(gpu, Some(&assets)).unwrap();
    let none = Ids::default();
    settle(&mut stage, &mut doc, &none).unwrap();
    let said = stage.problem(id, "TerrainFile").map(str::to_string);
    assert!(said.as_ref().is_some_and(|why| why.contains("gone.png")), "{said:?}");
    (bump["layers"], bump["weights"]) = (json!([]), json!([]));
    write(&bump);
    // As the editor does when a file changed.
    crate::maps::look_at(&assets.join("ground.json"));
    stage.file_changed(&mut doc, "ground.json");
    settle(&mut stage, &mut doc, &none).unwrap();
    assert_eq!(stage.problem(id, "TerrainFile"), None);
    let _ = std::fs::remove_dir_all(assets);
}

/// Drop to the Ground lifts what is under a terrain onto it, wherever its
/// feet are.
#[test]
fn what_is_sunk_in_the_ground_comes_up() {
    let Ok(gpu) = gpu() else { return };
    let assets = assets("sunk");
    for file in ["bump.json", "bump-heights.png"] {
        std::fs::copy(root().join("assets/terrain").join(file), assets.join(file)).unwrap();
    }
    let mut doc = Document::new();
    let ground = json!({ "Transform3D": {}, "TerrainFile": { "path": "bump.json" } });
    doc.edit("Add", |tx| tx.spawn(Entity::new(ground)));
    let cube = json!({ "Transform3D": { "position": [4.0, 0.0, 4.0] }, "Model": { "mesh": "shape:cube" } });
    let id = doc.edit("Add", |tx| tx.spawn(Entity::new(cube)));
    let mut level = Level::new("sunk.json", &assets.join("sunk.json"), doc);
    level.selection.set([id]);
    let mut from = |y: f64| {
        level.doc.edit("Move", |tx| {
            tx.set(id, "Transform3D", json!({ "position": [4.0, y, 4.0] }))
        });
        level.stage(gpu, Some(&assets)).unwrap();
        let (doc, _, stage) = level.parts();
        settle(stage.unwrap(), doc, &Ids::default()).unwrap();
        crate::tools::arrange::drop(&mut level);
        level.doc.component(id, "Transform3D").unwrap()["position"][1]
            .as_f64()
            .unwrap()
    };
    let top = from(9.0);
    assert!(top > 1.0, "on the bump, not at {top}");
    for y in [top - 0.4, top - 0.8, -20.0] {
        let at = from(y);
        assert!((at - top).abs() < 0.01, "from {y} to {at}, not {top}");
    }
    let _ = std::fs::remove_dir_all(assets);
}

/// What the engine spawned for a map isn't taken for an entity that is
/// added later.
#[test]
fn a_map_stays_where_it_is_when_something_is_added() {
    let Ok(gpu) = gpu() else { return };
    let assets = assets("map");
    let set = json!({ "firstgid": 1, "name": "crab", "image": "crab.png", "imagewidth": 8, "imageheight": 4,
        "tilewidth": 4, "tileheight": 4, "tilecount": 2, "columns": 2 });
    let layer = json!({ "id": 1, "name": "Ground", "type": "tilelayer", "width": 2, "height": 1,
        "data": [1, 2], "x": 0, "y": 0, "opacity": 1, "visible": true });
    let map = json!({ "type": "map", "version": "1.10", "orientation": "orthogonal", "renderorder": "right-down",
        "infinite": false, "width": 2, "height": 1, "tilewidth": 4, "tileheight": 4,
        "tilesets": [set], "layers": [layer] });
    std::fs::write(assets.join("map.tmj"), map.to_string()).unwrap();
    let mut doc = Document::new();
    let level = json!({ "Transform2D": {}, "TileMapFile": { "path": "map.tmj" } });
    doc.edit("Add", |tx| tx.spawn(Entity::new(level)));
    let mut stage = Stage::new(gpu, Some(&assets)).unwrap();
    let none = Ids::default();
    settle(&mut stage, &mut doc, &none).unwrap();
    for x in 1..4 {
        let sprite = json!({ "Transform2D": { "position": [100.0 * f64::from(x), 90.0] }, "Sprite": {} });
        doc.edit("Add", |tx| tx.spawn(Entity::new(sprite)));
        settle(&mut stage, &mut doc, &none).unwrap();
    }
    let world = &mut stage.engine().world;
    let mut layers = world.query::<(&ponko::d2::Transform, &ponko::tilemap::TileMap)>();
    let at: Vec<_> = layers.iter().map(|(t, _)| t.position).collect();
    assert_eq!(at, [ponko::prelude::Vec2::ZERO]);
    let _ = std::fs::remove_dir_all(assets);
}

/// Ground whose file is wrong is there as soon as the file is right.
#[test]
fn ground_comes_when_its_file_is_repaired() {
    let Ok(gpu) = gpu() else { return };
    let assets = assets("ground");
    std::fs::write(assets.join("ground.json"), "{}").unwrap();
    let mut doc = Document::new();
    let ground = json!({ "Transform3D": {}, "TerrainFile": { "path": "ground.json" } });
    let id = doc.edit("Add", |tx| tx.spawn(Entity::new(ground)));
    let mut stage = Stage::new(gpu, Some(&assets)).unwrap();
    let none = Ids::default();
    settle(&mut stage, &mut doc, &none).unwrap();
    assert!(stage.problem(id, "TerrainFile").is_some());
    for (from, to) in [("bump-heights.png", "bump-heights.png"), ("bump.json", "ground.json")] {
        std::fs::copy(root().join("assets/terrain").join(from), assets.join(to)).unwrap();
        stage.file_changed(&mut doc, to);
    }
    settle(&mut stage, &mut doc, &none).unwrap();
    assert_eq!(stage.problem(id, "TerrainFile"), None);
    assert!(stage.spot(id).is_some_and(|spot| spot.body.is_some()));
    assert_eq!(like_a_fresh_one(&mut stage, &mut doc, &none, &assets), Ok(()));
    let _ = std::fs::remove_dir_all(assets);
}

/// Every level is drawn with its own look, also the second with the same.
#[test]
fn pictures_of_two_levels_that_are_the_same_are_the_same() {
    let Ok(gpu) = gpu() else { return };
    let assets = assets("pictures");
    let level = json!({
        "format": "ponko-world",
        "version": 1,
        "resources": { "LevelLook": { "based_on": "look:evening" } },
        "entities": [{
            "entity": 1,
            "components": { "Transform3D": {}, "Model": { "mesh": "shape:cube" } },
        }],
    });
    let mut studio = crate::studio::Studio::default();
    let mut picture = |name: &str| {
        std::fs::write(assets.join(name), level.to_string()).unwrap();
        studio.ask(crate::studio::Ask {
            name: name.into(),
            kind: crate::project::AssetKind::Level,
            background: ponko::prelude::Color::BLACK,
            side: 32,
        });
        loop {
            if let Some((_, picture)) = studio.work(gpu, &assets) {
                return picture.unwrap();
            }
        }
    };
    let (first, second) = (picture("a.json"), picture("b.json"));
    let apart = first.iter().zip(second.iter()).map(|(a, b)| a.abs_diff(*b)).max();
    assert!(apart < Some(8), "{apart:?}");
    let _ = std::fs::remove_dir_all(assets);
}
