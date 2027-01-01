//! The page of the project file: everything that is set for the whole game,
//! from its title to what is in the download, with a search over all of it.
//! What each setting does is said by the engine's own schema; what it is
//! called here, and what other engines call it, is said here.

mod languages;
mod layers;
mod window;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, CornerRadius, Frame, Key, Layout, Margin, Popup, RichText, ScrollArea, Sense, Ui, Vec2, pos2,
};
use ponko::project::ProjectFile;
use serde_json::{Map, Value, json};

use super::{AssetEditor, EditorDef};
use crate::document::words;
use crate::editor::{Editor, Request};
use crate::fields::{self, Ask, Env, Field};
use crate::log::Level as Weight;
use crate::mood::with;
use crate::panels::sections::{body, hint, note};
use crate::physics::Need;
use crate::project::{AssetKind, PROJECT};
use crate::theme::{self, size, space, theme};
use crate::{icons, manifest, schema, settings, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Project,
        make: |name| Box::new(Page::new(name)),
    }
}

const OF: &str = "ponko-project";

/// A setting: the part of the file it is in and its key there, what it is
/// called here, and by what else it is found.
struct Row {
    part: &'static str,
    key: &'static str,
    label: &'static str,
    words: &'static str,
}

const fn row(part: &'static str, key: &'static str, label: &'static str, words: &'static str) -> Row {
    Row {
        part,
        key,
        label,
        words,
    }
}

struct Section {
    icon: &'static str,
    title: &'static str,
    about: &'static str,
    rows: &'static [Row],
}

/// The game's own settings.
const OWN: &str = "game";

const SECTIONS: [Section; 12] = [
    Section {
        icon: icons::GAME_CONTROLLER,
        title: "Game",
        about: "What it is called and how it begins.",
        rows: &[
            row("", "title", "Title", "name product caption"),
            row("", "version", "Version", "number release build semver"),
            row("", "icon", "Icon", "logo picture app"),
            row("", "start", "First level", "main scene startup entry begin boot open"),
            row("", "edit_first", "Shown first here", "editor level scene open begin"),
            row(
                "",
                "id",
                "Id",
                "bundle identifier application package name appid saves folder",
            ),
        ],
    },
    Section {
        icon: icons::FRAME_CORNERS,
        title: "Window",
        about: "How big it is, and what a larger screen shows.",
        rows: &[
            row(
                "window",
                "size",
                "Size",
                "resolution width height viewport display screen",
            ),
            row(
                "window",
                "pixel_art",
                "Pixel art size",
                "pixel perfect integer scaling retro low resolution snap sharp",
            ),
            row(
                "window",
                "fit",
                "In a larger window",
                "stretch aspect ratio keep expand scaling letterbox shape viewport",
            ),
            row(
                "window",
                "bars",
                "Bars around it",
                "letterbox pillarbox black borders keep aspect ratio",
            ),
            row("window", "resizable", "Can be resized", "resize edges fixed size"),
            row("window", "fullscreen", "Full screen", "fullscreen borderless mode"),
            row(
                "window",
                "vsync",
                "Wait for the screen",
                "vertical sync vsync tearing fps frame rate",
            ),
        ],
    },
    Section {
        icon: icons::ARROW_LINE_DOWN,
        title: "Physics",
        about: "How things fall, and what passes through what.",
        rows: &[
            row(
                "physics",
                "gravity",
                "Things fall",
                "gravity physics 2d 3d rigid body world down acceleration",
            ),
            row(
                "physics",
                "ticks",
                "Steps a second",
                "fixed timestep tick rate delta update simulation hertz",
            ),
            row(
                "physics",
                "layers",
                "Collision layers",
                "collision matrix mask groups tags filter touch ignore pass through",
            ),
        ],
    },
    Section {
        icon: icons::KEYBOARD,
        title: "Input",
        about: "What the player presses.",
        rows: &[row(
            "",
            "input",
            "Keys and buttons",
            "input map actions bindings controls keyboard gamepad mouse controller",
        )],
    },
    Section {
        icon: icons::TRANSLATE,
        title: "Languages",
        about: "In which languages the game speaks.",
        rows: &[row(
            "",
            "languages",
            "Languages",
            "localization translation locale i18n text strings",
        )],
    },
    Section {
        icon: icons::SPEAKER_HIGH,
        title: "Sound",
        about: "What sounds go through on their way to the ear.",
        rows: &[row("", "sound", "Mixer", "audio bus buses volume effects channels")],
    },
    Section {
        icon: icons::LAYOUT,
        title: "Menus",
        about: "How menus and what lies over the game look.",
        rows: &[row(
            "",
            "theme",
            "Theme",
            "ui style styles colors fonts buttons look skin",
        )],
    },
    Section {
        icon: icons::SPARKLE,
        title: "Quality",
        about: "How good 3D looks at first, until the player chooses.",
        rows: &[
            row(
                "quality",
                "desktop",
                "Computers",
                "graphics shadows antialiasing render preset windows mac linux pc",
            ),
            row(
                "quality",
                "web",
                "Browsers",
                "graphics shadows antialiasing render preset html5",
            ),
            row(
                "quality",
                "phone",
                "Phones and tablets",
                "graphics shadows antialiasing render preset mobile android ios",
            ),
        ],
    },
    Section {
        icon: icons::STACK,
        title: "2D Layers",
        about: "What is in front of what in 2D.",
        rows: &[row(
            "",
            "z_layers",
            "Layers",
            "sorting layers order z index depth front behind background",
        )],
    },
    Section {
        icon: icons::TERMINAL_WINDOW,
        title: "Commands",
        about: "Programs of the game's own in the Project menu.",
        rows: &[row(
            "",
            "commands",
            "Commands",
            "script tool automate menu python program macro",
        )],
    },
    Section {
        icon: icons::PACKAGE,
        title: "Download",
        about: "What players get, made by “ponko package”.",
        rows: &[
            row(
                "package",
                "assets",
                "Folders in it",
                "export build bundle publish ship content",
            ),
            row(
                "package",
                "files",
                "Files beside the game",
                "export licence license readme credits",
            ),
            row(
                "package",
                "pack",
                "Pack the assets",
                "export archive pak compress encrypt single file",
            ),
            row(
                "package",
                "orientation",
                "How a phone is held",
                "export portrait landscape rotation mobile android ios",
            ),
            row(
                "package",
                "windows_dxc",
                "Fast start on Windows",
                "export shader compiler directx dxc",
            ),
            row(
                "package",
                "web_page",
                "Web page of your own",
                "export html template browser",
            ),
        ],
    },
    Section {
        icon: icons::SLIDERS_HORIZONTAL,
        title: "Your Own",
        about: "What your game's code lets you set here.",
        rows: &[],
    },
];

/// What a running game doesn't take on.
const LATER: [&str; 5] = ["start", "id", "window.fit", "physics.ticks", "languages"];

/// What is remembered between frames.
struct Page {
    name: String,
    section: usize,
    search: String,
    /// The search box takes the keys.
    focus: bool,
    layers: layers::Grid,
    /// The version while it is typed.
    version: Option<String>,
    /// What is known of the project's other files, and when it was looked up.
    about: Option<(Instant, About)>,
    /// What is wrong in the file, and what the file was then.
    wrong: (Value, Vec<String>),
}

/// What other files of the project say.
#[derive(Clone, Default)]
struct About {
    /// The version in `Cargo.toml`; `None` if a workspace says it.
    version: Option<String>,
    /// Whether the code makes the game from the project file.
    is_read: bool,
    /// The size of the icon.
    icon: Option<(u32, u32)>,
}

/// What the page changes in the file.
pub(super) struct Change {
    label: String,
    joins: Option<u64>,
    said: Value,
}

impl Change {
    fn new(label: impl Into<String>, said: Value) -> Self {
        Self {
            label: label.into(),
            joins: None,
            said,
        }
    }
}

/// The file, and what each setting is unless it says so.
pub(super) struct Values {
    said: Value,
    base: Value,
}

impl Values {
    fn new(json: &Value, package: &str) -> Self {
        let mut said = json.as_object().cloned().unwrap_or_default();
        said.retain(|key, _| key != "format" && key != "version");
        let solid = said
            .get("physics")
            .and_then(|p| p["gravity"].as_array())
            .is_some_and(|g| g.len() == 3);
        let base = json!({
            "title": package,
            "id": package,
            "window": {
                "size": [1280, 720], "fit": "show_more", "resizable": true, "fullscreen": false, "vsync": true,
            },
            "physics": { "ticks": if solid { 50 } else { 60 } },
            "package": {
                "assets": ["assets"], "files": [], "pack": false, "orientation": "any", "windows_dxc": true,
            },
        });
        Self {
            said: Value::Object(said),
            base,
        }
    }

    fn said(&self, part: &str, key: &str) -> &Value {
        if part.is_empty() {
            &self.said[key]
        } else {
            &self.said[part][key]
        }
    }

    fn base(&self, part: &str, key: &str) -> &Value {
        if part.is_empty() {
            &self.base[key]
        } else {
            &self.base[part][key]
        }
    }

    /// What the setting is: what the file says if it can be that.
    fn get(&self, part: &str, key: &str, schema: &Value) -> Value {
        let said = self.said(part, key);
        if !said.is_null() && schema::accepts(schema, said) {
            said.clone()
        } else {
            self.base(part, key).clone()
        }
    }

    /// The file with another value, or without it where that is usual.
    fn with(&self, part: &str, key: &str, value: &Value) -> Value {
        with(&self.said, &self.base, part, key, value)
    }

    /// Whether the game is in 3D by its gravity.
    fn is_solid(&self) -> bool {
        self.said["physics"]["gravity"].as_array().is_some_and(|g| g.len() == 3)
    }
}

/// `physics.ticks`.
fn way(part: &str, key: &str) -> String {
    if part.is_empty() {
        key.to_string()
    } else {
        format!("{part}.{key}")
    }
}

/// Changes of one setting that go on are one step.
fn joins(way: &str) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    (OF, way).hash(&mut hasher);
    Some(hasher.finish())
}

/// The schema of a setting.
fn schema_of<'s>(whole: &'s Value, part: &str, key: &str) -> &'s Value {
    if part.is_empty() {
        &whole["properties"][key]
    } else {
        // A part is one that may be left out, or not.
        let inner = &whole["properties"][part];
        let inner = fields::optional(inner).unwrap_or(inner);
        &inner["properties"][key]
    }
}

/// A value in a few words: `1280 × 720`.
fn plainly(way: &str, value: &Value) -> String {
    match value {
        Value::Null => "nothing".into(),
        Value::Bool(on) => if *on { "on" } else { "off" }.into(),
        Value::String(text) => words(text),
        Value::Array(list) => {
            let between = if way.starts_with("window") { " × " } else { ", " };
            let list = list.iter().map(|one| match one {
                Value::String(text) => text.clone(),
                Value::Array(pair) => plainly("", &Value::Array(pair.clone())).replace(", ", " and "),
                Value::Number(n) => short(n.as_f64().unwrap_or_default()),
                other => other.to_string(),
            });
            let text = list.collect::<Vec<_>>().join(between);
            if text.is_empty() { "nothing".into() } else { text }
        }
        Value::Number(n) => short(n.as_f64().unwrap_or_default()),
        other => other.to_string(),
    }
}

fn short(number: f64) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A row with a name and something of its own beside it, lined up with the
/// fields.
pub fn beside(ui: &mut Ui, label: &str, changed: bool, help: &str, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let rect = ui.available_rect_before_wrap();
    let column = 14.0 + (rect.width() * 0.36).clamp(70.0, 170.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (at, response) = ui.allocate_exact_size(Vec2::new(column, space::ROW), Sense::hover());
        let color = if changed { t.text } else { t.text_dim };
        let text = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
        text.text(
            pos2(at.left() + 14.0, at.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::regular(size::BODY),
            color,
        );
        if changed {
            ui.painter()
                .circle_filled(pos2(at.left() + 6.0, at.center().y), 2.5, t.accent);
        }
        if !help.is_empty() {
            response.on_hover_text(help);
        }
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.vertical(add);
    });
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            section: 0,
            search: String::new(),
            focus: false,
            layers: layers::Grid::default(),
            version: None,
            about: None,
            wrong: (Value::Null, Vec::new()),
        }
    }

    /// Looks at the other files now and then.
    fn look_up(&mut self, ui: &Ui, editor: &Editor, values: &Values) -> About {
        let old = self
            .about
            .as_ref()
            .filter(|(when, _)| when.elapsed() < Duration::from_secs(2));
        if let Some((_, about)) = old {
            return about.clone();
        }
        let mut about = About::default();
        if let Some(project) = &editor.project {
            let text = std::fs::read_to_string(project.root.join("Cargo.toml")).unwrap_or_default();
            about.version = manifest::version(&text);
            about.is_read = manifest::starts_from_project(&project.root);
            let icon = values.said["icon"].as_str().map(|name| project.file(name));
            about.icon = icon.and_then(|file| ::image::image_dimensions(file).ok());
        }
        self.about = Some((Instant::now(), about.clone()));
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        about
    }

    /// The words that are searched for.
    fn searched(&self) -> Vec<String> {
        self.search.split_whitespace().map(str::to_lowercase).collect()
    }

    /// The sections at the left; `found` says how many settings of each the
    /// search has.
    fn sections(&mut self, ui: &mut Ui, found: &[usize], wide: bool) {
        let t = theme(ui);
        let searching = !self.search.trim().is_empty();
        ui.spacing_mut().item_spacing.y = 1.0;
        for (i, section) in SECTIONS.iter().enumerate() {
            let on = i == self.section && !searching;
            let there = !searching || found[i] > 0;
            let high = if wide { space::ROW + 2.0 } else { 32.0 };
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), high), Sense::click());
            let info = egui::WidgetInfo::selected(egui::Role::Tab, true, on, section.title);
            response.widget_info(|| info.clone());
            if response.clicked() {
                self.section = i;
                self.search.clear();
            }
            let fill = if on {
                t.selected
            } else if response.hovered() || response.has_focus() {
                t.hover
            } else {
                egui::Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
            let (icon, text) = match (on, there) {
                (true, _) => (t.accent, t.text),
                (_, true) => (t.text_dim, t.text),
                _ => (t.text_faint, t.text_faint),
            };
            let x = if wide { rect.left() + 17.0 } else { rect.center().x };
            let font = theme::regular(size::ICON);
            ui.painter().text(
                pos2(x, rect.center().y),
                egui::Align2::CENTER_CENTER,
                section.icon,
                font,
                icon,
            );
            if wide {
                let font = theme::regular(size::BODY);
                let at = pos2(rect.left() + 34.0, rect.center().y);
                ui.painter()
                    .text(at, egui::Align2::LEFT_CENTER, section.title, font, text);
                if searching && found[i] > 0 {
                    let at = pos2(rect.right() - 10.0, rect.center().y);
                    let font = theme::regular(size::SMALL);
                    ui.painter()
                        .text(at, egui::Align2::RIGHT_CENTER, found[i].to_string(), font, t.text_faint);
                }
            } else {
                response.on_hover_text(section.title);
            }
        }
    }

    /// The settings of section `at` that are looked for.
    fn section(&mut self, ui: &mut Ui, at: usize, search: &[String], on: &mut On) -> Option<Change> {
        let section = &SECTIONS[at];
        let t = theme(ui);
        ui.add_space(space::L);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(section.title)
                        .font(theme::medium(size::BODY + 3.0))
                        .color(t.text),
                );
                ui.add(egui::Label::new(RichText::new(section.about).size(size::SMALL).color(t.text_faint)).wrap());
            });
        });
        ui.add_space(space::S);
        let mut change = None;
        body(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for row in section.rows {
                if !finds(search, section, row, on.schema) {
                    continue;
                }
                // Of use in 2D only.
                let flat = matches!(row.key, "pixel_art" | "fit" | "bars" | "z_layers");
                let unsaid = on.values.said(row.part, row.key).is_null();
                if flat && on.values.is_solid() && unsaid && search.is_empty() {
                    if row.key == "z_layers" {
                        hint(ui, "In 3D what is nearer is in front. These are for games in 2D.");
                    }
                    continue;
                }
                change = self.row(ui, row, on).or(change.take());
                let way = way(row.part, row.key);
                in_code(ui, on.editor, &way);
                if LATER.contains(&way.as_str()) && on.editor.runner.is_playing() {
                    hint(ui, "Counts when the game starts next.");
                }
            }
            if section.icon == icons::SLIDERS_HORIZONTAL {
                change = own(ui, search, on).or(change.take());
            }
            if search.is_empty() {
                change = unknown(ui, at, on).or(change.take());
            }
        });
        change
    }

    fn row(&mut self, ui: &mut Ui, row: &Row, on: &mut On) -> Option<Change> {
        match row.key {
            "version" => {
                self.version(ui, on);
                None
            }
            "gravity" => gravity(ui, on),
            "layers" => self.layers.ui(ui, on),
            "languages" => languages::ui(ui, on),
            "z_layers" => {
                depth(ui, on);
                None
            }
            "commands" => {
                let new = crate::outside::own::page(ui, &on.values.said["commands"])?;
                Some(Change::new("Change the Commands", on.values.with("", "commands", &new)))
            }
            _ => {
                let change = field(ui, row.part, row.key, row.label, on);
                if row.key == "input" {
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        if widgets::button(ui, icons::KEYBOARD, "Open the Controls").clicked() {
                            super::controls::open(on.editor);
                        }
                    });
                }
                match row.key {
                    "icon" => icon_note(ui, on),
                    "id" => id_note(ui, on),
                    "bars" => window::sketch(ui, on.values),
                    "input" if on.values.said["input"].is_null() => {
                        hint(
                            ui,
                            "A file with the actions of the game, such as “jump”, and what is pressed for them.",
                        );
                    }
                    "phone" => {
                        hint(
                            ui,
                            "Where nothing is set, light and shadows are as the level and the code have them.",
                        );
                    }
                    "theme" if on.values.said["theme"].is_null() => {
                        hint(ui, "Without a file they have the look that the engine gives them.");
                    }
                    "sound" if on.values.said["sound"].is_null() => {
                        hint(ui, "Without a file all sounds go straight to the speakers.");
                    }
                    _ => {}
                }
                change
            }
        }
    }

    /// The version is said in `Cargo.toml`.
    fn version(&mut self, ui: &mut Ui, on: &mut On) {
        let help = "Players see it where they get the game, and crash reports name it. It is the one in Cargo.toml.";
        beside(ui, "Version", false, help, |ui| {
            let Some(now) = &on.about.version else {
                ui.label(RichText::new("In the workspace's Cargo.toml").color(theme(ui).text_faint));
                return;
            };
            let mut text = self.version.clone().unwrap_or_else(|| now.clone());
            let edit = egui::TextEdit::singleline(&mut text).desired_width(ui.available_width());
            let response = ui.add(edit);
            if fields::escaped(ui, &response) {
                self.version = None;
            } else if response.lost_focus() {
                self.version = None;
                if text.trim() != now {
                    set_version(on.editor, text.trim());
                    self.about = None;
                }
            } else if response.has_focus() {
                self.version = Some(text);
            }
        });
    }
}

/// What the rows are drawn with.
pub(super) struct On<'o> {
    editor: &'o mut Editor,
    values: &'o Values,
    schema: &'o Value,
    about: &'o About,
    asks: Vec<Ask>,
    /// The drag that goes on is taken back.
    cancel: bool,
}

/// Whether a setting has all of the words that are searched for.
fn finds(search: &[String], section: &Section, row: &Row, schema: &Value) -> bool {
    if search.is_empty() {
        return true;
    }
    let of = schema_of(schema, row.part, row.key);
    let help = of["description"].as_str().unwrap_or_default();
    let key = row.key.replace('_', " ");
    has(
        search,
        &format!("{} {} {key} {} {help}", section.title, row.label, row.words),
    )
}

/// Whether `text` has all of the words, short ones only where a word begins.
fn has(search: &[String], text: &str) -> bool {
    let text = text.to_lowercase();
    let begins = text.split(|c: char| !c.is_alphanumeric());
    search.iter().all(|word| {
        if word.chars().count() > 3 {
            text.contains(word.as_str())
        } else {
            begins.clone().any(|other| other.starts_with(word.as_str()))
        }
    })
}

/// Shows a setting by its schema.
fn field(ui: &mut Ui, part: &str, key: &str, label: &str, on: &mut On) -> Option<Change> {
    let base = on.values.base(part, key);
    let schema = schema_of(on.schema, part, key);
    let is_color = (part, key) == ("window", "bars");
    let schema = if is_color {
        // As text, `#rrggbb`: so people write it in this file.
        let text = json!({ "type": "string", "format": "color" });
        json!({ "description": schema["description"], "anyOf": [text, { "type": "null" }] })
    } else if base.is_null() {
        schema.clone()
    } else {
        schema::always(schema)
    };
    let mut value = on.values.get(part, key, &schema);
    let said = on.values.said(part, key);
    if is_color && said.is_object() {
        value = fields::color::hex(fields::color::read(said)).into();
    }
    let way = way(part, key);
    if !one(ui, &way, label, &schema, base, &mut value, on) {
        return None;
    }
    // A picture of nothing would only be an error to start from.
    if (part, key) == ("window", "pixel_art") && value == json!([0, 0]) {
        value = json!([320, 180]);
    }
    // Bars are black, until somebody says otherwise.
    if is_color && said.is_null() && value.is_string() {
        value = "#000000".into();
    }
    Some(Change {
        label: format!("Change {label}"),
        joins: joins(&way),
        said: on.values.with(part, key, &value),
    })
}

/// Shows a value with its name; whether it changed.
fn one(ui: &mut Ui, way: &str, label: &str, schema: &Value, base: &Value, value: &mut Value, on: &mut On) -> bool {
    let editor = &mut *on.editor;
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
    env.line_up(ui);
    if way.starts_with("window") {
        env.letters = ["W", "H", "", ""];
    }
    let mut field = Field::new(OF, schema, Some(base), &mut env);
    field.path = way.to_string();
    field.label = Some(label.to_string());
    let changed = fields::show(ui, &mut field, value);
    on.cancel |= env.cancel;
    on.asks.append(&mut env.asks);
    editor.workspace.fields = kept;
    changed
}

/// Says that code has the last word on a setting.
fn in_code(ui: &mut Ui, editor: &Editor, way: &str) {
    if let Some(value) = editor.catalog.set_in_code(way) {
        let text = format!("The game's code sets it to {}, whatever is here.", plainly(way, value));
        note(ui, icons::CODE, theme(ui).warn, &text);
    }
}

/// No physics, or how things fall in 2D or 3D.
fn gravity(ui: &mut Ui, on: &mut On) -> Option<Change> {
    let schema = schema_of(on.schema, "physics", "gravity");
    let said = on.values.said("physics", "gravity");
    let now = said.as_array().map_or(0, |g| if g.len() == 3 { 2 } else { 1 });
    let help = schema["description"].as_str().unwrap_or_default().to_string();
    let mut change = None;
    beside(ui, "Things fall", now > 0, &help, |ui| {
        let names = ["Not at all", "In 2D", "In 3D"].map(String::from);
        let about = |i: usize| {
            let help = [
                "Without physics nothing falls or bumps into anything by itself",
                "Turns on 2D physics",
                "Turns on 3D physics",
            ];
            help[i].to_string()
        };
        if let Some(i) = fields::one_of(ui, &names, Some(now), "", &about) {
            let gravity = [Value::Null, json!([0, 980]), json!([0, -9.81, 0])];
            let said = on.values.with("physics", "gravity", &gravity[i]);
            change = Some(Change::new("Change How Things Fall", said));
        }
    });
    if now == 0 {
        return change;
    }
    let (count, unit) = if now == 1 { (2, "px/s²") } else { (3, "m/s²") };
    let usual = if now == 1 {
        json!([0, 980])
    } else {
        json!([0, -9.81, 0])
    };
    let numbers = json!({
        "type": "array", "items": { "type": "number", "x-ponko-unit": unit },
        "minItems": count, "maxItems": count, "x-ponko-unit": unit,
        "description": if now == 1 {
            "How much faster things fall every second, in pixels: down is +y. 980 looks like on earth if a metre is 100 pixels."
        } else {
            "How much faster things fall every second, in metres: down is -y. -9.81 is the earth's."
        },
    });
    let mut value = said.clone();
    if one(ui, "physics.gravity", "Gravity", &numbers, &usual, &mut value, on) {
        let mut said = on.values.said.clone();
        said["physics"]["gravity"] = value;
        change = Some(Change {
            label: "Change Gravity".into(),
            joins: joins("physics.gravity"),
            said,
        });
    }
    let feature = if now == 1 { "physics" } else { "physics3d" };
    let features = on.editor.project.as_ref().and_then(|p| p.engine_features.as_ref());
    if features.is_some_and(|features| !features.contains(feature)) {
        let text = format!("The game is built without {}D physics.", now + 1);
        note(ui, icons::WARNING, theme(ui).warn, &text);
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            if widgets::small_button(ui, "Turn it on in Cargo.toml").clicked() {
                on.editor.provide(&[Need::Feature(feature)]);
            }
        });
    }
    change
}

/// The layers of 2D have a panel of their own.
fn depth(ui: &mut Ui, on: &mut On) {
    let names: Vec<String> = on.editor.layers.list.iter().rev().map(|l| l.name.clone()).collect();
    beside(
        ui,
        "Front to back",
        !names.is_empty(),
        "Names for what is in front of what",
        |ui| {
            let text = if names.is_empty() {
                "None yet".to_string()
            } else {
                names.join(", ")
            };
            ui.add(egui::Label::new(RichText::new(text).color(theme(ui).text_dim)).wrap());
            if widgets::small_button(ui, "Open the Layers panel").clicked() {
                on.editor.request(Request::Panel("layers"));
            }
        },
    );
}

fn icon_note(ui: &mut Ui, on: &On) {
    match on.about.icon {
        Some((w, h)) if w != h => {
            let text = format!("It is {w} × {h}: only a square one looks right.");
            note(ui, icons::WARNING, theme(ui).warn, &text);
        }
        Some((w, _)) if w < 512 => {
            let text = format!("It is {w} pixels wide: with 512 or 1024 it is sharp everywhere.");
            note(ui, icons::WARNING, theme(ui).warn, &text);
        }
        Some(_) => {}
        None if on.values.said["icon"].is_null() => {
            hint(
                ui,
                "A square image, 512 or 1024 pixels wide. All sizes are made from it.",
            );
        }
        None => {}
    }
}

fn id_note(ui: &mut Ui, on: &On) {
    let id = on.values.said["id"].as_str();
    if id.is_none_or(|id| !id.contains('.')) {
        hint(
            ui,
            "For Macs, phones and stores it is a name nobody else has, such as com.example.crab-cove. Choose it before \
             the game is out: the saves are in a folder of this name.",
        );
    }
}

/// The settings of the game's own type.
fn own(ui: &mut Ui, search: &[String], on: &mut On) -> Option<Change> {
    let Some(settings) = on.editor.catalog.game_settings().cloned() else {
        if search.is_empty() {
            teach(ui, on.editor);
        }
        return None;
    };
    let mut change = None;
    let schema = settings.schema.unwrap_or_default();
    let base = settings.default.unwrap_or_default();
    let mut said = on.values.said[OWN].as_object().cloned().unwrap_or_default();
    for (key, of) in schema["properties"].as_object().into_iter().flatten() {
        let label = words(key);
        let help = of["description"].as_str().unwrap_or_default();
        if !has(search, &format!("{label} {key} {help}")) {
            continue;
        }
        let way = way(OWN, key);
        let there = said.get(key).filter(|value| schema::accepts(of, value));
        let mut value = there.cloned().unwrap_or_else(|| base[key].clone());
        if one(ui, &way, &label, of, &base[key], &mut value, on) {
            if fields::differs(&base[key], &value) {
                said.insert(key.clone(), value);
            } else {
                said.remove(key);
            }
            let mut all = on.values.said.clone();
            put(&mut all, OWN, (!said.is_empty()).then(|| Value::Object(said.clone())));
            change = Some(Change {
                label: format!("Change {label}"),
                joins: joins(&way),
                said: all,
            });
        }
        in_code(ui, on.editor, &way);
    }
    change
}

/// Puts `value` at `key`, or takes it away.
fn put(said: &mut Value, key: &str, value: Option<Value>) {
    if let Some(map) = said.as_object_mut() {
        match value {
            Some(value) => drop(map.insert(key.to_string(), value)),
            None => drop(map.remove(key)),
        }
    }
}

const EXAMPLE: &str = "\
use ponko::prelude::*;
use ponko::reflect::Describe;

#[derive(Describe, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Rules {
    /// How often the player may be hit.
    #[field(range = 1..=9)]
    lives: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Self { lives: 3 }
    }
}

// Game::from_project(ponko::project!()).project_settings::<Rules>()
// Then, in a system: ctx.world.resource::<Rules>().lives
";

fn teach(ui: &mut Ui, editor: &mut Editor) {
    hint(
        ui,
        "How many lives there are, how fast the night comes: give your game a type with its numbers, and they are here \
         after the next build, with sliders and help, to be changed without code.",
    );
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        if widgets::button(ui, icons::COPY_SIMPLE, "Copy an Example").clicked() {
            ui.ctx().copy_text(EXAMPLE.to_string());
            editor.toast(Weight::Info, "Copied. Paste it into the game's code");
        }
        if widgets::button(ui, icons::BOOK_OPEN, "Read about It").clicked() {
            editor.open_url("https://ponko.dev/guide/project.html#settings-of-your-own");
        }
    });
}

/// Settings of this section that this version doesn't know.
fn unknown(ui: &mut Ui, at: usize, on: &On) -> Option<Change> {
    let part = SECTIONS[at].rows.first().map_or("", |row| row.part);
    let is_game = at == 0;
    if part.is_empty() && !is_game {
        return None;
    }
    let known = |key: &str| !schema_of(on.schema, part, key).is_null();
    let there = if is_game {
        &on.values.said
    } else {
        &on.values.said[part]
    };
    let mut change = None;
    for (key, value) in there.as_object()?.iter().filter(|(key, _)| !known(key)) {
        let text = format!(
            "“{key}” isn't known to this version: misspelled, or from a newer one. It stays in the file as {}.",
            plainly("", value)
        );
        note(ui, icons::QUESTION, theme(ui).text_dim, &text);
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            if widgets::small_button(ui, "Remove it").clicked() {
                let mut said = on.values.said.clone();
                let map = if is_game { Some(&mut said) } else { said.get_mut(part) };
                if let Some(map) = map.and_then(Value::as_object_mut) {
                    map.remove(key);
                }
                change = Some(Change::new(format!("Remove {key}"), said));
            }
        });
    }
    change
}

fn set_version(editor: &mut Editor, version: &str) {
    let Some(file) = editor.project.as_ref().map(|p| p.root.join("Cargo.toml")) else {
        return;
    };
    let done = std::fs::read_to_string(&file)
        .map_err(|e| e.to_string())
        .and_then(|text| manifest::with_version(&text, version))
        .and_then(|text| settings::write_file(&file, &text).map_err(|e| e.to_string()));
    match done {
        Ok(()) => editor.toast(Weight::Info, format!("The version is {version} now, in Cargo.toml")),
        Err(why) => editor.toast(Weight::Error, format!("Cargo.toml stays as it was: {why}")),
    }
}

/// Opens the page, with a file for it if the project has none.
pub fn open(editor: &mut Editor) {
    if make(editor) {
        editor.find_setting = true;
        editor.request(Request::Open(PROJECT.into()));
    }
}

/// Writes a project file if there is none; whether there is one now.
pub fn make(editor: &mut Editor) -> bool {
    let Some(project) = &mut editor.project else {
        return false;
    };
    let file = project.file(PROJECT);
    if !file.exists() {
        let mut keys = Map::new();
        keys.insert("title".into(), words(&project.name).into());
        let whole = |size: Option<[f32; 2]>| size.map(|size| json!(size.map(|x| x as u32)));
        let mut window = Map::new();
        for (key, size) in [("size", project.sizes.window), ("pixel_art", project.sizes.art)] {
            window.extend(whole(size).map(|size| (key.to_string(), size)));
        }
        if !window.is_empty() {
            keys.insert("window".into(), window.into());
        }
        if let Err(error) = settings::write_file(&file, &ponko::project::file_text(&keys)) {
            editor.toast(Weight::Error, format!("assets/{PROJECT} can't be written: {error}"));
            return false;
        }
        project.rescan();
        editor.toast(Weight::Info, format!("Made assets/{PROJECT} for the settings"));
    }
    true
}

impl AssetEditor for Page {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let json = match editor.sheet(&self.name) {
            Ok(sheet) if sheet.broken.is_some() => Err(sheet.broken.clone().unwrap_or_default()),
            Ok(sheet) => Ok(sheet.value().clone()),
            Err(why) => Err(why),
        };
        let json = match json {
            Ok(json) => json,
            Err(why) => {
                widgets::empty(ui, icons::WARNING, "The settings can't be read", &why, |ui| {
                    if widgets::button(ui, icons::APP_WINDOW, "Open Them as Text").clicked() {
                        crate::files::open_outside(editor, &format!("assets/{}", self.name));
                    }
                });
                return;
            }
        };
        let Some(schema) = editor.catalog.file(OF).cloned() else {
            return;
        };
        let package = editor.project.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let values = Values::new(&json, &package);
        let about = self.look_up(ui, editor, &values);
        if self.wrong.0 != json {
            let read = ProjectFile::parse(&json.to_string()).map(|(_, problems)| problems);
            let mut problems = read.unwrap_or_default();
            problems.retain(|p| !p.contains("a project has no such key"));
            // The text that was read has one line.
            for problem in &mut problems {
                *problem = problem.trim_start_matches("line 1: ").to_string();
            }
            self.wrong = (json.clone(), problems);
        }
        self.focus |= std::mem::take(&mut editor.find_setting);
        let wide = ui.available_width() > 520.0;
        widgets::toolbar(ui, |ui| {
            let width = (ui.available_width() - 60.0).clamp(80.0, 300.0);
            let box_ = widgets::search(ui, &mut self.search, "Find a setting", width);
            if std::mem::take(&mut self.focus) {
                widgets::go_to(ui, &box_, &self.search);
            }
            if box_.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) || fields::escaped(ui, &box_) {
                self.search.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "More");
                Popup::menu(&dots).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if widgets::menu_item(ui, icons::APP_WINDOW, "Open as Text", None, true).clicked() {
                        crate::files::open_outside(editor, &format!("assets/{}", self.name));
                        ui.close();
                    }
                    if widgets::menu_item(ui, icons::FOLDER_OPEN, "Show in Files", None, true).clicked() {
                        editor.show_in_files = Some(self.name.clone());
                        editor.request(Request::Panel("files"));
                        ui.close();
                    }
                });
            });
        });
        let search = self.searched();
        let own = editor
            .catalog
            .game_settings()
            .and_then(|c| c.schema.clone())
            .unwrap_or_default();
        let found: Vec<usize> = SECTIONS
            .iter()
            .map(|section| {
                if section.icon == icons::SLIDERS_HORIZONTAL {
                    let all = own["properties"].as_object().into_iter().flatten();
                    let fits = |(key, of): &(&String, &Value)| {
                        let help = of["description"].as_str().unwrap_or_default();
                        has(&search, &format!("{} {key} {help}", words(key)))
                    };
                    return all.filter(fits).count();
                }
                let rows = section.rows.iter();
                rows.filter(|row| finds(&search, section, row, &schema)).count()
            })
            .collect();
        let t = theme(ui);
        let frame = Frame::new().fill(t.panel).inner_margin(Margin::same(6));
        egui::Panel::left(egui::Id::unique("project sections"))
            .exact_size(if wide { 156.0 } else { 44.0 })
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.sections(ui, &found, wide));
            });
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), CornerRadius::ZERO, t.panel);
        let mut change = None;
        let mut on = On {
            editor,
            values: &values,
            schema: &schema,
            about: &about,
            asks: Vec::new(),
            cancel: false,
        };
        let at = if search.is_empty() { Some(self.section) } else { None };
        ScrollArea::vertical()
            .id_salt(("project", at))
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(620.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                self.warn(ui, &about);
                match at {
                    Some(at) => change = self.section(ui, at, &search, &mut on),
                    None => {
                        for i in (0..SECTIONS.len()).filter(|i| found[*i] > 0) {
                            change = self.section(ui, i, &search, &mut on).or(change.take());
                        }
                        if found.iter().all(|n| *n == 0) {
                            let text = "Try another word, or fewer letters.";
                            widgets::empty(ui, icons::MAGNIFYING_GLASS, "No setting is called that", text, |_| {});
                        }
                    }
                }
                ui.add_space(space::XL);
            });
        let (asks, cancel) = (on.asks, on.cancel);
        for ask in asks {
            match ask {
                Ask::Show(name) => {
                    editor.show_in_files = Some(name);
                    editor.request(Request::Panel("files"));
                }
                Ask::Say(text) => editor.toast(Weight::Info, text),
                _ => {}
            }
        }
        let Ok(sheet) = editor.sheet(&self.name) else { return };
        if cancel {
            sheet.cancel();
        } else if let Some(Change { label, joins, said }) = change {
            let mut file = json!({ "format": OF, "version": json["version"].as_u64().unwrap_or(1) });
            if let (Some(file), Value::Object(said)) = (file.as_object_mut(), said) {
                file.extend(said);
            }
            sheet.edit(label, joins, file);
            ui.request_repaint();
        }
    }
}

impl Page {
    /// What is wrong with the file as a whole.
    fn warn(&self, ui: &mut Ui, about: &About) {
        let warn = theme(ui).warn;
        if about.is_read && self.wrong.1.is_empty() {
            return;
        }
        body(ui, |ui| {
            if !about.is_read {
                note(
                    ui,
                    icons::WARNING,
                    warn,
                    "The game doesn't read these settings: its code has to start with \
                     Game::from_project(ponko::project!()) instead of Game::new(…).",
                );
            }
            for problem in &self.wrong.1 {
                note(ui, icons::WARNING, warn, problem);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Value {
        let mut catalog = schema::Catalog::default();
        catalog.add(&crate::stage::components(), false);
        catalog.file(OF).unwrap().clone()
    }

    #[test]
    fn every_setting_of_a_project_is_somewhere_on_the_page() {
        let schema = schema();
        let rows: Vec<(&str, &str)> = SECTIONS
            .iter()
            .flat_map(|s| s.rows.iter().map(|r| (r.part, r.key)))
            .collect();
        for (key, of) in schema["properties"].as_object().unwrap() {
            let inner = fields::optional(of).unwrap_or(of);
            let parts = ["window", "physics", "quality", "package"];
            if parts.contains(&key.as_str()) {
                for inner in inner["properties"].as_object().unwrap().keys() {
                    let there = rows.contains(&(key, inner)) || inner == "apart";
                    assert!(there, "{key}.{inner}");
                }
            } else {
                assert!(rows.contains(&("", key)) || key == OWN, "{key}");
            }
        }
        for (part, key) in rows {
            assert!(
                key == "version" || !schema_of(&schema, part, key).is_null(),
                "{part}.{key} is gone"
            );
        }
    }

    #[test]
    fn settings_are_found_by_what_other_engines_call_them() {
        let schema = schema();
        let found = |text: &str| {
            let search: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
            let mut keys = Vec::new();
            for section in &SECTIONS {
                let rows = section.rows.iter();
                keys.extend(rows.filter(|r| finds(&search, section, r, &schema)).map(|r| r.key));
            }
            keys
        };
        assert_eq!(found("fixed timestep"), ["ticks"]);
        assert_eq!(found("Collision Matrix"), ["layers"]);
        assert_eq!(found("bundle identifier"), ["id"]);
        assert_eq!(found("main scene"), ["start"]);
        assert_eq!(found("vsync"), ["vsync"]);
        assert!(found("resolution").contains(&"size"));
        assert!(found("grav").contains(&"gravity"));
        assert!(found("input map") == ["input"] && found("localization") == ["languages"]);
        assert!(!found("ma").contains(&"size") && found("ma").contains(&"start"));
        assert_eq!(found("no such thing"), [""; 0]);
    }

    #[test]
    fn what_is_as_usual_is_not_in_the_file() {
        let json = json!({ "format": OF, "version": 1, "title": "Cove", "window": { "size": [800, 600], "shape": 1 } });
        let values = Values::new(&json, "crab-cove");
        assert_eq!(values.get("", "id", &json!({ "type": "string" })), json!("crab-cove"));
        let said = values.with("window", "size", &json!([1280, 720]));
        assert_eq!(said, json!({ "title": "Cove", "window": { "shape": 1 } }));
        let said = values.with("physics", "ticks", &json!(30));
        assert_eq!(said["physics"], json!({ "ticks": 30 }));
        assert_eq!(plainly("window.size", &json!([800.0, 600.0])), "800 × 600");
        assert_eq!(plainly("physics.gravity", &json!([0.0, -9.81, 0.0])), "0, -9.81, 0");
    }
}
