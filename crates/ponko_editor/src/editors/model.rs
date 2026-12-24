//! A model in a tab: turned by hand with its real materials, beside a
//! person for its size, with its clips below: played, cut into several, and
//! with what happens at a moment of them.

use std::time::SystemTime;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Key, Layout, Margin, Modifiers, PointerButton, Pos2,
    Rect, RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder, vec2,
};
use ponko::prelude::{Vec2 as Point, Vec3};
use serde_json::{Map, Value, json};

use super::image::set;
use super::said::{self, Rows};
use super::sprite_clips::{event_box, line};
use super::track::{Part, RULER, Track, clock};
use super::{AssetEditor, EditorDef, uses_of_clips};
use crate::asset_settings::{self, In};
use crate::document::{Entity, Id};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::options::Options;
use crate::pieces::Contents;
use crate::preview::{Scene, color};
use crate::project::AssetKind;
use crate::stage::Look;
use crate::theme::{self, size, space, theme};
use crate::{icons, studio, view, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Model,
        make: |name| Box::new(Model::new(name)),
    }
}

/// How tall a person is.
const TALL: f32 = 1.8;
/// The shortest clip that can be cut.
const LEAST: f32 = 0.02;

struct Model {
    name: String,
    stamp: Option<(u64, Option<SystemTime>)>,
    contents: Contents,
    shown: Option<Shown>,
    /// One with other settings that isn't loaded yet.
    next: Option<Shown>,
    /// What can't be shown, and with which settings.
    wrong: Option<(Map<String, Value>, String)>,
    person: bool,
    solid: bool,
    clips: Clips,
}

/// The model on a stage of its own.
struct Shown {
    scene: Scene,
    /// What was said of it when it was loaded.
    said: Map<String, Value>,
    /// The corners of the box around it.
    size: Option<[Vec3; 2]>,
    person: Vec<Id>,
}

#[derive(Default)]
struct Clips {
    /// The one that plays; none for how the model stands.
    open: Option<String>,
    plays: bool,
    /// In seconds of the clip, not of the one it is cut from.
    time: f32,
    seek: bool,
    part: Part,
    /// A part of the clip picked by dragging, in seconds of the file's.
    picked: Option<[f32; 2]>,
    from: Option<f32>,
    new: String,
    focus: bool,
    name: Option<String>,
    /// The event that is typed: which one, its text and where it shows.
    event: Option<(usize, String, Pos2)>,
}

/// A clip of the file, or one cut out of it.
#[derive(Clone, PartialEq, Debug)]
struct Clip {
    name: String,
    /// The clip of the file it is, or is cut from.
    from: String,
    /// How long that one is; `None` if the file has none of this name.
    whole: Option<f32>,
    start: f32,
    end: f32,
    once: bool,
    /// By their seconds in this clip.
    events: Vec<(f32, String)>,
}

impl Clip {
    fn all(contents: &Contents, said: &Map<String, Value>) -> Vec<Self> {
        let none = Map::new();
        let told = said.get("clips").and_then(Value::as_object).unwrap_or(&none);
        let one = |name: &str| {
            let told = told.get(name).unwrap_or(&Value::Null);
            let from = told["from"].as_str().unwrap_or(name).to_string();
            let whole = contents.clips.iter().find(|(clip, _)| *clip == from).map(|c| c.1);
            let end = whole.unwrap_or(1.0);
            let time = |key: &str, usual: f32| told[key].as_f64().map_or(usual, |t| (t as f32).clamp(0.0, end));
            let mut events: Vec<(f32, String)> = told["events"].as_object().map_or_else(Vec::new, |events| {
                let each = events.iter();
                each.filter_map(|(at, event)| Some((at.parse().ok()?, event.as_str()?.to_string())))
                    .collect()
            });
            events.sort_by(|a, b| a.0.total_cmp(&b.0));
            Self {
                name: name.to_string(),
                whole,
                start: time("start", 0.0),
                end: time("end", end),
                once: told["once"].as_bool().unwrap_or(false),
                events,
                from,
            }
        };
        let own = contents.clips.iter().map(|(name, _)| one(name));
        let there = |name: &str| contents.clips.iter().any(|(clip, _)| clip == name);
        own.chain(told.keys().filter(|name| !there(name)).map(|name| one(name)))
            .collect()
    }

    fn long(&self) -> f32 {
        (self.end - self.start).max(0.0)
    }

    fn is_cut(&self) -> bool {
        self.from != self.name
    }

    /// What the file of settings says of it; `None` for nothing.
    fn write(&self) -> Option<Value> {
        let mut told = Map::new();
        let whole = self.whole.unwrap_or(self.end);
        let part = self.start > 0.0 || self.end < whole - 5e-4;
        if self.is_cut() || part {
            told.insert("from".into(), json!(self.from));
        }
        if part {
            told.insert("start".into(), crate::json::num(self.start));
            told.insert("end".into(), crate::json::num(self.end));
        }
        if self.once {
            told.insert("once".into(), json!(true));
        }
        let mut events = Map::new();
        for (at, event) in &self.events {
            // Two at one moment: the later one a little later.
            let mut at = round(at.clamp(0.0, self.long()));
            while events.contains_key(&at.to_string()) {
                at = round(at + 0.001);
            }
            events.insert(at.to_string(), json!(event));
        }
        if !events.is_empty() {
            told.insert("events".into(), Value::Object(events));
        }
        (!told.is_empty()).then_some(Value::Object(told))
    }
}

/// The clips the game finds in a model, with their lengths.
pub fn clips(contents: &Contents, said: &Map<String, Value>) -> Vec<(String, f32)> {
    let clips = Clip::all(contents, said).into_iter();
    let there = clips.filter(|clip| clip.whole.is_some());
    there.map(|clip| (clip.name.clone(), clip.long())).collect()
}

/// To a thousandth of a second.
fn round(time: f32) -> f32 {
    (time * 1e3).round() / 1e3
}

/// What of the settings the engine reads as it loads a model: the rest
/// doesn't show.
fn of_loading(said: &Map<String, Value>) -> Map<String, Value> {
    let mut said = said.clone();
    if let Some(clips) = said.get_mut("clips").and_then(Value::as_object_mut) {
        for clip in clips.values_mut().filter_map(Value::as_object_mut) {
            clip.remove("events");
        }
        clips.retain(|_, clip| clip.as_object().is_some_and(|c| !c.is_empty()));
        if clips.is_empty() {
            said.remove("clips");
        }
    }
    said
}

/// A person of simple shapes who stands at `at`.
fn person(at: Vec3) -> Vec<Entity> {
    let part = |mesh: &str, x: f32, y: f32, size: [f32; 3], turn: f32| {
        // A capsule is 2 high and 1 wide.
        let [width, height, deep] = size;
        let place = ponko::d3::Transform {
            position: at + ponko::prelude::vec3(x, y, 0.0),
            rotation: ponko::prelude::Quat::from_rotation_z(turn),
            scale: ponko::prelude::vec3(width, height / if mesh == "shape:capsule" { 2.0 } else { 1.0 }, deep),
        };
        Entity::new(json!({
            "Transform3D": crate::transform::write_3d(&place),
            "Model": { "mesh": mesh },
        }))
    };
    vec![
        part("shape:sphere", 0.0, TALL - 0.115, [0.19, 0.23, 0.21], 0.0),
        part("shape:capsule", 0.0, 1.185, [0.36, 0.74, 0.22], 0.0),
        part("shape:capsule", -0.09, 0.45, [0.15, 0.9, 0.16], 0.0),
        part("shape:capsule", 0.09, 0.45, [0.15, 0.9, 0.16], 0.0),
        part("shape:capsule", -0.235, 1.1, [0.1, 0.72, 0.11], -0.1),
        part("shape:capsule", 0.235, 1.1, [0.1, 0.72, 0.11], 0.1),
    ]
}

impl Model {
    fn new(name: String) -> Self {
        Self {
            name,
            stamp: None,
            contents: Contents::default(),
            shown: None,
            next: None,
            wrong: None,
            person: true,
            solid: true,
            clips: Clips {
                plays: true,
                ..Clips::default()
            },
        }
    }

    /// Loads the model again when the file or what is said of it changed;
    /// the old one is shown until then.
    fn look(&mut self, ui: &Ui, editor: &Editor, said: &Map<String, Value>) {
        let Some(project) = &editor.project else { return };
        let stamp = project.asset(&self.name).map(|a| (a.size, a.changed));
        let said = of_loading(said);
        if self.stamp != stamp {
            self.stamp = stamp;
            self.contents = Contents::read(&project.file(&self.name)).unwrap_or_default();
            self.next = None;
            self.wrong = None;
            if let Some(shown) = &mut self.shown {
                // Not like any that can be asked for.
                shown.said = Map::from_iter([("old".to_string(), Value::Null)]);
            }
        }
        let newest = self.next.as_ref().or(self.shown.as_ref());
        let wrong = self.wrong.as_ref().is_some_and(|(then, _)| *then == said);
        if newest.is_none_or(|shown| shown.said != said) && !wrong {
            self.wrong = None;
            self.next = match Scene::new(editor, project, &self.name, AssetKind::Model) {
                Ok(scene) => Some(Shown {
                    scene,
                    said,
                    size: None,
                    person: Vec::new(),
                }),
                Err(why) => {
                    self.wrong = Some((said, why));
                    None
                }
            };
        }
        if let Some(mut next) = self.next.take() {
            if next.scene.is_loaded() {
                self.arrive(next);
            } else {
                next.scene.table.framed = false;
                self.next = Some(next);
            }
            ui.ctx().request_repaint();
        }
    }

    /// What was loading is shown from now on.
    fn arrive(&mut self, mut next: Shown) {
        let id = next.scene.table.doc.ids().first().copied();
        let spots = next.scene.table.stage.shown(id);
        let bodies = spots.filter_map(|spot| spot.body.as_ref());
        let corners: Vec<Vec3> = bodies
            .flat_map(|b| b.shape.corners(&b.at).collect::<Vec<_>>())
            .collect();
        let low = corners.iter().copied().reduce(Vec3::min);
        let high = corners.iter().copied().reduce(Vec3::max);
        next.size = low.zip(high).map(|(low, high)| [low, high]);
        if next.size.is_none() {
            let why = next
                .scene
                .table
                .stage
                .problems()
                .next()
                .map(|(_, _, why)| why.to_string());
            self.wrong = Some((next.said, why.unwrap_or_else(|| "Nothing in it can be seen".into())));
            return;
        }
        if self.person {
            next.stand();
        }
        let places = |said: &Map<String, Value>| ["scale", "up"].map(|key| said.get(key).cloned());
        let same = self.shown.as_ref().filter(|s| places(&s.said) == places(&next.said));
        let framed = same.is_some_and(|s| s.size == next.size);
        if let Some(shown) = &self.shown {
            next.scene.table.camera = shown.scene.table.camera;
        }
        next.scene.table.framed = framed;
        self.shown = Some(next);
        self.clips.seek = true;
    }

    fn toolbar(&mut self, ui: &mut Ui, said: &Map<String, Value>) {
        let t = theme(ui);
        let Some(shown) = &mut self.shown else { return };
        widgets::toolbar(ui, |ui| {
            let hint = "Someone 1.8 m tall beside it, to see how large it is";
            if widgets::icon_button(ui, icons::PERSON, self.person, hint).clicked() {
                self.person = !self.person;
                if self.person {
                    shown.stand();
                } else {
                    let ids = std::mem::take(&mut shown.person);
                    shown.scene.table.doc.edit("Go", |tx| tx.despawn(&ids));
                }
                shown.scene.table.framed = false;
            }
            if said.contains_key("collider") {
                let hint = "What bodies touch of it";
                if widgets::icon_button(ui, icons::CUBE_TRANSPARENT, self.solid, hint).clicked() {
                    self.solid = !self.solid;
                }
            }
            if widgets::icon_button(ui, icons::FRAME_CORNERS, false, "Look at the model  F").clicked() {
                shown.frame(ui.ctx().content_rect().size());
            }
            if let Some([low, high]) = shown.size {
                let size = high - low;
                let [x, y, z] = [size.x, size.y, size.z].map(length);
                let text = format!("{x} × {y} × {z} m");
                let label = ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
                label.on_hover_text("Its width, height and depth in a level");
            }
            if self.next.is_some() {
                ui.add(egui::Spinner::new().size(14.0).color(t.text_dim));
            }
        });
    }
}

/// Meters as exactly as they are worth it.
fn length(meters: f32) -> String {
    let step = match meters {
        m if m >= 100.0 => 1.0,
        m if m >= 1.0 => 1e2,
        _ => 1e3,
    };
    crate::fields::number::short(f64::from((meters * step).round() / step))
}

impl Shown {
    /// Has the person stand to its left.
    fn stand(&mut self) {
        let Some([low, high]) = self.size else { return };
        let beside = (high.x - low.x).clamp(0.2, 1.0) * 0.25 + 0.35;
        let at = Vec3::new(low.x - beside, 0.0, (low.z + high.z) / 2.0);
        self.person = self
            .scene
            .table
            .doc
            .edit("Come", |tx| person(at).into_iter().map(|part| tx.spawn(part)).collect());
    }

    /// Looks at the model alone, as near as it goes.
    fn frame(&mut self, size: egui::Vec2) {
        let id = self.scene.table.doc.ids().first().copied();
        let ids: Vec<Id> = id.into_iter().collect();
        studio::fit(
            &mut self.scene.table.camera,
            &self.scene.table.stage,
            &ids,
            Point::new(size.x, size.y),
        );
        self.scene.table.framed = true;
    }
}

impl AssetEditor for Model {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let said = editor.project.as_ref().map(|project| {
            let said = asset_settings::said(project, &editor.asset_settings, In::Use, &self.name)?;
            let mut typing = said.all.clone();
            editor.asset_settings.with_typing(In::Use, &self.name, &mut typing);
            Ok::<_, String>((said.all, typing))
        });
        let (written, telling) = match said {
            Some(Ok(said)) => said,
            Some(Err(why)) => {
                widgets::empty(ui, icons::WARNING, "Its settings can't be read", &why, |_| {});
                return;
            }
            None => return,
        };
        self.look(ui, editor, &written);
        if let Some((_, why)) = &self.wrong {
            widgets::empty(ui, icons::WARNING, "This model can't be shown", why, |_| {});
            return;
        }
        if self.shown.is_none() {
            ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(22.0).color(t.accent)));
            return;
        }
        self.toolbar(ui, &telling);
        let clips = Clip::all(&self.contents, &telling);
        if !clips.is_empty() {
            self.clips.ui(ui, editor, &self.name, &clips);
        }
        let Some(shown) = &mut self.shown else { return };
        // One that was just made is there once the model is loaded again.
        if self.next.is_none() && shown.said == of_loading(&written) {
            self.clips.play(ui, &self.name, &clips, &mut shown.scene);
        }
        let look = Look {
            night: false,
            lamp: false,
            inset: None,
            background: color(t.view_2d),
            options: Options {
                grid: true,
                colliders: self.solid && written.contains_key("collider"),
                ..Options::default()
            },
            line: color(t.grid),
            axes: t.axes.map(color),
        };
        let rect = ui.available_rect_before_wrap();
        let hovers = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| rect.contains(at));
        if hovers && !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F)) {
            shown.frame(rect.size());
        }
        if let Err(why) = shown.scene.view(ui, &look) {
            widgets::empty(ui, icons::WARNING, "This model can't be shown", &why, |_| {});
            return;
        }
        // The size is written over the head.
        if let Some(&head) = shown.person.first()
            && let Some(at) = shown.scene.table.doc.component(head, "Transform3D")
        {
            let at = crate::transform::read_3d(at).position + Vec3::Y * 0.2;
            if let Some(at) = view::project(shown.scene.table.stage.lens(), at) {
                let at = rect.min + vec2(at.x, at.y.max(16.0));
                let painter = ui.painter().with_clip_rect(rect);
                painter.text(
                    at,
                    Align2::CENTER_BOTTOM,
                    "1.8 m",
                    theme::regular(size::SMALL),
                    t.text_dim,
                );
            }
        }
    }
}

impl Clips {
    /// Lets time pass in the clip that is open.
    fn play(&mut self, ui: &Ui, name: &str, clips: &[Clip], scene: &mut Scene) {
        let clip = self
            .open
            .as_ref()
            .and_then(|open| clips.iter().find(|c| c.name == *open));
        let clip = clip.filter(|c| c.whole.is_some());
        let wanted = clip.map(|c| c.name.clone());
        if scene.clip != wanted {
            scene.play(name, wanted);
            self.seek = true;
        }
        let Some(clip) = clip else {
            scene.plays = false;
            return;
        };
        if self.plays && self.from.is_none() {
            // As much as the scene takes.
            self.time += ui.input(|i| i.stable_dt).min(0.05);
            let long = clip.long().max(1e-3);
            if clip.once && self.time > long {
                // One that stops shows its end for a moment.
                if self.time > long + 0.7 {
                    self.time = 0.0;
                    self.seek = true;
                }
            } else {
                self.time %= long;
            }
        }
        if std::mem::take(&mut self.seek) {
            scene.seek(name, self.time.clamp(0.0, clip.long()));
        }
        scene.plays = self.plays && self.from.is_none();
    }

    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, clips: &[Clip]) {
        let t = theme(ui);
        if !self
            .open
            .as_ref()
            .is_some_and(|open| clips.iter().any(|c| c.name == *open))
        {
            let idle = clips.iter().find(|c| c.name.to_lowercase().contains("idle"));
            self.show(idle.or(clips.first()).map(|c| c.name.clone()));
        }
        let tall = ui.available_height();
        egui::Panel::bottom("model clips")
            .resizable(true)
            .default_size((tall * 0.34).clamp(130.0, 190.0))
            .size_range(118.0..=(tall * 0.6).max(130.0))
            .frame(Frame::new().fill(t.panel).inner_margin(Margin::symmetric(10, 8)))
            .show(ui, |ui| {
                let all = ui.available_rect_before_wrap();
                ui.allocate_rect(all, Sense::hover());
                let (left, right) = all.split_left_right_at_x(all.left() + (all.width() * 0.3).clamp(150.0, 220.0));
                let right = right.with_min_x(right.left() + 14.0);
                let room = |name: &str, rect: Rect| {
                    let layout = Layout::top_down(Align::Min);
                    UiBuilder::new().id_salt(name).max_rect(rect).layout(layout)
                };
                self.names(&mut ui.new_child(room("names", left)), editor, name, clips);
                let open = self.open.clone();
                if let Some(clip) = open.and_then(|open| clips.iter().find(|c| c.name == open)) {
                    self.line(&mut ui.new_child(room("line", right)), editor, name, clip, clips);
                }
            });
    }

    fn show(&mut self, clip: Option<String>) {
        *self = Self {
            open: clip,
            plays: self.plays,
            seek: true,
            new: std::mem::take(&mut self.new),
            ..Self::default()
        };
    }

    fn names(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, clips: &[Clip]) {
        let t = theme(ui);
        egui::Panel::bottom("new clip")
            .frame(Frame::new().inner_margin(Margin::symmetric(0, 2)))
            .show_separator_line(false)
            .show(ui, |ui| {
                let text = format!("{}  Animation Graph", icons::GRAPH);
                let hint = "Say when each clip plays: standing, walking, running, jumping";
                if widgets::small_button(ui, &text).on_hover_text(hint).clicked() {
                    crate::graphs::for_character(editor, name);
                }
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let picked = self.picked.is_some();
                    let hint = if picked {
                        "Name, like run"
                    } else {
                        "Drag over a part first"
                    };
                    let edit = TextEdit::singleline(&mut self.new)
                        .hint_text(RichText::new(hint).color(t.text_faint))
                        .desired_width(ui.available_width() - 34.0);
                    let edit = ui.add_enabled(picked, edit);
                    if std::mem::take(&mut self.focus) && picked {
                        edit.request_focus();
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let hint = "A clip of its own of the part that is picked in the timeline";
                    let button = ui.add_enabled_ui(picked, |ui| widgets::icon_button(ui, icons::PLUS, false, hint));
                    if enter || button.inner.clicked() {
                        self.make(editor, name, clips);
                    }
                });
            });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for clip in clips {
                let gone = clip.whole.is_none();
                let about = if gone {
                    icons::WARNING.to_string()
                } else {
                    let icon = if clip.is_cut() { icons::SCISSORS } else { "" };
                    format!("{icon} {} s", clock(clip.long(), 0.01))
                };
                let on = self.open.as_ref() == Some(&clip.name);
                let row = line(ui, &clip.name, &about, on, gone);
                if (row.clicked() || row.secondary_clicked()) && !on {
                    self.show(Some(clip.name.clone()));
                }
                let row = if gone {
                    row.on_hover_text(format!("The model has no clip {} any more", clip.from))
                } else {
                    row
                };
                if gone || clip.is_cut() {
                    row.context_menu(|ui| {
                        if widgets::menu_item(ui, icons::TRASH, "Delete", None, true).clicked() {
                            let label = format!("Delete clip {}", clip.name);
                            set(editor, name, &[(&["clips", &clip.name], None)], &label);
                            ui.close();
                        }
                    });
                }
            }
        });
    }

    /// Makes a clip of the part that is picked.
    fn make(&mut self, editor: &mut Editor, name: &str, clips: &[Clip]) {
        let title = self.new.trim().to_string();
        let open = self
            .open
            .as_ref()
            .and_then(|open| clips.iter().find(|c| c.name == *open));
        let (Some([start, end]), Some(open)) = (self.picked, open) else {
            return;
        };
        self.focus = true;
        if title.is_empty() {
            return;
        }
        if clips.iter().any(|c| c.name == title) {
            editor.toast(Weight::Info, format!("There is a clip {title} already"));
            return;
        }
        let new = Clip {
            name: title.clone(),
            start: round(start),
            end: round(end),
            once: false,
            events: Vec::new(),
            ..open.clone()
        };
        set(
            editor,
            name,
            &[(&["clips", &title], new.write())],
            &format!("Clip {title}"),
        );
        self.new.clear();
        self.show(Some(title));
    }

    /// The clip that is open, over the whole of the file's one.
    fn line(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, clip: &Clip, clips: &[Clip]) {
        let t = theme(ui);
        let Some(whole) = clip.whole else {
            ui.add_space((ui.available_height() * 0.3).max(4.0));
            ui.vertical_centered(|ui| {
                let text = format!(
                    "The model has no clip {} any more. Give it that name again where it is made, or delete this one.",
                    clip.from
                );
                ui.label(RichText::new(text).color(t.warn));
            });
            return;
        };
        ui.horizontal(|ui| {
            let (icon, hint) = if self.plays {
                (icons::PAUSE, "Pause  P")
            } else {
                (icons::PLAY, "Play  P")
            };
            let key = !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P));
            if widgets::icon_button(ui, icon, self.plays, hint).clicked() || key {
                self.plays = !self.plays;
                self.seek = true;
            }
            if clip.is_cut() {
                let mut text = self.name.clone().unwrap_or_else(|| clip.name.clone());
                let width = (ui.available_width() - 230.0).clamp(60.0, 140.0);
                let edit = ui.add(TextEdit::singleline(&mut text).desired_width(width));
                let edit = edit.on_hover_text("Its name");
                if edit.changed() {
                    self.name = Some(text);
                }
                if edit.lost_focus()
                    && let Some(new) = self.name.take().map(|n| n.trim().to_string())
                    && !new.is_empty()
                    && new != clip.name
                    && !ui.input(|i| i.key_pressed(Key::Escape))
                {
                    self.rename(editor, name, clip, &new, clips);
                }
            }
            if let Some(once) = said::once(ui, clip.once) {
                let new = Clip { once, ..clip.clone() };
                self.write(editor, name, &new, "Looping");
            }
            let hint = "Tell the game something at this moment: a step, a hit";
            let button = widgets::icon_button(ui, icons::FLAG_BANNER, false, hint);
            if button.clicked() {
                self.plays = false;
                self.seek = true;
                self.event = Some((usize::MAX, String::new(), button.rect.left_bottom()));
            }
            let text = format!(
                "{} / {} s",
                clock(self.time.min(clip.long()), 0.01),
                clock(clip.long(), 0.01)
            );
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        });
        ui.add_space(space::S);
        let all = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(all, Sense::click_and_drag());
        ui.painter().rect_filled(all, CornerRadius::same(space::ROUND), t.field);
        let rect = all.shrink2(vec2(14.0, 4.0));
        let track = self.part.track(ui, &response, rect, whole);
        track.ruler(ui);
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(track.between(clip.start, clip.end), 0.0, t.accent.gamma_multiply(0.14));
        if let Some([from, to]) = self.picked {
            painter.rect_filled(track.between(from, to), 0.0, t.accent.gamma_multiply(0.32));
        }
        self.scrub(ui, &response, track, clip, whole);
        self.ends(ui, editor, name, track, clip, whole);
        self.events(ui, editor, name, track, clip);
        track.cursor(ui, clip.start + self.time.min(clip.long()));
        if response.hovered() && self.picked.is_none() {
            let hint = "Drag over a part to make a clip of it. Along the seconds: look at that moment";
            response.on_hover_text_at_pointer(hint);
        }
    }

    /// A drag along the ruler goes through the clip, one below picks a part.
    fn scrub(&mut self, ui: &Ui, response: &egui::Response, track: Track, clip: &Clip, whole: f32) {
        let Some(at) = response.interact_pointer_pos() else {
            self.from = None;
            return;
        };
        let began = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
        let time = track.time(at.x).clamp(0.0, whole);
        let picks = began.y > track.rect.top() + RULER;
        if response.drag_started_by(PointerButton::Primary) && picks {
            self.from = Some(track.time(began.x).clamp(0.0, whole));
        }
        if let Some(from) = self.from.filter(|_| response.dragged_by(PointerButton::Primary)) {
            self.picked = Some([from.min(time), from.max(time)]);
        } else if response.drag_stopped() {
            self.from = None;
            self.picked = self.picked.filter(|[from, to]| to - from >= LEAST);
            self.focus = self.picked.is_some();
            return;
        } else if response.clicked() {
            self.picked = None;
        }
        if response.clicked() || response.dragged_by(PointerButton::Primary) {
            self.plays &= response.clicked();
            self.time = (time - clip.start).clamp(0.0, clip.long());
            self.seek = true;
        }
    }

    /// The marks where the clip starts and ends in the file's.
    fn ends(&mut self, ui: &Ui, editor: &mut Editor, name: &str, track: Track, clip: &Clip, whole: f32) {
        let color = theme(ui).accent;
        let names = [name.to_string()];
        for (i, label) in ["Clip, start", "Clip, end"].into_iter().enumerate() {
            let now = [clip.start, clip.end][i];
            let (response, time) = track.handle(ui, label, now, color, true, i == 1);
            let mut new = clip.clone();
            if i == 0 {
                new.start = round(time.clamp(0.0, clip.end - LEAST));
                // What happens in it stays where it is in the movement.
                for (at, _) in &mut new.events {
                    *at += clip.start - new.start;
                }
            } else {
                let time = time.clamp(clip.start + LEAST, whole);
                new.end = if time > whole - 5e-4 { whole } else { round(time) };
            }
            if response.dragged() {
                self.plays = false;
                self.time = if i == 0 { 0.0 } else { clip.long() };
            }
            let Ok(mut rows) = Rows::new(ui, editor, &names) else {
                return;
            };
            let value = new.write().unwrap_or_else(|| json!({}));
            rows.typed(ui, &response, In::Use, &["clips", &clip.name], value, label);
            response.on_hover_text("Drag it to where the clip begins or ends");
        }
    }

    /// The flags of what the game is told.
    fn events(&mut self, ui: &Ui, editor: &mut Editor, name: &str, track: Track, clip: &Clip) {
        let t = theme(ui);
        let names = [name.to_string()];
        let painter = ui.painter().with_clip_rect(track.rect);
        let mut after: Option<Clip> = None;
        for (i, (at, event)) in clip.events.iter().enumerate() {
            let x = track.x(clip.start + at);
            let font = theme::regular(size::SMALL);
            let galley = painter.layout_no_wrap(event.clone(), font, t.on_accent);
            let bottom = track.rect.bottom() - 2.0;
            let flag = Rect::from_min_max(
                Pos2::new(x, bottom - 17.0),
                Pos2::new(x + galley.size().x + 10.0, bottom),
            );
            let id = ui.scope_id().with(("event", i));
            let mut response = ui.interact(flag.intersect(track.rect), id, Sense::click_and_drag());
            let label = format!("Event {event} at {} s", clock(*at, 0.001));
            let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &label);
            response.widget_info(|| info.clone());
            let hot = response.hovered() || response.dragged();
            let fill = if hot { t.accent } else { t.accent.gamma_multiply(0.8) };
            painter.vline(x, track.rect.top() + RULER..=bottom, egui::Stroke::new(1.0, fill));
            painter.rect_filled(
                flag,
                CornerRadius {
                    nw: 0,
                    ..CornerRadius::same(3)
                },
                fill,
            );
            painter.galley(flag.min + vec2(5.0, 1.5), galley, Color32::WHITE);
            if response.dragged_by(PointerButton::Primary) {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                let by = response.drag_delta().x;
                let off = ui.data_mut(|d| {
                    let off = d.get_temp_mut_or_insert_with(id, || x);
                    *off += by;
                    *off
                });
                let mut new = clip.clone();
                new.events[i].0 = round((track.time(off) - clip.start).clamp(0.0, clip.long()));
                self.plays = false;
                self.time = new.events[i].0;
                self.seek = true;
                if by != 0.0 {
                    response.mark_changed();
                }
                if let Ok(mut rows) = Rows::new(ui, editor, &names)
                    && let Some(value) = new.write()
                {
                    rows.typed(ui, &response, In::Use, &["clips", &clip.name], value, "Event");
                }
            } else {
                ui.data_mut(|d| d.remove::<f32>(id));
                if response.drag_stopped() {
                    asset_settings::settle(editor, true);
                }
            }
            if response.clicked() {
                self.event = Some((i, event.clone(), flag.min));
            }
            let hint = format!("{} s: drag it to another moment, click to rename it", clock(*at, 0.001));
            response.on_hover_text(hint).context_menu(|ui| {
                if widgets::menu_item(ui, icons::TRASH, "Delete", None, true).clicked() {
                    let mut new = clip.clone();
                    new.events.remove(i);
                    after = Some(new);
                    ui.close();
                }
            });
        }
        if let Some((of, text, at)) = &mut self.event
            && let Some(done) = event_box(ui, *of, text, *at)
        {
            let (of, text) = (*of, text.trim().to_string());
            self.event = None;
            let mut new = clip.clone();
            match (new.events.get_mut(of), text.is_empty()) {
                (Some(event), false) => event.1 = text,
                (Some(_), true) => drop(new.events.remove(of)),
                (None, false) => new.events.push((self.time.min(clip.long()), text)),
                (None, true) => {}
            }
            after = (done && new != *clip).then_some(new).or(after);
        }
        if let Some(new) = after {
            self.write(editor, name, &new, "Event");
        }
    }

    fn write(&self, editor: &mut Editor, name: &str, clip: &Clip, label: &str) {
        let label = format!("{label} of {}", clip.name);
        set(editor, name, &[(&["clips", &clip.name], clip.write())], &label);
    }

    fn rename(&mut self, editor: &mut Editor, name: &str, clip: &Clip, new: &str, clips: &[Clip]) {
        if clips.iter().any(|c| c.name == new) {
            editor.toast(Weight::Info, format!("There is a clip {new} already"));
            return;
        }
        asset_settings::settle(editor, true);
        let old = clip.name.as_str();
        let files = uses_of_clips::renamed(editor, name, old, new);
        let sets: [asset_settings::Set; 2] = [(&["clips", old], None), (&["clips", new], clip.write())];
        let label = format!("Rename clip {old} to {new}");
        asset_settings::change_with(editor, In::Use, &[name.to_string()], label, &|_| sets.to_vec(), files);
        self.show(Some(new.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_say_what_they_are_cut_from_and_nothing_more_than_needed() {
        let contents = Contents {
            clips: vec![("Take".into(), 4.0), ("wave".into(), 1.0)],
            ..Contents::default()
        };
        let said = json!({ "clips": {
            "run": { "from": "Take", "start": 1.0, "end": 2.5, "events": { "0.25": "step" } },
            "jump": { "from": "Gone" },
            "wave": { "once": true },
        } });
        let said = said.as_object().unwrap();
        let clips = Clip::all(&contents, said);
        let named = |name: &str| clips.iter().find(|c| c.name == name).unwrap();
        assert_eq!(clips.len(), 4);
        assert_eq!(named("Take").write(), None);
        assert_eq!(named("run").long(), 1.5);
        for clip in ["run", "jump", "wave"] {
            assert_eq!(named(clip).write().as_ref(), said["clips"].get(clip), "{clip}");
        }
        assert_eq!(named("jump").whole, None, "what is gone is told, and kept");
        let quiet = of_loading(said);
        assert!(
            quiet["clips"]["run"].get("events").is_none(),
            "events don't load it again"
        );
    }
}
