//! The page of a material: what it looks like on a shape or a model of the
//! project, and everything that is set in its file. Whatever shows the
//! material in an open level changes with it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use eframe::egui::{
    self, Align, Color32, CornerRadius, DragAndDrop, Layout, Popup, Rect, RichText, ScrollArea, Stroke, StrokeKind, Ui,
    Vec2,
};
use ponko::assets::MaterialFile;
use ponko::look::LevelLook;
use ponko::render::ShaderValues;
use serde_json::{Map, Value, json};

use super::{AssetEditor, EditorDef};
use crate::document::{Document, words};
use crate::editor::{Editor, Request};
use crate::fields::{self, Ask, Env, Field};
use crate::log::Level as Weight;
use crate::mood::{LOOK, with};
use crate::panels::files::DraggedFile;
use crate::panels::sections::{self, Part, body, hint, note};
use crate::project::AssetKind;
use crate::stage::Stage;
use crate::theme::{self, size, space, theme};
use crate::turntable::Turntable;
use crate::{icons, index, live, materials, schema, studio, texture_set, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Material,
        make: |name| Box::new(Page::new(name)),
    }
}

/// The name of the settings, for what is remembered of them.
const OF: &str = "ponko-material";

/// The parts of the page: a name for each, its icon and title, what is in
/// it, and whether it is open at first.
type Section = (&'static str, &'static str, &'static str, &'static [&'static str], bool);
const SECTIONS: [Section; 8] = [
    (
        "surface",
        icons::PALETTE,
        "Surface",
        &[
            "base_color",
            "base_color_texture",
            "roughness",
            "roughness_texture",
            "metallic",
            "metallic_texture",
        ],
        true,
    ),
    (
        "bumps",
        icons::MOUNTAINS,
        "Bumps and Shade",
        &[
            "normal_texture",
            "normal_strength",
            "normal_directx",
            "occlusion_texture",
            "orm_texture",
        ],
        true,
    ),
    (
        "glow",
        icons::LIGHTBULB,
        "Glow",
        &["emissive", "emissive_texture", "emissive_strength"],
        true,
    ),
    (
        "images",
        icons::GRID_FOUR,
        "How the Images Lie",
        &["tile_size", "tile_follows_model", "tiling", "offset", "rotation"],
        true,
    ),
    (
        "through",
        icons::CUBE_TRANSPARENT,
        "See-Through",
        &["blend", "alpha_cutoff", "double_sided", "transmission", "ior"],
        false,
    ),
    (
        "coat",
        icons::SPARKLE,
        "Varnish and Velvet",
        &["clearcoat", "clearcoat_roughness", "sheen", "sheen_roughness"],
        false,
    ),
    (
        "light",
        icons::CLOUD_RAIN,
        "Weather and Light",
        &["weathering", "sway", "light_through", "unlit", "outlined"],
        false,
    ),
    (
        "shader",
        icons::CODE,
        "A Shader of Your Own",
        &["shader", "params", "shader_textures"],
        false,
    ),
];

/// What a setting is called where its key says too little.
fn label(key: &str) -> Option<&'static str> {
    Some(match key {
        "based_on" => "Based on",
        "base_color" | "emissive" => "Color",
        "base_color_texture" | "emissive_texture" => "Image",
        "roughness_texture" => "Its image",
        "metallic" => "Metal",
        "metallic_texture" => "Its image",
        "normal_texture" => "Bump image",
        "normal_strength" => "Bump height",
        "normal_directx" => "For DirectX",
        "occlusion_texture" => "Shade image",
        "orm_texture" => "All in one",
        "emissive_strength" => "Strength",
        "tile_size" => "Size in the world",
        "tile_follows_model" => "It moves",
        "tiling" => "Repeat",
        "offset" => "Shift",
        "rotation" => "Turn",
        "blend" => "Kind",
        "alpha_cutoff" => "Cut below",
        "double_sided" => "Both sides",
        "transmission" => "Like glass",
        "ior" => "Bends light",
        "clearcoat" => "Varnish",
        "clearcoat_roughness" => "How rough",
        "sheen" => "Soft edge",
        "sheen_roughness" => "How wide",
        "weathering" => "Gets wet",
        "sway" => "Moves in wind",
        "light_through" => "Light through it",
        "unlit" => "Ignores light",
        "outlined" => "Outlines",
        "params" => "Values",
        "shader_textures" => "Its images",
        _ => return None,
    })
}

/// What a material file comes to.
struct Values {
    /// What it says itself, every file by its name in the assets.
    said: Value,
    /// What each setting is, and what it is unless the file says it.
    whole: Value,
    base: Value,
}

/// `keys` with every setting there is.
fn filled(keys: &Map<String, Value>) -> Value {
    let mut text = json!({ "format": OF, "version": 1 });
    if let Some(map) = text.as_object_mut() {
        map.extend(keys.clone());
    }
    let read = MaterialFile::parse(&text.to_string());
    read.map(|(file, _)| file.filled().to_json()).unwrap_or_default()
}

/// The color material `name` in the assets `folder` has from afar: its own, times the
/// middle of its image.
pub fn from_afar(folder: &Path, name: &str) -> Option<Color32> {
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).ok();
    let json = serde_json::from_str(&read(name)?).ok()?;
    let whole = Values::new(name, &json, read).whole;
    let own = whole.get("base_color").and_then(Value::as_str);
    let own = own
        .and_then(|text| Color32::from_hex(text).ok())
        .unwrap_or(Color32::WHITE);
    let image = whole.get("base_color_texture").and_then(Value::as_str);
    let image = image.and_then(|image| crate::thumbnails::open_image(&folder.join(image)).ok());
    let Some(image) = image else { return Some(own) };
    let image::Rgba([r, g, b, _]) = *image::imageops::thumbnail(&image, 1, 1).get_pixel(0, 0);
    let both = |a: u8, b: u8| (u32::from(a) * u32::from(b) / 255) as u8;
    Some(Color32::from_rgb(both(own.r(), r), both(own.g(), g), both(own.b(), b)))
}

/// The settings of material `name` in `json`, with its files as assets.
fn own(name: &str, json: &Value) -> Map<String, Value> {
    let mut keys = json.as_object().cloned().unwrap_or_default();
    keys.retain(|key, _| key != "format" && key != "version");
    each_file(&mut keys, |file| index::beside(name, file));
    keys
}

/// Gives every file that `keys` name the name that `new` has for it.
fn each_file(keys: &mut Map<String, Value>, new: impl Fn(&str) -> Option<String>) {
    let change = |value: &mut Value| {
        if let Some(name) = value.as_str().filter(|name| !name.is_empty()).and_then(&new) {
            *value = name.into();
        }
    };
    for (key, value) in keys.iter_mut() {
        if key.ends_with("_texture") || key == "shader" || key == "based_on" {
            change(value);
        } else if key == "shader_textures" {
            value.as_array_mut().into_iter().flatten().for_each(change);
        }
    }
}

impl Values {
    /// Of material `name`, with `json` in its file; `read` gives the text of
    /// those it is based on.
    fn new(name: &str, json: &Value, read: impl Fn(&str) -> Option<String>) -> Self {
        let said = own(name, json);
        let mut under = Map::new();
        let mut seen = vec![name.to_string()];
        let mut next = said.get("based_on").and_then(Value::as_str).map(str::to_string);
        while let Some(of) = next.take().filter(|of| !seen.contains(of)) {
            let json = read(&of).and_then(|text| serde_json::from_str(&text).ok());
            let mut keys = own(&of, &json.unwrap_or_default());
            next = keys.remove("based_on").and_then(|of| Some(of.as_str()?.to_string()));
            for (key, value) in keys {
                under.entry(key).or_insert(value);
            }
            seen.push(of);
        }
        let mut all = under.clone();
        all.extend(said.clone());
        let mut whole = filled(&all);
        // With an image, a colour that nobody said is white, not grey.
        let mut plain = under.clone();
        plain.extend(said.clone().into_iter().filter(|(key, _)| key.ends_with("_texture")));
        let mut base = filled(&plain);
        for key in said
            .keys()
            .filter(|key| key.ends_with("_texture") || *key == "based_on")
        {
            base[key] = under.get(key).cloned().unwrap_or_default();
        }
        for (key, value) in &said {
            // One it takes away, or a wrong one, as it is.
            if whole.get(key).is_none() {
                whole[key] = value.clone();
            }
        }
        Self {
            said: Value::Object(said),
            whole,
            base,
        }
    }

    fn has(&self, key: &str) -> bool {
        match &self.whole[key] {
            Value::Null => false,
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::String(text) => !text.is_empty() && !text.starts_with("#000000"),
            Value::Array(list) => !list.is_empty(),
            _ => true,
        }
    }

    fn has_images(&self) -> bool {
        let keys = self.whole.as_object().into_iter().flatten();
        keys.into_iter()
            .any(|(key, _)| key.ends_with("_texture") && self.has(key))
    }

    /// Whether a setting changes anything with the others as they are.
    fn counts(&self, key: &str) -> bool {
        match key {
            "normal_strength" | "normal_directx" => self.has("normal_texture"),
            "emissive_strength" => self.has("emissive") || self.has("emissive_texture"),
            "tile_size" | "tiling" | "offset" | "rotation" => self.has_images(),
            "tile_follows_model" => self.has_images() && self.has("tile_size"),
            "alpha_cutoff" => self.whole["blend"] == "cutout",
            "transmission" | "clearcoat" | "sheen" => !self.has("shader"),
            "ior" => self.has("transmission") && !self.has("shader"),
            "clearcoat_roughness" => self.has("clearcoat") && !self.has("shader"),
            "sheen_roughness" => self.has("sheen") && !self.has("shader"),
            "params" | "shader_textures" => self.has("shader"),
            _ => true,
        }
    }

    /// The file with other settings, as it is written.
    fn write(name: &str, before: &Value, said: &Value) -> Value {
        let mut keys = said.as_object().cloned().unwrap_or_default();
        each_file(&mut keys, |file| Some(index::path_beside(name, file)));
        let mut out = json!({ "format": OF, "version": before["version"].as_u64().unwrap_or(1) });
        if let Some(map) = out.as_object_mut() {
            map.extend(keys);
        }
        out
    }
}

/// What the material is shown on.
#[derive(Clone, PartialEq)]
enum On {
    Shape(&'static str),
    Model(String),
    Sprite,
}

struct Page {
    name: String,
    table: Option<Result<Turntable, String>>,
    on: On,
    /// Which of the ready looks lights it.
    light: usize,
    /// How many changes of materials it has shown.
    shown: u64,
    /// How often the images and models were.
    drawn: u64,
    shaders: u64,
    /// How often shaders were, and what the material's declares.
    declared: Option<(u64, String, ShaderValues)>,
}

/// A change that was made in the page.
struct Change {
    label: String,
    joins: Option<u64>,
    said: Value,
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            table: None,
            on: On::Shape("shape:sphere"),
            light: 0,
            shown: 0,
            drawn: 0,
            shaders: 0,
            declared: None,
        }
    }

    /// Puts what shows the material on the table.
    fn set_table(&mut self, editor: &Editor) -> Result<Turntable, String> {
        let gpu = editor.gpu.as_ref().ok_or("There is no graphics card to draw it")?;
        let project = editor.project.as_ref().ok_or("No project is open")?;
        let assets = project.assets_folder();
        if studio::is_for_sprites(&project.file(&self.name)) {
            self.on = On::Sprite;
        } else if self.on == On::Sprite {
            self.on = On::Shape("shape:sphere");
        }
        let thing = match &self.on {
            On::Sprite => json!({
                "Transform2D": {},
                "Sprite": { "texture": "shape:square" },
                "SpriteMaterial": { "file": self.name },
            }),
            On::Shape(mesh) => json!({
                "Transform3D": {},
                "Model": { "mesh": mesh },
                "ModelMaterial": { "file": self.name },
            }),
            On::Model(mesh) => json!({
                "Transform3D": {},
                "Model": { "mesh": mesh },
                "ModelMaterial": { "file": self.name },
            }),
        };
        let stage = Stage::new(gpu, Some(&assets))?;
        let mut doc = Document::new();
        doc.edit("Show", |tx| tx.spawn(crate::document::Entity::new(thing)));
        let mut table = Turntable {
            stage,
            doc,
            camera: studio::camera(self.on != On::Sprite, false),
            map: None,
            away: 1.25,
            framed: false,
        };
        self.light_up(&mut table);
        Ok(table)
    }

    fn light_up(&self, table: &mut Turntable) {
        let look = LevelLook::ready().nth(self.light).filter(|_| self.on != On::Sprite);
        let look = look.map(|name| json!({ "based_on": name }));
        table.doc.edit("Light", |tx| tx.set_resource(LOOK, look));
    }

    /// The picture, with what it is shown on and what can be dropped on it.
    fn picture(&mut self, ui: &mut Ui, editor: &mut Editor, values: &Values) -> Option<Change> {
        self.tools(ui, editor);
        let whole = ui.available_rect_before_wrap();
        if self.drawn != editor.drawn || self.table.is_none() {
            // As it was looked at before.
            let camera = self
                .table
                .take()
                .and_then(Result::ok)
                .filter(|t| t.framed)
                .map(|t| t.camera);
            self.drawn = editor.drawn;
            let mut table = self.set_table(editor);
            if let (Ok(table), Some(camera)) = (&mut table, camera) {
                (table.camera, table.framed) = (camera, true);
            }
            self.table = Some(table);
            self.shown = editor.materials;
        }
        let t = theme(ui);
        if let Some(Ok(table)) = &mut self.table {
            if std::mem::replace(&mut self.shaders, editor.shaders.0) != editor.shaders.0 {
                table.stage.shader_changed(&editor.shaders.1);
            }
            if self.shown != editor.materials {
                self.shown = editor.materials;
                table.stage.material_changed(&self.name);
            }
            if let Err(why) = table.ui(ui, t.field, 0.0) {
                self.table = Some(Err(why));
            }
        }
        if let Some(Err(why)) = &self.table {
            widgets::empty(ui, icons::WARNING, "It can't be shown", why, |_| {});
        }
        self.take_images(ui, editor, values, whole)
    }

    /// Puts images dropped on the picture where their names say.
    fn take_images(&self, ui: &Ui, editor: &Editor, values: &Values, whole: Rect) -> Option<Change> {
        let project = editor.project.as_ref()?;
        let dragged = DragAndDrop::payload::<DraggedFile>(ui.ctx())?;
        let images: Vec<String> = dragged
            .1
            .iter()
            .filter(|name| project.kind(name) == AssetKind::Image)
            .cloned()
            .collect();
        if images.is_empty() || !ui.rect_contains_pointer(whole) {
            return None;
        }
        let (mut keys, left) = texture_set::keys(&self.name, &images);
        each_file(&mut keys, |file| index::beside(&self.name, file));
        let t = theme(ui);
        let places: Vec<String> = keys
            .keys()
            .filter(|key| key.ends_with("_texture"))
            .map(|key| match key.as_str() {
                "base_color_texture" => "color".to_string(),
                "normal_texture" => "bumps".to_string(),
                "orm_texture" => "shade, roughness and metal".to_string(),
                "occlusion_texture" => "shade".to_string(),
                "emissive_texture" => "glow".to_string(),
                other => words(other.trim_end_matches("_texture")).to_lowercase(),
            })
            .collect();
        let text = if places.is_empty() {
            format!(
                "There is no place for {} in a material",
                crate::rearrange::title(&left[0])
            )
        } else {
            format!("Use it as: {}", places.join(", "))
        };
        let painter = ui.painter();
        let round = CornerRadius::same(space::ROUND);
        painter.rect_stroke(whole.shrink(3.0), round, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        let text = painter.layout(text, theme::medium(size::BODY), t.text, whole.width() - 40.0);
        let card = Rect::from_center_size(whole.center(), text.size() + Vec2::new(24.0, 14.0));
        painter.rect(card, round, t.raised, Stroke::new(1.0, t.line), StrokeKind::Inside);
        painter.galley(card.min + Vec2::new(12.0, 7.0), text, t.text);
        if !ui.input(|i| i.pointer.any_released()) {
            return None;
        }
        DragAndDrop::clear_payload(ui.ctx());
        if places.is_empty() {
            return None;
        }
        let mut said = values.said.clone();
        said.as_object_mut()?.extend(keys);
        Some(Change {
            label: "Drop Images on the Material".into(),
            joins: None,
            said,
        })
    }

    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let mut on = self.on.clone();
        let mut light = self.light;
        widgets::toolbar(ui, |ui| {
            if self.on != On::Sprite {
                for (icon, mesh, name) in [
                    (icons::SPHERE, "shape:sphere", "On a ball"),
                    (icons::CUBE, "shape:cube", "On a box"),
                    (icons::CYLINDER, "shape:cylinder", "On a pillar"),
                    (icons::SQUARE, "shape:plane", "On the ground"),
                ] {
                    if widgets::icon_button(ui, icon, self.on == On::Shape(mesh), name).clicked() {
                        on = On::Shape(mesh);
                    }
                }
                let models = editor
                    .project
                    .as_ref()
                    .map(|p| p.of_kind(AssetKind::Model))
                    .unwrap_or_default();
                let models: Vec<String> = models.into_iter().filter(|name| !name.starts_with("shape:")).collect();
                if !models.is_empty() {
                    let is_model = matches!(self.on, On::Model(_));
                    let button = widgets::icon_button(ui, icons::PERSON, is_model, "On a model of the project");
                    let list = fields::pick::List {
                        count: models.len(),
                        now: models.iter().position(|name| self.on == On::Model(name.clone())),
                        name: &|i| fields::asset_title(&models[i]),
                        about: &|i| models[i].rsplit_once('/').map_or("", |(folder, _)| folder).to_string(),
                        icon: None,
                    };
                    if let Some(i) = fields::pick::list(ui, &button, list) {
                        on = On::Model(models[i].clone());
                    }
                }
                ui.separator();
                let looks: Vec<&str> = LevelLook::ready().collect();
                let name = |name: &str| words(name.trim_start_matches("look:"));
                let text = format!("{}  {}", name(looks[self.light]), icons::CARET_DOWN);
                let button = ui.add(egui::Button::new(text).frame_when_inactive(false));
                let button = button.on_hover_text("The light it is shown in");
                Popup::menu(&button).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, look) in looks.iter().enumerate() {
                        let icon = if i == self.light { icons::CHECK } else { icons::SUN };
                        if widgets::menu_item(ui, icon, &name(look), None, true).clicked() {
                            light = i;
                            ui.close();
                        }
                    }
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.actions(ui, editor));
        });
        if light != self.light {
            self.light = light;
            if let Some(Ok(table)) = self.table.take() {
                let mut table = table;
                self.light_up(&mut table);
                self.table = Some(Ok(table));
            }
        }
        if on != self.on {
            self.on = on;
            self.table = None;
        }
    }

    /// What can be done with the whole material.
    fn actions(&self, ui: &mut Ui, editor: &mut Editor) {
        let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "What to do with it");
        Popup::menu(&dots).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let item = |ui: &mut Ui, icon, text: &str| {
                let clicked = widgets::menu_item(ui, icon, text, None, true).clicked();
                if clicked {
                    ui.close();
                }
                clicked
            };
            if item(ui, icons::COPY_SIMPLE, "New Material Based on This") {
                materials::variant(editor, &self.name);
            }
            if item(ui, icons::FOLDER_OPEN, "Show in Files") {
                editor.show_in_files = Some(self.name.clone());
                editor.request(Request::Panel("files"));
            }
        });
        let uses = editor.project.as_ref().map_or(0, |p| p.index.uses(&self.name).len());
        let text = match uses {
            0 => "Not used yet".to_string(),
            1 => "Used in one file".to_string(),
            many => format!("Used in {many} files"),
        };
        if uses == 0 {
            let help = "Drag it from the Files panel onto something in a level";
            ui.label(RichText::new(text).size(size::SMALL).color(theme(ui).text_faint))
                .on_hover_text(help);
        } else if widgets::small_button(ui, &text).on_hover_text("Lists them").clicked() {
            editor.files.uses_of = Some(self.name.clone());
            editor.request(Request::Panel("uses"));
        }
    }

    fn settings(&mut self, ui: &mut Ui, editor: &mut Editor, values: &Values) -> Option<Change> {
        let schema = editor.catalog.file(OF).cloned()?;
        let mut change = None;
        let shader = values.whole["shader"].as_str().unwrap_or("");
        let as_before =
            |(count, of, _): &(u64, String, ShaderValues)| (*count, of.as_str()) == (editor.shaders.0, shader);
        if !self.declared.as_ref().is_some_and(as_before) {
            let new = if shader.is_empty() {
                ShaderValues::default()
            } else {
                crate::shaders::declared(editor, shader)
            };
            self.declared = Some((editor.shaders.0, shader.to_string(), new));
        }
        let declared = self
            .declared
            .as_ref()
            .map(|(.., values)| values.clone())
            .unwrap_or_default();
        let problems = match &mut self.table {
            Some(Ok(table)) => table.stage.engine().material_problems(&self.name).to_vec(),
            _ => Vec::new(),
        };
        let sprite = self.on == On::Sprite;
        let mut kept = std::mem::take(&mut editor.workspace.fields);
        let mut asks = Vec::new();
        let mut cancel = false;
        ui.add_space(space::S);
        body(ui, |ui| {
            // Beside the value itself, with what to do about it.
            let told = |problem: &str| !declared.is_empty() && problem.contains("the shader has no value");
            for problem in problems.iter().filter(|problem| !told(problem)) {
                note(ui, icons::WARNING, theme(ui).warn, problem);
            }
            change = wrong_places(ui, values).or(change.take());
            let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
            change = rows(ui, &mut env, &schema, values, &["based_on"]).or(change.take());
            asks.append(&mut env.asks);
        });
        // What its shader lets it set is what it is about.
        let first = SECTIONS
            .iter()
            .filter(|part| part.0 == "shader" && !declared.is_empty());
        let rest = SECTIONS.iter().filter(|part| part.0 != "shader" || declared.is_empty());
        for &(key, icon, title, names, open) in first.chain(rest) {
            let shows = names.iter().any(|name| values.counts(name));
            if sprite && key != "shader" || !shows && key != "images" {
                continue;
            }
            let own: Vec<&&str> = names.iter().filter(|name| !values.said[**name].is_null()).collect();
            let based = values.said["based_on"].as_str();
            let back = based.map_or_else(
                || "Back to the defaults".to_string(),
                |name| format!("As in {}", crate::rearrange::title(name)),
            );
            let id = format!("{OF}/{key}");
            let head = Part {
                key: &id,
                icon,
                title,
                about: "",
                reset: (!own.is_empty()).then_some(back.as_str()),
                open: open || sprite || key == "shader" && values.has("shader"),
            };
            let head = sections::head(ui, &mut kept.open, &head);
            if head.reset {
                let mut said = values.said.clone();
                if let Some(map) = said.as_object_mut() {
                    map.retain(|key, _| !names.contains(&key.as_str()));
                }
                change = Some(Change {
                    label: format!("Reset {title}"),
                    joins: None,
                    said,
                });
            }
            if !head.open {
                continue;
            }
            body(ui, |ui| {
                if !shows {
                    hint(ui, "Once the material has an image, this says how often it repeats.");
                    return;
                }
                let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
                // One with values of its own shows those instead of a list.
                let named = key == "shader" && !declared.is_empty();
                let names = if named { &["shader"] } else { names };
                change = rows(ui, &mut env, &schema, values, names).or(change.take());
                if named {
                    let (params, images) = (&values.whole["params"], &values.whole["shader_textures"]);
                    let new = crate::shaders::material::rows(ui, &mut env, &declared, params, images);
                    change = new
                        .map(|new| Change {
                            label: new.label,
                            joins: new.joins,
                            said: with(&values.said, &values.base, "", new.key, &new.value),
                        })
                        .or(change.take());
                }
                cancel |= env.cancel;
                asks.append(&mut env.asks);
                if key == "bumps" && !values.has("normal_texture") {
                    hint(ui, "A bump image, or normal map, is the bluish one of a set.");
                }
            });
        }
        editor.workspace.fields = kept;
        answer(editor, asks);
        if cancel {
            if let Ok(sheet) = editor.sheet(&self.name) {
                sheet.cancel();
            }
            return None;
        }
        change
    }
}

/// Shows the settings `names` that count; the change of one.
fn rows(ui: &mut Ui, env: &mut Env, schema: &Value, values: &Values, names: &[&str]) -> Option<Change> {
    let mut change = None;
    env.line_up(ui);
    for name in names.iter().filter(|name| values.counts(name)) {
        let of = &schema["properties"][*name];
        let sure = !values.base[*name].is_null();
        let of = if sure { schema::always(of) } else { of.clone() };
        let mut value = values.whole[*name].clone();
        let mut field = Field::new(OF, &of, Some(&values.base[*name]), env);
        field.path = (*name).to_string();
        field.label = label(name).map(str::to_string);
        if !fields::show(ui, &mut field, &mut value) {
            continue;
        }
        let title = label(name).map_or_else(|| words(name), str::to_string);
        let mut key = DefaultHasher::new();
        (OF, name).hash(&mut key);
        change = Some(Change {
            label: format!("Change {title}"),
            joins: Some(key.finish()),
            said: with(&values.said, &values.base, "", name, &value),
        });
    }
    change
}

/// Images that are in the wrong place by their names, with a way out.
fn wrong_places(ui: &mut Ui, values: &Values) -> Option<Change> {
    let slot = |key: &str| texture_set::slot(values.whole[key].as_str()?);
    let mut change = None;
    let mut fix = |ui: &mut Ui, text: &str, button: &str, label: &str, said: &dyn Fn(&mut Map<String, Value>)| {
        note(ui, icons::WARNING, theme(ui).warn, text);
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            if widgets::small_button(ui, button).clicked() {
                let mut new = values.said.clone();
                new.as_object_mut().map(said);
                change = Some(Change {
                    label: label.to_string(),
                    joins: None,
                    said: new,
                });
            }
        });
    };
    if slot("base_color_texture").is_some_and(|slot| slot.key == "normal_texture") {
        let image = values.whole["base_color_texture"].clone();
        let text = "The image of the color looks like one for bumps, by its name.";
        fix(ui, text, "Use it for bumps", "Use the Image for Bumps", &|said| {
            said.remove("base_color_texture");
            said.insert("normal_texture".into(), image.clone());
        });
    }
    let upside_down = slot("normal_texture").is_some_and(|slot| slot.directx);
    if upside_down && values.whole["normal_directx"] != true {
        let text = "The bump image was made for DirectX, by its name: its bumps look like dents.";
        fix(ui, text, "Turn it the right way", "Turn the Bumps", &|said| {
            said.insert("normal_directx".into(), true.into());
        });
    }
    change
}

/// Does what the fields asked for.
fn answer(editor: &mut Editor, asks: Vec<Ask>) {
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
                widgets::empty(ui, icons::WARNING, "This material can't be read", &why, |ui| {
                    if widgets::button(ui, icons::APP_WINDOW, "Open It as Text").clicked() {
                        crate::files::open_outside(editor, &format!("assets/{}", self.name));
                    }
                });
                return;
            }
        };
        let read = |of: &str| {
            let file = editor.project.as_ref()?.file(of);
            String::from_utf8(live::read(&file).ok()?).ok()
        };
        let values = Values::new(&self.name, &json, read);
        let t = theme(ui);
        let room = ui.available_size();
        let id = egui::Id::unique(("material", &self.name));
        let frame = egui::Frame::new().fill(t.panel);
        let mut change = None;
        // Beside the picture, or under it where there is no room.
        let panel = if room.x > 560.0 {
            let wide = (room.x * 0.42).clamp(280.0, 380.0);
            egui::Panel::right(id)
                .default_size(wide)
                .size_range(260.0..=room.x - 200.0)
        } else {
            let high = room.y * 0.58;
            egui::Panel::bottom(id)
                .default_size(high)
                .size_range(80.0..=(room.y - 120.0).max(90.0))
        };
        panel.resizable(true).frame(frame).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                change = self.settings(ui, editor, &values);
                ui.add_space(space::XL);
            });
        });
        ui.spacing_mut().item_spacing.y = 0.0;
        change = self.picture(ui, editor, &values).or(change);
        if let Some(Change { label, joins, said }) = change {
            let value = Values::write(&self.name, &json, &said);
            if let Ok(sheet) = editor.sheet(&self.name) {
                sheet.edit(label, joins, value);
            }
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(json: Value) -> Values {
        let stone = json!({ "format": OF, "version": 1, "roughness": 0.2, "base_color_texture": "stone.png" });
        Values::new("mats/wet.json", &json, |of| {
            (of == "art/stone.json").then(|| stone.to_string())
        })
    }

    #[test]
    fn from_afar_a_material_is_its_color_times_the_middle_of_its_image() {
        let folder = std::env::temp_dir().join(format!("ponko-afar-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let put = |name: &str, json: Value| std::fs::write(folder.join(name), json.to_string());
        put(
            "plain.json",
            json!({ "format": OF, "version": 1, "base_color": "#ff8000" }),
        )
        .unwrap();
        let image = json!({ "format": OF, "version": 1, "base_color": "#ff8000", "base_color_texture": "half.png" });
        put("image.json", image).unwrap();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([128, 128, 128, 255]))
            .save(folder.join("half.png"))
            .unwrap();
        assert_eq!(from_afar(&folder, "plain.json"), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(from_afar(&folder, "image.json"), Some(Color32::from_rgb(128, 64, 0)));
        assert_eq!(from_afar(&folder, "none.json"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_variant_shows_what_the_other_one_says() {
        let values = values(json!({ "based_on": "../art/stone.json", "metallic": 1 }));
        assert_eq!(values.whole["roughness"], 0.2);
        assert_eq!(values.whole["base_color_texture"], "art/stone.png");
        assert_eq!(values.whole["base_color"], "#ffffff");
        assert_eq!(values.base["metallic"], 0.0);
        let said = with(&values.said, &values.base, "", "roughness", &json!(0.9));
        let file = Values::write("mats/wet.json", &json!({ "version": 1 }), &said);
        assert_eq!(
            file,
            json!({ "format": OF, "version": 1, "based_on": "../art/stone.json", "metallic": 1, "roughness": 0.9 })
        );
        let said = with(&said, &values.base, "", "roughness", &json!(0.2));
        assert!(said["roughness"].is_null());
    }

    #[test]
    fn an_image_that_is_taken_away_gives_the_plain_values_back() {
        let values = values(json!({ "roughness_texture": "rough.png" }));
        assert_eq!(values.whole["roughness"], 1.0);
        let said = with(&values.said, &values.base, "", "roughness_texture", &Value::Null);
        assert_eq!(said, json!({}));
    }

    #[test]
    fn every_setting_of_a_material_is_somewhere_on_the_page() {
        let known: Vec<&str> = SECTIONS
            .iter()
            .flat_map(|(.., names, _)| names.iter().copied())
            .collect();
        let all = crate::stage::components();
        let mut catalog = crate::schema::Catalog::default();
        catalog.add(&all, false);
        let schema = catalog.file(OF).unwrap();
        for name in schema["properties"].as_object().unwrap().keys() {
            let elsewhere = ["format", "version", "based_on"].contains(&name.as_str());
            assert!(elsewhere || known.contains(&name.as_str()), "{name}");
        }
    }
}
