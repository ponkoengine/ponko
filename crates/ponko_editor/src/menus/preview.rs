//! A menu as the game draws it: the engine with nothing but the menu in it,
//! in one of the editor's textures. It reads the files as they are being
//! changed, and draws anew only when something did.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use eframe::egui::{self, Color32, Rect, pos2};
use egui_wgpu::wgpu;
use ponko::actions::InputEvent;
use ponko::assets::AssetSource;
use ponko::embed::Embedded;
use ponko::input::{Key, MouseButton};
use ponko::locale::{StringTable, Strings};
use ponko::prelude::{Color, Game};
use ponko::ui::{ScreenMode, UiDevice, UiDirection, UiFile, UiFlawKind, UiId, UiLimits, UiPose, UiRow, UiVar};
use ponko::window::SafeInsets;
use serde_json::{Map, Value};

use super::tree::{self, Path};
use super::{file_from, kinds};
use crate::editor::Editor;
use crate::editors::controls;
use crate::project::Project;
use crate::stage::{Folder, Gpu};
use crate::{live, manifest};

/// Frames drawn after a change: colours and places glide to where they go.
const SETTLES: u32 = 6;
/// No side of the picture has more pixels than this.
const LARGEST: f32 = 4096.0;
/// How the parts of a widget are shown, one after the other.
const POSES: [Option<UiPose>; 5] = [
    None,
    Some(UiPose::Hovered),
    Some(UiPose::Pressed),
    Some(UiPose::Focused),
    Some(UiPose::Disabled),
];

/// What is shown, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub file: String,
    /// The size of the game's window, and how many pixels a point of it has.
    pub size: [f32; 2],
    pub scale: f32,
    pub theme: Option<String>,
    /// The code of a language, or of a test, such as `Strings::PSEUDO`.
    pub language: String,
    /// Nodes as if the pointer were over them, and the like.
    pub poses: Vec<(Path, UiPose)>,
    /// The parts of the first widget, such as the rows of a list, each as in
    /// another state: as usual, then as the poses are, then chosen.
    pub parts: bool,
    /// Whether it is wanted what the nodes are drawn with.
    pub seen: bool,
    /// What is behind the menu.
    pub behind: Color32,
    /// A phone or tablet, and what its corners and camera cover: top, right,
    /// bottom, left.
    pub touch: bool,
    /// Whether it is used with a controller.
    pub controller: bool,
    pub insets: [f32; 4],
    /// How large the player wants the text.
    pub text: f32,
    pub amount: Amount,
    /// Whether the way of a controller through it is wanted.
    pub route: bool,
}

impl Look {
    pub fn new(file: &str, size: [f32; 2]) -> Self {
        Self {
            file: file.to_string(),
            size,
            scale: 1.0,
            theme: None,
            language: String::new(),
            poses: Vec::new(),
            parts: false,
            seen: false,
            behind: Color32::from_rgb(0x2b, 0x30, 0x3a),
            touch: false,
            controller: false,
            insets: [0.0; 4],
            text: 1.0,
            amount: Amount::Set,
            route: false,
        }
    }
}

/// The values it is shown with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Amount {
    /// The examples as they are.
    #[default]
    Set,
    /// As long and as large as they get.
    Most,
    /// Nothing: 0, no name, no rows.
    Least,
}

/// What a player would stumble over.
#[derive(Debug, Clone, PartialEq)]
pub struct Flaw {
    /// The node of this file that it is, or that it is in.
    pub path: Path,
    pub kind: UiFlawKind,
    pub what: String,
}

/// The way of a controller through a menu.
#[derive(Debug, Clone, Default)]
pub struct Route {
    pub controls: Vec<Control>,
    pub ways: Vec<Way>,
    /// Which of the controls has the focus first.
    pub first: Option<usize>,
}

/// Something that can have the focus.
#[derive(Debug, Clone)]
pub struct Control {
    /// Its node, unless it is in a part or in the row of a list.
    pub path: Option<Path>,
    /// What the file can call it.
    pub name: Option<String>,
    pub rect: Rect,
    pub reached: bool,
}

/// Where an arrow key leads: from one control to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    pub from: usize,
    pub to: usize,
    pub direction: UiDirection,
    /// The file says so.
    pub set: bool,
}

/// A node on the screen, in points of the game's window.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub path: Path,
    pub id: UiId,
    pub rect: Rect,
    /// The room in it for what it holds.
    pub room: Rect,
}

/// What a node is drawn with, in the state it is shown in.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub background: Color32,
    pub color: Color32,
    pub border: Color32,
    pub border_width: f32,
    pub accent: Color32,
    pub text_size: f32,
    /// The styles that are asked for a value, one after the other.
    pub order: Vec<String>,
}

pub struct Preview {
    game: Embedded,
    gpu: Gpu,
    texture: Option<egui::TextureId>,
    look: Look,
    screen: Option<UiId>,
    /// How it is opened; as a HUD without one.
    mode: Option<ScreenMode>,
    /// All files that were ever a part of it, and what was in them.
    texts: BTreeMap<String, u64>,
    /// The changes of the editor's files and the project's it has seen.
    known: (u64, u64),
    /// The texts and the language it has.
    speaks: (u64, String),
    /// The file of actions it has.
    bound: u64,
    /// Of images and the like.
    drawn: u64,
    /// Frames still to draw although nothing changes.
    frames: u32,
    /// The nodes, those around others first.
    pub placed: Vec<Placed>,
    pub seen: Arc<BTreeMap<Path, Seen>>,
    /// The same of the parts of the first widget, and where they are.
    pub parts: Vec<(Rect, Seen)>,
    pub problems: Vec<String>,
    pub flaws: Vec<Flaw>,
    pub route: Route,
    /// The colours that the theme names.
    pub colors: Vec<(String, Color32)>,
    /// The player presses things in it.
    pub tried: bool,
    /// What was pressed while it is tried.
    pub said: Option<String>,
    actions: Vec<String>,
    /// What the colours of the theme are called.
    names: Vec<String>,
}

impl Preview {
    pub fn new(editor: &Editor, look: Look) -> Result<Self, String> {
        let gpu = editor.gpu.as_ref().ok_or("There is no graphics card to draw it")?;
        let project = editor.project.as_ref().ok_or("No project is open")?;
        let filter = if manifest::sharp_pixels(&project.root) {
            ponko::prelude::TextureFilter::Nearest
        } else {
            ponko::prelude::TextureFilter::Linear
        };
        let mut game = Game::new("Menu", 64, 64)
            .hot_reload(false)
            .default_texture_filter(filter)
            .embed(&gpu.engine, 64, 64)
            .map_err(|e| e.to_string())?;
        let ctx = game.ctx();
        let folder = Folder(project.assets_folder());
        if [Strings::PSEUDO, Strings::PSEUDO_RTL].contains(&look.language.as_str()) {
            ctx.assets.add_background_source(Tested(folder, look.language.clone()));
        } else {
            ctx.assets.add_background_source(folder);
        }
        let mut preview = Self {
            game,
            gpu: gpu.clone(),
            texture: None,
            look: Look::new("", [0.0; 2]),
            screen: None,
            mode: None,
            texts: BTreeMap::new(),
            known: (editor.sheets.changes, project.revision),
            speaks: (u64::MAX, String::new()),
            bound: 0,
            drawn: editor.drawn,
            frames: 0,
            placed: Vec::new(),
            seen: Arc::default(),
            parts: Vec::new(),
            problems: Vec::new(),
            flaws: Vec::new(),
            route: Route::default(),
            colors: Vec::new(),
            tried: false,
            said: None,
            actions: Vec::new(),
            names: Vec::new(),
        };
        preview.set(project, look);
        preview.speak(editor);
        preview.bind(editor, project);
        Ok(preview)
    }

    /// Gives the game the project's actions: texts show their buttons.
    fn bind(&mut self, editor: &Editor, project: &Project) {
        let text = controls::file_of(editor).and_then(|file| read(project, &file));
        let now = hash(&text);
        if std::mem::replace(&mut self.bound, now) == now {
            return;
        }
        let json = text.and_then(|text| serde_json::from_str(&text).ok());
        if let Some(Ok(map)) = json.as_ref().map(controls::read) {
            self.game.ctx().input.set_actions(map);
            self.frames = SETTLES;
        }
    }

    pub fn texture(&self) -> Option<egui::TextureId> {
        self.texture
    }

    /// Whether it is still being drawn.
    pub fn is_busy(&self) -> bool {
        self.frames > 0
    }

    /// Whether images it may show changed since it was made.
    pub fn is_old(&self, editor: &Editor) -> bool {
        self.drawn != editor.drawn
    }

    /// Gives the game the texts of the project, and has it speak the language.
    fn speak(&mut self, editor: &Editor) {
        let now = (editor.texts.book.version, self.look.language.clone());
        if self.speaks == now {
            return;
        }
        let (mut strings, font) = editor.texts.strings(&now.1);
        let ctx = self.game.ctx();
        if let Some(font) = font.and_then(|name| ctx.gfx.try_load_font(name).ok()) {
            strings.set_font(&now.1, font);
        }
        ctx.world.insert_resource(strings);
        self.speaks = now;
        self.frames = SETTLES;
    }

    /// Shows `look`.
    fn set(&mut self, project: &Project, look: Look) {
        if look == self.look {
            return;
        }
        let was = std::mem::replace(&mut self.look, look);
        let look = self.look.clone();
        if (was.size, was.scale) != (look.size, look.scale) {
            let most = LARGEST / look.size[0].max(look.size[1]).max(1.0);
            let scale = look.scale.clamp(0.25, most.max(0.25));
            let [w, h] = look.size.map(|n| (n * scale).round().max(1.0) as u32);
            self.game.resize(w, h, scale);
        }
        let ctx = self.game.ctx();
        ctx.input.set_touch_device(look.touch);
        ctx.ui.set_device(match look {
            _ if look.controller => UiDevice::Controller,
            _ if look.touch => UiDevice::Touch,
            _ => UiDevice::Pointer,
        });
        let [top, right, bottom, left] = look.insets;
        ctx.window.feed_safe_insets(SafeInsets::new(top, right, bottom, left));
        ctx.ui.set_scale(look.text);
        if was.theme != look.theme
            && let Some(theme) = &look.theme
        {
            ctx.ui.load_theme(theme);
            self.texts.insert(theme.clone(), hash(&read(project, theme)));
        }
        if was.file != look.file {
            self.open(project);
        } else if was.amount != look.amount {
            self.give(project);
        }
        self.pose();
        self.frames = SETTLES;
    }

    /// Opens the menu, or opens it anew.
    fn open(&mut self, project: &Project) {
        let file = self.look.file.clone();
        let json = json(project, &file);
        let ui = &mut self.game.ctx().ui;
        if let Some(screen) = self.screen.take() {
            ui.close(screen);
            ui.remove(screen);
        }
        self.mode = mode_of(&json);
        let screen = match self.mode {
            None => ui.open_hud(&file),
            Some(mode) => ui.open(&file, mode),
        };
        self.screen = Some(screen);
        self.give(project);
    }

    /// Gives the menu the values it is shown with.
    fn give(&mut self, project: &Project) {
        let file = self.look.file.clone();
        let values = Values::of(project, &file, self.look.amount);
        for file in &values.files {
            let text = read(project, file);
            self.texts.entry(file.clone()).or_insert_with(|| hash(&text));
        }
        self.actions = values.actions;
        self.names = WORDS.iter().map(ToString::to_string).collect();
        let own = json(project, &file)["theme"]
            .as_str()
            .map(|theme| file_from(&file, theme));
        for theme in self.look.theme.iter().chain(&own) {
            let theme = json(project, theme);
            let more = theme["colors"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, _)| name.clone());
            let more: Vec<String> = more.filter(|name| !self.names.contains(name)).collect();
            self.names.extend(more);
        }
        let Some(screen) = self.screen else { return };
        let ui = &mut self.game.ctx().ui;
        for (name, value) in &values.set {
            if let Some(value) = var(value) {
                ui.set(screen, name, value);
            }
        }
        for (name, rows) in &values.lists {
            ui.fill(screen, name, rows, give);
        }
        self.problems = ui.file_problems(&file).to_vec();
    }

    fn pose(&mut self) {
        let ids: Vec<(Path, UiId)> = self.nodes();
        let poses = self.look.poses.clone();
        let ui = &mut self.game.ctx().ui;
        for (path, id) in ids {
            let state = poses.iter().find(|(of, _)| *of == path).map(|(_, state)| *state);
            ui.show_state(id, state);
        }
        self.pose_parts();
    }

    /// The parts of the first widget: what is chosen from is opened, once it
    /// has its place.
    fn pose_parts(&mut self) -> Vec<UiId> {
        if !self.look.parts {
            return Vec::new();
        }
        let first = self.nodes().into_iter().find(|(path, _)| *path == [0, 0]);
        let Some((_, first)) = first else { return Vec::new() };
        let ui = &mut self.game.ctx().ui;
        ui.open_dropdown(first);
        let parts = ui.parts(first);
        for (i, part) in parts.iter().enumerate() {
            ui.show_state(*part, POSES.get(i).copied().flatten());
        }
        parts
    }

    fn nodes(&mut self) -> Vec<(Path, UiId)> {
        let Some(screen) = self.screen else {
            return Vec::new();
        };
        let ui = &self.game.ctx().ui;
        ui.file_nodes(screen).map(|n| (n.at, n.id)).collect()
    }

    /// Reads the files anew that changed.
    fn follow(&mut self, editor: &Editor, project: &Project) {
        let now = (editor.sheets.changes, project.revision);
        if now == self.known {
            return;
        }
        self.known = now;
        self.bind(editor, project);
        let mut changed = false;
        for (file, was) in &mut self.texts {
            let text = read(project, file);
            let now = hash(&text);
            if now == *was {
                continue;
            }
            *was = now;
            changed = true;
            // What is wrong in it is among the problems.
            let _ = self.game.ctx().ui.read_file_again(file);
        }
        if changed {
            let file = self.look.file.clone();
            if mode_of(&json(project, &file)) == self.mode {
                self.give(project);
            } else {
                self.open(project);
            }
            self.pose();
            self.frames = SETTLES;
        }
    }

    /// Brings the picture up to date: it is that of `look` then, with all
    /// changes in it.
    pub fn show(&mut self, editor: &Editor, look: Look) {
        let Some(project) = editor.project.as_ref() else { return };
        self.follow(editor, project);
        self.set(project, look);
        self.speak(editor);
        if self.tried {
            self.frames = self.frames.max(1);
        }
        // Pictures and fonts come when they are read.
        if self.texture.is_none() {
            self.frames = self.frames.max(SETTLES);
        }
        if self.frames > 0 {
            self.frames -= 1;
            let seconds = if self.tried {
                editor.ctx.input(|i| i.stable_dt).min(0.1)
            } else {
                0.1
            };
            self.draw(seconds);
            editor.ctx.request_repaint();
        }
    }

    fn draw(&mut self, seconds: f32) {
        let back = self.look.behind;
        let ctx = self.game.ctx();
        ctx.gfx.clear(color(back));
        self.game.frame(seconds);
        let nodes = self.nodes();
        let parts = self.pose_parts();
        let ui = &self.game.ctx().ui;
        let named = self.names.iter().filter_map(|name| {
            let color = ui.theme_color(name)?;
            Some((name.clone(), egui_color(color)))
        });
        self.colors = named.collect();
        let place = |rect: Option<ponko::camera::Rect>| {
            let rect = rect.unwrap_or_default();
            Rect::from_min_max(pos2(rect.min.x, rect.min.y), pos2(rect.max.x, rect.max.y))
        };
        if self.look.seen {
            let seen_as = |id: UiId| {
                let (shown, paint) = (ui.shown_as(id)?, ui.paint(id)?);
                Some(Seen {
                    background: egui_color(shown.background),
                    color: egui_color(shown.color),
                    border: egui_color(shown.border),
                    border_width: shown.border_width,
                    accent: egui_color(paint.accent),
                    text_size: paint.font_size,
                    order: ui.style_order(id).into_iter().map(str::to_string).collect(),
                })
            };
            let seen = nodes
                .iter()
                .filter_map(|(path, id)| Some((path.clone(), seen_as(*id)?)));
            self.seen = Arc::new(seen.collect());
            let parts = parts
                .into_iter()
                .filter_map(|id| Some((place(ui.rect(id)), seen_as(id)?)));
            self.parts = parts.collect();
        }
        self.placed = nodes
            .into_iter()
            // What isn't shown has no place to point at.
            .filter(|(_, id)| ui.is_shown(*id))
            .map(|(path, id)| Placed {
                rect: place(ui.rect(id)),
                room: place(ui.inner_rect(id)),
                path,
                id,
            })
            .collect();
        if self.tried {
            self.listen();
        } else if self.frames == 0 {
            self.look_over();
        }
        let Some(view) = self.game.view() else { return };
        let mut renderer = self.gpu.renderer.write();
        let filter = wgpu::FilterMode::Linear;
        match self.texture {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(&self.gpu.device, &view, filter, id),
            None => self.texture = Some(renderer.register_native_texture(&self.gpu.device, &view, filter)),
        }
    }

    /// Finds what is wrong on this screen, and the ways of a controller.
    fn look_over(&mut self) {
        let Some(screen) = self.screen else { return };
        let route = self.look.route;
        let mut limits = if self.look.touch {
            UiLimits::touch()
        } else {
            UiLimits::default()
        };
        limits.controller |= route;
        let ui = &self.game.ctx().ui;
        let own = |id: UiId| self.placed.iter().find(|p| p.id == id).map(|p| p.path.clone());
        let around = |id: UiId| std::iter::successors(Some(id), |id| ui.parent(*id)).find_map(own);
        let flaws = ui.check(screen, &limits);
        let missed = |id: UiId| {
            let kind = UiFlawKind::Unreachable;
            flaws.iter().any(|f| f.id == id && f.kind == kind)
        };
        self.route = Route::default();
        if route {
            let all: Vec<UiId> = ui.focus_order(screen).collect();
            let at = |id: UiId| all.iter().position(|one| *one == id);
            self.route.first = ui.first_focus(screen).and_then(at);
            for (from, &id) in all.iter().enumerate() {
                let rect = ui.rect(id).unwrap_or_default();
                let name = ui.name(id).filter(|name| !name.is_empty() && !name.starts_with('#'));
                let path = own(id);
                self.route.controls.push(Control {
                    // What is in the row of a list has names of its own.
                    name: name.filter(|n| path.is_some() || n.contains('/')).map(Into::into),
                    path,
                    rect: Rect::from_min_max(pos2(rect.min.x, rect.min.y), pos2(rect.max.x, rect.max.y)),
                    reached: !missed(id),
                });
                for direction in WAYS {
                    let to = ui.focus_after(id, direction).and_then(at);
                    let set = ui.neighbor(id, direction).is_some();
                    self.route.ways.extend(to.map(|to| Way {
                        from,
                        to,
                        direction,
                        set,
                    }));
                }
            }
        }
        // One line for all rows of a list that say the same.
        let mut all: Vec<Flaw> = Vec::new();
        for flaw in &flaws {
            let Some(path) = around(flaw.id) else { continue };
            if own(flaw.id).is_none() && all.iter().any(|f| f.path == path && f.kind == flaw.kind) {
                continue;
            }
            all.push(Flaw {
                path,
                kind: flaw.kind,
                what: flaw.what.clone(),
            });
        }
        self.flaws = all;
    }

    // Trying it ---------------------------------------------------------

    /// Hears which action the player set off, and opens a menu again that
    /// closed itself.
    fn listen(&mut self) {
        let Some(screen) = self.screen else { return };
        let ui = &mut self.game.ctx().ui;
        let pressed = self.actions.iter().find(|name| ui.action(screen, name));
        if let Some(name) = pressed {
            self.said = Some(format!("The game hears \u{201c}{name}\u{201d}"));
        }
        if !ui.is_shown(screen) {
            self.said = Some("The menu closed".into());
            self.look.file.clear();
        }
    }

    /// Lets the player begin, or puts everything back as it was.
    pub fn try_it(&mut self, on: bool) {
        self.tried = on;
        self.said = None;
        // Opened anew, with the values it had.
        self.look.file.clear();
    }

    /// Gives the game what the mouse and the keys did; `at` in its window.
    pub fn feed(&mut self, ui: &egui::Ui, at: Option<egui::Pos2>) {
        let input = &mut self.game.ctx().input;
        if let Some(at) = at {
            input.feed(InputEvent::MouseMove(ponko::prelude::vec2(at.x, at.y)));
        }
        let mut typed = String::new();
        ui.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed,
                        ..
                    } if at.is_some() || !pressed => input.feed(InputEvent::Mouse(MouseButton::Left, *pressed)),
                    egui::Event::MouseWheel { delta, .. } if at.is_some() => {
                        input.feed(InputEvent::MouseWheel(ponko::prelude::vec2(delta.x, delta.y)));
                    }
                    egui::Event::Key { key, pressed, .. } => {
                        if let Some(key) = key_of(*key) {
                            input.feed(InputEvent::Key(key, *pressed));
                        }
                    }
                    egui::Event::Text(text) => typed.push_str(text),
                    _ => {}
                }
            }
        });
        if !typed.is_empty() {
            input.feed_text(&typed);
        }
    }
}

/// The project's files for a test of its languages: what menus say without
/// the tables of texts is longer there too, as it will be once they are
/// translated.
struct Tested(Folder, String);

impl AssetSource for Tested {
    fn id(&self) -> &str {
        self.0.id()
    }

    fn contains(&self, name: &str) -> bool {
        self.0.contains(name)
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, ponko::error::Error> {
        let bytes = self.0.read(name)?;
        if !name.ends_with(".json") {
            return Ok(bytes);
        }
        Ok(match serde_json::from_slice::<Value>(&bytes) {
            Ok(mut json) if json["format"] == super::FORMAT => {
                test(&self.1, &mut json);
                json.to_string().into_bytes()
            }
            _ => bytes,
        })
    }
}

/// Has the menu `json` say everything as test `language` does.
fn test(language: &str, json: &mut Value) {
    let mut paths = Vec::new();
    tree::each(json, &mut |path, _| paths.push(path.to_vec()));
    for path in paths {
        let mut texts = Vec::new();
        let Some(node) = tree::node_mut(json, &path).and_then(Value::as_object_mut) else {
            continue;
        };
        for (key, value) in node {
            let said = matches!(key.as_str(), "text" | "placeholder" | "tooltip" | "items" | "headers");
            match value {
                Value::String(text) if said => texts.push(text),
                Value::Array(all) if said => texts.extend(all.iter_mut().filter_map(|text| match text {
                    Value::String(text) => Some(text),
                    _ => None,
                })),
                _ => {}
            }
        }
        for text in texts.drain(..) {
            // The engine's own way to do it.
            let mut table = StringTable::new("en");
            table.set("text", text);
            let mut strings = Strings::default();
            strings.insert(table);
            strings.set_language(language);
            *text = strings.get("text").to_string();
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(id) = self.texture {
            self.gpu.renderer.write().free_texture(&id);
        }
    }
}

/// The keys that do something in a menu.
fn key_of(key: egui::Key) -> Option<Key> {
    use egui::Key as K;
    Some(match key {
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::Enter => Key::Enter,
        K::Space => Key::Space,
        K::Tab => Key::Tab,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        _ => return None,
    })
}

pub const WAYS: [UiDirection; 4] = [
    UiDirection::Up,
    UiDirection::Down,
    UiDirection::Left,
    UiDirection::Right,
];

/// The colours that every theme has.
pub const WORDS: [&str; 9] = [
    "panel", "control", "hover", "pressed", "disabled", "accent", "border", "text", "title",
];

fn egui_color(color: Color) -> Color32 {
    let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn color(color: Color32) -> Color {
    let [r, g, b, _] = color.to_array().map(|c| f32::from(c) / 255.0);
    Color::rgb(r, g, b)
}

fn hash(text: &Option<String>) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// File `name` of the assets as it is, or is about to be.
pub fn read(project: &Project, name: &str) -> Option<String> {
    String::from_utf8(live::read(&project.file(name)).ok()?).ok()
}

pub fn json(project: &Project, name: &str) -> Value {
    let text = read(project, name);
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// How a game would open the menu: a box stands before what it stops.
fn mode_of(json: &Value) -> Option<ScreenMode> {
    let boxed = tree::kind(&json["root"]) == "panel";
    let mode = if boxed { ScreenMode::Modal } else { ScreenMode::Modeless };
    (!is_hud(json)).then_some(mode)
}

/// Whether a menu only shows things: it lies over the game, which goes on.
pub fn is_hud(json: &Value) -> bool {
    let mut acts = false;
    tree::each(json, &mut |_, node| {
        acts |= kinds::acts(tree::kind(node));
        // What is in a part is not looked for: a card of a shop acts.
        acts |= tree::kind(node) == "part";
    });
    !acts && tree::kind(&json["root"]) != "panel"
}

fn var(value: &Value) -> Option<UiVar<'static>> {
    Some(match value {
        Value::Bool(on) => (*on).into(),
        Value::Number(n) => match n.as_i64() {
            Some(n) => n.into(),
            None => n.as_f64()?.into(),
        },
        Value::String(text) => text.clone().into(),
        _ => return None,
    })
}

/// Gives a row of a list its values, those of a list in it too.
fn give(values: &Row, row: &mut UiRow) {
    for (name, value) in values {
        if let Value::Array(rows) = value {
            let rows = rows.iter().filter_map(Value::as_object);
            row.fill(name, rows, |values, row| give(values, row));
        } else if let Some(value) = var(value) {
            row.set(name, value);
        }
    }
}

/// The values of one row, by name.
type Row = Map<String, Value>;

/// The values a menu is shown with: those under `examples` in its files, and
/// guesses for the rest.
#[derive(Debug, Default)]
pub struct Values {
    pub set: BTreeMap<String, Value>,
    pub lists: BTreeMap<String, Vec<Row>>,
    /// The files it is made of.
    pub files: BTreeSet<String>,
    pub actions: Vec<String>,
}

impl Values {
    pub fn of(project: &Project, file: &str, amount: Amount) -> Self {
        let mut values = Self::default();
        values.add(&|name| json(project, name), file, "", amount, 0);
        values
    }

    /// Adds what `file` wants, each name after `prefix`.
    fn add(&mut self, read: &dyn Fn(&str) -> Value, file: &str, prefix: &str, amount: Amount, deep: u32) {
        let json = read(file);
        self.files.insert(file.to_string());
        if deep > 8 {
            return;
        }
        if let Some(theme) = json["theme"].as_str() {
            self.files.insert(file_from(file, theme));
        }
        let examples = &json["examples"];
        for (name, guess) in wanted(&json) {
            let given = examples.get(&name).filter(|value| var(value).is_some());
            let mut value = given.cloned().unwrap_or(guess);
            value = amount.of(value);
            self.set.entry(format!("{prefix}{name}")).or_insert(value);
        }
        if let Ok(read) = UiFile::parse(&json.to_string()) {
            let actions = read.names().actions.into_iter();
            self.actions.extend(actions.map(|name| format!("{prefix}{name}")));
        }
        let mut more = Vec::new();
        tree::each(&json, &mut |_, node| {
            let name = node["name"].as_str();
            match tree::kind(node) {
                "part" => {
                    let Some(part) = node["file"].as_str() else { return };
                    // What it is given comes from the node, not from us.
                    let set: Vec<String> = node["set"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(k, _)| k.clone())
                        .collect();
                    let within = name.map_or_else(|| prefix.to_string(), |name| format!("{prefix}{name}/"));
                    more.push((file_from(file, part), within, set));
                }
                "list" => {
                    let (Some(row), Some(name)) = (node["row"].as_str(), name) else {
                        return;
                    };
                    let row = file_from(file, row);
                    let rows = rows(read, &row, &examples[name], amount, deep);
                    self.files.extend(files(read, &row, 0));
                    self.lists.insert(format!("{prefix}{name}"), rows);
                }
                _ => {}
            }
        });
        for (part, within, set) in more {
            let mut inner = Self::default();
            inner.add(read, &part, &within, amount, deep + 1);
            self.files.extend(inner.files);
            self.actions.extend(inner.actions);
            self.lists.extend(inner.lists);
            for (name, value) in inner.set {
                let own = name.strip_prefix(&within).unwrap_or(&name);
                if !set.iter().any(|set| set == own) {
                    self.set.entry(name).or_insert(value);
                }
            }
        }
    }
}

/// `file` and all it is made of.
fn files(read: &dyn Fn(&str) -> Value, file: &str, deep: u32) -> Vec<String> {
    let mut all = vec![file.to_string()];
    if deep < 8 {
        tree::each(&read(file), &mut |_, node| {
            let named = ["file", "row"].iter().find_map(|key| node[*key].as_str());
            if matches!(tree::kind(node), "part" | "list")
                && let Some(name) = named
            {
                all.extend(files(read, &file_from(file, name), deep + 1));
            }
        });
    }
    all
}

/// How many rows a list in a row of another one has at most.
const MOST_INSIDE: usize = 20;

/// The rows a list is shown with: those that the menu gives as examples, or
/// a few with those of the file of a row.
fn rows(read: &dyn Fn(&str) -> Value, row: &str, given: &Value, amount: Amount, deep: u32) -> Vec<Row> {
    let mut inner = Values::default();
    // Lists in lists in lists would be very many rows.
    if deep <= 2 {
        inner.add(read, row, "", amount, deep + 1);
    }
    let mut own: Row = inner.set.into_iter().collect();
    for (name, rows) in inner.lists {
        let rows = rows.into_iter().take(MOST_INSIDE).map(Value::Object);
        own.insert(name, rows.collect());
    }
    let with = |more: &Value| {
        let mut row = own.clone();
        for (name, value) in more.as_object().into_iter().flatten() {
            let value = amount.of(value.clone());
            row.insert(name.clone(), value);
        }
        row
    };
    let mut rows: Vec<Row> = match given {
        Value::Array(rows) => rows.iter().map(with).collect(),
        // How many of them.
        Value::Number(n) => vec![own; n.as_u64().unwrap_or(5).min(500) as usize],
        _ => vec![own; 5],
    };
    match amount {
        Amount::Set => {}
        Amount::Least => rows.clear(),
        Amount::Most => {
            if let Some(first) = rows.first().cloned() {
                rows.resize(rows.len().max(500), first);
            }
        }
    }
    rows
}

/// The values that `json` itself names, with a guess for each.
pub fn wanted(json: &Value) -> Vec<(String, Value)> {
    let mut all: Vec<(String, Value)> = Vec::new();
    tree::each(json, &mut |_, node| {
        let kind = tree::kind(node);
        for (key, value) in node.as_object().into_iter().flatten() {
            let Some(text) = value.as_str() else { continue };
            for (name, whole) in names_in(text) {
                let guess = match key.as_str() {
                    _ if !whole => name.clone().into(),
                    "shown" | "enabled" => true.into(),
                    "selected" => 0.into(),
                    "color" | "background" | "hover" | "pressed" | "disabled" | "accent" | "border" => "accent".into(),
                    "texture" => "shape:circle".into(),
                    "value" => match kind {
                        "toggle" => true.into(),
                        "number_field" => 5.into(),
                        "color_picker" | "color_button" => "accent".into(),
                        _ => 0.6.into(),
                    },
                    _ => name.clone().into(),
                };
                match all.iter_mut().find(|(known, _)| *known == name) {
                    // A number that is also in a text stays a number.
                    Some((_, value)) if value.as_str() == Some(name.as_str()) => *value = guess,
                    Some(_) => {}
                    None => all.push((name, guess)),
                }
            }
        }
    });
    all
}

/// The names in `{name}` and `{name:1}`, and whether one is all of the text.
fn names_in(text: &str) -> Vec<(String, bool)> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        let inner = &rest[at + 1..];
        if let Some(after) = inner.strip_prefix('{') {
            rest = after;
            continue;
        }
        let Some(end) = inner.find('}') else { break };
        let name = inner[..end].split(':').next().unwrap_or("").trim();
        if !name.is_empty() {
            names.push((name.to_string(), end + 2 == text.len()));
        }
        rest = &inner[end + 1..];
    }
    names
}

impl Amount {
    /// `value` in this amount.
    fn of(self, value: Value) -> Value {
        match (self, value) {
            (Self::Most, value) => most(&value),
            (Self::Least, Value::Number(_)) => 0.into(),
            (Self::Least, Value::String(text)) if !is_word(&text) => "".into(),
            (_, value) => value,
        }
    }
}

/// A colour, a file or the like, and nothing that is read.
fn is_word(text: &str) -> bool {
    text.starts_with('#') || text.contains(['/', ':']) || text == "accent"
}

/// `value` as long, or as large, as it may get in a game.
fn most(value: &Value) -> Value {
    match value {
        Value::Number(n) if n.is_i64() || n.is_u64() => 9_999_999.into(),
        Value::Number(_) => 1.0.into(),
        // Colours, files and choices stay.
        Value::String(text) if is_word(text) => value.clone(),
        Value::String(text) => {
            let long = format!("{text} Wolfeschlegelsteinhausenbergerdorff {text}");
            long.into()
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn files(name: &str) -> Value {
        match name {
            "ui/shop.json" => {
                json!({ "format": "ponko-ui", "version": 1, "examples": { "coins": 60, "goods": [{ "title": "Rope", "sizes": [{ "size": "S" }] }, {}] }, "root": {
                "kind": "column", "children": [
                    { "kind": "label", "text": "{coins} coins, {who}", "shown": "{open}" },
                    { "kind": "part", "file": "./price.json", "set": { "price": 3 } },
                    { "kind": "part", "file": "ui/price.json", "name": "best" },
                    { "kind": "list", "name": "goods", "row": "./card.json" } ] } })
            }
            "ui/price.json" => json!({ "format": "ponko-ui", "version": 1, "examples": { "price": 9 },
                "root": { "kind": "button", "action": "buy", "text": "{price}", "enabled": "{can}" } }),
            "ui/card.json" => json!({ "examples": { "title": "A thing", "n": 2 },
                "root": { "kind": "column", "children": [
                    { "kind": "label", "text": "{title} {n}" }, { "kind": "list", "name": "sizes", "row": "./size.json" } ] } }),
            "ui/size.json" => json!({ "root": { "kind": "label", "text": "{size}" } }),
            _ => Value::Null,
        }
    }

    #[test]
    fn a_test_of_languages_makes_every_text_longer() {
        let mut menu = json!({ "root": { "kind": "column", "children": [
            { "kind": "button", "name": "play", "text": "Play {n}" }, { "kind": "dropdown", "items": ["A choice"] } ] } });
        test(Strings::PSEUDO, &mut menu);
        let [play, choice] = [0, 1].map(|i| menu["root"]["children"][i].clone());
        assert_eq!(play["name"], "play");
        let text = play["text"].as_str().unwrap();
        assert!(text.len() > "Play {n}".len() && text.contains("{n}"), "{text}");
        assert_ne!(choice["items"][0], "A choice");
    }

    #[test]
    fn a_menu_is_shown_with_its_examples_and_guesses_for_the_rest() {
        let mut values = Values::default();
        values.add(&files, "ui/shop.json", "", Amount::Set, 0);
        let set = |name: &str| values.set.get(name).cloned().unwrap_or_default();
        assert_eq!(set("coins"), 60);
        assert_eq!(set("who"), "who");
        assert_eq!(set("open"), true);
        assert_eq!(set("best/price"), 9);
        assert_eq!(set("price"), Value::Null, "the file gives it itself");
        assert_eq!(values.actions, ["buy", "best/buy"]);
        let goods = &values.lists["goods"];
        assert_eq!(goods.len(), 2);
        assert_eq!(
            (&goods[0]["title"], &goods[1]["title"]),
            (&json!("Rope"), &json!("A thing"))
        );
        assert_eq!(goods[0]["sizes"], json!([{ "size": "S" }]));
        assert_eq!(goods[1]["sizes"][4], json!({ "size": "size" }), "five as a guess");
        assert_eq!(values.files.len(), 4);
    }

    #[test]
    fn a_screen_with_nothing_to_press_lies_over_the_game() {
        assert!(is_hud(
            &json!({ "root": { "kind": "column", "children": [{ "kind": "label" }] } })
        ));
        assert!(!is_hud(
            &json!({ "root": { "kind": "column", "children": [{ "kind": "button" }] } })
        ));
        assert!(!is_hud(&json!({ "root": { "kind": "panel" } })));
    }
}
