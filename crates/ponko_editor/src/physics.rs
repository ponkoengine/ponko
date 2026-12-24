//! What components need to work in the game: the features of the engine
//! they are in, and for bodies the call that turns physics on. The engine
//! is built with the features a project asks for in its `Cargo.toml`, so a
//! component the editor knows can be missing in the game.

use std::collections::BTreeSet;
use std::path::Path;

use eframe::egui::{self, Align, Layout, Margin, Panel, RichText, Ui};
use ponko::prelude::{vec2, vec3};
use ponko::project::Gravity;
use ponko::reflect::feature_of;

use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::project::project_file;
use crate::theme::theme;
use crate::{about, icons, manifest, settings, widgets};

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
                        because.insert(about::title(name));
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
                && root.as_deref().is_some_and(|root| !turns_on(root, call))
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
    let new = manifest::with_engine_feature(&manifest, feature)?;
    settings::write_file(&path, &new).map_err(|e| format!("Cargo.toml: {e}"))?;
    let mut done = vec![format!("Cargo.toml: added the `{feature}` feature to ponko")];
    if feature.starts_with("physics") && !turns_on(root, feature) {
        // Without it bodies only stand there; the bar at Play tells so too.
        done.extend(add_call(root, feature).unwrap_or_default());
    }
    Ok(done)
}

/// Whether the game in `root` turns on the physics that `call` does, in code
/// or with the gravity in its project file.
fn turns_on(root: &Path, call: &str) -> bool {
    let gravity = project_file(&root.join("assets")).and_then(|(file, _)| file.physics.gravity);
    let filed = match gravity {
        Some(Gravity::Flat(_)) => call == "physics",
        Some(Gravity::Solid(_)) => call == "physics3d",
        None => false,
    };
    filed || manifest::calls(root, call)
}

/// Turns on physics in the game in `root`: with the gravity in its project
/// file, or a call if it has none, or has the other kind of gravity in it.
fn add_call(root: &Path, call: &str) -> Result<Vec<String>, String> {
    if let Some((mut file, true)) = project_file(&root.join("assets"))
        && file.physics.gravity.is_none()
    {
        let (gravity, text) = match call {
            "physics" => (Gravity::Flat(vec2(0.0, 980.0)), "[0, 980]"),
            _ => (Gravity::Solid(vec3(0.0, -9.81, 0.0)), "[0, -9.81, 0]"),
        };
        file.physics.gravity = Some(gravity);
        let name = "assets/project.json";
        settings::write_file(&root.join(name), &file.to_text()).map_err(|e| format!("{name}: {e}"))?;
        return Ok(vec![format!("{name}: added \"gravity\": {text}")]);
    }
    for path in manifest::sources(root) {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let text = gravity(call, &source);
        if let Some((new, line)) = manifest::with_game_call(&source, &text, &[]) {
            let name = path.strip_prefix(root).unwrap_or(&path).display().to_string();
            settings::write_file(&path, &new).map_err(|e| format!("{name}: {e}"))?;
            return Ok(vec![format!("{name}:{line}: added {text}")]);
        }
    }
    let text = gravity(call, "ponko::prelude::*");
    Err(format!(
        "Bodies move once the game turns physics on: put `{text}` after its `Game::new(..)` or `Game::from_project(..)`."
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_goes_into_the_project_file_and_else_into_the_code() {
        let root = std::env::temp_dir().join(format!("ponko-editor-physics-{}", std::process::id()));
        for folder in ["src", "assets"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let file = root.join("assets/project.json");
        let code = "fn main() {\n    Game::from_project(ponko::project!())\n        .run();\n}\n";
        std::fs::write(root.join("src/main.rs"), code).unwrap();
        std::fs::write(&file, r#"{ "format": "ponko-project", "version": 1, "title": "Reef" }"#).unwrap();
        assert!(!turns_on(&root, "physics"));
        let said = add_call(&root, "physics").unwrap();
        assert_eq!(said, [r#"assets/project.json: added "gravity": [0, 980]"#]);
        assert!(turns_on(&root, "physics") && !turns_on(&root, "physics3d"));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.contains(r#""gravity": [0, 980]"#) && text.contains("Reef"),
            "{text}"
        );
        // The file has one gravity: the other physics are turned on in code.
        let said = add_call(&root, "physics3d").unwrap();
        assert!(said[0].starts_with("src/main.rs:3: added .physics3d("), "{said:?}");
        assert!(turns_on(&root, "physics3d"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
