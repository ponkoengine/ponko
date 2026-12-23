//! Bodies and colliders that work once they are added: a collider that
//! fits what it is on, and the features of the engine and the calls in the
//! game that they need. The engine is built with the features a project
//! asks for in its `Cargo.toml`, so a component the editor knows can be
//! missing in the game.

use std::collections::BTreeSet;
use std::path::Path;

use eframe::egui::{self, Align, Layout, Margin, Panel, RichText, Ui};
use ponko::prelude::*;
use ponko::reflect::feature_of;
use serde_json::{Value, json};

use crate::document::{Document, Id, words};
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::stage::Stage;
use crate::theme::theme;
use crate::{code, icons, settings, widgets};

/// What a game lacks for something in its levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// The engine is built without this feature.
    Feature(&'static str),
    /// The game never calls this, so bodies stay where they are.
    Call(&'static str),
}

/// The bar that asks before a game starts that lacks something.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    needs: Vec<Need>,
    text: String,
}

/// The body and the collider, in 2D and in 3D, with the call that moves
/// them.
const BODIES: [(&str, &str, &str); 2] = [
    ("RigidBody", "Collider", "physics"),
    ("RigidBody3D", "Collider3D", "physics3d"),
];

fn gravity(call: &str, source: &str) -> String {
    let path = if source.contains("ponko::prelude::*") {
        ""
    } else {
        "ponko::prelude::"
    };
    match call {
        "physics" => format!(".physics({path}vec2(0.0, 980.0))"),
        _ => format!(".physics3d({path}vec3(0.0, -9.81, 0.0))"),
    }
}

impl Editor {
    /// The feature that component `name` needs and the project's engine is
    /// built without.
    pub fn missing_feature(&self, name: &str) -> Option<&'static str> {
        let feature = feature_of(name)?;
        let on = self.project.as_ref()?.engine_features.as_ref()?.contains(feature);
        (!on && !self.catalog.in_game(name)).then_some(feature)
    }

    /// Switches on what the game lacks, in its own files, and says which
    /// lines are new.
    pub fn provide(&mut self, needs: &[Need]) {
        let Some(root) = self.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let mut done = Vec::new();
        for need in needs {
            let result = match need {
                Need::Feature(feature) => switch_on(&root, feature),
                Need::Call(call) => add_call(&root, call),
            };
            match result {
                Ok(lines) => done.extend(lines),
                Err(why) => {
                    self.log.say(Weight::Error, &why);
                    self.toast(Weight::Error, why);
                }
            }
        }
        if let Some(project) = &mut self.project {
            project.read_manifest();
        }
        if !done.is_empty() {
            for line in &done {
                self.log.say(Weight::Info, line);
            }
            self.toast(Weight::Info, done.join("\n"));
        }
    }

    /// Switches on the feature for component `name` if the project's engine
    /// is built without it.
    pub fn provide_for(&mut self, name: &str) {
        if let Some(feature) = self.missing_feature(name) {
            self.provide(&[Need::Feature(feature)]);
        }
    }

    /// Whether the game can start with the open levels as they are. If it
    /// lacks something for them, a bar asks what to do.
    pub fn ready_to_play(&mut self) -> bool {
        let mut needs = BTreeSet::new();
        let mut because = BTreeSet::new();
        for level in self.levels() {
            for &id in level.doc.ids() {
                let Some(entity) = level.doc.entity(id) else { continue };
                for name in entity.components.keys() {
                    if let Some(feature) = self.missing_feature(name) {
                        needs.insert(Need::Feature(feature));
                        because.insert(words(name));
                    }
                }
            }
        }
        let has = |name: &str| {
            let mut levels = self.levels();
            levels.any(|l| l.doc.ids().iter().any(|&id| l.doc.component(id, name).is_some()))
        };
        let root = self.project.as_ref().map(|p| p.root.clone());
        for (body, collider, call) in BODIES {
            if (has(body) || has(collider))
                && !needs.contains(&Need::Feature(call))
                && root.as_deref().is_some_and(|root| !code::calls(root, call))
            {
                needs.insert(Need::Call(call));
            }
        }
        let needs: Vec<Need> = needs.into_iter().collect();
        if needs.is_empty() || self.waived == needs {
            return true;
        }
        let because: Vec<String> = because.into_iter().collect();
        let text = if because.is_empty() {
            "The level has bodies, but the game never turns physics on, so they won't move.".to_string()
        } else {
            let features: Vec<&str> = needs
                .iter()
                .filter_map(|n| match n {
                    Need::Feature(feature) => Some(*feature),
                    Need::Call(_) => None,
                })
                .collect();
            format!(
                "The level uses {}, but the game is built without {}.",
                listed(&because),
                features.join(" and ")
            )
        };
        self.question = Some(Question { needs, text });
        false
    }
}

/// "A, B and 3 more".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [one, two, rest @ ..] => format!("{one}, {two} and {} more", rest.len()),
    }
}

/// Adds the engine's feature to the manifest in `root`, and the call that
/// starts physics. Returns what is new.
fn switch_on(root: &Path, feature: &str) -> Result<Vec<String>, String> {
    let path = root.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path).map_err(|e| format!("Cargo.toml: {e}"))?;
    let new = code::with_engine_feature(&manifest, feature)?;
    settings::write_file(&path, &new).map_err(|e| format!("Cargo.toml: {e}"))?;
    let mut done = vec![format!("Cargo.toml: added the `{feature}` feature to ponko")];
    if feature.starts_with("physics") && !code::calls(root, feature) {
        // Without it bodies only stand there; the bar at Play tells so too.
        done.extend(add_call(root, feature).unwrap_or_default());
    }
    Ok(done)
}

/// Adds the call that starts physics to the game in `root`.
fn add_call(root: &Path, call: &str) -> Result<Vec<String>, String> {
    for path in code::sources(root) {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let text = gravity(call, &source);
        if let Some((new, line)) = code::with_game_call(&source, &text, &[]) {
            let name = path.strip_prefix(root).unwrap_or(&path).display().to_string();
            settings::write_file(&path, &new).map_err(|e| format!("{name}: {e}"))?;
            return Ok(vec![format!("{name}:{line}: added {text}")]);
        }
    }
    let text = gravity(call, "ponko::prelude::*");
    Err(format!(
        "Bodies move once the game turns physics on: put `{text}` after its `Game::new(..)`."
    ))
}

/// The question of [`Editor::ready_to_play`], as a bar under the top.
pub fn bar(ui: &mut Ui, editor: &mut Editor) {
    let Some(question) = editor.question.clone() else {
        return;
    };
    let t = theme(ui);
    let frame = egui::Frame::new()
        .fill(t.selected)
        .inner_margin(Margin::symmetric(14, 8));
    Panel::top("needs")
        .frame(frame)
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(widgets::icon(icons::WARNING_CIRCLE).color(t.accent));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut play = false;
                    if widgets::main_button(ui, "", "Turn on and play").clicked() {
                        editor.provide(&question.needs);
                        play = true;
                    }
                    if ui.button("Play anyway").clicked() {
                        // Not asked again until something else is missing.
                        editor.waived.clone_from(&question.needs);
                        play = true;
                    }
                    if play {
                        editor.request(Request::Command("play.start"));
                    }
                    if play || ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        editor.question = None;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&question.text)).truncate());
                    });
                });
            });
        });
}

/// The collider that goes with body `name`.
pub fn collider_of(name: &str) -> Option<&'static str> {
    BODIES
        .iter()
        .find(|(body, ..)| *body == name)
        .map(|(_, collider, _)| *collider)
}

/// Makes `value`, a new collider called `name`, as large as what entity
/// `id` shows. One that shows nothing keeps the size it has.
pub fn fit(level: &mut Level, id: Id, name: &str, value: &mut Value) {
    let (doc, _, stage) = level.parts();
    let Some(stage) = stage else { return };
    let fitted = match name {
        "Collider" => fit_2d(stage, doc, id),
        "Collider3D" => fit_3d(stage, doc, id),
        _ => None,
    };
    if let (Some((shape, offset)), Some(collider)) = (fitted, value.as_object_mut()) {
        collider.insert("shape".into(), shape);
        collider.insert("offset".into(), offset);
    }
}

/// A length as it is written: without the noise of a multiplication.
fn round(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

// A collider has the size its component says, whatever the entity's scale
// is, so the scale goes into the size here.

fn fit_2d(stage: &Stage, doc: &Document, id: Id) -> Option<(Value, Value)> {
    let spot = stage.spot(id)?;
    let [a, b, c, d] = spot.quad.as_ref()?.corners;
    let at = spot.flat?;
    let size = vec2(a.distance(b), a.distance(d));
    if size.min_element() <= 0.0 {
        return None;
    }
    let offset = Vec2::from_angle(-at.rotation).rotate((a + c) / 2.0 - at.position);
    let picture = doc.component(id, "Sprite")?.get("texture")?.as_str()?;
    let shape = if picture == "shape:circle" {
        json!({ "Circle": { "radius": round(size.max_element() / 2.0) } })
    } else {
        json!({ "Rect": { "size": [round(size.x), round(size.y)] } })
    };
    Some((shape, json!([round(offset.x), round(offset.y)])))
}

fn fit_3d(stage: &Stage, doc: &Document, id: Id) -> Option<(Value, Value)> {
    let body = stage.spot(id)?.body.as_ref()?;
    let scale = body.at.scale;
    let mut size = ((body.shape.max - body.shape.min) * scale).abs();
    let mut offset = body.shape.middle() * scale;
    let mesh = doc.component(id, "Model")?.get("mesh")?.as_str()?;
    let shape = match mesh {
        "shape:sphere" => json!({ "Sphere": { "radius": round(size.max_element() / 2.0) } }),
        "shape:capsule" => {
            let radius = size.x.max(size.z) / 2.0;
            let height = (size.y - 2.0 * radius).max(0.0);
            json!({ "Capsule": { "height": round(height), "radius": round(radius) } })
        }
        _ => {
            if size.y < 0.05 {
                // The ground: some depth under it, or things fall through.
                size.y = 0.5;
                offset.y -= 0.25;
            }
            json!({ "Cuboid": { "size": [round(size.x), round(size.y), round(size.z)] } })
        }
    };
    Some((shape, json!([round(offset.x), round(offset.y), round(offset.z)])))
}
