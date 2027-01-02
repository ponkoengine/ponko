//! The light, sky, fog, weather and picture of a level, and where its
//! camera starts: a part of the inspector while nothing is selected.
//!
//! The level says only what is other than in the look it is based on. What
//! is shown for the rest comes from the stage, which has the engine fill it
//! in (`mood.rs`).

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{self, Popup, RichText, TextEdit, Ui};
use ponko::prelude::{Vec2, Vec3};
use serde_json::{Map, Value, json};

use super::sections::{self, Part, body, chips, hint, note};
use crate::bake::Age;
use crate::commands;
use crate::document::words;
use crate::editor::{Editor, Request};
use crate::fields::{self, Ask, Env, Field, Kept};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::mood::{self, LOOK};
use crate::options::Shading;
use crate::project::AssetKind;
use crate::schema::fill;
use crate::sun::{self, Sun};
use crate::theme::{self, size, space, theme};
use crate::view::{Camera, Kind};
use crate::{dots, entities, icons, index, widgets};

/// What a level has for itself, whatever look it shares.
const PLACES: [&str; 4] = ["camera", "camera_2d", "baked", "baked_on"];

/// The background of a game that doesn't say one: `Color::PONKO_DARK`.
const DARK: &str = "#1c1f26";

#[derive(Default)]
pub struct LightAndSky {
    /// The name of the look file that is about to be made.
    naming: Option<String>,
}

/// A change to the look: what undo calls it, what joins it with the one
/// before, and the look then. `Null` takes it away.
struct Change {
    label: String,
    joins: Option<u64>,
    look: Value,
}

impl Change {
    fn new(label: impl Into<String>, look: Value) -> Self {
        Self {
            label: label.into(),
            joins: None,
            look,
        }
    }
}

/// The look as it is shown.
struct Page {
    /// What the level says, `Null` for nothing.
    said: Value,
    /// What it comes to, and what it would without the level's own part.
    whole: Value,
    base: Value,
    schema: Value,
}

impl Page {
    /// How the setting `name` of `part` is described: as something that is
    /// always there, unless nobody knows what it is when it isn't said.
    fn schema_of(&self, part: &str, name: &str) -> Value {
        let schema = self.fields(part)[name].clone();
        let open = PLACES.contains(&part) || part.is_empty() || matches!(name, "around" | "colors");
        if open { schema } else { crate::schema::always(&schema) }
    }

    fn part(&self, part: &str) -> &Value {
        if part.is_empty() {
            &self.schema
        } else {
            let schema = &self.schema["properties"][part];
            fields::optional(schema).unwrap_or(schema)
        }
    }

    fn fields(&self, part: &str) -> &Value {
        &self.part(part)["properties"]
    }

    /// The settings of a part that count now, in the order of the engine.
    fn names(&self, part: &str) -> Vec<String> {
        let schema = self.part(part);
        let ordered = schema["x-ponko-order"].as_array();
        let ordered = ordered.map(|names| names.iter().filter_map(|n| Some(n.as_str()?.to_string())).collect());
        let mut names: Vec<String> = ordered.unwrap_or_else(|| {
            let all = schema["properties"].as_object().into_iter().flatten();
            all.map(|(name, _)| name.clone()).collect()
        });
        names.retain(|name| self.counts(part, name));
        names
    }

    fn get(&self, part: &str, name: &str) -> &Value {
        &self.whole[part][name]
    }

    fn number(&self, part: &str, name: &str) -> f64 {
        self.get(part, name).as_f64().unwrap_or_default()
    }

    /// Whether the setting changes anything with the others as they are.
    fn counts(&self, part: &str, name: &str) -> bool {
        let sky = self.get("sky", "kind").as_str().unwrap_or("");
        match (part, name) {
            ("sky", "clouds" | "cloud_height" | "cloud_wind") => sky == "clouds",
            ("sky", "moonlight") => sky != "flat" && self.number("sun", "height") < 0.0,
            ("sky", "above" | "around" | "below") => sky == "flat",
            ("sky", "haze" | "sun_size_degrees" | "stars" | "night_light" | "moon" | "land" | "light_tint") => {
                sky != "flat"
            }
            ("fog", "color") => sky == "flat",
            ("weather", "strength") => self.get("weather", "kind") != "dry",
            ("style", "rim") => self.number("style", "light_steps") > 1.0,
            ("style", "outline_color") => self.number("style", "outline") > 0.0,
            ("style", "pixel_colors" | "dither" | "wobble") => self.number("style", "pixel_lines") > 0.0,
            _ => true,
        }
    }

    /// Whether the level says something of `part` itself.
    fn is_own(&self, part: &str) -> bool {
        self.said[part].as_object().is_some_and(|map| !map.is_empty())
    }

    fn without(&self, part: &str) -> Value {
        let mut said = self.said.clone();
        if let Some(map) = said.as_object_mut() {
            map.remove(part);
        }
        said
    }

    fn based_on(&self) -> Option<&str> {
        self.said["based_on"].as_str()
    }

    /// The parts of the look that others can have too, or those that only
    /// make sense in this level.
    fn split(&self) -> (Map<String, Value>, Map<String, Value>) {
        let all = self.said.as_object().cloned().unwrap_or_default();
        all.into_iter().partition(|(key, _)| !PLACES.contains(&key.as_str()))
    }
}

/// What a look is called: "Sunny day" for `look:sunny_day`, "Storm" for
/// `looks/storm.json`.
fn look_title(name: &str) -> String {
    let title = name.rsplit([':', '/']).next().unwrap_or(name);
    words(&title.trim_end_matches(".json").replace('-', "_"))
}

/// Short names for settings that would be hard to understand by their own.
fn label(part: &str, name: &str) -> Option<&'static str> {
    Some(match (part, name) {
        ("sun", "turn") => "Direction",
        ("sun", "softness_degrees") => "Soft shadows",
        ("sky", "kind") => "Sky",
        ("sky", "light") => "Brightness",
        ("sky", "light_tint") => "Blue in the shade",
        ("sky", "indoors") => "Also indoors",
        ("sky", "sun_size_degrees") => "Sun size",
        ("sky", "moon") => "Moon phase",
        ("sky", "clouds") => "Cloud cover",
        ("sky", "above") => "Light from above",
        ("sky", "around") => "From the sides",
        ("sky", "below") => "From the ground",
        ("fog", "density") => "Ground fog",
        ("fog", "height") => "Up to",
        ("fog", "falloff") => "Thins out over",
        ("fog", "start") => "Far fog from",
        ("fog", "end") => "Hides all from",
        ("fog", "sun_glow") => "Glow at the sun",
        ("fog", "beams") => "Light beams",
        ("weather", "kind") => "Weather",
        ("picture", "auto_exposure") => "Eye adapts",
        ("picture", "curve") => "Film curve",
        ("picture", "temperature") => "Warmth",
        ("picture", "vignette") => "Dark corners",
        ("picture", "colors") => "Color table",
        ("style", "light_steps") => "Light steps",
        ("style", "rim") => "Rim light",
        ("style", "outline") => "Outlines",
        ("style", "pixel_lines") => "Pixel lines",
        ("style", "pixel_colors") => "Pixel colors",
        ("camera", "position") => "Stands at",
        ("camera", "look_at") => "Looks at",
        ("camera", "view") => "Sees",
        ("camera_2d", "center") => "Middle",
        ("camera_2d", "bounds") => "Edges",
        ("", "light_2d") => "Light",
        ("", "hours_2d") => "By the hour",
        ("", "baked_on") => "Up to quality",
        _ => return None,
    })
}

fn key(part: &str, name: &str) -> u64 {
    let mut key = DefaultHasher::new();
    (LOOK, part, name).hash(&mut key);
    key.finish()
}

/// `name` as a file in the same folder as `file` names it.
fn seen_from(file: &str, name: &str) -> String {
    if name.starts_with("look:") {
        return name.to_string();
    }
    index::path_beside(file, name)
}

/// The files that `look` names, as `file` has to name them.
fn moved_to(file: &str, look: &mut Map<String, Value>) {
    let change = |value: &mut Value| {
        if let Some(name) = value.as_str() {
            *value = seen_from(file, name).into();
        }
    };
    if let Some(name) = look.get_mut("based_on") {
        change(name);
    }
    if let Some(name) = look.get_mut("picture").and_then(|p| p.get_mut("colors")) {
        change(name);
    }
}

impl LightAndSky {
    /// Shows the look of `level` and changes it.
    pub fn ui(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, kept: &mut Kept, asks: &mut Vec<Ask>) {
        let t = theme(ui);
        let Some(schema) = editor.catalog.resource(LOOK).and_then(|c| c.schema.clone()) else {
            return;
        };
        let said = level.doc.resources().get(LOOK).cloned().unwrap_or_default();
        let (base, problems) = level.stage_now().map_or((Value::Null, Vec::new()), |stage| {
            (stage.mood().base.clone(), stage.mood().problems.clone())
        });
        if base.is_null() {
            body(ui, |ui| {
                hint(ui, "The light of the level is shown here once the level is.")
            });
            return;
        }
        let page = Page {
            whole: if said.is_null() {
                base.clone()
            } else {
                fill(&base, &said)
            },
            said,
            base,
            schema,
        };
        let solid = level.camera.kind == Kind::Solid;
        let mut change = self.title(ui, editor, level, &page, solid, asks);
        body(ui, |ui| {
            for problem in &problems {
                note(ui, icons::WARNING, t.warn, problem);
            }
            let of_file = page.based_on().is_some_and(|name| !name.starts_with("look:"));
            if solid || of_file {
                change = self.looks(ui, editor, &page).or(change.take());
            }
            if self.naming.is_some() {
                change = self.name_box(ui, editor, level, &page).or(change.take());
            }
            if page.said.is_null() && solid {
                hint(
                    ui,
                    "Without a look of its own the level is lit as the game's code says. \
                     What you see now is the engine's usual light, as a preview.",
                );
            }
            if solid {
                view_note(ui, editor);
            }
        });
        let parts: &[&str] = if solid {
            &["sun", "sky", "fog", "weather", "picture", "style", "baked", "camera"]
        } else {
            &["", "camera_2d"]
        };
        if !page.said.is_null() || !solid {
            let mut cancel = false;
            for part in parts {
                if *part == "baked" {
                    change = baked_ui(ui, editor, level, kept, asks, &page).or(change.take());
                    continue;
                }
                let done = part_ui(ui, editor, level, kept, asks, &page, part);
                cancel |= done.1;
                change = done.0.or(change.take());
            }
            if cancel {
                level.doc.cancel();
                return;
            }
        }
        let Some(Change { label, joins, look }) = change else {
            return;
        };
        // In 2D a look that says nothing is none.
        let nothing = look.is_null() || (!solid && look.as_object().is_some_and(Map::is_empty));
        let look = (!nothing).then_some(look);
        match joins {
            Some(key) => level.doc.edit_merged(label, key, |tx| tx.set_resource(LOOK, look)),
            None => level.doc.edit(label, |tx| tx.set_resource(LOOK, look)),
        }
        ui.request_repaint();
    }

    /// The name of the page, with the menu of what can be done with all of
    /// it.
    fn title(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        level: &mut Level,
        page: &Page,
        solid: bool,
        asks: &mut Vec<Ask>,
    ) -> Option<Change> {
        let t = theme(ui);
        let mut change = None;
        let title = if solid {
            "Light and Sky"
        } else {
            "Background and Camera"
        };
        ui.add_space(space::M);
        let dots = ui.horizontal(|ui| {
            ui.add_space(space::L);
            ui.label(RichText::new(icons::SUN).size(size::ICON).color(t.kind_light));
            ui.label(RichText::new(title).font(theme::medium(size::BODY)));
            let right = egui::Layout::right_to_left(egui::Align::Center);
            ui.with_layout(right, |ui| {
                ui.add_space(space::S);
                widgets::icon_button(ui, icons::DOTS_THREE, false, "Copy, reset, save as a look")
            })
            .inner
        });
        let copied = editor.copied.as_deref().and_then(entities::component_text);
        let copied = copied.filter(|(of, _)| of == LOOK).map(|(_, value)| value);
        let (shared, places) = page.split();
        let own = shared.keys().any(|key| key != "based_on");
        let file = page.based_on().filter(|name| !name.starts_with("look:"));
        Popup::menu(&dots.inner).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let item = |ui: &mut Ui, icon, text: &str, on| {
                let clicked = widgets::menu_item(ui, icon, text, None, on).clicked();
                if clicked {
                    ui.close();
                }
                clicked
            };
            let there = !page.said.is_null();
            if item(ui, icons::COPY, "Copy", there) {
                let text = crate::json::write(&json!({
                    "format": "ponko-component",
                    "version": 1,
                    "component": LOOK,
                    "value": shared,
                }));
                ui.copy_text(text.clone());
                editor.copied = Some(text);
            }
            if item(ui, icons::CLIPBOARD, "Paste", copied.is_some())
                && let Some(mut look) = copied.as_ref().and_then(Value::as_object).cloned()
            {
                look.retain(|key, _| !PLACES.contains(&key.as_str()));
                look.extend(places.clone());
                change = Some(Change::new("Paste Light and Sky", Value::Object(look)));
            }
            let back = match page.based_on() {
                Some(name) => format!("Reset to “{}”", look_title(name)),
                None => "Reset to Defaults".to_string(),
            };
            if item(ui, icons::ARROW_COUNTER_CLOCKWISE, &back, own) {
                let mut look = places.clone();
                look.extend(page.based_on().map(|name| ("based_on".to_string(), name.into())));
                change = Some(Change::new("Reset Light and Sky", Value::Object(look)));
            }
            ui.separator();
            if item(
                ui,
                icons::FLOPPY_DISK,
                "Save as a Look…",
                there && editor.project.is_some(),
            ) {
                self.naming = Some(look_title(level.title()));
            }
            if let Some(file) = file {
                let title = look_title(file);
                if item(ui, icons::ARROW_UP, &format!("Give Changes to “{title}”"), own) {
                    give(editor, level, page, file);
                }
                if item(ui, icons::FOLDER_OPEN, &format!("Show “{title}” in Files"), true) {
                    asks.push(Ask::Show(file.to_string()));
                }
            }
            ui.separator();
            if item(ui, icons::TRASH, "Leave It to the Code", there) {
                change = Some(Change::new("Take Light and Sky Away", Value::Null));
            }
        });
        change
    }

    /// The looks to begin with.
    fn looks(&self, ui: &mut Ui, editor: &Editor, page: &Page) -> Option<Change> {
        let files = editor.project.as_ref().map(|p| p.of_kind(AssetKind::Look));
        let ready = ponko::look::LevelLook::ready().map(str::to_string);
        let names: Vec<String> = ready.chain(files.unwrap_or_default()).collect();
        let list: Vec<(String, String)> = names
            .iter()
            .map(|name| {
                let help = if name.starts_with("look:") {
                    "Everything as in this look; then change what you like".to_string()
                } else {
                    format!("Shared by levels: {name}")
                };
                (look_title(name), help)
            })
            .collect();
        let now = page.based_on().and_then(|now| names.iter().position(|n| n == now));
        let picked = ui
            .horizontal_top(|ui| {
                ui.add_space(space::M);
                ui.vertical(|ui| chips(ui, now, &list)).inner
            })
            .inner?;
        // What was changed was changed in the other one.
        let (_, mut look) = page.split();
        look.insert("based_on".into(), names[picked].clone().into());
        Some(Change::new(
            format!("Light the Level as “{}”", list[picked].0),
            Value::Object(look),
        ))
    }

    /// Asks for the name of a new look file, and writes it.
    fn name_box(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, page: &Page) -> Option<Change> {
        let name = self.naming.as_mut()?;
        let (mut save, mut close) = (false, false);
        hint(
            ui,
            "A look is a file that several levels can use. Changing it changes all of them.",
        );
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let width = (ui.available_width() - 124.0).max(60.0);
            let edit = TextEdit::singleline(name)
                .hint_text("Name of the look")
                .desired_width(width)
                .min_size(egui::vec2(0.0, space::ROW + 2.0))
                .align(egui::Align2::LEFT_CENTER);
            let edit = ui.add(edit);
            let first = egui::Id::unique("look name asked");
            if ui.data(|d| d.get_temp::<bool>(first)).is_none() {
                ui.data_mut(|d| d.insert_temp(first, true));
                widgets::go_to(ui, &edit, name);
            }
            save = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            close = fields::escaped(ui, &edit);
            save |= widgets::small_button(ui, "Save").clicked();
            close |= widgets::small_button(ui, "Cancel").clicked();
        });
        let stem = name.trim().to_lowercase().replace([' ', '_', '/', '\\', ':'], "-");
        if close || (save && !stem.is_empty()) {
            self.naming = None;
            ui.data_mut(|d| d.remove::<bool>(egui::Id::unique("look name asked")));
        }
        if !save || stem.is_empty() {
            return None;
        }
        let file = editor.project.as_ref()?.free_name("looks", &stem, ".json");
        let (mut shared, mut look) = page.split();
        moved_to(&file, &mut shared);
        let mut text = json!({ "format": "ponko-look", "version": 1 });
        text.as_object_mut()?.extend(shared);
        look.insert("based_on".into(), file.clone().into());
        level.doc.edit("Save as a Look", |tx| {
            tx.write_file(&file, None, Some(crate::json::write(&text)));
            tx.set_resource(LOOK, Some(Value::Object(look)));
        });
        editor.toast(Weight::Info, format!("Saved as {file}: other levels can use it now"));
        None
    }
}

/// Writes what the level has other than its look file into that.
fn give(editor: &mut Editor, level: &mut Level, page: &Page, file: &str) {
    let read = editor.project.as_ref().map(|p| p.file(file));
    let before = read.and_then(|path| String::from_utf8(crate::live::read(&path).ok()?).ok());
    let now: Option<Value> = before.as_deref().and_then(|text| serde_json::from_str(text).ok());
    let Some(now) = now.filter(Value::is_object) else {
        editor.toast(Weight::Error, format!("{file} can't be read"));
        return;
    };
    let (mut shared, mut look) = page.split();
    shared.remove("based_on");
    moved_to(file, &mut shared);
    let text = crate::json::write(&fill(&now, &Value::Object(shared)));
    look.insert("based_on".into(), file.into());
    level.doc.edit(format!("Give Changes to “{}”", look_title(file)), |tx| {
        tx.write_file(file, before, Some(text));
        tx.set_resource(LOOK, Some(Value::Object(look)));
    });
    editor.toast(Weight::Info, format!("All levels with {file} have it now"));
}

/// Says that the view shows another light than the level has.
fn view_note(ui: &mut Ui, editor: &mut Editor) {
    let options = &editor.workspace.options;
    let (text, id) = match (options.shading, options.sun) {
        (Shading::Unlit, _) => ("The view shows the level without light.", "view.lit"),
        (_, false) => ("The sun is switched off in the view.", "view.sun"),
        _ => return,
    };
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(8.0);
        ui.label(RichText::new(icons::INFO).size(size::BODY).color(t.accent));
        ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        if widgets::small_button(ui, "Switch on").clicked()
            && let Some(command) = commands::find(id)
        {
            editor.request(Request::Command(command.id));
        }
    });
}

/// What a closed part says of itself.
fn about(page: &Page, part: &str) -> String {
    let number = |name: &str| page.get(part, name).as_f64().unwrap_or(0.0);
    match part {
        "sun" => {
            let sun = Sun {
                height: number("height") as f32,
                turn: 0.0,
            };
            sun.in_words()
        }
        "sky" | "weather" => words(page.get(part, "kind").as_str().unwrap_or("")),
        "fog" => match (number("density") > 0.0, number("end") > number("start")) {
            (false, false) => "None",
            (true, false) => "On the ground",
            (false, true) => "In the distance",
            (true, true) => "On the ground and far away",
        }
        .to_string(),
        "camera" if page.get(part, "position").is_null() => "Left to the game".to_string(),
        "camera_2d" if page.get(part, "center").is_null() => "At the corner".to_string(),
        _ => String::new(),
    }
}

/// One part of the look; what it changes, and whether that is to be taken
/// back.
fn part_ui(
    ui: &mut Ui,
    editor: &mut Editor,
    level: &mut Level,
    kept: &mut Kept,
    asks: &mut Vec<Ask>,
    page: &Page,
    part: &str,
) -> (Option<Change>, bool) {
    let (icon, title) = match part {
        "sun" => (icons::SUN, "Sun"),
        "sky" => (icons::CLOUD, "Sky"),
        "fog" => (icons::CLOUD_FOG, "Fog"),
        "weather" => (icons::CLOUD_RAIN, "Weather"),
        "picture" => (icons::IMAGE, "Picture"),
        "style" => (icons::PAINT_BRUSH, "Style"),
        "" => (icons::PALETTE, "Background"),
        _ => (icons::VIDEO_CAMERA, "Camera at Start"),
    };
    let own = if part.is_empty() {
        ["background", "light_2d", "hours_2d"]
            .iter()
            .any(|name| !page.said[*name].is_null())
    } else {
        page.is_own(part)
    };
    let back = page.based_on().map_or_else(
        || "Back to the defaults".to_string(),
        |name| format!("As in “{}”", look_title(name)),
    );
    let about = about(page, part);
    let head = Part {
        key: &format!("{LOOK}/{part}"),
        icon,
        title,
        about: &about,
        reset: own.then_some(back.as_str()),
        open: !matches!(part, "picture" | "style"),
    };
    let head = sections::head(ui, &mut kept.open, &head);
    let mut change = None;
    let mut cancel = false;
    if head.reset {
        let mut look = page.without(part);
        if part.is_empty()
            && let Some(map) = look.as_object_mut()
        {
            map.remove("background");
            map.remove("light_2d");
            map.remove("hours_2d");
        }
        change = Some(Change::new(format!("Reset {title}"), look));
    }
    if !head.open {
        return (change, cancel);
    }
    body(ui, |ui| {
        let window = editor.project.as_ref().and_then(|p| p.sizes.world());
        match part {
            "sun" => change = sun_ui(ui, page).or(change.take()),
            "camera" | "camera_2d" => camera_ui(ui, editor, level, page, part),
            _ => {}
        }
        let mut names = page.names(part);
        if part.is_empty() {
            names = vec!["background".into(), "light_2d".into(), "hours_2d".into()];
        } else if part == "sky" && page.get("sky", "kind") == "flat" {
            names.insert(1, "background".into());
        }
        let mut env = Env::new(Some(&level.doc), editor.project.as_ref(), &mut editor.thumbnails, kept);
        env.line_up(ui);
        for name in names {
            // It is the colour of a flat sky, too.
            let part = if name == "background" { "" } else { part };
            let schema = page.schema_of(part, &name);
            let of = |look: &Value| {
                if part.is_empty() {
                    look[&name].clone()
                } else {
                    look[part][&name].clone()
                }
            };
            let (before, base) = (of(&page.whole), of(&page.base));
            let mut value = before.clone();
            if name == "hours_2d" && value.is_null() {
                value = json!([]);
            }
            let mut field = Field::new(LOOK, &schema, Some(&base), &mut env);
            field.path = if part.is_empty() {
                name.clone()
            } else {
                format!("{part}.{name}")
            };
            field.label = label(part, &name).map(str::to_string);
            let title = field.label.clone().unwrap_or_else(|| words(&name));
            if !fields::show(ui, &mut field, &mut value) {
                continue;
            }
            // What is ticked just now begins with what the game shows without it.
            let [w, h] = window.unwrap_or([800.0, 600.0]);
            match name.as_str() {
                "bounds" if value["min"] == value["max"] && !value.is_null() => {
                    value = json!({ "min": [0.0, 0.0], "max": [w, h] });
                }
                "hours_2d" if value == json!([]) => value = Value::Null,
                "center" if before.is_null() && !value.is_null() => value = json!([w / 2.0, h / 2.0]),
                "background" if before.is_null() && !value.is_null() => value = DARK.into(),
                _ => {}
            }
            change = Some(Change {
                label: format!("Change {title}"),
                joins: Some(key(part, &name)),
                look: mood::with(&page.said, &page.base, part, &name, &value),
            });
        }
        cancel = env.cancel;
        asks.append(&mut env.asks);
        if part.is_empty() && page.whole["hours_2d"].as_array().is_some_and(|h| !h.is_empty()) {
            hour_ui(ui, level);
        }
    });
    (change, cancel)
}

/// The baked light: the button that makes it, and how it stands to the level.
fn baked_ui(
    ui: &mut Ui,
    editor: &mut Editor,
    level: &mut Level,
    kept: &mut Kept,
    asks: &mut Vec<Ask>,
    page: &Page,
) -> Option<Change> {
    let assets = editor.project.as_ref()?.assets_folder();
    let file = page.whole["baked"].as_str();
    let baking = editor.bakes.is_baking(&level.name);
    let of = (level.name.as_str(), level.doc.revision());
    let age = file.and_then(|file| {
        editor
            .bakes
            .age(ui.ctx(), assets.clone(), of, file, || level.doc.text())
    });
    let about = match (baking, file, age) {
        (true, ..) => "Baking…",
        (_, None, _) => "None",
        (.., Some(Age::Old)) => "Older than the level",
        (.., Some(Age::Missing)) => "Missing",
        _ => "",
    };
    let head = Part {
        key: &format!("{LOOK}/baked"),
        icon: icons::LIGHTBULB,
        title: "Baked Light",
        about,
        reset: page.said["baked"].is_string().then_some("Take the baked light away"),
        open: true,
    };
    let head = sections::head(ui, &mut kept.open, &head);
    let mut change = None;
    if head.reset {
        let mut look = page.without("baked");
        if let Some(map) = look.as_object_mut() {
            map.remove("baked_on");
        }
        change = Some(Change::new("Take Baked Light Away", look));
    }
    if !head.open {
        return change;
    }
    let t = theme(ui);
    body(ui, |ui| {
        match (file, age) {
            (None, _) => hint(
                ui,
                "The light that walls and floors pass on, worked out once and kept in a file. Rooms look \
                 lit with it on weak machines and in the browser, too.",
            ),
            (Some(file), Some(Age::Missing)) => note(ui, icons::WARNING, t.warn, &format!("{file} can't be read.")),
            (_, Some(Age::Old)) if !baking => {
                note(
                    ui,
                    icons::WARNING,
                    t.warn,
                    "The level changed since its light was baked.",
                );
            }
            (Some(file), _) => {
                let took = editor.bakes.took(&level.name);
                let took = took.map_or(String::new(), |s| format!(", baked in {s:.1} s"));
                hint(ui, &format!("{file}{took}"));
            }
        }
        if file.is_some() {
            let mut env = Env::new(Some(&level.doc), editor.project.as_ref(), &mut editor.thumbnails, kept);
            env.line_up(ui);
            let schema = page.schema_of("", "baked_on");
            let mut value = page.whole["baked_on"].clone();
            let base = page.base["baked_on"].clone();
            let mut field = Field::new(LOOK, &schema, Some(&base), &mut env);
            field.path = "baked_on".into();
            field.label = label("", "baked_on").map(str::to_string);
            if fields::show(ui, &mut field, &mut value) {
                change = Some(Change {
                    label: "Change Up to quality".into(),
                    joins: Some(key("", "baked_on")),
                    look: mood::with(&page.said, &page.base, "", "baked_on", &value),
                });
            }
            asks.append(&mut env.asks);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.add_space(14.0);
            let text = match (baking, file) {
                (true, _) => "Baking…",
                (_, None) => "Bake the light",
                _ => "Bake again",
            };
            let button = ui.add_enabled_ui(!baking, |ui| widgets::small_button(ui, text)).inner;
            let help = "Takes the level as it is here. What moves is left out";
            if button.on_hover_text(help).clicked() {
                let text = level.doc.text();
                editor.bakes.start(ui.ctx(), assets, &level.name, text);
            }
            if baking {
                ui.add(egui::Spinner::new().size(size::BODY));
            }
        });
    });
    change
}

/// The sun to drag.
fn sun_ui(ui: &mut Ui, page: &Page) -> Option<Change> {
    let t = theme(ui);
    let of = |name: &str| page.get("sun", name).as_f64().unwrap_or(0.0) as f32;
    let now = Sun {
        height: of("height"),
        turn: of("turn"),
    };
    let to = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::L;
            ui.add_space(space::S);
            let (_, to) = sun::dial(ui, 92.0, now);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::S;
                ui.add_space(space::L);
                ui.label(
                    RichText::new(now.in_words())
                        .font(theme::medium(size::BODY))
                        .color(t.text),
                );
                let help = "Drag the sun: in the middle it is straight above, outside of the ring it is night. \
                            The Sun tool does it in the view.";
                ui.add(egui::Label::new(RichText::new(help).size(size::SMALL).color(t.text_faint)).wrap());
            });
            to
        })
        .inner?;
    let mut look = page.said.clone();
    for (name, value) in [("height", to.height), ("turn", to.turn)] {
        look = mood::with(&look, &page.base, "sun", name, &crate::json::num(value));
    }
    Some(Change {
        label: "Move the Sun".into(),
        joins: Some(key("sun", "dial")),
        look,
    })
}

/// The hour the view shows the level at.
fn hour_ui(ui: &mut Ui, level: &mut Level) {
    let Some(stage) = level.stage_mut() else { return };
    let mut hour = stage.mood().hour();
    ui.horizontal(|ui| {
        ui.add_space(space::S);
        ui.label(RichText::new("Seen at").color(theme(ui).text_faint));
        ui.spacing_mut().slider_width = (ui.available_width() - 62.0).max(40.0);
        let slider = egui::Slider::new(&mut hour, 0.0..=24.0)
            .step_by(0.25)
            .custom_formatter(|h, _| format!("{:02}:{:02.0}", h.floor(), h.fract() * 60.0))
            .custom_parser(|text| {
                let (hours, minutes) = text.split_once(':').unwrap_or((text, "0"));
                Some(hours.trim().parse::<f64>().ok()? + minutes.trim().parse::<f64>().ok()? / 60.0)
            });
        let slider = ui.add(slider);
        if slider
            .on_hover_text("Only here in the editor: the hour the view shows. In the game the DayClock says it.")
            .changed()
        {
            stage.show_hour(hour);
        }
    });
}

/// Takes the camera from the view, or the view to the camera.
fn camera_ui(ui: &mut Ui, editor: &mut Editor, level: &mut Level, page: &Page, part: &str) {
    let solid = part == "camera";
    let set = !page.get(part, if solid { "position" } else { "center" }).is_null();
    if !set {
        let text = if solid {
            "Where the player looks from when the level begins. Not set, the game's code says it."
        } else {
            "What the player sees when the level begins. Not set, that is the frame at 0, 0."
        };
        hint(ui, text);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        ui.add_space(14.0);
        let use_it = widgets::small_button(ui, "Use this view");
        if use_it
            .on_hover_text("The game starts with what you see in the view now")
            .clicked()
        {
            editor.request(Request::Command("view.start_here"));
        }
        let go = ui.add_enabled_ui(set, |ui| widgets::small_button(ui, "Go there")).inner;
        if go.on_hover_text("Has the view look from there").clicked() {
            go_there(&mut level.camera, &page.whole);
        }
    });
}

/// Puts the editor's camera where the game's starts.
fn go_there(view: &mut Camera, look: &Value) {
    match view.kind {
        Kind::Flat => {
            if let Some((center, _)) = dots::start_2d(look, Vec2::ZERO) {
                view.center = center;
            }
        }
        Kind::Solid => {
            let Some((at, turn, _)) = dots::start_3d(look) else {
                return;
            };
            let way = turn * Vec3::NEG_Z;
            view.position = at;
            view.pitch = way.y.clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55);
            view.yaw = (-way.x).atan2(-way.z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_goes_where_the_game_starts() {
        let mut view = Camera {
            kind: Kind::Solid,
            ..Camera::default()
        };
        go_there(
            &mut view,
            &json!({ "camera": { "position": [3, 1, 2], "look_at": [3, 1, -5] } }),
        );
        assert_eq!(view.position, Vec3::new(3.0, 1.0, 2.0));
        assert!((view.forward() - Vec3::NEG_Z).length() < 1e-3);
        view.kind = Kind::Flat;
        go_there(&mut view, &json!({ "camera_2d": { "center": [100, 50] } }));
        assert_eq!(view.center, Vec2::new(100.0, 50.0));
    }

    #[test]
    fn a_look_file_names_others_from_where_it_is() {
        assert_eq!(seen_from("looks/storm.json", "look:sunny_day"), "look:sunny_day");
        assert_eq!(seen_from("looks/storm.json", "looks/rain.json"), "rain.json");
        assert_eq!(seen_from("looks/storm.json", "art/warm.png"), "../art/warm.png");
        assert_eq!(seen_from("storm.json", "art/warm.png"), "art/warm.png");
    }

    #[test]
    fn looks_have_names_for_people() {
        assert_eq!(look_title("look:sunny_day"), "Sunny day");
        assert_eq!(look_title("looks/red-storm.json"), "Red storm");
    }
}
