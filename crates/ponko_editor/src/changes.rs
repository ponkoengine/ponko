//! The list of what an instance has other than its prefab: each change can
//! be taken back, or given to the prefab.

use std::collections::HashMap;

use eframe::egui::{self, Align, Layout, Popup, RichText, ScrollArea, Sense, Ui, Vec2};
use serde_json::Value;

use crate::about::title;
use crate::document::{Document, Id, words};
use crate::editor::Editor;
use crate::fields;
use crate::level::Level;
use crate::overrides::{self, Difference, Files, Target, What};
use crate::theme::{size, space, theme};
use crate::{icons, widgets};

/// What a click in the list asks for.
pub enum Answer {
    TakeBack(Vec<Difference>),
    /// To which of the prefabs they are in: 0 is the instance's own.
    Give(Vec<Difference>, usize),
}

/// What is remembered while the list is open.
#[derive(Default)]
pub struct Changes {
    /// Those that are ticked although they usually aren't, or the other way
    /// round.
    other: Vec<Difference>,
    /// By part: the prefabs a change to it can go to.
    targets: HashMap<Option<String>, Vec<Target>>,
    /// How many instances of the prefab there are.
    count: usize,
}

impl Changes {
    fn is_on(&self, difference: &Difference) -> bool {
        difference.usually() != self.other.contains(difference)
    }

    /// The button with their number, and the list under it.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        editor: &Editor,
        level: &Level,
        id: Id,
        all: &[Difference],
        answer: &mut Option<Answer>,
    ) {
        let own = all.iter().filter(|d| !matches!(d.what, What::Child(_))).count();
        let count = match (own, all.len()) {
            (0, n) => format!("{n} added"),
            (1, _) => "1 change".to_string(),
            (n, _) => format!("{n} changes"),
        };
        let button = widgets::small_button(ui, &format!("{count}  {}", icons::CARET_DOWN));
        let button = button.on_hover_text("What is other here than in the prefab");
        let file = level.doc.entity(id).and_then(|e| e.prefab()).unwrap_or_default();
        if button.clicked() {
            self.other.clear();
            let mut files = Files::of(level);
            let parts = all.iter().map(|d| d.part.clone());
            let of = |part: Option<String>| Some((part.clone(), files.targets(file, part.as_deref()).ok()?));
            self.targets = parts.filter_map(of).collect();
            self.count = overrides::count(editor, Some(level), file);
        }
        Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(380.0)
            .show(|ui| {
                // It has boxes and buttons, not the bare lines of a menu.
                let style = ui.ctx().global_style();
                ui.set_style(style);
                ui.spacing_mut().item_spacing.y = 1.0;
                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for difference in all {
                        self.row(ui, &level.doc, id, difference);
                    }
                });
                ui.separator();
                self.buttons(ui, all, answer);
            });
    }

    fn row(&mut self, ui: &mut Ui, doc: &Document, id: Id, difference: &Difference) {
        let t = theme(ui);
        let (what, was, now) = say(doc, id, difference);
        let size = Vec2::new(ui.available_width(), space::ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let mut on = self.is_on(difference);
        let info = egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &what);
        response.widget_info(|| info.clone());
        if response.hovered() || response.has_focus() {
            let round = egui::CornerRadius::same(space::ROUND);
            ui.painter().rect_filled(rect, round, t.hover);
        }
        let inside = rect.shrink2(Vec2::new(6.0, 0.0));
        let layout = Layout::left_to_right(Align::Center);
        let mut line = ui.new_child(egui::UiBuilder::new().max_rect(inside).layout(layout));
        let ui = &mut line;
        ui.spacing_mut().item_spacing.x = space::S;
        ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, t.text_faint);
        let ticked = ui.checkbox(&mut on, "").clicked();
        if ticked || response.clicked() {
            match self.other.iter().position(|other| other == difference) {
                Some(at) => drop(self.other.remove(at)),
                None => self.other.push(difference.clone()),
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let small = |text: String, color| RichText::new(text).size(size::SMALL).color(color);
            let label = |text| egui::Label::new(text).selectable(false);
            ui.add(label(small(now, t.text)));
            if !was.is_empty() {
                ui.add(label(small(format!("{was} {}", icons::ARROW_RIGHT), t.text_faint)));
            }
            let rest = ui.available_size();
            ui.allocate_ui_with_layout(rest, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(rest.x);
                ui.add(label(RichText::new(what)).truncate());
            });
        });
    }

    fn buttons(&self, ui: &mut Ui, all: &[Difference], answer: &mut Option<Answer>) {
        let t = theme(ui);
        let on: Vec<Difference> = all.iter().filter(|d| self.is_on(d)).cloned().collect();
        let giving = on.iter().any(Difference::can_give);
        let mut own = Vec::new();
        if let Some(first) = on.first() {
            own = self.targets.get(&first.part).cloned().unwrap_or_default();
        }
        // What is in several parts has only the instance's prefab in common.
        if on.iter().any(|d| self.targets.get(&d.part) != Some(&own)) {
            own.truncate(1);
        }
        if on.iter().any(|d| d.part.is_some()) && own.len() == 1 {
            own[0].label = overrides::title(&own[0].file);
        }
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(2.0);
            ui.spacing_mut().item_spacing = Vec2::splat(space::S);
            for (i, target) in own.iter().enumerate() {
                let text = format!("{}  Give to {}", icons::ARROW_UP, target.label);
                let give = ui.add_enabled_ui(giving, |ui| widgets::small_button(ui, &text)).inner;
                let hint = format!("Changes {}, so all its instances have it", target.file);
                if give.on_hover_text(hint).clicked() {
                    *answer = Some(Answer::Give(on.clone(), i));
                    ui.close();
                }
            }
            let text = format!("{}  Take Back", icons::ARROW_COUNTER_CLOCKWISE);
            let back = ui.add_enabled_ui(!on.is_empty(), |ui| widgets::small_button(ui, &text));
            if back.inner.on_hover_text("Be like the prefab again").clicked() {
                *answer = Some(Answer::TakeBack(on.clone()));
                ui.close();
            }
        });
        let others = match self.count.saturating_sub(1) {
            0 => "This is its only instance.".to_string(),
            1 => "1 other instance changes with the prefab.".to_string(),
            n => format!("{n} other instances change with the prefab."),
        };
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(others).size(size::SMALL).color(t.text_faint));
        });
    }
}

/// The start of a long text.
fn clipped(text: &str) -> String {
    match text.char_indices().nth(16) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_string(),
    }
}

/// A change of an instance in words: what, what it was, and what it is.
fn say(doc: &Document, id: Id, difference: &Difference) -> (String, String, String) {
    let short = |value: &Value| match value {
        Value::Number(n) => fields::number::short(n.as_f64().unwrap_or(0.0)),
        Value::String(text) => clipped(&fields::asset::title(text)),
        Value::Bool(on) => if *on { "on" } else { "off" }.to_string(),
        Value::Null => "nothing".to_string(),
        Value::Array(list) if list.len() <= 4 && list.iter().all(Value::is_number) => {
            let each = list.iter().filter_map(Value::as_f64);
            each.map(fields::number::short).collect::<Vec<_>>().join(", ")
        }
        Value::Object(fields) if ["r", "g", "b"].iter().all(|c| fields.contains_key(*c)) => {
            fields::color::hex(fields::color::read(value))
        }
        Value::Array(list) => format!("{} in it", list.len()),
        Value::Object(fields) if fields.len() == 1 => fields.keys().map(|k| words(k)).collect(),
        Value::Object(_) => "other".to_string(),
    };
    let of = difference.part.as_ref();
    let of = of.map(|part| overrides::part_name(doc, id, part));
    let within = |what: String| match &of {
        Some(of) => format!("{of} › {what}"),
        None => what,
    };
    match &difference.what {
        What::Field(component, path, was, now) => {
            let parts: Vec<String> = path.split('.').filter(|p| !p.is_empty()).map(words).collect();
            let mut field = title(component);
            if !parts.is_empty() {
                field = [field, parts.join(" ")].join(" › ");
            }
            (within(field), short(was), short(now))
        }
        What::Added(name) => (within(title(name)), String::new(), "added".into()),
        What::Removed(name) => (within(title(name)), String::new(), "left out".into()),
        What::Gone => (of.clone().unwrap_or_default(), String::new(), "left out".into()),
        What::Child(child) => (doc.label(*child), String::new(), "added under it".into()),
        What::Lost(name, _) if name.is_empty() => {
            (of.clone().unwrap_or_default(), String::new(), "gone from it".into())
        }
        What::Lost(name, path) => {
            let field = if path.is_empty() {
                title(name)
            } else {
                format!("{} › {}", title(name), words(path))
            };
            (within(field), String::new(), "gone from it".into())
        }
    }
}
