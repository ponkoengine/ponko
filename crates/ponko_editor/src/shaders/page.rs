//! The page of a shader: its code, and beside it what it looks like and
//! the values it has.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{
    self, Align, Align2, CornerRadius, Key, Layout, Modifiers, Popup, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use ponko::look::LevelLook;
use ponko::render::{ShaderKind, ShaderValue, ShaderValues, ValueKind};
use serde_json::{Value, json};

use super::check::{Checker, Flaw, Question};
use super::code::{self, Code};
use super::preview::{self, On, Preview, Shown};
use super::ready::{GROUPS, Ready};
use super::{elsewhere, kind_of, make_material, usage, values, words};
use crate::document::words as spoken;
use crate::editor::{Editor, Request};
use crate::editors::{AssetEditor, EditorDef};
use crate::fields::{self, Env, Field};
use crate::log::Level as Weight;
use crate::panels::sections::{self, Part, body, hint, note};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Shader,
        make: |name| Box::new(Page::new(name)),
    }
}

/// What the changes of a shader are remembered by.
const OF: &str = "shader";
/// Somebody who doesn't type for so long, in seconds, has ended a step.
const REST: f64 = 0.8;

struct Page {
    name: String,
    code: Code,
    checker: Checker,
    preview: Preview,
    /// What the code declares, and the code that it was read from.
    read: Option<(String, ShaderValues)>,
    /// Somebody wants to see this byte as a color.
    showing: Option<usize>,
    /// The code before the last frame, to follow that byte.
    before: String,
    /// Since when nobody has typed.
    typed: Option<f64>,
    /// The examples are to be chosen from, though there is code.
    choosing: bool,
    /// The values with what the material on the table is tried with, for
    /// those the code can't have: its images.
    message: Option<String>,
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            code: Code::default(),
            checker: Checker::default(),
            preview: Preview::default(),
            read: None,
            showing: None,
            before: String::new(),
            typed: None,
            choosing: false,
            message: None,
        }
    }

    fn edit(&mut self, editor: &mut Editor, label: impl Into<String>, joins: Option<u64>, text: String) {
        if let Ok(sheet) = editor.sheet(&self.name) {
            sheet.edit(label, joins, Value::String(text));
        }
        editor.ctx.request_repaint();
    }

    /// Follows the byte that is shown through a change of the code.
    fn follow(&mut self, text: &str) {
        if self.before == text {
            return;
        }
        if let Some(at) = self.showing {
            let same = self
                .before
                .bytes()
                .zip(text.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            if same < at {
                let moved = at as isize + text.len() as isize - self.before.len() as isize;
                self.showing = usize::try_from(moved)
                    .ok()
                    .filter(|at| *at < text.len() && text.is_char_boundary(*at));
            }
        }
        self.before = text.to_string();
    }

    /// Begins with one of the ready shaders.
    fn start(&mut self, ui: &mut Ui, editor: &mut Editor, empty: bool) {
        let mut chosen: Option<&'static Ready> = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let card = vec2(236.0, 60.0);
            let room = ui.available_width() - 2.0 * space::L;
            let across = ((room + space::S) / (card.x + space::S)).floor().clamp(1.0, 3.0);
            let wide = across * (card.x + space::S) - space::S;
            let side = ((ui.available_width() - wide) / 2.0).max(space::M);
            let margin = egui::Margin::symmetric(side as i8, 22);
            egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.set_width(wide.min(room));
                ui.spacing_mut().item_spacing = Vec2::splat(space::S);
                let t = theme(ui);
                ui.label(RichText::new("What should it do?").font(theme::semibold(size::TITLE)).color(t.text));
                let text = "Each works at once and has sliders. Its code says what it does, line by line, so it can become something else.";
                ui.label(RichText::new(text).size(size::BODY).color(t.text_dim));
                ui.add_space(space::S);
                for (group, all) in GROUPS {
                    ui.add_space(space::S);
                    ui.label(RichText::new(group).font(theme::medium(size::BODY)).color(t.text_dim));
                    ui.horizontal_wrapped(|ui| {
                        for one in all {
                            let (rect, response) = ui.allocate_exact_size(card, Sense::click());
                            let info = || egui::WidgetInfo::labeled(egui::Role::Button, true, one.title);
                            response.widget_info(info);
                            draw_card(ui, rect, &response, one);
                            if response.clicked() {
                                chosen = Some(one);
                            }
                        }
                    });
                }
                if !empty {
                    ui.add_space(space::M);
                    let text = format!("{}  Back to the Code", icons::ARROW_LEFT);
                    if widgets::small_button(ui, &text).clicked() {
                        self.choosing = false;
                    }
                }
            });
        });
        if let Some(one) = chosen {
            self.choosing = false;
            self.showing = None;
            self.preview.on = None;
            self.preview.images.clear();
            self.edit(
                editor,
                format!("Begin with {}", one.title),
                None,
                one.source.to_string(),
            );
        }
    }

    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor, text: &str, declared: &ShaderValues) {
        let kind = kind_of(text);
        widgets::toolbar(ui, |ui| {
            widgets::command_button(ui, editor, "edit.undo", false);
            widgets::command_button(ui, editor, "edit.redo", false);
            ui.separator();
            let button = ui.button(format!("{}  Value  {}", icons::PLUS, icons::CARET_DOWN));
            let button = button.on_hover_text("Something every material with this shader can set for itself");
            Popup::menu(&button).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let kinds = [
                    (
                        icons::SLIDERS_HORIZONTAL,
                        "Number",
                        "amount",
                        "var<private> NAME: f32 = 0.5; // value 0 to 1",
                    ),
                    (
                        icons::PALETTE,
                        "Color",
                        "color",
                        "var<private> NAME: vec3f = vec3f(1.0, 0.6, 0.2); // value color",
                    ),
                    (
                        icons::TOGGLE_LEFT,
                        "Switch",
                        "switched_on",
                        "var<private> NAME: bool = true; // value",
                    ),
                    (
                        icons::VECTOR_TWO,
                        "Direction",
                        "direction",
                        "var<private> NAME: vec2f = vec2f(1.0, 0.0); // value -1 to 1",
                    ),
                    (icons::IMAGE, "Image", "image", "var NAME: texture_2d<f32>; // value"),
                ];
                for (icon, title, stem, line) in kinds {
                    if !widgets::menu_item(ui, icon, title, None, true).clicked() {
                        continue;
                    }
                    ui.close();
                    let name = values::fresh(text, stem);
                    let line = format!("/// What it does, in a few words.\n{}\n", line.replace("NAME", &name));
                    let lines = declared.values.iter().map(|v| v.line);
                    let last = lines.chain(declared.images.iter().map(|i| i.line)).max();
                    let (new, at) = values::with_new(text, last, &line);
                    self.edit(editor, format!("Add {title}"), None, new);
                    // Its name is what is changed first.
                    self.code.go_to = Some((at, "var<private> ".len() as u32 + 1));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.actions(ui, editor, text, kind)
            });
        });
    }

    fn actions(&mut self, ui: &mut Ui, editor: &mut Editor, text: &str, kind: Option<ShaderKind>) {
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
            if item(ui, icons::CODE, "Open in My Code Editor") {
                self.open_outside(editor, text);
            }
            if item(ui, icons::COPY_SIMPLE, "Copy the Code to Use It") {
                ui.ctx().copy_text(usage(&self.name, kind));
                editor.toast(Weight::Info, "Copied. Paste it where the game is set up");
            }
            if item(ui, icons::SPARKLE, "Begin with Another Example") {
                self.choosing = true;
            }
            if item(ui, icons::FOLDER_OPEN, "Show in Files") {
                editor.show_in_files = Some(self.name.clone());
                editor.request(Request::Panel("files"));
            }
        });
        if matches!(kind, Some(ShaderKind::Material | ShaderKind::Sprite)) {
            let uses = editor.project.as_ref().map_or(0, |p| p.index.uses(&self.name).len());
            let help = "A material with this shader, to put on things in a level";
            let text = format!("{}  Make a Material", icons::PALETTE);
            if widgets::small_button(ui, &text).on_hover_text(help).clicked() {
                make_material(editor, &self.name);
            }
            if uses > 0 {
                let text = if uses == 1 {
                    "Used in one file".to_string()
                } else {
                    format!("Used in {uses} files")
                };
                if widgets::small_button(ui, &text).on_hover_text("Lists them").clicked() {
                    editor.files.uses_of = Some(self.name.clone());
                    editor.request(Request::Panel("uses"));
                }
            }
        }
    }

    fn open_outside(&self, editor: &mut Editor, text: &str) {
        let Some(file) = editor.project.as_ref().map(|p| p.file(&self.name)) else {
            return;
        };
        let before = &text[..self.code.cursor.min(text.len())];
        let line = before.matches('\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().map_or(1, |l| l.chars().count() as u32 + 1);
        editor.open_code(&crate::problems::Place { file, line, column });
    }

    /// The strip over the picture: what it is shown on.
    fn picture_tools(&mut self, ui: &mut Ui, editor: &Editor) {
        let now = self.preview.on();
        let kind = self.preview.shown.as_ref().map(|s| s.kind);
        let mut on = None;
        let mut light = self.preview.light;
        widgets::toolbar(ui, |ui| {
            let of_kind = |kind| {
                let project = editor.project.as_ref();
                let all = project.map(|p| p.of_kind(kind)).unwrap_or_default();
                all.into_iter()
                    .filter(|name| !name.starts_with("shape:"))
                    .collect::<Vec<String>>()
            };
            let mut choose = |ui: &mut Ui, icon, help: &str, all: Vec<String>, is_on: bool, to: fn(String) -> On| {
                if all.is_empty() {
                    return;
                }
                let button = widgets::icon_button(ui, icon, is_on, help);
                let list = fields::pick::List {
                    count: all.len(),
                    now: all.iter().position(|name| now == to(name.clone())),
                    name: &|i| fields::asset_title(&all[i]),
                    about: &|i| all[i].rsplit_once('/').map_or("", |(folder, _)| folder).to_string(),
                    icon: None,
                };
                if let Some(i) = fields::pick::list(ui, &button, list) {
                    on = Some(to(all[i].clone()));
                }
            };
            match kind {
                Some(ShaderKind::Sprite) => {
                    let mut all: Vec<String> = ["star", "circle", "triangle", "flame"]
                        .map(|s| format!("shape:{s}"))
                        .to_vec();
                    all.extend(of_kind(AssetKind::Image));
                    choose(ui, icons::IMAGE, "On an image of the project", all, true, On::Picture);
                }
                Some(ShaderKind::Material) => {
                    let is_model = matches!(now, On::Model(_));
                    let models = of_kind(AssetKind::Model);
                    let mut shape = None;
                    for (icon, what, name) in [
                        (icons::SPHERE, On::Shape("shape:sphere"), "On a ball"),
                        (icons::CUBE, On::Shape("shape:cube"), "On a box"),
                        (icons::CYLINDER, On::Shape("shape:cylinder"), "On a pillar"),
                        (icons::WAVES, On::Water, "On water with a shore"),
                        (icons::FLAG_BANNER, On::Cloth, "On a cloth at a pole"),
                    ] {
                        if widgets::icon_button(ui, icon, now == what, name).clicked() {
                            shape = Some(what);
                        }
                    }
                    choose(
                        ui,
                        icons::PERSON,
                        "On a model of the project",
                        models,
                        is_model,
                        On::Model,
                    );
                    on = shape.or(on.take());
                }
                _ => {}
            }
            let paused = self.preview.paused;
            let (icon, help) = if paused {
                (icons::PLAY, "Let time go on")
            } else {
                (icons::PAUSE, "Stop the time")
            };
            if self.preview.moves() && widgets::icon_button(ui, icon, paused, help).clicked() {
                self.preview.paused = !paused;
            }
            if matches!(kind, Some(ShaderKind::Material | ShaderKind::Effect)) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let looks: Vec<&str> = LevelLook::ready().collect();
                    let name = |name: &str| spoken(name.trim_start_matches("look:"));
                    // Its name only where there is room for it.
                    let text = if ui.available_width() > 130.0 {
                        format!("{}  {}", name(looks[light]), icons::CARET_DOWN)
                    } else {
                        format!("{} {}", icons::SUN, icons::CARET_DOWN)
                    };
                    let button = ui.add(egui::Button::new(text).frame_when_inactive(false));
                    let button = button.on_hover_text(format!("The light it is shown in: {}", name(looks[light])));
                    Popup::menu(&button).show(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, look) in looks.iter().enumerate() {
                            let icon = if i == light { icons::CHECK } else { icons::SUN };
                            if widgets::menu_item(ui, icon, &name(look), None, true).clicked() {
                                light = i;
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
        if light != self.preview.light {
            self.preview.set_light(light);
        }
        if on.as_ref().is_some_and(|on| *on != now) {
            self.preview.on = on;
            self.preview.start_over();
        }
    }

    /// What it looks like, and whether that is what the code says.
    fn picture(&mut self, ui: &mut Ui, editor: &Editor, declared: &ShaderValues, flaws: usize) {
        self.picture_tools(ui, editor);
        let rect = ui.available_rect_before_wrap();
        if self.preview.shown.is_none() {
            let waits = self.checker.last.is_none();
            if waits {
                preview::waiting(ui);
            } else {
                let text = "It is shown here as soon as nothing is wrong with it.";
                widgets::empty(ui, icons::EYE_SLASH, "Nothing to see yet", text, |_| {});
            }
            return;
        }
        if self
            .preview
            .shown
            .as_ref()
            .is_some_and(|s| s.kind == ShaderKind::Compute)
        {
            let text = "It works out numbers for other shaders. The game shows what comes of it.";
            widgets::empty(ui, icons::HASH, "This one draws nothing itself", text, |_| {});
            return;
        }
        let params: Vec<Value> = declared
            .values
            .iter()
            .map(|v| json!({ "name": v.name, "value": values::usual(v) }))
            .collect();
        let image = |i: &ponko::render::ShaderImage| self.preview.images.get(&i.name).cloned().unwrap_or_default();
        let images: Vec<String> = declared.images.iter().map(image).collect();
        let now = json!({ "params": params, "images": images });
        let shown = self.preview.ui(ui, editor, &self.name, now);
        self.message = shown.err();
        let t = theme(ui);
        if let Some(why) = &self.message {
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            widgets::empty(&mut inner, icons::WARNING, "It can't be shown", why, |_| {});
            return;
        }
        let label = |ui: &Ui, text: &str, color| {
            let text = ui
                .painter()
                .layout(text.into(), theme::medium(size::SMALL), t.text, rect.width() - 40.0);
            let card = Rect::from_min_size(
                rect.left_bottom() + vec2(8.0, -text.size().y - 18.0),
                text.size() + vec2(16.0, 10.0),
            );
            let round = CornerRadius::same(space::ROUND);
            ui.painter()
                .rect(card, round, t.raised, Stroke::new(1.0, color), StrokeKind::Inside);
            ui.painter().galley(card.min + vec2(8.0, 5.0), text, t.text);
        };
        if flaws > 0 {
            code::corner(ui, rect, t.error);
            label(ui, "How it was before the code went wrong", t.error);
        } else if self.showing.is_some()
            && let Some(Some(Ok(shown))) = self.checker.last.as_ref().map(|a| a.shown.as_ref())
        {
            code::corner(ui, rect, t.accent);
            label(ui, &format!("{}: {}", shown.name, shown.about), t.accent);
            let at = Rect::from_min_size(rect.right_bottom() - vec2(34.0, 34.0), Vec2::splat(26.0));
            ui.painter().rect_filled(at, CornerRadius::same(space::ROUND), t.raised);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(at));
            if widgets::icon_button(&mut inner, icons::X, false, "Show the shader itself again").clicked() {
                self.showing = None;
            }
        }
    }

    /// The values as fields: they write into the code.
    fn sliders(&mut self, ui: &mut Ui, editor: &mut Editor, text: &str, declared: &ShaderValues) {
        let mut kept = std::mem::take(&mut editor.workspace.fields);
        let mut new = None;
        let (mut go, mut cancel) = (None, false);
        let head = Part {
            key: "shader/values",
            icon: icons::SLIDERS_HORIZONTAL,
            title: "Values",
            about: "",
            reset: None,
            open: true,
        };
        if sections::head(ui, &mut kept.open, &head).open {
            body(ui, |ui| {
                if declared.is_empty() {
                    hint(
                        ui,
                        "What a material can set for itself shows up here. Add one with Value above the code.",
                    );
                    return;
                }
                let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
                env.line_up(ui);
                for value in &declared.values {
                    let schema = values::schema(value);
                    let mut now = values::usual(value);
                    let mut field = Field::new(OF, &schema, None, &mut env);
                    field.path.clone_from(&value.name);
                    let row = ui.scope(|ui| fields::show(ui, &mut field, &mut now));
                    if row.inner {
                        new = Some((value.clone(), now));
                    }
                }
                for image in &declared.images {
                    let schema = json!({ "type": "string", "x-ponko-asset": "image", "description": image.help });
                    let mut now = Value::String(self.preview.images.get(&image.name).cloned().unwrap_or_default());
                    let mut field = Field::new(OF, &schema, None, &mut env);
                    field.path.clone_from(&image.name);
                    if fields::show(ui, &mut field, &mut now) {
                        let name = now.as_str().unwrap_or("").to_string();
                        self.preview.images.insert(image.name.clone(), name);
                    }
                }
                cancel = env.cancel;
                ui.add_space(2.0);
                let text = if declared.images.is_empty() {
                    "These are what a new material begins with. Each material can have its own."
                } else {
                    "These are what a new material begins with; the images are only for trying it here."
                };
                hint(ui, text);
                if declared.values.len() > 1
                    && ui
                        .link(RichText::new("     Show them in the code").size(size::SMALL))
                        .clicked()
                {
                    go = declared.values.first().map(|v| (v.line, 1));
                }
            });
        }
        let kind = kind_of(text);
        if let Some(text) = elsewhere(text, kind) {
            body(ui, |ui| note(ui, icons::GLOBE, theme(ui).warn, text));
        }
        if super::has_loop(text) {
            body(ui, |ui| {
                hint(
                    ui,
                    "Where a loop never ends, the editor cuts it off and draws pink. A game would hang there.",
                );
            });
        }
        editor.workspace.fields = kept;
        self.code.go_to = go.or(self.code.go_to);
        if cancel {
            if let Ok(sheet) = editor.sheet(&self.name) {
                sheet.cancel();
            }
        } else if let Some((value, now)) = new {
            let mut key = DefaultHasher::new();
            (OF, &self.name, &value.name).hash(&mut key);
            let label = format!("Change {}", spoken(&value.name));
            self.edit(
                editor,
                label,
                Some(key.finish()),
                values::with_default(text, &value, &now),
            );
        }
    }

    /// The code, and below it what is wrong or what the word at the cursor
    /// is.
    fn code(&mut self, ui: &mut Ui, editor: &mut Editor, text: &str, declared: &ShaderValues, flaws: &[Flaw]) {
        self.tools(ui, editor, text, declared);
        let kind = kind_of(text);
        let below = egui::Panel::bottom(egui::Id::unique(("shader below", &self.name)));
        let frame = egui::Frame::new().fill(theme(ui).panel);
        below.resizable(false).frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !flaws.is_empty() {
                self.code.go_to = code::list(ui, flaws).or(self.code.go_to);
                return;
            }
            if self.showing.is_some()
                && let Some(Some(Err(why))) = self.checker.last.as_ref().map(|a| a.shown.as_ref())
            {
                let why = why.clone();
                ui.horizontal(|ui| {
                    ui.set_height(space::ROW);
                    ui.add_space(12.0);
                    ui.label(RichText::new(format!("{why}.")).size(size::SMALL).color(theme(ui).warn));
                    if widgets::small_button(ui, "All Right").clicked() {
                        self.showing = None;
                    }
                });
                return;
            }
            let at = self.code.cursor.min(text.len());
            let at = if text.is_char_boundary(at) { at } else { 0 };
            let word = words::at(text, at, kind.unwrap_or(ShaderKind::Material), declared);
            let range = words::word_at(text, at);
            let name = &text[range.clone()];
            let known = |word: &words::Word| !word.sign.starts_with('(') && !word.sign.is_empty();
            let is_value =
                name.starts_with(|c: char| c.is_alphabetic() || c == '_') && word.as_ref().is_some_and(known);
            let pixels = !matches!(kind, None | Some(ShaderKind::Compute | ShaderKind::Sky));
            if code::about(ui, word.as_ref(), name, is_value && pixels) {
                self.showing = Some(range.start);
            }
        });
        let mut new = text.to_string();
        // The undo of the page: the sliders are in it too.
        let has_keys = ui.memory(|m| m.has_focus(egui::Id::unique(("shader code", self.name.as_str()))));
        if has_keys {
            let pressed = |m, key| ui.input_mut(|i| i.consume_key(m, key));
            let redo = pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || pressed(Modifiers::COMMAND, Key::Y);
            let undo = !redo && pressed(Modifiers::COMMAND, Key::Z);
            if (undo || redo)
                && let Ok(sheet) = editor.sheet(&self.name)
            {
                if redo {
                    sheet.redo()
                } else {
                    sheet.undo()
                }
                new = sheet.value().as_str().unwrap_or("").to_string();
                ui.ctx().request_repaint();
                self.typed = None;
                self.code.ui(ui, &self.name, &mut new, kind, declared, flaws);
                return;
            }
        }
        let done = self.code.ui(ui, &self.name, &mut new, kind, declared, flaws);
        if done.changed && new != text {
            let mut key = DefaultHasher::new();
            (OF, "typing", &self.name).hash(&mut key);
            self.edit(editor, "Write Code", Some(key.finish()), new);
            self.typed = Some(ui.input(|i| i.time));
        }
        if let Some(at) = self.code.asked_at.take() {
            self.showing = Some(at);
        }
        if let Some(since) = self.typed {
            let left = since + REST - ui.input(|i| i.time);
            if left <= 0.0 || done.step || !has_keys {
                self.typed = None;
                if let Ok(sheet) = editor.sheet(&self.name) {
                    sheet.seal();
                }
            } else {
                ui.ctx().request_repaint_after_secs(left as f32 + 0.01);
            }
        }
    }

    /// Takes in what the checker found, and has the picture follow.
    fn follow_checker(&mut self, ctx: &egui::Context, editor: &Editor, text: &str, declared: &ShaderValues) {
        let now = |source: String, show| Question { source, show };
        // What only has other defaults needs no compiling: the material on
        // the table is told the values.
        let same = self.checker.last.as_ref().is_some_and(|last| {
            last.flaws.is_empty()
                && last.to.show == self.showing
                && last.to.source != text
                && ShaderValues::read(&last.to.source).is_ok_and(|before| {
                    let same_places = before.values.iter().map(place).eq(declared.values.iter().map(place));
                    same_places
                        && values::without_defaults(&last.to.source, &before.values)
                            == values::without_defaults(text, &declared.values)
                })
        });
        if same {
            return;
        }
        self.checker.go_on(ctx, &self.name, now(text.to_string(), self.showing));
        let Some(last) = &self.checker.last else { return };
        let Some(kind) = last.kind.filter(|_| last.flaws.is_empty()) else {
            return;
        };
        let source = match &last.shown {
            Some(Ok(shown)) => shown.source.clone(),
            _ => last.to.source.clone(),
        };
        self.preview.show(editor, &self.name, Shown { source, kind });
    }
}

/// What has to stay for a value to keep its place in a material.
fn place(value: &ShaderValue) -> (&str, ValueKind, (usize, usize)) {
    (&value.name, value.kind, value.slot)
}

fn draw_card(ui: &Ui, rect: Rect, response: &egui::Response, one: &Ready) {
    let t = theme(ui);
    let lit = response.hovered() || response.has_focus();
    let round = CornerRadius::same(space::ROUND);
    let line = Stroke::new(1.0, if response.has_focus() { t.accent } else { t.line });
    let fill = if lit { t.hover } else { t.raised };
    ui.painter().rect(rect, round, fill, line, StrokeKind::Inside);
    let icon = Rect::from_min_size(rect.min + Vec2::splat(9.0), Vec2::splat(rect.height() - 18.0));
    ui.painter().rect_filled(icon, round, t.field);
    let center = Align2::CENTER_CENTER;
    ui.painter()
        .text(icon.center(), center, one.icon, theme::regular(20.0), t.accent);
    let left = icon.right() + 10.0;
    let wide = rect.right() - left - 8.0;
    let title = Rect::from_min_size(pos2(left, rect.top() + 8.0), vec2(wide, 18.0));
    fields::field_text(ui, title, one.title, t.text);
    let about = ui
        .painter()
        .layout(one.about.into(), theme::regular(size::SMALL), t.text_dim, wide);
    ui.painter().galley(pos2(left, title.bottom()), about, t.text_dim);
}

impl AssetEditor for Page {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let text = match editor.sheet(&self.name) {
            Ok(sheet) => sheet.value().as_str().unwrap_or("").to_string(),
            Err(why) => {
                widgets::empty(ui, icons::WARNING, "This shader can't be read", &why, |_| {});
                return;
            }
        };
        let empty = text.trim().is_empty();
        if empty || self.choosing {
            self.start(ui, editor, empty);
            return;
        }
        self.follow(&text);
        if self.read.as_ref().is_none_or(|(of, _)| *of != text) {
            let declared = ShaderValues::read(&text)
                .ok()
                .or_else(|| self.read.take().map(|(_, before)| before))
                .unwrap_or_default();
            self.read = Some((text.clone(), declared));
        }
        let declared = self.read.as_ref().map(|(_, values)| values.clone()).unwrap_or_default();
        self.follow_checker(ui.ctx(), editor, &text, &declared);
        let flaws = self.checker.last.as_ref().map(|a| a.flaws.clone()).unwrap_or_default();
        editor.page_loads |= self.checker.is_behind() || self.preview.is_busy();
        let room = ui.available_size();
        let frame = egui::Frame::new().fill(theme(ui).panel);
        ui.spacing_mut().item_spacing.y = 0.0;
        if room.x > 640.0 {
            let id = egui::Id::unique(("shader beside", &self.name));
            let panel = egui::Panel::right(id)
                .default_size((room.x * 0.38).clamp(280.0, 460.0))
                .size_range(250.0..=room.x - 330.0);
            panel.resizable(true).frame(frame).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let id = egui::Id::unique(("shader values", &self.name));
                let high = ui.available_height();
                let below = egui::Panel::bottom(id)
                    .default_size(high * 0.42)
                    .size_range(60.0..=(high - 140.0).max(61.0));
                below.resizable(true).frame(frame).show(ui, |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        self.sliders(ui, editor, &text, &declared);
                    });
                });
                self.picture(ui, editor, &declared, flaws.len());
            });
        } else {
            // One above the other, where there is no room.
            let id = egui::Id::unique(("shader above", &self.name));
            let panel = egui::Panel::top(id)
                .default_size(room.y * 0.36)
                .size_range(90.0..=(room.y - 160.0).max(91.0));
            panel.resizable(true).frame(frame).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.picture(ui, editor, &declared, flaws.len());
            });
            let id = egui::Id::unique(("shader values", &self.name));
            let panel = egui::Panel::bottom(id)
                .default_size(room.y * 0.26)
                .size_range(40.0..=(room.y * 0.5).max(41.0));
            panel.resizable(true).frame(frame).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.sliders(ui, editor, &text, &declared);
                });
            });
        }
        self.code(ui, editor, &text, &declared, &flaws);
    }
}
