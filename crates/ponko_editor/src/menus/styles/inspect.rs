//! The inspector while a theme is in front: what the picked style says, and
//! for all the rest who says it; or the values of the theme itself.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{self, Color32, Rect, RichText, ScrollArea, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

use super::look::{self, Origin, STATES, title};
use super::{Asking, change, count, state, uses, widget_of};
use crate::document::words;
use crate::editor::{Editor, Request};
use crate::editors::said::segments;
use crate::fields::{self, Ask, Env, Field, pick};
use crate::log::Level as Weight;
use crate::menus::ink::{self, Colored, Ink};
use crate::menus::inspect::row;
use crate::menus::{kinds, tree};
use crate::panels::sections::{self, Part, body, hint, note};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

struct Section {
    key: &'static str,
    icon: &'static str,
    title: &'static str,
    keys: &'static [&'static str],
    rare: &'static [&'static str],
}

const STYLE: [Section; 3] = [
    Section {
        key: "box",
        icon: icons::SQUARE,
        title: "Box",
        keys: &["background", "accent", "border", "border_width", "radius", "padding"],
        rare: &["texture", "slice", "tiled"],
    },
    Section {
        key: "text",
        icon: icons::TEXT_T,
        title: "Text",
        keys: &["color", "font", "text_size", "text_align"],
        rare: &[
            "text_outline",
            "text_outline_width",
            "text_shadow",
            "text_shadow_offset",
            "text_shadow_blur",
            "text_halo",
        ],
    },
    Section {
        key: "sound",
        icon: icons::SPEAKER_HIGH,
        title: "Sound",
        keys: &["sound", "silent"],
        rare: &[],
    },
];

const STATE: [Section; 1] = [Section {
    key: "state",
    icon: icons::CURSOR_CLICK,
    title: "What Changes",
    keys: &["background", "color", "border", "border_width", "scale", "texture"],
    rare: &[],
}];

const THEME: [Section; 4] = [
    Section {
        key: "text",
        icon: icons::TEXT_T,
        title: "Text",
        keys: &["font", "text_size", "title_size"],
        rare: &[],
    },
    Section {
        key: "shape",
        icon: icons::SQUARE,
        title: "Shape",
        keys: &["radius", "border_width", "spacing", "control_height"],
        rare: &[],
    },
    Section {
        key: "motion",
        icon: icons::GAUGE,
        title: "Motion",
        keys: &["transition", "press_scale", "tooltip_delay"],
        rare: &[],
    },
    Section {
        key: "sounds",
        icon: icons::SPEAKER_HIGH,
        title: "Sounds",
        keys: &[
            "sounds.focus",
            "sounds.confirm",
            "sounds.change",
            "sounds.back",
            "sounds.refused",
        ],
        rare: &["sounds.bus", "sounds.volume", "sounds.pitch", "sounds.gap"],
    },
];

/// What the engine has where the theme says nothing.
fn usual(key: &str) -> Value {
    match key {
        "text_size" => json!(18),
        "title_size" => json!(28.8),
        "radius" => json!(6),
        "border_width" | "text_shadow_blur" => json!(0),
        "spacing" => json!(10),
        "transition" => json!(0.1),
        "press_scale" | "scale" | "sounds.volume" => json!(1),
        "tooltip_delay" => json!(0.5),
        "sounds.pitch" => json!(0.04),
        "sounds.gap" => json!(0.06),
        "text_outline_width" => json!(2),
        "text_shadow_offset" => json!([2, 2]),
        "slice" | "padding" => json!(0),
        "tiled" | "text_halo" | "silent" => json!(false),
        _ => Value::Null,
    }
}

fn label(key: &str) -> String {
    let name = match key {
        "accent" => "Highlight",
        "border" => "Edge",
        "border_width" => "Edge Width",
        "radius" => "Round Corners",
        "padding" => "Room Inside",
        "texture" => "Picture",
        "slice" => "Fixed Edge",
        "tiled" => "Repeats",
        "color" => "Text",
        "text_size" => "Size",
        "title_size" => "Title Size",
        "text_align" => "Lines",
        "text_outline" => "Outline",
        "text_outline_width" => "Outline Width",
        "text_shadow" => "Shadow",
        "text_shadow_offset" => "Shadow Falls",
        "text_shadow_blur" => "Shadow Blur",
        "text_halo" => "Soft Edge",
        "scale" => "Drawn Larger",
        "spacing" => "Room Between",
        "control_height" => "Control Height",
        "transition" => "Change Takes",
        "press_scale" => "Size Pressed",
        "tooltip_delay" => "Tooltip After",
        "sounds.focus" => "Comes Upon",
        "sounds.confirm" => "Is Pressed",
        "sounds.change" => "Is Moved",
        "sounds.back" => "Goes Back",
        "sounds.refused" => "Can't Be Used",
        "sounds.pitch" => "Pitch Varies",
        "sounds.gap" => "Time Between",
        _ => return words(key.rsplit('.').next().unwrap_or(key)),
    };
    name.to_string()
}

/// What was done in the panel.
struct Done {
    key: String,
    value: Option<Value>,
    live: bool,
}

/// What the rows are drawn with.
struct Rows<'r, 'e> {
    env: Env<'e>,
    file: &'r str,
    json: &'r Value,
    /// The schemas of the keys.
    schema: &'r Value,
    colors: &'r [(String, egui::Color32)],
    /// The picked style and who is asked for what it doesn't say.
    style: Option<&'r str>,
    order: Vec<String>,
    /// The key of the state, empty for as usual.
    state: &'static str,
    seen: Option<&'r super::Seen>,
    done: Option<Done>,
    goes: Option<Origin>,
}

/// Shows the settings of the theme in front; whether there is one.
pub fn inspect(ui: &mut Ui, editor: &mut Editor) -> bool {
    let Some(name) = super::front(editor) else { return false };
    if editor.chosen_files.iter().any(|file| *file != name) {
        return false;
    }
    let json = super::json(editor, &name);
    let Some(schema) = editor.catalog.file(look::FORMAT) else {
        return false;
    };
    let schema = schema["properties"].clone();
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt("theme settings")
        .auto_shrink(false)
        .show(ui, |ui| {
            match state(editor, &name).picked.clone() {
                Some(style) => {
                    let one = &fields::optional(&schema["styles"]).unwrap_or(&schema["styles"])["additionalProperties"];
                    style_settings(ui, editor, &name, &json, &style, &one["properties"]);
                }
                None => theme_settings(ui, editor, &name, &json, &schema),
            }
            ui.add_space(space::XL);
        });
    true
}

fn heading(ui: &mut Ui, icon: &str, text: &str, more: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(icon).size(18.0).color(t.kind_2d));
        ui.label(RichText::new(text).font(theme::semibold(size::TITLE)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(4.0);
            more(ui);
        });
    });
}

fn style_settings(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value, style: &str, schema: &Value) {
    let widget = look::is_widget(style);
    let icon = if widget {
        kinds::find(style).map_or(icons::SQUARE, |k| k.icon)
    } else {
        icons::PALETTE
    };
    body(ui, |ui| {
        heading(ui, icon, &title(style), |ui| {
            let more = widgets::icon_button(ui, icons::DOTS_THREE_VERTICAL, false, "What can be done with it");
            egui::Popup::menu(&more).show(|ui| super::outline::add_menu(ui, editor, name, Some(style)));
        });
        used_by(ui, editor, name, style);
        based_on(ui, editor, name, json, style);
        let states = states_of(editor, name, style);
        if states.len() > 1 {
            let now = state(editor, name).state;
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let room = vec2(ui.available_width() - 2.0, space::ROW);
                let names: Vec<&str> = states.iter().map(|i| STATES[*i].1).collect();
                let at = states.iter().position(|i| *i == now);
                let picked = ui.allocate_ui(room, |ui| segments(ui, &names, at)).inner;
                if let Some(i) = picked {
                    state(editor, name).state = states[i];
                }
            });
            ui.add_space(space::XS);
        }
    });
    let now = state(editor, name).state;
    let mut order = look::chain(json, style);
    if !widget {
        let kind = super::shown_on(editor, name, style)
            .into_iter()
            .next()
            .unwrap_or_default();
        for widget in widget_of(&kind).into_iter().flat_map(|kind| look::chain(json, kind)) {
            if !order.contains(&widget) {
                order.push(widget);
            }
        }
    }
    let of = STATES[now].0;
    let state_schema = &fields::optional(&schema[of]).unwrap_or(&schema[of]);
    let inner = state_schema["anyOf"]
        .as_array()
        .and_then(|any| any.iter().find(|one| one["type"] == "object"));
    let seen = state(editor, name).seen[now].clone();
    let schema = if of.is_empty() {
        schema
    } else {
        &inner.unwrap_or(state_schema)["properties"]
    };
    let sections: &[Section] = if of.is_empty() { &STYLE } else { &STATE };
    settings(
        ui,
        editor,
        name,
        json,
        Some(style),
        order,
        of,
        seen.as_ref(),
        schema,
        sections,
    );
}

/// The states that a style can say something about.
pub fn states_of(editor: &mut Editor, name: &str, style: &str) -> Vec<usize> {
    let kinds = super::shown_on(editor, name, style);
    let kind = kinds.first().map_or("button", String::as_str);
    let json = super::json(editor, name);
    let ticks = matches!(kind, "toggle" | "radio" | "radio_group" | "tabs" | "list") || matches!(style, "menu_item");
    let acts = kinds::acts(kind) || kind == "radio";
    let has = |i: usize| !json["styles"][style][STATES[i].0].is_null();
    (0..STATES.len())
        .filter(|i| match i {
            0 => true,
            5 => ticks || has(5),
            i => acts || has(*i),
        })
        .collect()
}

fn used_by(ui: &mut Ui, editor: &mut Editor, name: &str, style: &str) {
    let t = theme(ui);
    let places = uses(editor).of(name, style).to_vec();
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let small = |text: String| RichText::new(text).size(size::SMALL).color(t.text_dim);
        if places.is_empty() {
            ui.label(small("No menu has it yet".into()));
            return;
        }
        ui.label(small(format!("{} have it", count(&places))));
        let shown = widgets::small_button(ui, "Show");
        if let [(menu, paths)] = &places[..] {
            if shown.clicked() {
                super::outline::show(editor, menu, paths);
            }
            return;
        }
        egui::Popup::menu(&shown).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (menu, paths) in &places {
                let text = format!("{menu}   {}", paths.len());
                if widgets::menu_item(ui, icons::LAYOUT, &text, None, true).clicked() {
                    super::outline::show(editor, menu, paths);
                    ui.close();
                }
            }
        });
    });
}

fn based_on(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value, style: &str) {
    let t = theme(ui);
    let now = json["styles"][style]["based_on"].as_str();
    let mut all = vec![String::new()];
    let rows = look::tree(json).into_iter().map(|(row, _)| row);
    all.extend(rows.filter(|row| row != style && look::can_follow(json, style, row)));
    let say = |i: usize| if i == 0 { "Nothing".to_string() } else { title(&all[i]) };
    let help = "Whatever this style doesn't say, that one is asked. Without one it is the look of every widget of the \
                kind it is on, such as Button.";
    let picked = row(ui, "Based On", now.is_some(), help, |ui| {
        let at = all.iter().position(|one| one == now.unwrap_or(""));
        let text = RichText::new(format!("{}  {}", at.map_or_else(|| "?".into(), say), icons::CARET_DOWN));
        let text = if now.is_none() { text.color(t.text_dim) } else { text };
        let button = egui::Button::new(text)
            .fill(t.field)
            .truncate()
            .min_size(vec2(ui.available_width(), space::ROW));
        let button = ui.add(button);
        let list = pick::List {
            count: all.len(),
            now: at,
            name: &say,
            about: &|_| String::new(),
            icon: None,
        };
        pick::list(ui, &button, list)
    });
    if let Some(i) = picked {
        let value = (i > 0).then(|| json!(all[i]));
        change(editor, name, "Change Based On", None, |json| {
            look::set(json, style, "", "based_on", value)
        });
    }
}

fn theme_settings(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value, schema: &Value) {
    let t = theme(ui);
    let file = name.rsplit('/').next().unwrap_or(name);
    let title = file.trim_end_matches(".json").trim_end_matches(".theme");
    let used = editor
        .project
        .as_ref()
        .is_some_and(|project| super::is_used(project, name));
    body(ui, |ui| {
        heading(ui, icons::PAINT_BRUSH, &words(title), |_| {});
        if !used {
            note(
                ui,
                icons::WARNING,
                t.warn,
                "The game doesn't say yet that it has this theme.",
            );
        }
        let light = json["base"] == "light";
        let help = "What the theme doesn't say is as in this look of the engine";
        let picked = row(ui, "Begins With", light, help, |ui| {
            segments(ui, &["Dark", "Light"], Some(usize::from(light)))
        });
        if let Some(i) = picked {
            let base = ["dark", "light"][i];
            change(editor, name, "Change What It Begins With", None, |json| {
                json["base"] = base.into()
            });
        }
    });
    settings(ui, editor, name, json, None, Vec::new(), "", None, schema, &THEME);
}

#[expect(
    clippy::too_many_arguments,
    reason = "all that the rows of a style, a state or the theme differ in"
)]
fn settings(
    ui: &mut Ui,
    editor: &mut Editor,
    name: &str,
    json: &Value,
    style: Option<&str>,
    order: Vec<String>,
    state_key: &'static str,
    seen: Option<&super::Seen>,
    schema: &Value,
    sections: &[Section],
) {
    let colors = state(editor, name).colors.clone();
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let mut rows = Rows {
        env: Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept),
        file: name,
        json,
        schema,
        colors: &colors,
        style,
        order,
        state: state_key,
        seen,
        done: None,
        goes: None,
    };
    for section in sections {
        let key = format!("theme/{}", section.key);
        let part = Part {
            key: &key,
            icon: section.icon,
            title: section.title,
            about: "",
            reset: None,
            open: section.key != "sound",
        };
        if !sections::head(ui, &mut rows.env.kept.open, &part).open {
            continue;
        }
        body(ui, |ui| {
            for key in section.keys {
                rows.row(ui, key);
            }
            rows.more(ui, section);
            if section.key == "state" {
                hint(
                    ui,
                    "What a state doesn't say is as usual. Under the mouse and pressed, the colour of the box follows by itself.",
                );
            }
        });
    }
    let (done, goes, asks, cancel) = (
        rows.done.take(),
        rows.goes.take(),
        std::mem::take(&mut rows.env.asks),
        rows.env.cancel,
    );
    drop(rows);
    editor.workspace.fields = kept;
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
    if cancel {
        if let Ok(sheet) = editor.sheet(name) {
            sheet.cancel();
        }
        return;
    }
    if let Some(Origin::Style(to)) = goes {
        let at = state(editor, name).state;
        state(editor, name).pick(Some(to));
        state(editor, name).state = at;
    } else if goes.is_some() {
        state(editor, name).pick(None);
    }
    if let Some(Done { key, value, live }) = done {
        let mut hasher = DefaultHasher::new();
        ("style", style, state_key, &key).hash(&mut hasher);
        let joins = live.then(|| hasher.finish());
        let text = format!("Change {}", label(&key));
        change(editor, name, &text, joins, |json| match (style, key.split_once('.')) {
            (Some(style), _) => look::set(json, style, state_key, &key, value),
            (None, Some((outer, inner))) => {
                let mut map = json[outer].as_object().cloned().unwrap_or_default();
                match value {
                    Some(value) => drop(map.insert(inner.into(), value)),
                    None => drop(map.remove(inner)),
                }
                let map = (!map.is_empty()).then_some(Value::Object(map));
                put(json, outer, map);
            }
            (None, None) => put(json, &key, value),
        });
        ui.ctx().request_repaint();
    }
}

fn put(json: &mut Value, key: &str, value: Option<Value>) {
    match value {
        Some(value) => json[key] = value,
        None => drop(json.as_object_mut().map(|json| json.remove(key))),
    }
}

fn is_color(key: &str) -> bool {
    matches!(
        key,
        "background" | "color" | "accent" | "border" | "text_outline" | "text_shadow"
    )
}

impl Rows<'_, '_> {
    fn own(&self, key: &str) -> Option<&Value> {
        match self.style {
            Some(style) => look::own(self.json, style, self.state, key),
            None => tree::get(self.json, key),
        }
        .filter(|value| !value.is_null())
    }

    fn schema_for(&self, key: &str) -> Value {
        let of = match key.split_once('.') {
            Some((outer, inner)) => {
                let outer = &self.schema[outer];
                &fields::optional(outer).unwrap_or(outer)["properties"][inner]
            }
            None => &self.schema[key],
        };
        of.clone()
    }

    fn row(&mut self, ui: &mut Ui, key: &str) {
        let schema = self.schema_for(key);
        if schema.is_null() {
            return;
        }
        let own = self.own(key).cloned();
        let origin = match (self.style, own.is_some()) {
            (Some(style), true) => Origin::Style(style.to_string()),
            (Some(_), false) => self.origin(key),
            (None, _) => Origin::Theme(None),
        };
        // At the right: back to what it is by itself, or to who says it.
        let whole = ui.available_rect_before_wrap();
        let corner = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
        ui.scope(|ui| {
            ui.set_max_width(whole.width() - 26.0);
            if own.is_none() {
                ui.visuals_mut().override_text_color = Some(theme(ui).text_faint);
            }
            if key == "text_align" {
                self.lines(ui, own.as_ref());
            } else if is_color(key) {
                self.color(ui, key, own.as_ref(), &origin, &schema);
            } else {
                self.value(ui, key, own.as_ref(), &schema);
            }
        });
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner).id_salt(("origin", key)));
        if own.is_some() {
            let back = match self.style {
                Some(style) => {
                    let next: Vec<String> = self.order.iter().filter(|one| *one != style).cloned().collect();
                    let next = look::origin(self.json, &next, self.state, key);
                    format!("Say nothing here. It is said then by: {}", next.title())
                }
                None => "As the engine has it".to_string(),
            };
            if widgets::icon_button(&mut corner, icons::ARROW_COUNTER_CLOCKWISE, false, &back).clicked() {
                self.done = Some(Done {
                    key: key.to_string(),
                    value: None,
                    live: false,
                });
            }
        } else if self.style.is_some() && self.leads(key, &origin) {
            let help = format!("{}. Go there", origin.help());
            if widgets::icon_button(&mut corner, icons::ARROW_BEND_UP_LEFT, false, &help).clicked() {
                self.goes = Some(origin);
            }
        }
    }

    /// Whether there is something to see where `key` comes from.
    fn leads(&self, key: &str, origin: &Origin) -> bool {
        match origin {
            Origin::Made | Origin::Usual => false,
            Origin::Theme(None) => {
                let its = matches!(key, "radius" | "text_size" | "font" | "border_width");
                self.state.is_empty() && its && !self.json[key].is_null()
            }
            Origin::Style(name) => Some(name.as_str()) != self.style,
            Origin::Theme(_) => true,
        }
    }

    /// Where the lines of a text are.
    fn lines(&mut self, ui: &mut Ui, own: Option<&Value>) {
        let help = "Where each line of its text is";
        row(ui, &label("text_align"), own.is_some(), help, |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let mut others = self
                .order
                .iter()
                .filter_map(|name| look::own(self.json, name, "", "text_align"));
            let now = own.or_else(|| others.next()).and_then(Value::as_str);
            for (word, icon, hint) in [
                ("start", icons::TEXT_ALIGN_LEFT, "At the left"),
                ("center", icons::TEXT_ALIGN_CENTER, "In the middle"),
                ("end", icons::TEXT_ALIGN_RIGHT, "At the right"),
            ] {
                if widgets::icon_button(ui, icon, now == Some(word), hint).clicked() {
                    self.done = Some(Done {
                        key: "text_align".into(),
                        value: Some(word.into()),
                        live: false,
                    });
                }
            }
        });
    }

    /// Who says `key`, as the style doesn't.
    fn origin(&self, key: &str) -> Origin {
        look::origin_seen(
            self.json,
            &self.order,
            self.state,
            key,
            self.colors,
            self.seen_color(key),
        )
    }

    fn seen_color(&self, key: &str) -> Option<egui::Color32> {
        let seen = self.seen?;
        Some(match key {
            "background" => seen.background,
            "color" => seen.color,
            "border" => seen.border,
            "accent" => seen.accent,
            _ => return None,
        })
    }

    fn color(&mut self, ui: &mut Ui, key: &str, own: Option<&Value>, origin: &Origin, schema: &Value) {
        let name = label(key);
        let help = schema["description"].as_str().unwrap_or("").to_string();
        let from = match (key, self.seen_color(key)) {
            ("text_outline" | "text_shadow", _) if *origin == Origin::Theme(None) => "None".to_string(),
            (_, Some(Color32::TRANSPARENT)) if *origin == Origin::Theme(None) => "None".to_string(),
            // Every theme has it, without a word in the file.
            _ if own.is_none() && matches!(origin, Origin::Style(name) if Some(name.as_str()) == self.style) => {
                "Of the Engine".to_string()
            }
            _ => origin.title(),
        };
        let seen = self.seen_color(key).filter(|color| color.a() > 0);
        let colored = Colored {
            name: &name,
            named: self.colors,
            now: own.and_then(Value::as_str),
            seen,
            from: &from,
            own: true,
        };
        let env = &mut self.env;
        let done = row(ui, &name, own.is_some(), &help, |ui| ink::field(ui, env, &colored));
        self.done = done
            .map(|done| match done {
                Ink::Once(value) => (value, false),
                Ink::Live(value) => (Some(value), true),
            })
            .map(|(value, live)| Done {
                key: key.to_string(),
                value,
                live,
            })
            .or(self.done.take());
    }

    fn value(&mut self, ui: &mut Ui, key: &str, own: Option<&Value>, schema: &Value) {
        // What others say of it, or the engine.
        let mut base = Value::Null;
        if self.style.is_some() {
            let chain = self
                .order
                .iter()
                .filter_map(|name| look::own(self.json, name, self.state, key));
            let usual_of = self.order.iter().filter_map(|name| look::own(self.json, name, "", key));
            let theme = matches!(key, "radius" | "text_size" | "font" | "border_width").then(|| &self.json[key]);
            let mut all = chain
                .filter(|value| Some(*value) != own)
                .chain(usual_of.filter(|_| !self.state.is_empty()));
            base = all.next().or(theme).cloned().unwrap_or_default();
            if let Some(seen) = self.seen.filter(|_| own.is_none()) {
                match key {
                    "border_width" => base = tree::number(seen.border_width),
                    "text_size" => base = tree::number(seen.text_size),
                    _ => {}
                }
            }
        }
        if base.is_null() {
            base = usual(key);
        }
        let shape = own.unwrap_or(&base);
        let mut always = crate::schema::always(schema);
        // One number for all sides, unless the file has several.
        if matches!(key, "radius" | "padding") {
            always = if shape.is_array() {
                json!({ "type": "array", "items": { "type": "number", "minimum": 0 } })
            } else {
                json!({ "type": "number", "minimum": 0 })
            };
        }
        if always["description"].is_null() {
            always["description"] = schema["description"].clone();
        }
        let mut now = own.cloned().unwrap_or_else(|| base.clone());
        if now.is_null() {
            now = match always["type"].as_str() {
                Some("string") if always["enum"].is_null() => json!(""),
                Some("boolean") => json!(false),
                Some("number" | "integer") => json!(0),
                _ => Value::Null,
            };
        }
        if let Some(name) = now.as_str().filter(|_| matches!(key, "texture" | "font" | "sound")) {
            now = json!(crate::menus::file_from(self.file, name));
        }
        let mark = if own.is_none() { now.clone() } else { base.clone() };
        self.env.line_up(ui);
        let mut field = Field::new(look::FORMAT, &always, Some(&mark), &mut self.env);
        field.path = key.to_string();
        field.label = Some(label(key));
        if fields::show(ui, &mut field, &mut now) {
            let value = match now {
                Value::Null => None,
                Value::String(text) if text.is_empty() => None,
                Value::Number(n) => Some(n.as_f64().map_or(json!(n), |n| tree::number(n as f32))),
                other => Some(other),
            };
            self.done = Some(Done {
                key: key.to_string(),
                value,
                live: true,
            });
        }
    }

    /// Those that few need: what is said, and the others on demand.
    fn more(&mut self, ui: &mut Ui, section: &Section) {
        if section.rare.is_empty() {
            return;
        }
        let id = format!("theme/{}/more", section.key);
        let open = self.env.kept.open.get(&id).copied().unwrap_or(false);
        let mut hidden = 0;
        for key in section.rare {
            // A colour or a picture that is there wants its measures too.
            let with = match *key {
                "slice" | "tiled" => self.own("texture").is_some(),
                "text_outline_width" => self.own("text_outline").is_some(),
                "text_shadow_offset" | "text_shadow_blur" => self.own("text_shadow").is_some(),
                _ => false,
            };
            if open || with || self.own(key).is_some() {
                self.row(ui, key);
            } else {
                hidden += 1;
            }
        }
        if hidden == 0 && !open {
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let text = if open { "Less" } else { "More\u{2026}" };
            let color = theme(ui).text_faint;
            let link = egui::Label::new(RichText::new(text).size(size::SMALL).color(color)).sense(egui::Sense::click());
            if ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.env.kept.open.insert(id, !open);
            }
        });
    }
}

/// Asks for the name of a new style that is made of the node at `path`.
pub fn ask_for_new(editor: &mut Editor, menu: &str, path: &[usize]) {
    let Some(project) = &editor.project else { return };
    let theme = super::theme_for(project, menu);
    let asking = Asking::new(theme, Some((menu.to_string(), path.to_vec())), "", None);
    editor.menus.styles.asking = Some(asking);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_a_theme_is_somewhere_in_the_panel() {
        let mut catalog = crate::schema::Catalog::default();
        catalog.add(&crate::stage::components(), false);
        let theme = &catalog.file(look::FORMAT).unwrap()["properties"];
        let has = |sections: &[Section], key: &str| {
            let is = |list: &[&str]| list.contains(&key);
            sections.iter().any(|s| is(s.keys) || is(s.rare))
        };
        let inner = |value: &Value| fields::optional(value).unwrap_or(value).clone();
        for key in theme.as_object().unwrap().keys() {
            let elsewhere = ["format", "version", "base", "colors", "styles", "sounds"].contains(&key.as_str());
            assert!(elsewhere || has(&THEME, key), "{key}");
        }
        for key in inner(&theme["sounds"])["properties"].as_object().unwrap().keys() {
            assert!(has(&THEME, &format!("sounds.{key}")), "{key}");
        }
        let style = inner(&theme["styles"])["additionalProperties"]["properties"].clone();
        for key in style.as_object().unwrap().keys() {
            let state = STATES.iter().any(|(state, _)| state == key);
            assert!(state || key == "based_on" || has(&STYLE, key), "{key}");
        }
        let hover = inner(&style["hover"]);
        let hover = hover["anyOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["type"] == "object")
            .unwrap();
        for key in hover["properties"].as_object().unwrap().keys() {
            assert!(has(&STATE, key), "{key}");
        }
    }
}
