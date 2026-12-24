//! The clips of a sprite sheet, below its image: their names, the frames of
//! the one that is open in their order, with its speed and its events, and
//! how it looks while it plays.

use std::collections::HashSet;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Key, Layout, Margin, Modifiers, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, vec2,
};
use serde_json::{Map, Value, json};

use super::image::{Picture, set, squares};
use super::said::{self, Num, Rows};
use super::sheet::{Cut, Step, steps, with_steps};
use super::uses_of_clips;
use crate::asset_settings::{self, In};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// The speed of a clip that says none, as in the engine.
const FPS: f64 = 10.0;
/// From this width on all of a clip has room beside the list.
const WIDE: f32 = 640.0;

#[derive(Default)]
pub struct Clips {
    /// The one whose frames are shown.
    open: Option<String>,
    /// The name of one about to be made, and whether its box gets the keys.
    new: String,
    focus: bool,
    /// Another name being typed for the open one.
    name: Option<String>,
    /// The step that is picked, or dragged to another place.
    step: Option<usize>,
    dragged: Option<usize>,
    /// The event being typed, and of which step.
    event: Option<(usize, String)>,
    stands: bool,
    time: f32,
}

fn list(said: &Map<String, Value>) -> Option<&Map<String, Value>> {
    said.get("sheet")?.get("clips")?.as_object()
}

fn fps(clip: &Value) -> f64 {
    clip["fps"].as_f64().filter(|f| *f > 0.0).unwrap_or(FPS)
}

impl Clips {
    /// The frames of the one that is open.
    pub fn frames(&self, said: &Map<String, Value>) -> HashSet<u32> {
        let open = self.open.as_ref().and_then(|name| list(said)?.get(name));
        open.map(|clip| steps(clip).into_iter().map(|s| s.frame).collect())
            .unwrap_or_default()
    }

    /// Frames were picked: what is typed next is the name of their clip.
    pub fn name_it(&mut self) {
        self.focus = true;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        picture: &Picture,
        said: &Map<String, Value>,
        cut: Cut,
        picked: &mut Vec<u32>,
    ) {
        let t = theme(ui);
        let none = Map::new();
        let clips = list(said).unwrap_or(&none);
        if !self.open.as_ref().is_some_and(|open| clips.contains_key(open)) {
            self.open = clips.keys().next().cloned();
            self.step = None;
        }
        let tall = ui.available_height();
        egui::Panel::bottom("sprite clips")
            .resizable(true)
            .default_size((tall * 0.36).clamp(if ui.available_width() < WIDE { 178.0 } else { 150.0 }, 210.0))
            .size_range(130.0..=(tall * 0.6).max(140.0))
            .frame(Frame::new().fill(t.panel).inner_margin(Margin::symmetric(10, 8)))
            .show(ui, |ui| {
                let all = ui.available_rect_before_wrap();
                ui.allocate_rect(all, Sense::hover());
                let side = all.height().min(all.width() * 0.26);
                let (left, rest) = all.split_left_right_at_x(all.left() + (all.width() * 0.3).clamp(150.0, 220.0));
                let (middle, right) = rest.split_left_right_at_x(all.right() - side);
                let room = |name: &str, rect: Rect| {
                    let layout = Layout::top_down(Align::Min);
                    UiBuilder::new().id_salt(name).max_rect(rect).layout(layout)
                };
                self.names(
                    &mut ui.new_child(room("names", left)),
                    editor,
                    name,
                    clips,
                    picture,
                    cut,
                    picked,
                );
                let middle = middle.shrink2(vec2(14.0, 0.0));
                let open = self.open.clone();
                match open.as_ref().and_then(|open| Some((open, clips.get(open)?))) {
                    Some((open, clip)) => {
                        let mut ui = ui.new_child(room("frames", middle));
                        self.strip(&mut ui, editor, name, (open, clip), picture, cut, picked);
                        self.play(&mut ui.new_child(room("plays", right)), (open, clip), picture, cut);
                    }
                    None => {
                        let mut ui = ui.new_child(room("none", Rect::from_min_max(middle.min, right.max)));
                        ui.add_space((middle.height() * 0.3).max(4.0));
                        ui.vertical_centered(|ui| {
                            let text = "Drag over the frames of one movement in the picture, type its name and press \
                                        Enter. It plays here then.";
                            ui.label(RichText::new(text).color(t.text_dim));
                        });
                    }
                }
            });
    }

    /// The list of the clips, and the box for a new one.
    #[allow(clippy::too_many_arguments)]
    fn names(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        clips: &Map<String, Value>,
        picture: &Picture,
        cut: Cut,
        picked: &mut Vec<u32>,
    ) {
        let t = theme(ui);
        let most = cut.count(picture.size);
        egui::Panel::bottom("new clip")
            .frame(Frame::new().inner_margin(Margin::symmetric(0, 2)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let count = picked.len();
                    let hint = if count == 0 {
                        "Pick frames first"
                    } else {
                        "Name, like run"
                    };
                    let edit = TextEdit::singleline(&mut self.new)
                        .hint_text(RichText::new(hint).color(t.text_faint))
                        .desired_width(ui.available_width() - 34.0);
                    let edit = ui.add_enabled(count > 0, edit);
                    if std::mem::take(&mut self.focus) && count > 0 {
                        edit.request_focus();
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let hint = match count {
                        0 => "A clip of the frames that are picked in the picture".to_string(),
                        1 => "A clip of the frame that is picked".to_string(),
                        _ => format!("A clip of the {count} frames that are picked"),
                    };
                    let button = ui.add_enabled_ui(count > 0, |ui| widgets::icon_button(ui, icons::PLUS, false, &hint));
                    if enter || button.inner.clicked() {
                        self.make(editor, name, clips, picked);
                    }
                });
            });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (title, clip) in clips {
                let steps = steps(clip);
                let gone = steps.iter().any(|s| s.frame >= most);
                let about = if gone {
                    icons::WARNING.to_string()
                } else {
                    format!("{} · {} fps", steps.len(), crate::fields::number::short(fps(clip)))
                };
                let on = self.open.as_ref() == Some(title);
                let row = line(ui, title, &about, on, gone);
                if row.clicked() || row.secondary_clicked() {
                    *self = Self {
                        open: Some(title.clone()),
                        new: std::mem::take(&mut self.new),
                        ..Self::default()
                    };
                }
                let row = if gone {
                    row.on_hover_text("The image has fewer frames now: some of this clip are gone")
                } else {
                    row
                };
                row.context_menu(|ui| {
                    if widgets::menu_item(ui, icons::TRASH, "Delete", None, true).clicked() {
                        set(
                            editor,
                            name,
                            &[(&["sheet", "clips", title], None)],
                            &format!("Delete clip {title}"),
                        );
                        ui.close();
                    }
                });
            }
        });
    }

    /// Makes a clip of the frames that are picked.
    fn make(&mut self, editor: &mut Editor, name: &str, clips: &Map<String, Value>, picked: &mut Vec<u32>) {
        let title = self.new.trim().to_string();
        if title.is_empty() || picked.is_empty() {
            self.focus = !picked.is_empty();
            return;
        }
        if clips.contains_key(&title) {
            editor.toast(Weight::Info, format!("There is a clip {title} already"));
            self.focus = true;
            return;
        }
        let clip = json!({ "frames": picked, "fps": FPS as u32 });
        set(
            editor,
            name,
            &[(&["sheet", "clips", &title], Some(clip))],
            &format!("Clip {title}"),
        );
        *self = Self {
            open: Some(title),
            ..Self::default()
        };
        picked.clear();
    }

    /// The box with the name of the open clip.
    fn title(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, open: (&str, &Value), width: f32) {
        let title = open.0;
        let mut text = self.name.clone().unwrap_or_else(|| title.to_string());
        let edit = TextEdit::singleline(&mut text).desired_width(width);
        let edit = ui.add(edit).on_hover_text("Its name");
        if edit.changed() {
            self.name = Some(text);
        }
        if edit.lost_focus()
            && let Some(new) = self.name.take().map(|n| n.trim().to_string())
            && !new.is_empty()
            && new != title
            && !ui.input(|i| i.key_pressed(Key::Escape))
        {
            self.rename(editor, name, open, &new);
        }
    }

    /// The open clip: its name, its speed and its frames.
    #[allow(clippy::too_many_arguments)]
    fn strip(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        (title, clip): (&String, &Value),
        picture: &Picture,
        cut: Cut,
        picked: &mut Vec<u32>,
    ) {
        let mut steps = steps(clip);
        // With little room the name gets a line of its own.
        let narrow = ui.available_width() < 340.0;
        if narrow {
            self.title(ui, editor, name, (title, clip), f32::INFINITY);
        }
        ui.horizontal(|ui| {
            if !narrow {
                self.title(ui, editor, name, (title, clip), 130.0);
            }
            let names = [name.to_string()];
            if let Ok(mut rows) = Rows::new(ui, editor, &names) {
                let speed = Num::new(FPS, 0.1..=240.0, 0.1, 1, " fps");
                rows.number(ui, 58.0, &speed, In::Use, &["sheet", "clips", title, "fps"], "Speed");
            }
            let once = clip["once"].as_bool().unwrap_or(false);
            if let Some(once) = said::once(ui, once) {
                let value = once.then_some(json!(true));
                set(editor, name, &[(&["sheet", "clips", title, "once"], value)], "Looping");
            }
            let add = ui.add_enabled_ui(!picked.is_empty(), |ui| {
                widgets::icon_button(ui, icons::PLUS, false, "Add the frames that are picked in the picture")
            });
            if add.inner.clicked() {
                let at = self.step.map_or(steps.len(), |i| (i + 1).min(steps.len()));
                let new = picked.drain(..).map(|frame| Step { frame, event: None });
                steps.splice(at..at, new);
                self.write(editor, name, (title, clip), &steps, "Frames");
            }
        });
        ui.add_space(space::S);
        self.thumbs(ui, editor, name, (title, clip), steps, picture, cut);
    }

    #[allow(clippy::too_many_arguments)]
    fn thumbs(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        name: &str,
        (title, clip): (&String, &Value),
        steps: Vec<Step>,
        picture: &Picture,
        cut: Cut,
    ) {
        let t = theme(ui);
        let most = cut.count(picture.size);
        let now = now(&steps, clip, self.time);
        let high = (ui.available_height() - 34.0).clamp(24.0, 110.0);
        let wide = (high * cut.frame[0] as f32 / cut.frame[1] as f32).clamp(20.0, high * 2.0);
        let mut after = None;
        let mut moved = None;
        let all = ui.available_rect_before_wrap();
        ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (i, step) in steps.iter().enumerate() {
                    let (rect, _) = ui.allocate_exact_size(vec2(wide.max(34.0), high + 18.0), Sense::hover());
                    let tile = Rect::from_min_size(rect.min, vec2(rect.width(), high));
                    let id = ui.scope_id().with(("step", i));
                    let response = ui.interact(tile, id, Sense::click_and_drag());
                    let picked = self.step == Some(i);
                    squares(ui.painter(), tile, t.field, t.raised);
                    if step.frame < most {
                        let part = cut.rect(picture.size, step.frame);
                        let fit = Rect::from_center_size(tile.center(), vec2(wide, high));
                        picture.paint(ui.painter(), part, fit, Color32::WHITE);
                    } else {
                        let font = theme::regular(size::ICON);
                        ui.painter()
                            .text(tile.center(), Align2::CENTER_CENTER, icons::WARNING, font, t.warn);
                    }
                    let line = match (picked, response.hovered()) {
                        (true, _) => Stroke::new(1.5, t.accent),
                        (_, true) => Stroke::new(1.0, t.text_dim),
                        _ => Stroke::new(1.0, t.line),
                    };
                    ui.painter()
                        .rect_stroke(tile, CornerRadius::same(2), line, StrokeKind::Inside);
                    if now == Some(i) && !self.stands {
                        let bar = Rect::from_min_max(tile.left_bottom() - vec2(0.0, 2.5), tile.max);
                        ui.painter().rect_filled(bar, 0.0, t.accent);
                    }
                    if response.clicked() {
                        self.step = Some(i);
                        self.stands = true;
                        self.time = (i as f32 + 0.5) / fps(clip) as f32;
                    }
                    if response.drag_started() {
                        self.dragged = Some(i);
                    }
                    if self.dragged == Some(i) {
                        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    }
                    if let (Some(from), Some(at)) = (self.dragged, ui.input(|i| i.pointer.latest_pos())) {
                        let first = i == 0 && at.x < tile.center().x;
                        let last = i + 1 == steps.len() && at.x > tile.center().x;
                        let step = tile.width() + 5.0;
                        let here = first || last || (at.x - tile.center().x).abs() <= step / 2.0;
                        if here {
                            let to = if at.x > tile.center().x { i + 1 } else { i };
                            let x = if to > i { tile.right() + 2.5 } else { tile.left() - 2.5 };
                            ui.painter().vline(x, tile.y_range(), Stroke::new(2.0, t.accent));
                            moved = Some((from, to));
                        }
                    }
                    let frame = step.frame;
                    let response = response.on_hover_text(format!("Frame {frame}: drag it to another place"));
                    response.context_menu(|ui| {
                        self.step = Some(i);
                        if widgets::menu_item(ui, icons::FLAG_BANNER, "Event…", None, true).clicked() {
                            self.event = Some((i, step.event.clone().unwrap_or_default()));
                            ui.close();
                        }
                        if widgets::menu_item(ui, icons::COPY, "Twice", None, true).clicked() {
                            let mut more = steps.clone();
                            more.insert(
                                i,
                                Step {
                                    event: None,
                                    ..step.clone()
                                },
                            );
                            after = Some((more, "Frames"));
                            ui.close();
                        }
                        if widgets::menu_item(ui, icons::TRASH, "Take out", None, true).clicked() {
                            let mut less = steps.clone();
                            less.remove(i);
                            after = Some((less, "Frames"));
                            ui.close();
                        }
                    });
                    let under = Rect::from_min_max(tile.left_bottom() + vec2(0.0, 2.0), rect.max);
                    if let Some(text) = self.event_of(ui, i, step, under) {
                        let mut all = steps.clone();
                        all[i].event = text;
                        after = Some((all, "Event"));
                    }
                }
            });
        });
        if let Some(from) = self.dragged
            && !ui.input(|i| i.pointer.any_down())
        {
            self.dragged = None;
            if let Some((_, to)) = moved.filter(|(_, to)| *to != from && *to != from + 1) {
                let mut all = steps.clone();
                let step = all.remove(from);
                let to = if to > from { to - 1 } else { to };
                all.insert(to, step);
                self.step = Some(to);
                after = Some((all, "Frames"));
            }
        }
        // Delete takes the picked one out, if the pointer is still here.
        let here = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| all.contains(p));
        if let Some(i) = self.step.filter(|i| here && *i < steps.len())
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace)
            })
        {
            let mut less = steps.clone();
            less.remove(i);
            self.step = (!less.is_empty()).then(|| i.min(less.len() - 1));
            after = Some((less, "Frames"));
        }
        if let Some((steps, label)) = after {
            self.write(editor, name, (title, clip), &steps, label);
        }
    }

    /// What happens at a step, below it: a click types it. The new one, once
    /// that is done.
    fn event_of(&mut self, ui: &mut Ui, i: usize, step: &Step, under: Rect) -> Option<Option<String>> {
        let t = theme(ui);
        if let Some((_, text)) = self.event.as_mut().filter(|(of, _)| *of == i) {
            let done = event_box(ui, i, text, under.min)?;
            let text = text.trim().to_string();
            self.event = None;
            if !done {
                return None;
            }
            let new = (!text.is_empty()).then_some(text);
            return (new != step.event).then_some(new);
        }
        let response = ui.interact(under, ui.scope_id().with(("event", i)), Sense::click());
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Event of step {i}"));
        response.widget_info(|| info.clone());
        let font = theme::regular(size::SMALL);
        let (text, color) = match &step.event {
            Some(event) => (event.as_str(), t.accent),
            None if response.hovered() => ("+ event", t.text_dim),
            None => ("", t.text_faint),
        };
        let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
        let at = Align2::CENTER_CENTER.align_size_within_rect(galley.size().min(under.size()), under);
        let painter = ui.painter().with_clip_rect(under.expand(2.0).intersect(ui.clip_rect()));
        painter.galley(at.min, galley, color);
        if response.clicked() {
            self.event = Some((i, step.event.clone().unwrap_or_default()));
        }
        response.on_hover_text("What the game is told when this frame shows: a step, a hit");
        None
    }

    fn write(&self, editor: &mut Editor, name: &str, (title, clip): (&str, &Value), steps: &[Step], label: &str) {
        let new = with_steps(clip, steps);
        let label = format!("{label} of {title}");
        set(editor, name, &[(&["sheet", "clips", title], Some(new))], &label);
    }

    fn rename(&mut self, editor: &mut Editor, name: &str, (title, clip): (&str, &Value), new: &str) {
        let there = |name: &str| {
            let project = editor.project.as_ref()?;
            let all = asset_settings::said(project, &editor.asset_settings, In::Use, name)
                .ok()?
                .all;
            Some(list(&all)?.contains_key(new))
        };
        if there(name) == Some(true) {
            editor.toast(Weight::Info, format!("There is a clip {new} already"));
            return;
        }
        asset_settings::settle(editor, true);
        let files = uses_of_clips::renamed(editor, name, title, new);
        let sets: [asset_settings::Set; 2] = [
            (&["sheet", "clips", title], None),
            (&["sheet", "clips", new], Some(clip.clone())),
        ];
        let label = format!("Rename clip {title} to {new}");
        asset_settings::change_with(editor, In::Use, &[name.to_string()], label, &|_| sets.to_vec(), files);
        self.open = Some(new.to_string());
    }

    /// Plays the open clip.
    fn play(&mut self, ui: &mut Ui, (title, clip): (&String, &Value), picture: &Picture, cut: Cut) {
        let t = theme(ui);
        let all = ui.available_rect_before_wrap();
        let response = ui.interact(all, ui.scope_id().with("play"), Sense::click());
        let hint = if self.stands { "Play" } else { "Pause" };
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, hint);
        response.widget_info(|| info.clone());
        if response.clicked() {
            self.stands = !self.stands;
            self.step = None;
        }
        let steps = steps(clip);
        let seconds = steps.len() as f32 / fps(clip) as f32;
        if !self.stands && !steps.is_empty() {
            self.time += ui.input(|i| i.stable_dt).min(0.1);
            let once = clip["once"].as_bool().unwrap_or(false);
            // One that stops shows its end for a moment.
            let whole = if once { seconds + 0.7 } else { seconds };
            self.time %= whole.max(1e-3);
            ui.ctx().request_repaint();
        }
        let round = CornerRadius::same(space::ROUND);
        ui.painter().rect_filled(all, round, t.field);
        let frame = now(&steps, clip, self.time).map(|i| steps[i].frame);
        let room = Rect::from_min_max(all.min, all.max - vec2(0.0, 22.0)).shrink(6.0);
        if let Some(frame) = frame.filter(|f| *f < cut.count(picture.size)) {
            let part = cut.rect(picture.size, frame);
            let scale = (room.size() / part.size()).min_elem();
            let scale = if scale > 1.0 { scale.floor() } else { scale };
            let at = Rect::from_center_size(room.center(), part.size() * scale);
            picture.paint(ui.painter(), part, at, Color32::WHITE);
        }
        let icon = if self.stands { icons::PLAY } else { icons::PAUSE };
        let color = if response.hovered() { t.text } else { t.text_dim };
        let text = format!("{icon}  {title}");
        let galley = ui.painter().layout_no_wrap(text, theme::regular(size::SMALL), color);
        let at = Pos2::new(
            (all.center().x - galley.size().x / 2.0).max(all.left() + 6.0),
            all.bottom() - 19.0,
        );
        ui.painter().with_clip_rect(all.shrink(4.0)).galley(at, galley, color);
        response.on_hover_text(hint);
    }
}

/// A box over all else to type the event `of` something in; once that is
/// done, whether it counts.
pub fn event_box(ui: &Ui, of: usize, text: &mut String, at: Pos2) -> Option<bool> {
    let t = theme(ui);
    let edit = TextEdit::singleline(text)
        .hint_text(RichText::new("step, hit…").color(t.text_faint))
        .margin(Margin::symmetric(4, 1))
        .font(theme::regular(size::SMALL));
    let area = egui::Area::new(ui.scope_id().with("event"))
        .order(egui::Order::Foreground)
        .fixed_pos(at);
    let edit = area.show(ui.ctx(), |ui| ui.add_sized(vec2(84.0, 20.0), edit)).inner;
    let id = ui.scope_id().with("event has keys");
    let begun = ui.data(|d| d.get_temp::<usize>(id)) == Some(of);
    if !begun {
        edit.request_focus();
        ui.data_mut(|d| d.insert_temp(id, of));
        return None;
    }
    if edit.has_focus() {
        return None;
    }
    ui.data_mut(|d| d.remove::<usize>(id));
    Some(!ui.input(|i| i.key_pressed(Key::Escape)))
}

/// The step shown `time` seconds after the start.
fn now(steps: &[Step], clip: &Value, time: f32) -> Option<usize> {
    let at = (f64::from(time) * fps(clip)) as usize;
    steps.len().checked_sub(1).map(|last| at.min(last))
}

/// A row of a list: a name, and something small at its end.
pub fn line(ui: &mut Ui, title: &str, about: &str, on: bool, warns: bool) -> egui::Response {
    let t = theme(ui);
    let size = Vec2::new(ui.available_width(), space::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, title);
    response.widget_info(|| info.clone());
    let fill = match (on, response.hovered()) {
        (true, _) => Some(t.selected),
        (_, true) => Some(t.hover),
        _ => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
    }
    let small = theme::regular(size::SMALL);
    let color = if warns { t.warn } else { t.text_faint };
    let end = ui.painter().text(
        rect.right_center() - vec2(8.0, 0.0),
        Align2::RIGHT_CENTER,
        about,
        small,
        color,
    );
    let room = Rect::from_min_max(rect.min + vec2(8.0, 0.0), Pos2::new(end.left() - 6.0, rect.bottom()));
    crate::fields::field_text(ui, room, title, t.text);
    response
}
