//! What a shader looks like: on a shape, on water with a shore, on a cloth,
//! on a sprite or over a small scene. It is drawn from a copy in memory of
//! the last code that worked, so what is being typed never breaks it.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use eframe::egui::{self, Ui};
use ponko::prelude::*;
use ponko::render::{ShaderKind, ShaderValues};
use serde_json::{Value, json};

use crate::document::{Document, Entity};
use crate::editor::Editor;
use crate::mood::LOOK;
use crate::stage::Stage;
use crate::theme::theme;
use crate::turntable::Turntable;
use crate::{index, live, studio};

/// The folder of the files that are only in memory.
const AWAY: &str = ".ponko-preview";

/// What a shader is shown on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum On {
    Shape(&'static str),
    /// A surface cut into many squares, with a shore around it.
    Water,
    /// The same upright, to wave.
    Cloth,
    Model(String),
    /// An image of the project, or a built-in one.
    Picture(String),
    /// The whole picture of a small scene.
    Scene,
}

impl On {
    /// What fits the shader best, by what it does.
    pub fn best(source: &str, kind: ShaderKind) -> Self {
        let code = super::without_comments(source);
        match kind {
            ShaderKind::Sprite => Self::Picture("shape:circle".into()),
            ShaderKind::Effect | ShaderKind::Effect2D | ShaderKind::Sky => Self::Scene,
            _ if ["scene_position", "scene_distance", "scene_color"]
                .iter()
                .any(|w| code.contains(w)) =>
            {
                Self::Water
            }
            _ if code.contains("fn vertex") => Self::Cloth,
            _ if code.contains("discard") => Self::Shape("shape:cube"),
            _ => Self::Shape("shape:sphere"),
        }
    }
}

/// How a material of this shader is drawn, by what the code does.
pub fn blend(source: &str) -> &'static str {
    let code: String = super::without_comments(source).split_whitespace().collect();
    let sees = ["scene_position(", "scene_distance(", "scene_color("]
        .iter()
        .any(|w| code.contains(w));
    if sees || code.contains(".alpha=") || code.contains(".alpha*=") {
        "transparent"
    } else {
        "opaque"
    }
}

fn moves(source: &str) -> bool {
    let code = super::without_comments(source);
    code.contains("frame.time") || code.contains(".time") || code.contains("elapsed_time")
}

/// The code that is shown, and as what.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub source: String,
    pub kind: ShaderKind,
}

#[derive(Default)]
pub struct Preview {
    table: Option<Result<Turntable, String>>,
    /// Chosen by somebody; what fits best otherwise.
    pub on: Option<On>,
    pub light: usize,
    pub paused: bool,
    /// What it draws now.
    pub shown: Option<Shown>,
    /// Images for those the shader declares.
    pub images: BTreeMap<String, String>,
    /// The values the material on the table has.
    values: Value,
    drawn: u64,
    /// An effect over the picture, once it is loaded.
    effect: Option<ScreenOf>,
}

enum ScreenOf {
    Solid(ponko::d3::ScreenEffect),
    Flat(ponko::d2::ScreenEffect),
    Sky,
}

/// The names of the files in memory for shader `name`.
fn file(name: &str, ending: &str) -> String {
    let mut key = DefaultHasher::new();
    name.hash(&mut key);
    format!("{AWAY}/{:x}{ending}", key.finish())
}

impl Preview {
    /// Whether it looks different a moment later.
    pub fn moves(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| moves(&s.source))
    }

    pub fn on(&self) -> On {
        let best = |s: &Shown| On::best(&s.source, s.kind);
        self.on
            .clone()
            .or_else(|| self.shown.as_ref().map(best))
            .unwrap_or(On::Shape("shape:sphere"))
    }

    /// Has it begin again on something else.
    pub fn start_over(&mut self) {
        self.table = None;
        self.effect = None;
    }

    /// Shows other code from now on.
    pub fn show(&mut self, editor: &Editor, name: &str, new: Shown) {
        if self.shown.as_ref() == Some(&new) {
            return;
        }
        let before = self.on();
        let same_kind = self.shown.as_ref().is_some_and(|s| s.kind == new.kind);
        let same_blend = self
            .shown
            .as_ref()
            .is_some_and(|s| blend(&s.source) == blend(&new.source));
        set(editor, &file(name, ".wgsl"), Some(new.source.clone()));
        self.shown = Some(new);
        self.values = Value::Null;
        if !same_kind || self.on() != before {
            self.start_over();
        } else if let Some(Ok(table)) = &mut self.table {
            if let Err(why) = table.stage.engine().reload_shader(&file(name, ".wgsl")) {
                self.table = Some(Err(why.message().to_string()));
            } else if !same_blend {
                self.start_over();
            }
        }
    }

    fn material(&self, values: &Value) -> Value {
        let source = self.shown.as_ref().map_or("", |s| s.source.as_str());
        let mut material = json!({
            "format": "ponko-material",
            "version": 1,
            "base_color": "#d9d9d9",
            "roughness": 0.5,
            "double_sided": self.on() == On::Cloth,
            "blend": blend(source),
            "params": values["params"],
            "shader_textures": values["images"],
        });
        if matches!(self.on(), On::Picture(_))
            && let Some(map) = material.as_object_mut()
        {
            map.retain(|key, _| ["format", "version", "params", "shader_textures"].contains(&key.as_str()));
        }
        material
    }

    fn set_table(&self, editor: &Editor, name: &str) -> Result<Turntable, String> {
        let gpu = editor.gpu.as_ref().ok_or("There is no graphics card to draw it")?;
        let project = editor.project.as_ref().ok_or("No project is open")?;
        let mut material = self.material(&self.values);
        material["shader"] = index::path_beside(&file(name, ".json"), &file(name, ".wgsl")).into();
        set(editor, &file(name, ".json"), Some(material.to_string()));
        for (mesh, upright) in [("water", false), ("cloth", true)] {
            let there = format!("{AWAY}/{mesh}.gltf");
            if !live::has(&project.file(&there)) {
                set(editor, &there, Some(squares(upright)));
            }
        }
        let stage = Stage::new(gpu, Some(&project.assets_folder()))?;
        let mut doc = Document::new();
        let on = self.on();
        let with = json!({ "file": file(name, ".json") });
        let model = |mesh: &str| json!({ "Transform3D": {}, "Model": { "mesh": mesh }, "ModelMaterial": with });
        let plain = |mesh: &str, at: [f32; 3], size: [f32; 3], color: &str| {
            json!({
                "Transform3D": { "position": at, "scale": size },
                "Model": { "mesh": mesh, "color": tint(color) },
            })
        };
        let mut things = match &on {
            On::Shape(mesh) => vec![model(mesh)],
            On::Model(mesh) => vec![model(mesh)],
            On::Water => vec![
                model(&format!("{AWAY}/water.gltf")),
                plain("shape:cube", [0.0, -1.3, 0.0], [6.0, 1.0, 6.0], "#cdb27f"),
                plain("shape:sphere", [-1.5, -0.55, -1.4], [3.4, 1.7, 3.0], "#d8bf8a"),
                plain("shape:sphere", [1.5, -0.45, 0.9], [1.1, 1.3, 1.0], "#8d8f94"),
            ],
            On::Cloth => vec![
                model(&format!("{AWAY}/cloth.gltf")),
                plain("shape:cylinder", [-1.55, -0.45, 0.0], [0.08, 3.0, 0.08], "#a08058"),
            ],
            On::Picture(image) => vec![json!({
                "Transform2D": {},
                "Sprite": { "texture": image },
                "SpriteMaterial": with,
            })],
            On::Scene if self.shown.as_ref().is_some_and(|s| s.kind == ShaderKind::Effect2D) => scene_2d(),
            On::Scene => vec![
                plain("shape:plane", [0.0, -0.5, 0.0], [9.0, 1.0, 9.0], "#7f9a6a"),
                plain("shape:cube", [-1.3, 0.0, 0.3], [1.0, 1.0, 1.0], "#c8563c"),
                plain("shape:sphere", [0.1, 0.0, -0.3], [1.0, 1.0, 1.0], "#e8c25a"),
                plain("shape:cone", [1.4, 0.25, 0.4], [1.0, 1.5, 1.0], "#4f86c6"),
            ],
        };
        let flat = things[0].get("Transform2D").is_some();
        doc.edit("Show", |tx| {
            for thing in things.drain(..) {
                tx.spawn(Entity::new(thing));
            }
        });
        let mut camera = studio::camera(!flat, matches!(on, On::Water | On::Scene));
        if on == On::Cloth {
            (camera.yaw, camera.pitch) = (0.35, -0.12);
        } else if on == On::Scene {
            camera.pitch = -0.3;
        }
        let away = match on {
            On::Water | On::Scene => 0.72,
            On::Cloth => 1.0,
            _ => 1.25,
        };
        let mut table = Turntable {
            stage,
            doc,
            camera,
            map: None,
            away,
            framed: false,
        };
        self.light_up(&mut table, flat);
        Ok(table)
    }

    fn light_up(&self, table: &mut Turntable, flat: bool) {
        let look = ponko::look::LevelLook::ready().nth(self.light).filter(|_| !flat);
        let look = look.map(|name| json!({ "based_on": name }));
        table.doc.edit("Light", |tx| tx.set_resource(LOOK, look));
    }

    pub fn set_light(&mut self, light: usize) {
        self.light = light;
        if let Some(Ok(mut table)) = self.table.take() {
            self.light_up(&mut table, false);
            self.table = Some(Ok(table));
        }
    }

    /// Draws it with `values`, which are the numbers and images by name.
    ///
    /// # Errors
    /// Says why nothing can be seen.
    pub fn ui(&mut self, ui: &mut Ui, editor: &Editor, name: &str, values: Value) -> Result<(), String> {
        let new = values != self.values;
        self.values = values;
        if self.drawn != editor.drawn || self.table.is_none() {
            self.drawn = editor.drawn;
            let camera = self
                .table
                .take()
                .and_then(Result::ok)
                .filter(|t| t.framed)
                .map(|t| t.camera);
            let mut table = self.set_table(editor, name);
            if let (Ok(table), Some(camera)) = (&mut table, camera) {
                (table.camera, table.framed) = (camera, true);
            }
            self.effect = None;
            self.table = Some(table);
        } else if new {
            let mut material = self.material(&self.values);
            material["shader"] = index::path_beside(&file(name, ".json"), &file(name, ".wgsl")).into();
            set(editor, &file(name, ".json"), Some(material.to_string()));
            if let Some(Ok(table)) = &mut self.table {
                table.stage.material_changed(&file(name, ".json"));
            }
        }
        let over = self.over_all(name, new);
        let still = self.paused || !self.moves();
        let table = match self.table.as_mut().ok_or("Nothing is there")? {
            Ok(table) => table,
            Err(why) => return Err(why.clone()),
        };
        over?;
        let seconds = if still { 0.0 } else { ui.input(|i| i.stable_dt).min(0.1) };
        table.ui(ui, theme(ui).field, seconds)
    }

    /// Puts an effect over the whole picture, or a sky behind it.
    fn over_all(&mut self, name: &str, new: bool) -> Result<(), String> {
        let (Some(shown), Some(Ok(table))) = (&self.shown, &mut self.table) else {
            return Ok(());
        };
        let over = matches!(shown.kind, ShaderKind::Effect | ShaderKind::Effect2D | ShaderKind::Sky);
        if !over || self.effect.is_some() && !new {
            return Ok(());
        }
        let ctx = table.stage.engine();
        let path = file(name, ".wgsl");
        let set: Vec<(String, ponko::assets::ParamValue)> = self.values["params"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let value = serde_json::from_value(p["value"].clone()).ok()?;
                Some((p["name"].as_str()?.to_string(), value))
            })
            .collect();
        let numbers = |values: &ShaderValues| {
            let known = set.iter().filter(|(name, _)| values.value(name).is_some());
            let known: Vec<_> = known.map(|(name, value)| (name.as_str(), *value)).collect();
            values.numbers(&known)
        };
        let mut images = [None; 2];
        for (to, image) in images
            .iter_mut()
            .zip(self.values["images"].as_array().into_iter().flatten())
        {
            let image = image.as_str().filter(|image| !image.is_empty());
            *to = image.and_then(|image| ctx.gfx.try_load_texture(image).ok());
        }
        let why = |e: ponko::error::Error| e.message().to_string();
        match shown.kind {
            ShaderKind::Effect => {
                let effect = ctx.gfx.try_load_effect(&path).map_err(why)?;
                let mut desc = ponko::render::MaterialDesc::default();
                desc.custom = numbers(ctx.gfx.shader_values(effect));
                desc.custom_textures = images;
                let entry = match &self.effect {
                    Some(ScreenOf::Solid(entry)) => *entry,
                    _ => ponko::d3::ScreenEffect::new(effect).with_material(ctx.gfx.create_material(desc)),
                };
                if let Some(material) = entry.material {
                    ctx.gfx.update_material(material, desc);
                }
                ctx.scene3d.passes.effects = vec![entry];
                self.effect = Some(ScreenOf::Solid(entry));
            }
            ShaderKind::Effect2D => {
                let effect = ctx.gfx.try_load_effect2d(&path).map_err(why)?;
                let mut entry = ponko::d2::ScreenEffect::new(effect);
                entry.params = numbers(ctx.gfx.shader_values(effect));
                entry.textures = images;
                ctx.gfx.post2d.effects = vec![entry];
                self.effect = Some(ScreenOf::Flat(entry));
            }
            ShaderKind::Sky => {
                let sky = ctx.gfx.try_load_sky_shader(&path).map_err(why)?;
                ctx.scene3d.sky.shader = Some(sky);
                self.effect = Some(ScreenOf::Sky);
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether something in it is still being loaded.
    pub fn is_busy(&self) -> bool {
        matches!(&self.table, Some(Ok(table)) if table.is_busy())
    }
}

/// Forgets the files in memory.
pub fn forget(editor: &Editor, name: &str) {
    for ending in [".wgsl", ".json"] {
        set(editor, &file(name, ending), None);
    }
}

fn set(editor: &Editor, name: &str, text: Option<String>) {
    let path: Option<PathBuf> = editor.project.as_ref().map(|p| p.file(name));
    if let Some(path) = path {
        live::set(&path, text);
    }
}

fn tint(hex: &str) -> Value {
    let [r, g, b, a] = crate::fields::color::parse(hex).unwrap_or([1.0; 4]);
    json!({ "r": r, "g": g, "b": b, "a": a })
}

/// Sprites on a ground, for an effect over a 2D game.
fn scene_2d() -> Vec<Value> {
    let mut z = 0.0;
    let mut one = |shape: &str, at: [f32; 2], size: [f32; 2], color: &str| {
        z += 1.0;
        json!({
            "Transform2D": { "position": at, "scale": [size[0] / 128.0, size[1] / 128.0] },
            "Sprite": { "texture": shape, "color": tint(color), "z": z },
        })
    };
    vec![
        one("shape:square", [0.0, 0.0], [640.0, 400.0], "#8fc3e0"),
        one("shape:circle", [190.0, -110.0], [90.0, 90.0], "#fff1b0"),
        one("shape:triangle", [-120.0, 40.0], [300.0, 220.0], "#5e7f8f"),
        one("shape:square", [0.0, 150.0], [640.0, 110.0], "#6f9a5a"),
        one("shape:square", [80.0, 62.0], [90.0, 90.0], "#c8563c"),
        one("shape:star", [-20.0, 0.0], [70.0, 70.0], "#ffd75e"),
    ]
}

/// A surface of 4 by 4 metres, or a cloth of 3 by 2, cut into squares: a
/// model as text, with the numbers in it.
fn squares(upright: bool) -> String {
    const CUTS: usize = 64;
    let (wide, high) = if upright { (3.0_f32, 1.9_f32) } else { (5.6, 5.6) };
    let mut bytes: Vec<u8> = Vec::new();
    let count = (CUTS + 1) * (CUTS + 1);
    let each = |bytes: &mut Vec<u8>, of: &dyn Fn(f32, f32) -> Vec<f32>| {
        let from = bytes.len();
        for row in 0..=CUTS {
            for column in 0..=CUTS {
                let (u, v) = (column as f32 / CUTS as f32, row as f32 / CUTS as f32);
                bytes.extend(of(u, v).into_iter().flat_map(f32::to_le_bytes));
            }
        }
        json!({ "buffer": 0, "byteOffset": from, "byteLength": bytes.len() - from })
    };
    let place = |u: f32, v: f32| {
        let (x, y) = ((u - 0.5) * wide, (v - 0.5) * high);
        if upright { vec![x, -y, 0.0] } else { vec![x, 0.0, y] }
    };
    let places = each(&mut bytes, &place);
    let normal = if upright { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let normals = each(&mut bytes, &|_, _| normal.to_vec());
    let uvs = each(&mut bytes, &|u, v| vec![u, v]);
    let from = bytes.len();
    for row in 0..CUTS {
        for column in 0..CUTS {
            let a = row * (CUTS + 1) + column;
            let (b, c, d) = (a + 1, a + CUTS + 1, a + CUTS + 2);
            for i in [a, c, b, b, c, d] {
                bytes.extend((i as u32).to_le_bytes());
            }
        }
    }
    let corners = json!({ "buffer": 0, "byteOffset": from, "byteLength": bytes.len() - from });
    let (low, top) = (
        place(0.0, if upright { 1.0 } else { 0.0 }),
        place(1.0, if upright { 0.0 } else { 1.0 }),
    );
    json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{
            "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
            "indices": 3,
        }] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3", "min": low, "max": top },
            { "bufferView": 1, "componentType": 5126, "count": count, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": count, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5125, "count": CUTS * CUTS * 6, "type": "SCALAR" },
        ],
        "bufferViews": [places, normals, uvs, corners],
        "buffers": [{
            "byteLength": bytes.len(),
            "uri": format!("data:application/octet-stream;base64,{}", base64(&bytes)),
        }],
    })
    .to_string()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let all = three
            .iter()
            .enumerate()
            .fold(0_u32, |all, (i, b)| all | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= three.len() {
                out.push(char::from(LETTERS[(all >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The spinner's place while nothing was drawn yet.
pub fn waiting(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    let spin = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0));
    let color = theme(ui).accent;
    ui.put(spin, egui::Spinner::new().size(22.0).color(color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_ready_shader_is_shown_on_what_it_is_for() {
        let on = |source: &str| On::best(source, super::super::kind_of(source).unwrap());
        assert_eq!(on(include_str!("ready/water.wgsl")), On::Water);
        assert_eq!(on(include_str!("ready/flag.wgsl")), On::Cloth);
        assert_eq!(on(include_str!("ready/dissolve.wgsl")), On::Shape("shape:sphere"));
        assert_eq!(on(include_str!("ready/screen.wgsl")), On::Scene);
        assert_eq!(blend(include_str!("ready/hologram.wgsl")), "transparent");
        assert_eq!(blend(include_str!("ready/dissolve.wgsl")), "opaque");
    }

    #[test]
    fn bytes_are_written_as_letters() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
