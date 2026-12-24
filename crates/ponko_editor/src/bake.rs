//! Baking the light of a level, on a thread of its own, and whether a bake
//! is older than its level.
//!
//! The engine does it as `ponko bake` has the game do it, but in here: the
//! game's own components, which this engine doesn't know, are left out.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use ponko::assets::AssetSource;
use ponko::prelude::*;
use serde_json::Value;

use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::mood::LOOK;
use crate::stage::Folder;

/// A baked level.
struct Made {
    bytes: Vec<u8>,
    seconds: f64,
}

/// How the bake a level names stands to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Age {
    /// The file can't be read.
    Missing,
    /// The level changed since.
    Old,
    Fresh,
}

enum News {
    Made(String, Result<Made, String>),
    Age(String, Age),
}

/// What an age was looked up for: the revision of the level, the bake and
/// when that was written.
type Asked = (u64, String, u64);

pub struct Bakes {
    running: HashSet<String>,
    asked: HashMap<String, Asked>,
    ages: HashMap<String, Age>,
    /// How long the bakes of this session took.
    took: HashMap<String, f64>,
    /// Goes up with every bake that was written.
    written: u64,
    send: Sender<News>,
    news: Receiver<News>,
}

impl Default for Bakes {
    fn default() -> Self {
        let (send, news) = channel();
        Self {
            running: HashSet::new(),
            asked: HashMap::new(),
            ages: HashMap::new(),
            took: HashMap::new(),
            written: 0,
            send,
            news,
        }
    }
}

impl Bakes {
    pub fn is_baking(&self, level: &str) -> bool {
        self.running.contains(level)
    }

    /// How long the last bake of `level` took, in seconds, if it was made
    /// since the editor started.
    pub fn took(&self, level: &str) -> Option<f64> {
        self.took.get(level).copied()
    }

    /// Bakes the level `name` as it is in `text`.
    pub fn start(&mut self, ctx: &egui::Context, assets: PathBuf, name: &str, text: String) {
        if !self.running.insert(name.to_string()) {
            return;
        }
        let (send, ctx, name) = (self.send.clone(), ctx.clone(), name.to_string());
        crate::runner::spawn("bake", move || {
            let baked = std::panic::catch_unwind(|| bake(assets, &name, text));
            let baked = baked.unwrap_or_else(|_| Err("the engine stopped while baking it; the log says why".into()));
            let _ = send.send(News::Made(name, baked));
            ctx.request_repaint();
        });
    }

    /// Whether `file` is the bake of the level `name` as it is now, once
    /// that is known. `revision` says when the level is another one.
    pub fn age(
        &mut self,
        ctx: &egui::Context,
        assets: PathBuf,
        (name, revision): (&str, u64),
        file: &str,
        text: impl FnOnce() -> String,
    ) -> Option<Age> {
        let asked = (revision, file.to_string(), self.written);
        let known = self.ages.get(name).copied();
        // Not in the middle of a drag: every step of it is a revision.
        if self.asked.get(name) == Some(&asked) || ctx.input(|i| i.pointer.any_down()) {
            return known;
        }
        self.asked.insert(name.to_string(), asked);
        let (send, ctx, text) = (self.send.clone(), ctx.clone(), text());
        let (name, file) = (name.to_string(), file.to_string());
        crate::runner::spawn("bake age", move || {
            let _ = send.send(News::Age(name, age(assets, &file, &text)));
            ctx.request_repaint();
        });
        known
    }
}

fn age(assets: PathBuf, file: &str, text: &str) -> Age {
    let folder = Folder(assets);
    let bytes = folder.read(file).ok();
    let Some(baked) = bytes.and_then(|b| ponko::render::BakedLighting::from_bytes(&b).ok()) else {
        return Age::Missing;
    };
    let level: Value = serde_json::from_str(text).unwrap_or_default();
    let read = |name: &str| String::from_utf8(folder.read(name).ok()?).ok();
    let now = ponko::look::light_mark(&level, &read, &|name| folder.size(name));
    // One that a program made doesn't say what it is of.
    if baked.level.is_none_or(|of| of.mark == now) {
        Age::Fresh
    } else {
        Age::Old
    }
}

fn bake(assets: PathBuf, name: &str, text: String) -> Result<Made, String> {
    let mut made = Err(String::new());
    let game = Game::new("Bake", 1, 1).physics(Vec2::ZERO).physics3d(Vec3::ZERO);
    let run = game.try_run_headless_with(0, |ctx| {
        let list = ponko::reflect::component_list(&ctx.world);
        let known = list["components"].as_array().into_iter().flatten();
        ctx.assets.add_source(Known {
            folder: Folder(assets),
            level: (name.to_string(), text),
            components: known
                .filter_map(|item| Some(item["name"].as_str()?.to_string()))
                .collect(),
        });
        made = ctx.bake_level(name).map_err(|e| e.to_string()).map(|light| Made {
            seconds: light.stats().seconds,
            bytes: light.to_bytes(),
        });
    });
    run.map_err(|e| e.to_string())?;
    made
}

/// The project's assets as an engine without the game's code can load them.
struct Known {
    folder: Folder,
    /// The level as it is on the screen.
    level: (String, String),
    components: HashSet<String>,
}

impl AssetSource for Known {
    fn id(&self) -> &str {
        self.folder.id()
    }

    fn contains(&self, name: &str) -> bool {
        name == self.level.0 || self.folder.contains(name)
    }

    fn size(&self, name: &str) -> Option<u64> {
        self.folder.size(name)
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, ponko::error::Error> {
        let bytes = if name == self.level.0 {
            self.level.1.clone().into_bytes()
        } else {
            self.folder.read(name)?
        };
        if !name.ends_with(".json") {
            return Ok(bytes);
        }
        Ok(match serde_json::from_slice::<Value>(&bytes) {
            Ok(mut file) if ["ponko-world", "ponko-prefab"].iter().any(|f| file["format"] == **f) => {
                self.keep_known(&mut file);
                file.to_string().into_bytes()
            }
            _ => bytes,
        })
    }
}

impl Known {
    /// Takes out of a level or a prefab what only the game knows.
    fn keep_known(&self, file: &mut Value) {
        if let Some(resources) = file.get_mut("resources").and_then(Value::as_object_mut) {
            resources.retain(|name, _| name == LOOK);
        }
        let strip = |item: &mut Value| {
            if let Some(all) = item.get_mut("components").and_then(Value::as_object_mut) {
                all.retain(|name, _| self.components.contains(name));
                if all.is_empty() {
                    // An entity has to have something.
                    all.insert("EntityName".into(), "-".into());
                }
            }
        };
        strip(file);
        for item in file
            .get_mut("entities")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            strip(item);
            let parts = item.get_mut("parts").and_then(Value::as_object_mut);
            parts.into_iter().flat_map(|p| p.values_mut()).for_each(strip);
        }
    }
}

/// Takes in the bakes that are done: writes them beside their levels, which
/// name them from then on.
pub fn poll(editor: &mut Editor) {
    while let Ok(news) = editor.bakes.news.try_recv() {
        match news {
            News::Age(level, age) => {
                editor.bakes.ages.insert(level, age);
            }
            News::Made(level, made) => {
                editor.bakes.running.remove(&level);
                match made.and_then(|made| keep(editor, &level, &made).map(|file| (file, made))) {
                    Ok((file, made)) => {
                        editor.bakes.took.insert(level, made.seconds);
                        let size = made.bytes.len().div_ceil(1024);
                        let text = format!("Light baked in {:.1} s: {file}, {size} KB", made.seconds);
                        editor.toast(Weight::Info, text);
                    }
                    Err(why) => editor.toast(Weight::Error, format!("The light of {level} wasn't baked: {why}")),
                }
            }
        }
    }
}

/// Writes the bake of `level`; the name of its file.
fn keep(editor: &mut Editor, level: &str, made: &Made) -> Result<String, String> {
    let project = editor.project.as_ref().ok_or("the project was closed")?;
    let usual = ponko::look::bake_file(level);
    let at = editor.levels.iter().position(|open| open.name == level);
    let said = at.and_then(|at| {
        let look = editor.levels[at].doc.resources().get(LOOK)?;
        Some(look["baked"].as_str()?.to_string())
    });
    let file = said.clone().unwrap_or(usual);
    let path = project.file(&file);
    std::fs::write(&path, &made.bytes).map_err(|e| format!("{file} can't be written: {e}"))?;
    editor.bakes.written += 1;
    if let (Some(at), None) = (at, said) {
        let doc = &mut editor.levels[at].doc;
        let mut look = doc.resources().get(LOOK).cloned().unwrap_or_default();
        if !look.is_object() {
            look = serde_json::json!({});
        }
        look["baked"] = file.clone().into();
        doc.edit("Bake the Light", |tx| tx.set_resource(LOOK, Some(look)));
    }
    // The view shows the new one.
    editor.levels.iter_mut().for_each(|open| open.file_changed(&file));
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: &str = r##"{ "format": "ponko-world", "version": 1,
      "resources": { "LevelLook": { "based_on": "look:sunny_day" }, "Score": { "points": 3 } },
      "entities": [
        { "entity": 0, "components": { "EntityName": "Floor",
          "Transform3D": { "position": [0, -0.5, 0], "scale": [8, 1, 8] }, "Model": { "mesh": "shape:cube" } } },
        { "entity": 1, "components": { "Transform3D": { "position": [0, 1, 0] },
          "Model": { "mesh": "shape:cube" }, "Spin": { "speed": 2 } } },
        { "entity": 2, "components": { "Spawner": null } },
        { "entity": 3, "prefab": "lamp.json", "components": { "Transform3D": { "position": [2, 2, 0] } } } ] }"##;
    const LAMP: &str = r#"{ "format": "ponko-prefab", "version": 1,
      "components": { "PointLight3D": { "range": 5 }, "Flicker": { "speed": 3 } } }"#;

    #[test]
    fn a_level_with_components_of_the_game_is_baked_and_its_age_told() {
        let folder = std::env::temp_dir().join(format!("ponko-editor-bake-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("levels")).unwrap();
        std::fs::write(folder.join("lamp.json"), LAMP).unwrap();
        let made = bake(folder.clone(), "levels/a.json", LEVEL.into()).unwrap();
        std::fs::write(folder.join("levels/a.lit"), &made.bytes).unwrap();
        let of = |text: &str| age(folder.clone(), "levels/a.lit", text);
        assert_eq!(of(LEVEL), Age::Fresh);
        assert_eq!(
            of(&LEVEL.replace("Floor", "Ground")),
            Age::Fresh,
            "a name gives no light"
        );
        assert_eq!(of(&LEVEL.replace("[0, 1, 0]", "[0, 2, 0]")), Age::Old);
        assert_eq!(of(&LEVEL.replace("sunny_day", "evening")), Age::Old);
        std::fs::write(folder.join("lamp.json"), LAMP.replace('5', "9")).unwrap();
        assert_eq!(of(LEVEL), Age::Old, "its lamp shines further");
        assert_eq!(age(folder.clone(), "levels/b.lit", LEVEL), Age::Missing);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
