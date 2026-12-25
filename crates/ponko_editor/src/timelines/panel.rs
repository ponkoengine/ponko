//! The Animation panel: what is open and how it plays above, the parts and
//! their tracks below, over the seconds.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, DragAndDrop, DragValue, Key, Layout, Modifiers, Popup,
    Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use ponko::timeline::{KeyValue, Property};
use serde_json::{Value, json};

use super::curves::Curves;
use super::file::{self, Picks};
use super::lanes::{self, Ask, Drag, Lanes, ROW};
use super::parts::{self, Who};
use super::rows::{self, Kind, Row};
use super::start::{self, Start};
use super::waves::Waves;
use super::{DRAG, Open, PANEL, add, curve, values};
use crate::editor::{Editor, Request};
use crate::editors::track::{RULER, Track};
use crate::panels::hierarchy::Dragged;
use crate::panels::{Panel, PanelDef, Place};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: PANEL,
        title: "Animation",
        icon: icons::FILM_STRIP,
        place: Place::Bottom,
        order: 15,
        open_by_default: true,
        make: || Box::new(Animation::default()),
    }
}

struct Animation {
    start: Start,
    waves: Waves,
    curves: Curves,
    drag: Option<Drag>,
    /// How wide the names are.
    names: f32,
    /// Where the menu was opened.
    menu_at: f32,
    menu_row: Option<usize>,
    /// The file as it was before its length was dragged.
    before: Option<Value>,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            start: Start::default(),
            waves: Waves::default(),
            curves: Curves::default(),
            drag: None,
            names: 250.0,
            menu_at: 0.0,
            menu_row: None,
            before: None,
        }
    }
}

/// What a click is to do once everything is drawn.
enum Do {
    Lanes(Ask),
    Command(&'static str),
    Open(String),
    Add(Who, add::Add),
    Select(Who),
    Fold(String, bool),
    Mute(Row, bool),
    Remove(Row),
    /// The tracks of this part are for the entities that were dropped, or
    /// for the selected one.
    Point(String, Who),
    Key(usize),
    Curve(Option<Value>),
    Loop(bool),
    /// How long it is to be, and what it was before the drag.
    Length(f32, Value),
    When(Who, usize, &'static str),
    Give,
}

impl Panel for Animation {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(mut open) = editor.timelines.open.take() else {
            self.drag = None;
            self.start.ui(ui, editor);
            return;
        };
        let mut todo = Vec::new();
        keys(ui, editor, &mut open, &mut todo);
        self.header(ui, editor, &mut open, &mut todo);
        if let Some(why) = &open.problem {
            widgets::empty(ui, icons::WARNING, "This animation can't be read", why, |_| {});
        } else {
            self.body(ui, editor, &mut open, &mut todo);
        }
        // A command may have closed it meanwhile, but not here.
        editor.timelines.open = Some(open);
        for one in todo {
            act(editor, one);
        }
    }
}

/// The keys that are the panel's while it was clicked last.
fn keys(ui: &Ui, editor: &mut Editor, open: &mut Open, todo: &mut Vec<Do>) {
    if !open.has_keys || ui.ctx().text_edit_focused() || editor.is_covered() || editor.leaving.is_some() {
        return;
    }
    editor.has_keys(ui.ctx());
    let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    if pressed(Key::Space) {
        todo.push(Do::Command("timeline.play"));
    }
    let end = file::seconds(&open.json);
    let ways = [
        (Key::Home, 0.0),
        (Key::End, end),
        (Key::ArrowLeft, (open.time - STEP).max(0.0)),
        (Key::ArrowRight, open.time + STEP),
    ];
    for (key, to) in ways {
        if pressed(key) {
            open.playing = false;
            open.go_to(to);
        }
    }
    // To the key before and after the cursor.
    let times = || {
        file::tracks(&open.json)
            .iter()
            .flat_map(|track| file::on(track).iter().map(file::at))
    };
    let before = times().filter(|at| *at < open.time - file::SAME).max_by(f32::total_cmp);
    let after = times().filter(|at| *at > open.time + file::SAME).min_by(f32::total_cmp);
    for (key, to) in [(Key::ArrowUp, before), (Key::ArrowDown, after)] {
        if pressed(key)
            && let Some(to) = to
        {
            open.playing = false;
            open.go_to(to);
        }
    }
}

/// How far an arrow key moves the cursor, in seconds.
const STEP: f32 = 0.05;

/// Does what was asked for in the panel.
fn act(editor: &mut Editor, one: Do) {
    match one {
        Do::Lanes(Ask::Edit {
            label,
            joins,
            json,
            picks,
        }) => super::edit(editor, label, joins, |now, _| {
            *now = json;
            picks
        }),
        Do::Lanes(Ask::Add { track, time }) => add_on(editor, track, time),
        Do::Lanes(Ask::Drop { file, part, time }) => {
            let Some(project) = &editor.project else { return };
            let (list, cue) = lanes::cue_of(project.kind(&file), &file);
            super::edit(editor, format!("Add {}", rows::title_of(list)), None, |json, _| {
                let same = |track: &Value| file::part(track) == part && file::list_of(track) == list;
                let track = file::tracks(json).iter().position(same);
                let track = track.unwrap_or_else(|| file::add_track(json, &part, list));
                file::add_cue(json, track, time, cue).into_iter().collect()
            });
        }
        Do::Open(file) => super::open(editor, &file),
        Do::Command(id) => editor.request(Request::Command(id)),
        Do::Add(who, what) => add::add(editor, &who, &what),
        Do::Select(who) => {
            if let Some(level) = editor.level_mut() {
                level.selection.set([who.id()]);
            }
            editor.chosen_files.clear();
        }
        Do::Fold(part, open) => {
            if open {
                editor.timelines.shut.remove(&part);
            } else {
                editor.timelines.shut.insert(part);
            }
        }
        Do::Mute(row, muted) => {
            let label = if muted { "Mute" } else { "Unmute" };
            super::edit(editor, format!("{label} {}", row.label), None, |json, picks| {
                file::mute(json, &row.tracks(), muted);
                picks.clone()
            });
        }
        Do::Remove(row) => super::edit(editor, format!("Remove {}", row.label), None, |json, _| {
            file::remove_tracks(json, &row.tracks());
            Picks::new()
        }),
        Do::Point(part, who) => {
            let root = editor.timelines.open.as_ref().and_then(|open| open.root.clone());
            super::lift(editor);
            let Some(level) = editor.level_mut() else { return };
            let name = root.and_then(|root| parts::named(&mut level.doc, &root, &who));
            let label = parts::label(&level.doc, &who);
            if let Some(name) = name {
                super::edit(editor, format!("Animate {label} Instead"), None, |json, picks| {
                    file::retarget(json, &part, &name);
                    picks.clone()
                });
            }
        }
        Do::Key(track) => {
            let Some(time) = editor.timelines.open.as_ref().map(|open| open.time) else {
                return;
            };
            add_on(editor, track, time);
        }
        Do::Curve(curve) => super::edit(editor, "Change the Curve", None, |json, picks| {
            file::set_curve(json, picks, curve.as_ref());
            picks.clone()
        }),
        Do::Loop(on) => super::edit(editor, "Loop", None, |json, picks| {
            if on {
                json["loop"] = true.into();
            } else if let Some(json) = json.as_object_mut() {
                json.remove("loop");
            }
            picks.clone()
        }),
        Do::Length(long, before) => super::edit(editor, "Change the Length", Some(DRAG), |json, picks| {
            *json = before;
            file::set_length(json, long);
            picks.clone()
        }),
        Do::When(who, at, when) => {
            super::lift(editor);
            let Some(level) = editor.level_mut() else { return };
            let mut all = super::entries(&level.doc, &who);
            let Some(one) = all.get_mut(at) else { return };
            one["when"] = when.into();
            if let Who::Own(id) = who {
                level
                    .doc
                    .edit("Change When It Plays", |tx| tx.set(id, "Timelines", Value::Array(all)));
            }
        }
        Do::Give => {
            let Some(file) = editor.timelines.open.as_ref().map(|open| open.file.clone()) else {
                return;
            };
            let Some(id) = editor.level().and_then(|level| level.selection.primary()) else {
                return;
            };
            super::give(editor, id, super::stem(&file), &file, "asked");
        }
    }
}

/// Puts a key of what the value is then on `track`, or something new.
fn add_on(editor: &mut Editor, track: usize, time: f32) {
    let Some(open) = &editor.timelines.open else { return };
    let Some(there) = file::tracks(&open.json).get(track) else {
        return;
    };
    let list = file::list_of(there);
    if there.get("value").is_none() {
        super::edit(editor, format!("Add {}", rows::title_of(list)), None, |json, _| {
            file::add_cue(json, track, time, add::blank(list)).into_iter().collect()
        });
        return;
    }
    let (Some(value), part) = (file::property(there), file::part(there).to_string()) else {
        return;
    };
    let now = open.timeline.tracks.get(track).and_then(|track| track.value_at(time));
    let now = now.or_else(|| {
        let level = editor.level()?;
        let who = parts::find(&level.doc, open.root.as_ref()?, &part)?;
        values::read(&editor.catalog, &level.doc, &who, &value)
    });
    let Some(now) = now else { return };
    super::edit(editor, format!("Key {}", parts::title(&value)), None, |json, _| {
        [file::set_key(json, &part, &value, time, &now, None)].into()
    });
}

impl Animation {
    fn header(&mut self, ui: &mut Ui, editor: &mut Editor, open: &mut Open, todo: &mut Vec<Do>) {
        let t = theme(ui);
        widgets::toolbar(ui, |ui| {
            self.names_menu(ui, editor, open, todo);
            ui.add_space(space::S);
            let long = file::seconds(&open.json);
            let button = |ui: &mut Ui, id: &'static str, icon: &str, on: bool| {
                let command = crate::commands::find(id);
                let mut hint = command
                    .map(|command| widgets::hint(ui.ctx(), command))
                    .unwrap_or_default();
                match id {
                    "timeline.play" => hint.push_str(" (Space)"),
                    "timeline.start" => hint.push_str(" (Home)"),
                    "timeline.end" => hint.push_str(" (End)"),
                    _ => {}
                }
                widgets::icon_button(ui, icon, on, &hint).clicked()
            };
            if button(ui, "timeline.start", icons::SKIP_BACK, false) {
                open.go_to(0.0);
            }
            let play = if open.playing { icons::PAUSE } else { icons::PLAY };
            if button(ui, "timeline.play", play, open.playing) {
                todo.push(Do::Command("timeline.play"));
            }
            if button(ui, "timeline.end", icons::SKIP_FORWARD, false) {
                open.go_to(long);
            }
            record_button(ui, open, todo);
            let mut time = open.time;
            let field = DragValue::new(&mut time)
                .speed(0.01)
                .range(0.0..=long)
                .max_decimals(3)
                .min_decimals(2)
                .suffix(" s");
            if ui.add(field).on_hover_text("Where the cursor is").changed() {
                open.playing = false;
                open.go_to(time);
            }
            ui.label(RichText::new("of").size(size::SMALL).color(t.text_faint));
            let mut to = long;
            let field = DragValue::new(&mut to)
                .speed(0.01)
                .range(0.01..=3600.0)
                .max_decimals(3)
                .suffix(" s");
            let field = ui.add(field).on_hover_text("How long it is. What is after that goes");
            if !field.has_focus() && !field.dragged() && !field.changed() {
                self.before = None;
            }
            if field.changed() {
                let before = self.before.get_or_insert_with(|| open.json.clone());
                todo.push(Do::Length(to, before.clone()));
            }
            let loops = open.json["loop"] == true;
            if widgets::icon_button(ui, icons::REPEAT, loops, "Start again at its end").clicked() {
                todo.push(Do::Loop(!loops));
            }
            let hint = "Stick to round times, to the cursor and to other keys. Ctrl or Cmd turns it around for a drag";
            if widgets::icon_button(ui, icons::MAGNET, editor.timelines.snaps, hint).clicked() {
                editor.timelines.snaps = !editor.timelines.snaps;
            }
            let curves = editor.timelines.curves;
            if button(ui, "timeline.curves", icons::ACTIVITY, curves) {
                todo.push(Do::Command("timeline.curves"));
            }
            if let Some(root) = open.root.clone() {
                self.add_menu(ui, editor, &root, todo);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "timeline.close", icons::X, false) {
                    todo.push(Do::Command("timeline.close"));
                }
                let width = (ui.available_width() - 160.0).clamp(0.0, 140.0);
                if width > 60.0 {
                    widgets::search(ui, &mut editor.timelines.search, "Search", width);
                }
                match &open.root {
                    Some(root) => when_menu(ui, editor, open, root, todo),
                    None => nobody(ui, editor, todo),
                }
            });
        });
        if open.recording {
            let bar = ui.min_rect();
            let y = bar.bottom() - 1.0;
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(2.0, t.error));
        }
    }

    /// Which animation it is, with the others to choose from.
    fn names_menu(&self, ui: &mut Ui, editor: &Editor, open: &Open, todo: &mut Vec<Do>) {
        let doc = editor.level().map(|level| &level.doc);
        let mut name = super::stem(&open.file).to_string();
        if let (Some(doc), Some(root)) = (doc, &open.root) {
            let all = super::entries(doc, root);
            let one = all.iter().find(|one| one["file"] == open.file.as_str());
            let called = one.and_then(|one| one["name"].as_str()).filter(|name| !name.is_empty());
            name = format!("{}  ·  {}", parts::label(doc, root), called.unwrap_or(&name));
        }
        let button = ui.add(egui::Button::new(start::heading(
            &format!("{name}  {}", icons::CARET_DOWN),
            ui,
        )));
        let button = button.on_hover_text(&open.file);
        Popup::menu(&button).show(|ui| {
            let mut whose: Vec<Who> = open.root.iter().cloned().collect();
            if let Some(id) = editor.level().and_then(|level| level.selection.primary()) {
                whose.extend(Some(Who::Own(id)).filter(|who| !whose.contains(who)));
            }
            for (who, doc) in whose.iter().zip(doc.iter().cycle()) {
                for one in super::entries(doc, who) {
                    let file = one["file"].as_str().unwrap_or("");
                    let name = one["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(file);
                    let icon = if file == open.file {
                        icons::CHECK
                    } else {
                        icons::FILM_STRIP
                    };
                    let label = format!("{}: {name}", parts::label(doc, who));
                    if !file.is_empty() && widgets::menu_item(ui, icon, &label, None, true).clicked() {
                        todo.push(Do::Open(file.to_string()));
                    }
                }
            }
            ui.separator();
            if widgets::menu_item(ui, icons::PLUS, "New Animation…", None, true).clicked() {
                todo.push(Do::Command("timeline.close"));
            }
            let files = editor
                .project
                .as_ref()
                .map(|project| project.of_kind(AssetKind::Timeline));
            let files = files.unwrap_or_default();
            let line = widgets::sub_menu(ui, icons::FILES, "Others in the Project");
            egui::containers::menu::SubMenu::new().show(ui, &line, |ui| {
                ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                    for file in files {
                        if widgets::menu_item(ui, icons::FILM_STRIP, &file, None, true).clicked() {
                            todo.push(Do::Open(file));
                        }
                    }
                });
            });
        });
    }

    fn add_menu(&self, ui: &mut Ui, editor: &Editor, root: &Who, todo: &mut Vec<Do>) {
        let Some(level) = editor.level() else { return };
        let button = ui.add(egui::Button::new(format!("{}  Add", icons::PLUS)));
        Popup::menu(&button).show(|ui| {
            let who = level.selection.primary().map_or_else(|| root.clone(), Who::Own);
            if let Some((who, add)) = add::menu(ui, &editor.catalog, &level.doc, root, &who) {
                todo.push(Do::Add(who, add));
            }
        });
    }

    fn body(&mut self, ui: &mut Ui, editor: &mut Editor, open: &mut Open, todo: &mut Vec<Do>) {
        let t = theme(ui);
        let all = ui.available_rect_before_wrap();
        let names = self.names.clamp(120.0, (all.width() * 0.6).max(120.0));
        let split = all.left() + names;
        let rows = {
            let found = editor
                .level()
                .zip(open.root.as_ref())
                .map(|(level, root)| (&level.doc, root));
            rows::of(&open.json, &editor.timelines, found)
        };
        ui.painter().rect_filled(all, 0.0, t.panel);
        let lanes_rect = Rect::from_min_max(pos2(split, all.top()), all.max);
        ui.painter().rect_filled(lanes_rect, 0.0, t.field);

        // The time, with some room behind the end.
        let long = file::seconds(&open.json);
        let whole = long + (long * 0.12).max(0.1);
        let ruler = Rect::from_min_max(lanes_rect.min, pos2(all.right(), all.top() + RULER + 2.0));
        let seen = lanes_rect.shrink2(vec2(10.0, 0.0));
        let over = ui.interact(lanes_rect, ui.scope_id().with("time"), Sense::hover());
        let track = open.part.track_by(ui, &over, seen, whole, false);
        track.ruler(ui);
        let below = Rect::from_min_max(pos2(all.left(), ruler.bottom()), all.max);
        let after = Rect::from_min_max(pos2(track.x(long).max(lanes_rect.left()), ruler.top()), all.max);
        if after.width() > 0.0 {
            ui.painter()
                .with_clip_rect(lanes_rect)
                .rect_filled(after, 0.0, Color32::from_black_alpha(46));
        }

        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(below));
        inside.set_clip_rect(below.intersect(ui.clip_rect()));
        let waves = &mut self.waves;
        let curves = editor.timelines.curves.then_some(&mut self.curves);
        let lines = curves.is_some();
        let drag = &mut self.drag;
        let (menu_at, menu_row) = (&mut self.menu_at, &mut self.menu_row);
        let area = ScrollArea::vertical().auto_shrink(false).id_salt("tracks");
        // Dragging picks, it doesn't scroll.
        let area = area
            .scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR | egui::scroll_area::ScrollSource::MOUSE_WHEEL);
        area.show_viewport(&mut inside, |ui, _| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let high = (rows.len() as f32 * ROW).max(below.height());
            let (whole, _) = ui.allocate_exact_size(vec2(below.width(), high), Sense::hover());
            let clip = lanes_rect.intersect(ui.clip_rect());
            let lanes = Lanes {
                track,
                rows: &rows,
                top: whole.top(),
                clip,
                snaps: editor.timelines.snaps,
            };
            let room = Rect::from_min_max(pos2(split, whole.top()), whole.max);
            let mut asks = Vec::new();
            let response = if let Some(curves) = curves {
                // What the ruler began is still for the lanes.
                lanes.go_on(ui, open, drag, &mut asks);
                curves.ui(ui, open, &rows, track, clip, lanes.snaps, &mut asks)
            } else {
                let response = ui.interact(room, ui.scope_id().with("lanes"), Sense::click_and_drag());
                lanes.mouse(ui, editor, waves, open, drag, &response, &mut asks);
                lanes.draw(ui, editor, waves, open, drag.as_ref());
                response
            };
            todo.extend(asks.into_iter().map(Do::Lanes));
            if response.secondary_clicked()
                && let Some(at) = response.interact_pointer_pos()
            {
                *menu_at = track.time(at.x).max(0.0);
                *menu_row = Some(((at.y - whole.top()) / ROW) as usize).filter(|row| !lines && *row < rows.len());
            }
            response.context_menu(|ui| {
                lane_menu(ui, editor, open, menu_row.and_then(|row| rows.get(row)), *menu_at, todo);
            });
            for (n, row) in rows.iter().enumerate() {
                let top = whole.top() + n as f32 * ROW;
                let rect = Rect::from_min_max(pos2(whole.left(), top), pos2(split, top + ROW));
                if rect.intersects(ui.clip_rect()) {
                    ui.push_id(n, |ui| name(ui, editor, open, row, rect, todo));
                }
            }
            if rows.is_empty() {
                hint(ui, below, open);
            }
        });

        self.over_time(ui, open, track, ruler);
        // Between the names and the lanes.
        let handle = Rect::from_x_y_ranges(split - 3.0..=split + 3.0, all.y_range());
        let handle = ui.interact(handle, ui.scope_id().with("split"), Sense::drag());
        if handle.hovered() || handle.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.names = names + handle.drag_delta().x;
        ui.painter().vline(split, all.y_range(), Stroke::new(1.0, t.line));
        self.end(ui, open, track, lanes_rect);
        track.cursor_in(ui, open.time, if open.recording { t.error } else { t.accent });
    }

    /// The ruler: a press goes there, and what is picked can be stretched by
    /// its ends.
    fn over_time(&mut self, ui: &Ui, open: &mut Open, track: Track, ruler: Rect) {
        let t = theme(ui);
        let response = ui.interact(ruler, ui.scope_id().with("ruler"), Sense::click_and_drag());
        if response.contains_pointer() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if ui.input(|i| i.pointer.primary_pressed()) && response.contains_pointer() {
            self.drag = Some(Drag::Cursor);
        }
        let span = file::span(&open.json, &open.picks).filter(|span| span[1] - span[0] > file::SAME);
        if let Some(span) = span {
            let [from, to] = span.map(|time| track.x(time));
            let y = ruler.bottom() - 3.0;
            let painter = ui.painter().with_clip_rect(ruler);
            painter.hline(from..=to, y, Stroke::new(3.0, t.accent));
            for (i, x) in [from, to].into_iter().enumerate() {
                let grip = Rect::from_center_size(pos2(x, y - 2.0), vec2(8.0, 10.0));
                let handle = ui.interact(grip.expand(2.0), ui.scope_id().with(("stretch", i)), Sense::drag());
                painter.rect_filled(
                    grip,
                    CornerRadius::same(2),
                    if handle.hovered() { t.text } else { t.accent },
                );
                if ui.input(|i| i.pointer.primary_pressed()) && handle.contains_pointer() {
                    self.drag = Some(Drag::Stretch {
                        base: open.json.clone(),
                        picks: open.picks.clone(),
                        about: span[1 - i],
                        from: span[i],
                    });
                }
                handle.on_hover_text("Drag to stretch what is picked");
            }
        }
        if matches!(self.drag, Some(Drag::Cursor | Drag::Stretch { .. } | Drag::End { .. })) {
            // The lanes go on with it in the next frame.
            ui.ctx().request_repaint();
        }
    }

    /// The end of the timeline, to be dragged.
    fn end(&mut self, ui: &Ui, open: &Open, track: Track, lanes: Rect) {
        let t = theme(ui);
        let x = track.x(file::seconds(&open.json));
        let grip = Rect::from_min_size(pos2(x, lanes.top()), vec2(7.0, RULER));
        if !lanes.x_range().contains(x) {
            return;
        }
        let handle = ui.interact(grip.expand2(vec2(2.0, 0.0)), ui.scope_id().with("end"), Sense::drag());
        let color = if handle.hovered() { t.text } else { t.text_faint };
        ui.painter().vline(x, lanes.y_range(), Stroke::new(1.0, color));
        ui.painter().rect_filled(grip, CornerRadius::same(1), color);
        if handle.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if ui.input(|i| i.pointer.primary_pressed()) && handle.contains_pointer() {
            self.drag = Some(Drag::End {
                base: open.json.clone(),
            });
        }
        handle.on_hover_text("The end. Drag it to make this longer or shorter");
    }
}

fn record_button(ui: &mut Ui, open: &Open, todo: &mut Vec<Do>) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(space::ROW + 2.0, space::ROW + 2.0), Sense::click());
    let can = open.root.is_some();
    let info = egui::WidgetInfo::selected(egui::Role::Button, can, open.recording, "Record");
    response.widget_info(|| info.clone());
    if response.hovered() || open.recording {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(space::ROUND),
            if open.recording {
                t.error.gamma_multiply(0.25)
            } else {
                t.hover
            },
        );
    }
    let color = if can { t.error } else { t.text_faint };
    if open.recording {
        let square = Rect::from_center_size(rect.center(), vec2(9.0, 9.0));
        ui.painter().rect_filled(square, CornerRadius::same(2), color);
    } else {
        ui.painter().circle_filled(rect.center(), 5.0, color);
    }
    let command = crate::commands::find("timeline.record");
    let keys = command
        .map(|command| widgets::hint(ui.ctx(), command))
        .unwrap_or_default();
    let hint = if open.recording {
        "Recording: what you change in the level becomes a key at the cursor. Click to stop".to_string()
    } else {
        format!("{keys}\nWhat you change then becomes keys, and the level stays as it is")
    };
    if response.on_hover_text(hint).clicked() && can {
        todo.push(Do::Command("timeline.record"));
    }
}

/// When it plays by itself.
fn when_menu(ui: &mut Ui, editor: &Editor, open: &Open, root: &Who, todo: &mut Vec<Do>) {
    let t = theme(ui);
    let Some(level) = editor.level() else { return };
    let all = super::entries(&level.doc, root);
    let Some(at) = all.iter().position(|one| one["file"] == open.file.as_str()) else {
        return;
    };
    let now = all[at]["when"].as_str().unwrap_or("asked");
    let text = RichText::new(format!("{}  {}", start::say_when(now), icons::CARET_DOWN)).size(size::SMALL);
    let button = ui.add_enabled(matches!(root, Who::Own(_)), egui::Button::new(text.color(t.text_dim)));
    let button = button.on_hover_text("When it plays in the game");
    Popup::menu(&button).show(|ui| {
        for (word, says) in start::WHEN {
            let icon = if word == now { icons::CHECK } else { "" };
            if widgets::menu_item(ui, icon, says, None, true).clicked() {
                todo.push(Do::When(root.clone(), at, word));
            }
        }
        let name = all[at]["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or(&open.file);
        ui.separator();
        ui.label(
            RichText::new("In the code of the game:")
                .size(size::SMALL)
                .color(t.text_faint),
        );
        let code = format!("ctx.world.play_timeline(it, {name:?});");
        if ui
            .add(egui::Button::new(RichText::new(&code).font(theme::mono(size::SMALL))).frame(false))
            .on_hover_text("Click to copy")
            .clicked()
        {
            ui.ctx().copy_text(code);
        }
    });
}

/// Nobody in the level has it.
fn nobody(ui: &mut Ui, editor: &Editor, todo: &mut Vec<Do>) {
    let t = theme(ui);
    let selected = editor
        .level()
        .and_then(|level| Some(level.doc.label(level.selection.primary()?)));
    if let Some(label) = &selected
        && widgets::small_button(ui, &format!("Play It on {label}")).clicked()
    {
        todo.push(Do::Give);
    }
    let text = if selected.is_some() {
        "Nobody here plays it"
    } else {
        "Nobody here plays it: select somebody"
    };
    ui.label(RichText::new(text).size(size::SMALL).color(t.warn));
}

/// What to do with an animation that has nothing in it.
fn hint(ui: &Ui, rect: Rect, open: &Open) {
    let t = theme(ui);
    let text = if open.recording {
        "Recording. Move the cursor to a time, then move, turn or change anything in the level."
    } else {
        "Press the red button and change something in the level, or add a track."
    };
    let font = theme::regular(size::BODY);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, t.text_faint);
}

/// The left side of a row.
fn name(ui: &mut Ui, editor: &Editor, open: &Open, row: &Row, rect: Rect, todo: &mut Vec<Do>) {
    let t = theme(ui);
    let response = ui.interact(rect, ui.scope_id().with("name"), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &row.label);
    response.widget_info(|| info.clone());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let is_part = matches!(row.kind, Kind::Part(_));
    let selected = is_part
        && row.who.as_ref().is_some_and(
            |who| matches!(who, Who::Own(id) if editor.level().is_some_and(|level| level.selection.contains(*id))),
        );
    if selected {
        painter.rect_filled(rect, 0.0, t.selected);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, t.hover);
    } else if is_part {
        painter.rect_filled(rect, 0.0, t.raised.gamma_multiply(0.45));
    }
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, t.line.gamma_multiply(0.6)),
    );
    let lost = row.who.is_none() && open.root.is_some();
    let tracks = file::tracks(&open.json);
    let muted = row
        .tracks()
        .iter()
        .all(|at| tracks.get(*at).is_some_and(file::is_muted));
    let ink = match (lost || muted, is_part) {
        (true, _) => t.text_faint,
        (_, true) => t.text,
        _ => t.text_dim,
    };
    let middle = rect.center().y;
    let mut left = rect.left() + 8.0;
    if is_part {
        let caret = Rect::from_center_size(pos2(left + 4.0, middle), vec2(16.0, ROW));
        let caret = ui.interact(caret, ui.scope_id().with("fold"), Sense::click());
        let icon = if row.open {
            icons::CARET_DOWN
        } else {
            icons::CARET_RIGHT
        };
        let color = if caret.hovered() { t.text } else { t.text_faint };
        painter.text(
            caret.rect.center(),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::SMALL),
            color,
        );
        if caret.clicked() || response.double_clicked() {
            todo.push(Do::Fold(row.part.clone(), !row.open));
        }
    }
    left += 14.0;
    let icon = if lost && is_part { icons::WARNING } else { row.icon };
    let color = if lost && is_part { t.warn } else { ink };
    painter.text(
        pos2(left + 6.0, middle),
        Align2::CENTER_CENTER,
        icon,
        theme::regular(size::BODY),
        color,
    );
    left += 18.0;
    let mut right = rect.right() - 6.0;
    let small = |ui: &Ui, right: &mut f32, icon: &str, on: bool, hint: &str| {
        let spot = Rect::from_center_size(pos2(*right - 8.0, middle), vec2(18.0, ROW));
        *right -= 19.0;
        let button = ui.interact(spot, ui.scope_id().with(hint), Sense::click());
        let color = match (on, button.hovered()) {
            (true, _) => t.accent,
            (_, true) => t.text,
            _ => t.text_faint,
        };
        painter.text(
            spot.center(),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::BODY),
            color,
        );
        button.on_hover_text(hint).clicked()
    };
    if let Kind::Track(at) = row.kind {
        let track = &tracks[at];
        let here = file::on(track)
            .iter()
            .any(|cue| (file::at(cue) - open.time).abs() < file::SAME);
        let hint = if track.get("value").is_some() {
            "A key at the cursor"
        } else {
            "Add one at the cursor"
        };
        let icon = if track.get("value").is_some() {
            DIAMOND
        } else {
            icons::PLUS
        };
        if small(ui, &mut right, icon, here, hint) {
            todo.push(Do::Key(at));
        }
    }
    if (response.contains_pointer() || muted) && !row.tracks().is_empty() {
        let (icon, hint) = if muted {
            (icons::EYE_SLASH, "Play it again")
        } else {
            (icons::EYE, "Leave it out")
        };
        if small(ui, &mut right, icon, false, hint) {
            todo.push(Do::Mute(row.clone(), !muted));
        }
    }
    if let Kind::Track(at) = row.kind
        && let Some(now) = open.timeline.tracks.get(at).and_then(|track| track.value_at(open.time))
    {
        let value = file::property(&tracks[at]);
        if value == Some(Property::Color)
            && let KeyValue::Numbers(color) = &now
        {
            let mut rgba = [0.0, 0.0, 0.0, 1.0];
            rgba.iter_mut().zip(color.numbers()).for_each(|(to, from)| *to = *from);
            let swatch = Rect::from_center_size(pos2(right - 10.0, middle), vec2(18.0, 11.0));
            painter.rect_filled(swatch, CornerRadius::same(2), crate::fields::color::color32(rgba));
            right -= 24.0;
        } else {
            let text = painter.layout_no_wrap(
                rows::say(&now, value.as_ref()),
                theme::regular(size::SMALL),
                t.text_faint,
            );
            if text.size().x < right - left - 40.0 {
                let width = text.size().x;
                painter.galley(pos2(right - width, middle - text.size().y / 2.0), text, t.text_faint);
                right -= width + 6.0;
            }
        }
    }
    if lost && is_part {
        let text = painter.layout_no_wrap("find…".into(), theme::regular(size::SMALL), t.accent);
        let spot = Rect::from_min_size(pos2(right - text.size().x, rect.top()), vec2(text.size().x, ROW));
        let find = ui.interact(spot, ui.scope_id().with("find"), Sense::click());
        painter.galley(pos2(spot.left(), middle - text.size().y / 2.0), text, t.accent);
        right = spot.left() - 6.0;
        let hint = "There is nothing of this name now. Select what it is, then click here; or drop it on this row";
        if find.on_hover_text(hint).clicked()
            && let Some(id) = editor.level().and_then(|level| level.selection.primary())
        {
            todo.push(Do::Point(row.part.clone(), Who::Own(id)));
        }
    }
    let words = Rect::from_x_y_ranges(left..=right.max(left + 10.0), rect.y_range());
    crate::fields::field_text(ui, words, &row.label, ink);
    if is_part {
        onto(ui, row, rect, &response, todo);
    }
    if response.clicked() {
        match (&row.kind, &row.who) {
            (Kind::Part(_), Some(who)) => todo.push(Do::Select(who.clone())),
            (Kind::Track(at), _) => {
                let picks = (0..file::on(&tracks[*at]).len()).map(|i| (*at, i)).collect();
                todo.push(Do::Lanes(Ask::Edit {
                    label: "",
                    joins: None,
                    json: open.json.clone(),
                    picks,
                }));
            }
            _ => {}
        }
    }
    response.context_menu(|ui| {
        if let (Some(who), Some(root), Some(level)) = (&row.who, &open.root, editor.level()) {
            let line = widgets::sub_menu(ui, icons::PLUS, "Add");
            egui::containers::menu::SubMenu::new().show(ui, &line, |ui| {
                if let Some((who, add)) = add::menu(ui, &editor.catalog, &level.doc, root, who) {
                    todo.push(Do::Add(who, add));
                }
            });
        }
        let (icon, text) = if muted {
            (icons::EYE, "Play It Again")
        } else {
            (icons::EYE_SLASH, "Leave It Out")
        };
        if widgets::menu_item(ui, icon, text, None, true).clicked() {
            todo.push(Do::Mute(row.clone(), !muted));
        }
        if is_part && let Some(level) = editor.level() {
            let selected = level.selection.primary();
            let label = selected.map_or_else(|| "the Selected".to_string(), |id| level.doc.label(id));
            let text = format!("Move {label} Instead");
            if widgets::menu_item(ui, icons::CROSSHAIR, &text, None, selected.is_some()).clicked()
                && let Some(id) = selected
            {
                todo.push(Do::Point(row.part.clone(), Who::Own(id)));
            }
        }
        if widgets::menu_item(ui, icons::TRASH, "Remove", None, true).clicked() {
            todo.push(Do::Remove(row.clone()));
        }
    });
}

/// A small key, as letters have it.
const DIAMOND: &str = "◆";

/// An entity from the hierarchy can be dropped on a part: that one is moved
/// then.
fn onto(ui: &Ui, row: &Row, rect: Rect, response: &egui::Response, todo: &mut Vec<Do>) {
    let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else {
        return;
    };
    let t = theme(ui);
    let hot = response.contains_pointer();
    let line = Stroke::new(
        if hot { 2.0 } else { 1.0 },
        t.accent.gamma_multiply(if hot { 1.0 } else { 0.4 }),
    );
    ui.painter()
        .rect_stroke(rect.shrink(1.0), CornerRadius::same(2), line, StrokeKind::Inside);
    if hot && ui.input(|i| i.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        if let Some(id) = dragged.0.first() {
            todo.push(Do::Point(row.part.clone(), Who::Own(*id)));
        }
    }
}

/// The menu on the lanes.
fn lane_menu(ui: &mut Ui, editor: &Editor, open: &Open, row: Option<&Row>, time: f32, todo: &mut Vec<Do>) {
    let t = theme(ui);
    let tracks = file::tracks(&open.json);
    let mut picked = open
        .picks
        .iter()
        .filter_map(|pick| Some((tracks.get(pick.0)?, file::get(&open.json, *pick)?)));
    let curves: Vec<&str> = picked
        .by_ref()
        .filter(|(track, _)| track.get("value").is_some())
        .map(|(_, key)| curve::name(&key["curve"]).unwrap_or(""))
        .collect();
    if !curves.is_empty() {
        ui.label(
            RichText::new("From here to the next key")
                .size(size::SMALL)
                .color(t.text_dim),
        );
        for (word, says) in curve::CURVES {
            let icon = if curves.iter().all(|curve| *curve == word) {
                icons::CHECK
            } else {
                ""
            };
            if widgets::menu_item(ui, icon, says, None, true).clicked() {
                todo.push(Do::Curve((word != "smooth").then(|| json!(word))));
            }
        }
        ui.separator();
    }
    if let Some(Kind::Track(at)) = row.map(|row| &row.kind) {
        let text = if tracks[*at].get("value").is_some() {
            "Add a Key Here"
        } else {
            "Add One Here"
        };
        if widgets::menu_item(ui, icons::PLUS, text, None, true).clicked() {
            todo.push(Do::Lanes(Ask::Add { track: *at, time }));
        }
    }
    for id in ["edit.copy", "edit.paste", "edit.duplicate", "edit.delete"] {
        let Some(command) = crate::commands::find(id) else {
            continue;
        };
        let can = super::can(editor, id) == Some(true) || (!open.picks.is_empty() && id != "edit.paste");
        if can && widgets::menu_item(ui, command.icon, command.name, command.shortcut().as_ref(), true).clicked() {
            todo.push(Do::Command(command.id));
        }
    }
}
