//! The Settings: how the editor looks, which key does what, what opens the
//! code, and what the mouse does. They are the person's own, for every
//! project; what belongs to a game is in its project file.

use std::collections::HashMap;

use eframe::egui::{
    self, Align, Align2, CornerRadius, Event, Key, KeyboardShortcut, Layout, Modifiers, Rect, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, Vec2, pos2,
};

use super::{Panel, PanelDef, Place};
use crate::editor::{Editor, Request};
use crate::fields::{choice, tick};
use crate::keys::{self, Like, Row};
use crate::theme::{self, Mode, size, space, theme};
use crate::{code, commands, icons, settings, widgets};

inventory::submit! {
    PanelDef {
        id: "settings",
        title: "Settings",
        icon: icons::GEAR,
        place: Place::Middle,
        order: 0,
        open_by_default: false,
        make: || Box::new(SettingsPanel::default()),
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    General,
    #[default]
    Keys,
    Code,
    Mouse,
}

const PAGES: [(Page, &str, &str); 4] = [
    (Page::General, icons::SLIDERS_HORIZONTAL, "General"),
    (Page::Keys, icons::KEYBOARD, "Keys"),
    (Page::Code, icons::CODE, "Code"),
    (Page::Mouse, icons::MOUSE, "Mouse and trackpad"),
];

/// What the next key that is pressed is for.
#[derive(Clone, PartialEq)]
enum Asks {
    /// To find what it does.
    Find,
    /// To do this from now on.
    For(String),
}

#[derive(Default)]
struct SettingsPanel {
    page: Page,
    search: String,
    /// The key that is looked for.
    pressed: Option<KeyboardShortcut>,
    asks: Option<Asks>,
    /// Why something didn't get its key: whose, and the reason.
    refused: Option<(String, String)>,
}

/// How wide a page gets at most: longer lines are hard to follow.
const WIDE: f32 = 660.0;
/// Where what can be set begins, after its name.
const NAMES: f32 = 380.0;
const KEYS: f32 = 132.0;

impl Panel for SettingsPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if self.asks.is_some() {
            self.take(ui, editor);
        }
        let whole = ui.available_rect_before_wrap();
        if whole.width() < 560.0 {
            egui::Frame::new().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                let names: Vec<String> = ["General", "Keys", "Code", "Mouse"].map(String::from).into();
                let now = PAGES.iter().position(|(page, ..)| *page == self.page);
                if let Some(to) = choice::one_of(ui, &names, now, "", &|_| String::new()) {
                    self.page = PAGES[to].0;
                }
            });
            self.page(ui, editor);
            return;
        }
        let (left, right) = whole.split_left_right_at_x(whole.left() + 190.0);
        let t = theme(ui);
        ui.painter()
            .vline(left.right(), whole.y_range(), Stroke::new(1.0, t.line));
        let mut list = ui.new_child(egui::UiBuilder::new().max_rect(left.shrink(8.0)));
        list.spacing_mut().item_spacing.y = 1.0;
        for (page, icon, name) in PAGES {
            if self.tab(&mut list, icon, name, self.page == page) {
                self.page = page;
                self.asks = None;
            }
        }
        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(right));
        self.page(&mut page, editor);
        ui.advance_cursor_after_rect(whole);
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.add_space(space::L);
    ui.label(RichText::new(text).font(theme::medium(size::BODY)).color(t.text));
    ui.add_space(space::XS);
}

/// A line with a name, what it is about under it, and `add` beside that.
fn line(ui: &mut Ui, name: &str, about: &str, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let narrow = ui.available_width() < 420.0;
    let words = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(name);
            if !about.is_empty() {
                let about = RichText::new(about).size(size::SMALL).color(t.text_faint);
                ui.add(egui::Label::new(about).wrap());
            }
        });
    };
    if narrow {
        words(ui);
        ui.add_space(space::XS);
        ui.horizontal(add);
    } else {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(Vec2::new(NAMES, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(NAMES - space::XL);
                words(ui);
            });
            ui.add_space(space::XL);
            let size = Vec2::new(ui.available_width(), space::ROW);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), add);
        });
    }
    ui.add_space(space::L);
}

fn names<const N: usize>(names: [&str; N]) -> Vec<String> {
    names.map(String::from).into()
}

impl SettingsPanel {
    fn tab(&self, ui: &mut Ui, icon: &str, name: &str, on: bool) -> bool {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        let info = egui::WidgetInfo::selected(egui::Role::Tab, true, on, name);
        response.widget_info(|| info.clone());
        let fill = match (on, response.hovered() || response.has_focus()) {
            (true, _) => t.selected,
            (false, true) => t.hover,
            _ => egui::Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
        let at = |x: f32| pos2(rect.left() + x, rect.center().y);
        let dim = if on { t.accent } else { t.text_dim };
        let font = theme::regular(size::ICON);
        ui.painter().text(at(16.0), Align2::CENTER_CENTER, icon, font, dim);
        let font = theme::regular(size::BODY);
        ui.painter().text(at(32.0), Align2::LEFT_CENTER, name, font, t.text);
        response.clicked()
    }

    fn page(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let margin = egui::Margin::symmetric(18, 10);
        if self.page == Page::Keys {
            egui::Frame::new()
                .inner_margin(margin)
                .show(ui, |ui| self.keys(ui, editor));
            return;
        }
        let page = self.page;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(WIDE));
                match page {
                    Page::General => general(ui, editor),
                    Page::Code => code_page(ui, editor),
                    _ => mouse(ui, editor),
                }
            });
        });
    }

    // Keys -------------------------------------------------------------------

    /// The next key is for what was asked, not for the editor.
    fn take(&mut self, ui: &Ui, editor: &mut Editor) {
        editor.captures = Some(ui.ctx().cumulative_frame_nr());
        ui.ctx().request_repaint();
        let mut got = None;
        let away = ui.input_mut(|input| {
            input.events.retain(|event| {
                let clip = |key| Some(KeyboardShortcut::new(Modifiers::COMMAND, key));
                let this = match event {
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some(keys::pressed(*modifiers, *key)),
                    Event::Copy => clip(Key::C),
                    Event::Cut => clip(Key::X),
                    Event::Paste(_) => clip(Key::V),
                    Event::Text(_) => return false,
                    _ => return true,
                };
                got = got.or(this);
                this.is_none()
            });
            input.pointer.any_pressed()
        });
        let Some(keys) = got else {
            if away {
                self.asks = None;
            }
            return;
        };
        let asks = self.asks.take();
        if keys.logical_key == Key::Escape {
            return;
        }
        match asks {
            Some(Asks::Find) => {
                self.pressed = Some(keys);
                self.search.clear();
            }
            Some(Asks::For(id)) => match keys::refuses(&id, &keys) {
                Some(why) => self.refused = Some((id, why)),
                None => {
                    editor.settings.keys.set(&id, Some(keys));
                    editor.settings.save();
                }
            },
            None => {}
        }
    }

    fn keys(&mut self, ui: &mut Ui, editor: &mut Editor) {
        ui.set_max_width(ui.available_width().min(WIDE));
        self.keys_bar(ui, editor);
        ui.add_space(space::S);
        let rows = keys::all(ui.ctx(), &editor.settings.keys);
        let clashes = keys::clashes(&rows);
        let words: Vec<String> = self
            .search
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let shown = |row: &Row| match &self.pressed {
            Some(keys) => row.has(keys),
            None => {
                let name = format!("{} {}", row.name, row.group).to_lowercase();
                words.iter().all(|word| name.contains(word))
            }
        };
        let list: Vec<usize> = (0..rows.len()).filter(|&i| shown(&rows[i])).collect();
        if list.is_empty() {
            let (title, text) = match &self.pressed {
                Some(keys) => (
                    format!("{} does nothing yet", commands::keys_text(ui.ctx(), keys)),
                    "It is free to be given to something.",
                ),
                None => (
                    "Nothing is called that".to_string(),
                    "Try another word, or press the key itself.",
                ),
            };
            widgets::empty(ui, icons::KEYBOARD, &title, text, |_| {});
            return;
        }
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut group = "";
            for i in list {
                let row = &rows[i];
                if row.group != group {
                    group = row.group;
                    heading(ui, group);
                }
                self.key_row(ui, editor, &rows, i, &clashes);
            }
            ui.add_space(space::XL);
        });
    }

    fn keys_bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let narrow = ui.available_width() < 600.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            let rest = if narrow { 124.0 } else { 124.0 + 330.0 };
            let width = (ui.available_width() - rest).max(80.0);
            if widgets::search(ui, &mut self.search, "What it does", width).changed() {
                self.pressed = None;
            }
            let finds = self.asks == Some(Asks::Find);
            let text = match (&self.pressed, finds) {
                (_, true) => "Press a key…".to_string(),
                (Some(keys), _) => format!("{}  {}", commands::keys_text(ui.ctx(), keys), icons::X),
                _ => format!("{}  By key", icons::KEYBOARD),
            };
            let color = if finds || self.pressed.is_some() {
                t.accent
            } else {
                t.text
            };
            let button = egui::Button::new(RichText::new(text).color(color)).min_size(Vec2::new(112.0, space::ROW));
            let hint = "Press a key to see what it does";
            if ui.add(button).on_hover_text(hint).clicked() {
                self.asks = (!finds && self.pressed.is_none()).then_some(Asks::Find);
                self.pressed = None;
            }
            if !narrow {
                keys_like(ui, editor);
            }
        });
        if narrow {
            ui.horizontal(|ui| keys_like(ui, editor));
        }
        let many = editor.settings.keys.changed.len();
        if many > 0 {
            ui.horizontal(|ui| {
                let own = if many == 1 {
                    "One key is your own".into()
                } else {
                    format!("{many} keys are your own")
                };
                ui.label(RichText::new(own).size(size::SMALL).color(t.text_dim));
                if widgets::small_button(ui, "All as they were").clicked() {
                    editor.settings.keys.changed.clear();
                    keys::apply(&editor.settings.keys);
                    editor.settings.save();
                }
            });
        }
    }

    fn key_row(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        rows: &[Row],
        i: usize,
        clashes: &HashMap<usize, Vec<String>>,
    ) {
        let t = theme(ui);
        let row = &rows[i];
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 27.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            if ui.rect_contains_pointer(rect) {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(space::ROUND), t.hover);
            }
            let at = |x: f32| pos2(rect.left() + x, rect.center().y);
            let font = theme::regular(size::ICON);
            ui.painter()
                .text(at(16.0), Align2::CENTER_CENTER, row.icon, font, t.text_dim);
            let words = Rect::from_min_max(
                pos2(rect.left() + 32.0, rect.top()),
                pos2(rect.right() - KEYS - 62.0, rect.bottom()),
            );
            crate::fields::field_text(ui, words, &row.name, t.text);
            let place = Rect::from_min_size(
                pos2(rect.right() - KEYS - 54.0, rect.top() + 2.0),
                Vec2::new(KEYS, space::ROW - 1.0),
            );
            if let Some(fixed) = &row.fixed {
                let font = theme::regular(size::BODY);
                ui.painter().text(
                    place.left_center() + Vec2::new(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    fixed,
                    font,
                    t.text_faint,
                );
            } else if let Some(id) = &row.id {
                self.key_button(ui, editor, row, id, place, clashes.contains_key(&i));
            }
        }
        let below = |ui: &mut Ui, text: String, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                ui.add_space(32.0);
                let text = RichText::new(format!("{}  {text}", icons::WARNING))
                    .size(size::SMALL)
                    .color(t.warn);
                ui.label(text);
                add(ui);
            });
            ui.add_space(space::S);
        };
        let id = row.id.clone().unwrap_or_default();
        if let Some((_, why)) = self.refused.as_ref().filter(|(of, _)| *of == id) {
            below(ui, why.clone(), &mut |_| {});
        }
        if let Some(others) = clashes.get(&i) {
            let keys = row
                .keys
                .map_or_else(String::new, |keys| commands::keys_text(ui.ctx(), &keys));
            let mut only = false;
            below(ui, format!("{keys} is also {}", others.join(" and ")), &mut |ui| {
                let hint = "Takes it away from the others";
                only |= widgets::small_button(ui, "Only here").on_hover_text(hint).clicked();
            });
            if only {
                for other in rows.iter().filter(|other| other.id != row.id && row.clashes(other)) {
                    if let Some(other) = &other.id {
                        editor.settings.keys.set(other, None);
                    }
                }
                editor.settings.save();
            }
        }
    }

    /// The key itself: a click has the next one pressed take its place.
    fn key_button(&mut self, ui: &mut Ui, editor: &mut Editor, row: &Row, id: &str, place: Rect, clashes: bool) {
        let t = theme(ui);
        let whole = place.expand2(Vec2::new(62.0, 2.0));
        let hot = ui.rect_contains_pointer(whole.with_min_x(ui.max_rect().left()));
        let asks = self.asks == Some(Asks::For(id.to_string()));
        let response = ui.interact(place, ui.scope_id().with(("key", id)), Sense::click());
        let line = if asks {
            Stroke::new(1.5, t.accent)
        } else if clashes {
            Stroke::new(1.0, t.warn)
        } else {
            Stroke::new(
                1.0,
                if response.hovered() || response.has_focus() {
                    t.active
                } else {
                    t.line
                },
            )
        };
        let round = CornerRadius::same(space::ROUND);
        ui.painter().rect(place, round, t.field, line, egui::StrokeKind::Inside);
        let (text, color) = match (asks, &row.keys) {
            (true, _) => ("Press a key…".to_string(), t.accent),
            (_, Some(keys)) => (
                commands::keys_text(ui.ctx(), keys),
                if row.changed { t.accent } else { t.text },
            ),
            _ => ("—".to_string(), t.text_faint),
        };
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {text}", row.name));
        response.widget_info(|| info.clone());
        let font = theme::regular(size::BODY);
        ui.painter().text(
            place.left_center() + Vec2::new(8.0, 0.0),
            Align2::LEFT_CENTER,
            text,
            font,
            color,
        );
        if response
            .on_hover_text("Click, then press the key it should have")
            .clicked()
        {
            self.refused = None;
            self.asks = Some(Asks::For(id.to_string()));
        }
        let button = |ui: &mut Ui, x: f32, icon: &str, hint: &str| {
            let rect = Rect::from_center_size(pos2(place.right() + x, place.center().y), Vec2::splat(22.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt((id, hint)));
            widgets::icon_button(&mut ui, icon, false, hint).clicked()
        };
        if row.keys.is_some() && hot && button(ui, 16.0, icons::X, "No key for it") {
            editor.settings.keys.set(id, None);
            editor.settings.save();
        }
        if row.changed && button(ui, 41.0, icons::ARROW_COUNTER_CLOCKWISE, "As it was") {
            editor.settings.keys.reset(id);
            editor.settings.save();
        }
    }
}

fn keys_like(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    ui.add_space(space::S);
    ui.label(RichText::new("Keys like").color(t.text_dim));
    let texts: Vec<String> = Like::ALL.iter().map(|like| like.name().to_string()).collect();
    let now = Like::ALL.iter().position(|like| *like == editor.settings.keys.like);
    let help = |i: usize| match Like::ALL[i] {
        Like::Ponko => "The keys the editor starts with".to_string(),
        like => format!(
            "The keys of {}, and its middle mouse button. Your own keys stay.",
            like.name()
        ),
    };
    if let Some(i) = choice::one_of(ui, &texts, now, "", &help) {
        editor.settings.keys.like = Like::ALL[i];
        keys::apply(&editor.settings.keys);
        editor.settings.save();
    }
}

// The other pages ------------------------------------------------------------

fn general(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    ui.add_space(space::S);
    line(ui, "Theme", "", |ui| {
        let now = usize::from(editor.settings.theme == Mode::Light);
        if choice::one_of(ui, &names(["Dark", "Light"]), Some(now), "", &|_| String::new()).is_some_and(|to| to != now)
        {
            editor.request(Request::Command("view.theme"));
        }
    });
    line(ui, "Size", "How large everything in the window is", |ui| {
        for (icon, id) in [(icons::MINUS, "view.smaller"), (icons::PLUS, "view.larger")] {
            widgets::command_button(ui, editor, id, false);
            if icon == icons::MINUS {
                let percent = format!("{:.0} %", ui.ctx().zoom_factor() * 100.0);
                ui.add_sized([52.0, space::ROW], egui::Label::new(percent));
            }
        }
        if (ui.ctx().zoom_factor() - 1.0).abs() > 0.01 && widgets::small_button(ui, "Usual").clicked() {
            editor.request(Request::Command("view.usual_size"));
        }
    });
    let about = "How often unsaved work is put aside, to have it back after a crash";
    line(ui, "Keep work", about, |ui| {
        let every = [5, 15, 60, 300];
        let now = every.iter().position(|every| *every == editor.settings.keep_every());
        let texts = names(["5 s", "15 s", "1 min", "5 min"]);
        if let Some(i) = choice::one_of(ui, &texts, now, "", &|_| String::new()) {
            editor.settings.keep_every = every[i];
            editor.settings.save();
        }
    });
    let about = "So that Play starts at once. For this project; not on battery.";
    line(ui, "Build when the code changes", about, |ui| {
        tick(ui, &mut editor.workspace.play.background, false);
    });
    let about = "Programs on this computer, such as a script or a coding agent, can do here what you can. What they \
                 change is in the History.";
    line(ui, "Scripts and agents", about, |ui| {
        let mut on = editor.settings.outside;
        if tick(ui, &mut on, false) {
            crate::outside::allow(editor, on);
        }
    });
    ui.separator();
    ui.add_space(space::M);
    let text = "These are yours, for all your games. What belongs to this game, such as the size of its window, is in its \
                project file.";
    ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        if widgets::button(ui, icons::FILE_CODE, "Open project.json").clicked() {
            crate::files::open_outside(editor, "assets/project.json");
        }
        if let Some(folder) = settings::folder()
            && widgets::button(ui, icons::FOLDER_OPEN, "Show the settings file").clicked()
        {
            editor.request(Request::Reveal(folder.join("settings.json")));
        }
    });
}

fn code_page(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    ui.add_space(space::S);
    ui.label("Errors, components and scripts open in this program, at the right line.");
    ui.add_space(space::M);
    let installed = code::installed_once();
    let first = installed.first().map(|i| i.name);
    let now = editor.settings.code_editor.clone();
    let now = now.as_deref().or(first);
    let mut chosen = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let found = installed.iter().map(|i| (i.name, "Found on this computer"));
        for (name, about) in found.chain([(code::SYSTEM, "Whatever the system opens such files with")]) {
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
            let on = now == Some(name);
            let info = egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name);
            response.widget_info(|| info.clone());
            if on || response.hovered() || response.has_focus() {
                let fill = if on { t.selected } else { t.hover };
                ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
            }
            let at = |x: f32| pos2(rect.left() + x, rect.center().y);
            if on {
                let font = theme::regular(size::ICON);
                ui.painter()
                    .text(at(16.0), Align2::CENTER_CENTER, icons::CHECK, font, t.accent);
            }
            let font = theme::regular(size::BODY);
            let text = ui.painter().text(at(32.0), Align2::LEFT_CENTER, name, font, t.text);
            let font = theme::regular(size::SMALL);
            let after = pos2(text.right().max(rect.left() + 140.0) + 14.0, rect.center().y);
            ui.painter().text(after, Align2::LEFT_CENTER, about, font, t.text_faint);
            if response.clicked() {
                chosen = Some(name.to_string());
            }
        }
    });
    ui.add_space(space::L);
    ui.label("Another program");
    let known = now == Some(code::SYSTEM) || installed.iter().any(|i| now == Some(i.name));
    let mut own = if known {
        String::new()
    } else {
        now.unwrap_or_default().to_string()
    };
    let edit = TextEdit::singleline(&mut own)
        .hint_text("my-editor {file}:{line}")
        .desired_width(340.0);
    if ui.add(edit).changed() {
        chosen = Some(own);
    }
    let about = "Its command, with {file}, {line}, {column} and {folder} where they belong";
    ui.label(RichText::new(about).size(size::SMALL).color(t.text_faint));
    if let Some(chosen) = chosen {
        editor.settings.code_editor = (!chosen.trim().is_empty()).then_some(chosen);
        editor.settings.save();
    }
}

fn mouse(ui: &mut Ui, editor: &mut Editor) {
    ui.add_space(space::S);
    let mut now = editor.settings.mouse;
    let usual = editor.settings.keys.like.middle_turns();
    line(ui, "Middle button in 3D", "With Shift it does the other one", |ui| {
        let turns = usize::from(now.middle_turns.unwrap_or(usual));
        if let Some(to) = choice::one_of(ui, &names(["Moves the view", "Turns it"]), Some(turns), "", &|_| {
            String::new()
        }) {
            now.middle_turns = (to != usize::from(usual)).then_some(to == 1);
        }
    });
    line(
        ui,
        "Flying",
        "How fast, with the right button and the keys; the wheel changes it on the way",
        |ui| {
            let speeds = [0.5, 1.0, 2.0, 4.0];
            let speed = speeds.iter().position(|speed| *speed == now.fly());
            if let Some(i) = choice::one_of(ui, &names(["Slow", "Usual", "Fast", "Faster"]), speed, "", &|_| {
                String::new()
            }) {
                now.fly = speeds[i];
            }
        },
    );
    line(ui, "Wheel the other way round", "Towards you comes closer", |ui| {
        tick(ui, &mut now.wheel_back, false);
    });
    line(ui, "Two fingers the other way round", "", |ui| {
        tick(ui, &mut now.fingers_back, false);
    });
    ui.separator();
    heading(ui, "In a level");
    let t = theme(ui);
    egui::Grid::new("what the mouse does")
        .num_columns(2)
        .min_row_height(18.0)
        .spacing([24.0, 5.0])
        .show(ui, |ui| {
            let (middle, shift) = match now.middle_turns.unwrap_or(usual) {
                true => ("Turn around what is in the middle (3D), or move (2D)", "Move the view"),
                false => ("Move the view", "Turn around what is in the middle (3D)"),
            };
            for (what, does) in [
                ("Middle button", middle),
                ("Shift and middle button", shift),
                ("Right button", "Look around and fly (3D), or move (2D)"),
                ("Alt and left button", "Turn around what is in the middle (3D)"),
                ("Wheel, or pinch", "Closer and further"),
                ("Two fingers", "Turn (3D), or move (2D)"),
            ] {
                ui.label(RichText::new(what).color(t.text_dim));
                ui.label(does);
                ui.end_row();
            }
        });
    if now != editor.settings.mouse {
        editor.settings.mouse = now;
        editor.settings.save();
    }
}
