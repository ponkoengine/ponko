//! The inspector while a menu is in front: the settings of what is picked,
//! as plain choices where that says more than a number, and of the menu
//! itself while nothing is.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Popup, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};
use ponko::ui::UiPose;
use serde_json::{Value, json};

use super::ink::{self, Colored, Ink};
use super::styles::{self, look};
use super::tree::{self, Flow, Path};
use super::{canvas, change, kinds, names, preview, rules, state};
use crate::document::words;
use crate::editor::{Editor, Request};
use crate::editors::said::segments;
use crate::fields::number::{self, Number};
use crate::fields::{self, Ask, Env, Field, pick};
use crate::log::Level as Weight;
use crate::panels::sections::{self, Part, body, hint, note};
use crate::project::AssetKind;
use crate::texts::{self, Texts};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// A change that was made in the panel: of a key of all picked nodes.
struct Edit {
    label: String,
    joins: Option<u64>,
    set: Vec<(String, Option<Value>)>,
}

impl Edit {
    /// A step of its own.
    fn once(label: &str, set: Vec<(&str, Option<Value>)>) -> Self {
        Self {
            label: label.to_string(),
            joins: None,
            set: set.into_iter().map(|(key, value)| (key.to_string(), value)).collect(),
        }
    }

    /// One that goes on while the mouse is down, or while somebody types.
    fn live(key: &str, value: Option<Value>) -> Self {
        let mut hasher = DefaultHasher::new();
        ("menu", key).hash(&mut hasher);
        Self {
            label: format!("Change {}", label(key)),
            joins: Some(hasher.finish()),
            set: vec![(key.to_string(), value)],
        }
    }
}

/// The keys of a node by what they are about; those that few need come after
/// the bar.
struct Section {
    key: &'static str,
    icon: &'static str,
    title: &'static str,
    keys: &'static [&'static str],
    rare: &'static [&'static str],
    open: bool,
}

const SECTIONS: [Section; 5] = [
    Section {
        key: "text",
        icon: icons::TEXT_T,
        title: "Text",
        keys: &["text", "placeholder", "text_size", "text_align", "color", "wrap"],
        rare: &[
            "text_key",
            "placeholder_key",
            "max_length",
            "font",
            "fit",
            "rich",
            "italic",
        ],
        open: true,
    },
    Section {
        key: "content",
        icon: icons::LIST_BULLETS,
        title: "What It Shows",
        keys: &[
            "file",
            "texture",
            "value",
            "min",
            "max",
            "items",
            "selected",
            "row",
            "columns",
            "row_height",
            "empty",
            "headers",
            "chart",
        ],
        rare: &["step", "item_keys", "empty_key", "region", "slice", "tiled"],
        open: true,
    },
    Section {
        key: "does",
        icon: icons::CURSOR_CLICK,
        title: "What It Does",
        keys: &["action", "closes_screen", "shown", "enabled"],
        rare: &[
            "sound",
            "silent",
            "tooltip",
            "tooltip_key",
            "draggable",
            "drop_target",
            "pointer_events",
            "resizable",
            "closable",
            "collapsible",
            "neighbors",
            "fine",
        ],
        open: true,
    },
    Section {
        key: "look",
        icon: icons::PALETTE,
        title: "Look",
        keys: &["style", "background", "accent", "border", "border_width", "radius"],
        rare: &["hover", "pressed", "disabled", "turn", "pivot", "glides", "clip"],
        open: true,
    },
    Section {
        key: "said",
        icon: icons::SPEAKER_HIGH,
        title: "For a Screen Reader",
        keys: &["accessible_name", "accessible_description", "live"],
        rare: &["accessible_name_key"],
        open: false,
    },
];

/// What a player reads, or hears: it stands in the menu, or in the languages
/// of the project under the key that `text_key` and so on name.
const READ: [&str; 5] = ["text", "placeholder", "tooltip", "empty", "accessible_name"];

/// Keys that have a place of their own in the panel.
const ELSEWHERE: [&str; 5] = ["kind", "name", "layout", "children", "set"];

/// What a key is called where its own name says too little.
pub(super) fn label(key: &str) -> String {
    let name = match key {
        "layout.width" => "Width",
        "layout.height" => "Height",
        "layout.gap" => "Gap",
        "layout.padding" => "Room Inside",
        "layout.margin" => "Room Around",
        "layout.flow" => "Goes",
        "layout.align" => "Across",
        "layout.align_self" => "Across",
        "layout.spread" => "Along",
        "layout.grow" => "Share of the Rest",
        "layout.aspect" => "Width per Height",
        "layout.columns" => "Columns",
        "layout.span" => "Covers",
        "layout.offset" => "Distance",
        "layout.wrap" => "New Lines",
        "layout.min_width" => "Never Narrower",
        "layout.max_width" => "Never Wider",
        "layout.min_height" => "Never Lower",
        "layout.max_height" => "Never Higher",
        "layout.bleed" => "To the Edges",
        "layout.mirror" => "Mirrored",
        "text_key" => "By Its Name",
        "placeholder" => "While Empty",
        "placeholder_key" => "The Same by Name",
        "max_length" => "Most Letters",
        "text_size" => "Size",
        "text_align" => "Lines Are",
        "wrap" => "New Lines",
        "fit" => "Shrinks Down To",
        "rich" => "Has [b]Marks[/b]",
        "texture" => "Picture",
        "region" => "Part of It",
        "slice" => "Edge That Stays",
        "tiled" => "Repeats",
        "row" => "Row File",
        "row_height" => "Row Height",
        "empty" => "While Empty",
        "headers" => "Names",
        "closes_screen" => "Closes Menu",
        "shown" => "Is There",
        "enabled" => "Can Be Used",
        "draggable" => "Can Be Dragged",
        "drop_target" => "Takes Dropped",
        "pointer_events" => "Stops the Mouse",
        "accent" => "Highlight",
        "border" => "Edge",
        "border_width" => "Edge Width",
        "radius" => "Round Corners",
        "hover" => "Under the Mouse",
        "disabled" => "Switched Off",
        "turn" => "Turned",
        "pivot" => "Turns Around",
        "glides" => "Children Glide",
        "fine" => "Is Fine",
        "clip" => "Cut at Its Edge",
        "accessible_name" => "Is Called",
        "accessible_name_key" => "The Same by Name",
        "accessible_description" => "Then Says",
        "live" => "Says Changes",
        _ => return words(key.rsplit('.').next().unwrap_or(key)),
    };
    name.to_string()
}

/// The name of the setting that says `key` in all languages.
fn by_key(key: &str) -> String {
    format!("{key}_key")
}

/// What the panel draws with.
struct Panel<'p, 'e> {
    env: Env<'e>,
    texts: &'e Texts,
    node: &'p Value,
    /// The file that it is in.
    name: &'p str,
    /// The schemas of its keys, and of those of its layout.
    schema: &'p Value,
    layout: &'p Value,
    colors: &'p [(String, Color32)],
    /// The names of what a controller can stand on.
    controls: &'p [String],
    /// The theme that it has: the file, and what is in it.
    theme: (Option<String>, Value),
    /// What it is drawn with, and the state in which it is shown.
    seen: Option<&'p preview::Seen>,
    pose: Option<UiPose>,
    edit: Option<Edit>,
    /// The style that is to be opened, or the theme.
    goes: Option<Option<String>>,
    /// What is to become of its look.
    look: Option<ForLook>,
    /// The file as it is without a rule, the rule that is chosen, and the
    /// value of one whose mark was clicked.
    base: &'p Value,
    rule: Option<usize>,
    ruled: Option<(usize, String)>,
}

impl Panel<'_, '_> {
    /// A mark beside the line that began at `top` if a rule changes `key`.
    fn mark(&mut self, ui: &Ui, top: f32, key: &str) {
        let Some(name) = self.node["name"].as_str() else { return };
        let by = rules::that_change(self.base, name, Some(key));
        let own = self.rule.filter(|at| by.contains(at));
        if self.rule.is_some() && own.is_none() {
            return;
        }
        let Some(&at) = own.as_ref().or(by.first()) else { return };
        let titles: Vec<String> = by.iter().map(|at| rules::title(&self.base["when"][*at])).collect();
        let hint = if own.is_some() {
            "Changed by this rule. Click to have it as always".to_string()
        } else {
            format!("It has another value when: {}. Click to see it", titles.join("; "))
        };
        if rules::mark(ui, top, ui.max_rect().left(), key, &hint) {
            self.ruled = Some((at, key.to_string()));
        }
    }
}

/// What can be done with the look of a node.
enum ForLook {
    /// Everything with this style looks like it.
    Into(String),
    New,
    Away,
}

/// Shows the settings of the menu in front; whether there is one.
pub fn inspect(ui: &mut Ui, editor: &mut Editor) -> bool {
    let Some(name) = super::front(editor) else { return false };
    // The file itself was picked among the files, or another one.
    if editor.chosen_files.iter().any(|file| *file != name) {
        return false;
    }
    let json = super::json(editor, &name);
    if !json["root"].is_object() {
        return false;
    }
    super::tidy(editor, &name, &json);
    let picked = state(editor, &name).picked.clone();
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt("menu settings")
        .auto_shrink(false)
        .show(ui, |ui| {
            match picked.last().and_then(|path| Some((path, tree::node(&json, path)?))) {
                Some((path, node)) => node_settings(ui, editor, &name, &json, path, node, picked.len()),
                None => menu_settings(ui, editor, &name, &json),
            }
            ui.add_space(space::XL);
        });
    true
}

/// The schema of a node of `kind`.
fn schema_of(editor: &Editor, kind: &str) -> Option<Value> {
    let file = editor.catalog.file(super::FORMAT)?;
    let nodes = file["properties"]["root"]["anyOf"].as_array()?;
    let is = |node: &&Value| node["properties"]["kind"]["enum"][0] == kind;
    nodes.iter().find(is).cloned()
}

fn node_settings(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value, path: &Path, node: &Value, count: usize) {
    let kind = tree::kind(node).to_string();
    head(ui, editor, name, path, node, count);
    let Some(schema) = schema_of(editor, &kind) else {
        body(ui, |ui| {
            note(
                ui,
                icons::WARNING,
                theme(ui).warn,
                &format!("The engine has no \u{201c}{kind}\u{201d}."),
            );
        });
        return;
    };
    let own = state(editor, name).placed(path).map(|p| p.rect);
    let room = path
        .split_last()
        .and_then(|(_, up)| state(editor, name).placed(up))
        .map(|p| p.room);
    let colors = state(editor, name).colors.clone();
    let controls = super::route::controls(json);
    let parent = path.split_last().and_then(|(_, up)| tree::node(json, up));
    let (seen, pose) = (state(editor, name).seen.clone(), state(editor, name).pose);
    let theme_file = editor
        .project
        .as_ref()
        .and_then(|project| styles::theme_for(project, name));
    let theme_json = theme_file.as_ref().map(|file| super::json(editor, file));
    let rule = state(editor, name).rule;
    let base = editor
        .sheet(name)
        .map(|sheet| sheet.value().clone())
        .unwrap_or_default();
    let properties = &schema["properties"];
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let mut panel = Panel {
        env: Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept),
        texts: &editor.texts,
        node,
        name,
        schema: properties,
        layout: &fields::optional(&properties["layout"]).unwrap_or(&properties["layout"])["properties"],
        colors: &colors,
        controls: &controls,
        theme: (theme_file.clone(), theme_json.unwrap_or_default()),
        seen: seen.get(path),
        pose,
        edit: None,
        goes: None,
        look: None,
        base: &base,
        rule,
        ruled: None,
    };
    // The box of a whole screen is as large as the window.
    let whole = path.is_empty() && kind != "panel";
    let own_size = ["width", "height", "margin", "max_width"]
        .iter()
        .any(|key| !node["layout"][key].is_null());
    let laid = kind != "slot" && kind != "tab" && (!whole || own_size);
    if laid {
        place(ui, &mut panel, path, parent, own, room);
    }
    let bare = kind == "button" && tree::children(node).is_empty();
    if kinds::holds(&kind) && kind != "part" && !bare {
        inside(ui, &mut panel, own);
    }
    if kind == "part" {
        part_values(ui, &mut panel, name, &kind);
    }
    for section in &SECTIONS {
        section_of(ui, &mut panel, section);
    }
    others(ui, &mut panel);
    let (mut edit, asks, cancel) = (panel.edit.take(), std::mem::take(&mut panel.env.asks), panel.env.cancel);
    let (goes, look) = (panel.goes.take(), panel.look.take());
    let ruled = panel.ruled.take();
    drop(panel);
    editor.workspace.fields = kept;
    if let Some(translated) = answer(editor, name, node, asks) {
        edit = Some(translated);
    }
    if let (Some((at, key)), Some(id)) = (ruled, node["name"].as_str()) {
        if rule.is_some() {
            rules::take_back(editor, name, at, id, &key);
        } else {
            state(editor, name).rule = Some(at);
        }
    }
    if let (Some(style), Some(file)) = (goes, &theme_file) {
        styles::go_to(editor, file, style.as_deref());
    }
    match look {
        Some(ForLook::New) => styles::ask_for_new(editor, name, path),
        Some(ForLook::Into(style)) => styles::put_into(editor, name, path, &style),
        Some(ForLook::Away) => styles::take_away(editor, name),
        None => {}
    }
    if cancel {
        if let Ok(sheet) = editor.sheet(name) {
            sheet.cancel();
        }
        return;
    }
    if let Some(edit) = edit {
        let picked = state(editor, name).picked.clone();
        change(editor, name, &edit.label, edit.joins, |json| {
            for path in &picked {
                for (key, value) in &edit.set {
                    match key.strip_prefix("set.") {
                        Some(key) => {
                            let mut set = tree::node(json, path)?["set"].clone();
                            if !set.is_object() {
                                set = json!({});
                            }
                            match value {
                                Some(value) => set[key] = value.clone(),
                                None => drop(set.as_object_mut()?.remove(key)),
                            }
                            let empty = set.as_object().is_none_or(serde_json::Map::is_empty);
                            tree::set(json, path, "set", (!empty).then_some(set));
                        }
                        None => tree::set(json, path, key, value.clone()),
                    }
                }
            }
            Some(picked)
        });
        ui.ctx().request_repaint();
    }
}

/// Does what the fields asked for; what is to change in the menu for it.
fn answer(editor: &mut Editor, name: &str, node: &Value, asks: Vec<Ask>) -> Option<Edit> {
    let mut edit = None;
    for ask in asks {
        match ask {
            Ask::Show(name) => {
                editor.show_in_files = Some(name);
                editor.request(Request::Panel("files"));
            }
            Ask::Say(text) => editor.toast(Weight::Info, text),
            Ask::Text(key) => {
                editor.texts.go = Some((key, 0));
                editor.request(Request::Panel("texts"));
            }
            Ask::Translate(_, of, text) => {
                let Some(key) = texts::translate(editor, &text, &wish(name, node, &of, &text)) else {
                    continue;
                };
                editor.texts.go = Some((key.clone(), 1));
                let said = format!("The text is {key} in the translations now");
                editor.toast_with(Weight::Info, said, Some(("Show", "texts.open")));
                let named = by_key(&of);
                let set = vec![(of.as_str(), None), (named.as_str(), Some(json!(key)))];
                edit = Some(Edit::once("Translate", set));
            }
            _ => {}
        }
    }
    edit
}

/// What the text of a node would be called among the translations:
/// `pause.go_on`, the menu and the name it has there, or how it begins.
fn wish(menu: &str, node: &Value, of: &str, text: &str) -> String {
    let file = menu.rsplit('/').next().unwrap_or(menu);
    let own = node["name"].as_str().map(texts::part).filter(|name| !name.is_empty());
    let own = own.unwrap_or_else(|| {
        let words: Vec<&str> = text.split_whitespace().take(4).collect();
        texts::part(&words.join(" "))
    });
    let more = if of == "text" { "" } else { of };
    let last = [own.as_str(), more].into_iter().filter(|part| !part.is_empty());
    let last = last.collect::<Vec<_>>().join("_");
    let menu = texts::part(file.trim_end_matches(".json"));
    let parts = [menu, last].into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(".")
}

/// The texts of a menu that are in one language only: where they are, the
/// setting, and what they say.
fn untranslated(json: &Value) -> Vec<(Path, &'static str, String)> {
    let mut found = Vec::new();
    tree::each(json, &mut |path, node| {
        for key in READ {
            let text = node[key].as_str().unwrap_or("");
            if fields::text::has_words(text) && node[by_key(key).as_str()].is_null() {
                found.push((path.to_vec(), key, text.to_string()));
            }
        }
    });
    found
}

/// Gives all texts of a menu keys, so that they can be said in all languages.
fn translate_all(editor: &mut Editor, name: &str, json: &Value) {
    let found = untranslated(json);
    let wishes: Vec<(String, String)> = found
        .iter()
        .filter_map(|(path, of, text)| Some((text.clone(), wish(name, tree::node(json, path)?, of, text))))
        .collect();
    let Some(keys) = texts::translate_all(editor, &wishes) else {
        return;
    };
    editor.texts.go = keys.first().map(|key| (key.clone(), 1));
    let picked = state(editor, name).picked.clone();
    change(editor, name, "Translate the Menu", None, |json| {
        for ((path, of, _), key) in found.iter().zip(&keys) {
            tree::set(json, path, of, None);
            tree::set(json, path, &by_key(of), Some(json!(key)));
        }
        Some(picked)
    });
    let said = match keys.as_slice() {
        [key] => format!("The text is {key} in the translations now"),
        _ => format!("{} texts are in the translations now", keys.len()),
    };
    editor.toast_with(Weight::Info, said, Some(("Show", "texts.open")));
}

/// What it is and what code calls it, and the states it can be seen in.
fn head(ui: &mut Ui, editor: &mut Editor, name: &str, path: &Path, node: &Value, count: usize) {
    let t = theme(ui);
    let kind = tree::kind(node);
    body(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(kinds::icon(kind)).size(18.0).color(t.kind_2d));
            let title = if count > 1 {
                format!("{count} Things")
            } else {
                kinds::name(kind).to_string()
            };
            let title = ui.label(RichText::new(title).font(theme::semibold(size::TITLE)));
            if let Some(kind) = kinds::find(kind) {
                title.on_hover_text(kind.help);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                let more = widgets::icon_button(ui, icons::DOTS_THREE_VERTICAL, false, "What can be done with it");
                Popup::menu(&more).show(|ui| super::context_menu(ui, editor, name));
                if !path.is_empty() {
                    let up = widgets::icon_button(ui, icons::ARROW_BEND_UP_LEFT, false, "Pick the box it is in");
                    if up.clicked() {
                        state(editor, name).pick(path[..path.len() - 1].to_vec());
                    }
                }
            });
        });
        if count == 1 && kind != "slot" {
            name_field(ui, editor, name, path, node);
        }
        let states = stated(kind);
        if states {
            let poses = [
                ("Usual", None),
                ("Hover", Some(UiPose::Hovered)),
                ("Pressed", Some(UiPose::Pressed)),
                ("Focus", Some(UiPose::Focused)),
                ("Off", Some(UiPose::Disabled)),
            ];
            let now = poses.iter().position(|(_, pose)| *pose == state(editor, name).pose);
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let room = vec2(ui.available_width() - 2.0, space::ROW);
                let picked = ui
                    .allocate_ui(room, |ui| segments(ui, &poses.map(|(name, _)| name), now))
                    .inner;
                if let Some(i) = picked {
                    state(editor, name).pose = poses[i].1;
                }
            });
            ui.add_space(space::XS);
        }
    });
}

/// Whether a widget looks different under the mouse, pressed and so on.
fn stated(kind: &str) -> bool {
    kinds::acts(kind) || kind == "radio"
}

fn name_field(ui: &mut Ui, editor: &mut Editor, name: &str, path: &Path, node: &Value) {
    let before = node["name"].as_str().unwrap_or("").to_string();
    let id = ui.scope_id().with(("menu name", path));
    let help = "What code finds it by. Things that only stand there need none.";
    row(ui, "Name", !before.is_empty(), help, |ui| {
        let mut typed: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| before.clone());
        let edit = egui::TextEdit::singleline(&mut typed)
            .id(id.with("edit"))
            .hint_text("none")
            .margin(egui::Margin::symmetric(8, 4))
            .desired_width(ui.available_width());
        let edit = ui.add(edit);
        if edit.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, typed.clone()));
        }
        if edit.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(id));
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && typed.trim() != before {
                super::outline::set_name(editor, name, path, typed.trim());
            }
        }
    });
}

/// A line with a name at its left, as [`fields::show`] draws them.
pub(super) fn row<R>(ui: &mut Ui, name: &str, changed: bool, help: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme(ui);
    let rect = ui.available_rect_before_wrap();
    let wide = (rect.width() * 0.36).clamp(70.0, 170.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(14.0);
        let (place, title) = ui.allocate_exact_size(vec2(wide - space::S, space::ROW), Sense::hover());
        let color = if changed { t.text } else { t.text_dim };
        let painter = ui.painter().with_clip_rect(place.expand(1.0).intersect(ui.clip_rect()));
        let font = theme::regular(size::BODY);
        painter.text(place.left_center(), Align2::LEFT_CENTER, name, font, color);
        if !help.is_empty() {
            title.on_hover_text(help);
        }
        ui.add_space(space::S);
        let layout = egui::Layout::left_to_right(egui::Align::Min);
        let room = vec2(ui.available_width().max(40.0), space::ROW);
        ui.allocate_ui_with_layout(room, layout, |ui| ui.push_id(name, add).inner)
            .inner
    })
    .inner
}

fn part_head(ui: &mut Ui, panel: &mut Panel, key: &str, icon: &str, title: &str, open: bool) -> bool {
    let key = format!("menu/{key}");
    let part = Part {
        key: &key,
        icon,
        title,
        about: "",
        reset: None,
        open,
    };
    sections::head(ui, &mut panel.env.kept.open, &part).open
}

/// Where it is and how large.
fn place(ui: &mut Ui, panel: &mut Panel, path: &Path, parent: Option<&Value>, own: Option<Rect>, room: Option<Rect>) {
    if !part_head(ui, panel, "place", icons::FRAME_CORNERS, "Place and Size", true) {
        return;
    }
    let node = panel.node;
    let layout = &node["layout"];
    let pin = tree::pin(node);
    let root = path.is_empty();
    body(ui, |ui| {
        if !root {
            let now = usize::from(pin.is_some());
            let help =
                "In the flow it follows the thing before it. Pinned, it keeps to a side or corner of its box.   P";
            panel.mark(ui, ui.cursor().top(), "layout.pin");
            let picked = row(ui, "Stands", pin.is_some(), help, |ui| {
                segments(ui, &["In the Flow", "Pinned"], Some(now))
            });
            match (picked, own, room) {
                (Some(0), ..) => {
                    let set = vec![("layout.pin", None), ("layout.offset", None)];
                    panel.edit = Some(Edit::once("Put into the Flow", set));
                }
                (Some(_), Some(own), Some(room)) => {
                    let (pin, by) = canvas::pin_for(own, room);
                    let mut set = vec![("layout.pin", Some(json!(pin))), ("layout.offset", canvas::offset(by))];
                    set.extend(super::kept_width(parent, node, own));
                    panel.edit = Some(Edit::once("Pin", set));
                }
                _ => {}
            }
        }
        if let Some(pin) = pin {
            pins(ui, panel, pin);
            let old = [0, 1].map(|i| layout["offset"][i].as_f64().unwrap_or(0.0));
            let mut new = old;
            let help = "How far from there, to the right and down. Less than nothing is to the left and up.";
            panel.mark(ui, ui.cursor().top(), "layout.offset");
            row(ui, "Distance", old != [0.0; 2], help, |ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                let wide = (ui.available_width() - space::S) / 2.0;
                for (i, tag) in ["X", "Y"].into_iter().enumerate() {
                    let number = Number {
                        tag: Some((tag, theme(ui).axes[i])),
                        ..Number::default()
                    };
                    number::edit(ui, i, wide, &number, &mut panel.env, &mut new[i]);
                }
            });
            if new != old {
                let value =
                    (new != [0.0; 2]).then(|| json!([tree::number(new[0] as f32), tree::number(new[1] as f32)]));
                panel.edit = Some(Edit::live("layout.offset", value));
            }
        }
        if pin != Some("fill") {
            for (key, across) in [("layout.width", true), ("layout.height", false)] {
                let now = own.map(|r| if across { r.width() } else { r.height() });
                length(ui, panel, key, now);
            }
        }
        if let Some(parent) = parent.filter(|_| pin.is_none()) {
            let flow = tree::flow(parent);
            if flow == Flow::Grid {
                key_row(ui, panel, "layout.span");
            }
            let usual = parent["layout"]["align"].as_str().unwrap_or("stretch");
            align(ui, panel, "layout.align_self", flow != Flow::Row, usual);
        }
        let rare = [
            "min_width",
            "max_width",
            "min_height",
            "max_height",
            "aspect",
            "grow",
            "margin",
            "bleed",
            "mirror",
        ];
        let rare = rare.map(|key| format!("layout.{key}"));
        more(ui, panel, "place", &rare.iter().map(String::as_str).collect::<Vec<_>>());
    });
}

/// The nine places to pin to, as a picture of the box.
fn pins(ui: &mut Ui, panel: &mut Panel, now: &str) {
    let help = "The side, corner or middle that it keeps to when the window has another size";
    row_high(ui, "Keeps To", help, 62.0, |ui| {
        let t = theme(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(96.0, 60.0), Sense::hover());
        let round = CornerRadius::same(space::ROUND);
        ui.painter()
            .rect(rect, round, t.field, Stroke::new(1.0, t.line), StrokeKind::Inside);
        for (y, line) in canvas::PINS.iter().enumerate() {
            for (x, pin) in line.iter().enumerate() {
                let cell = rect.size() / 3.0;
                let at = Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * cell, cell);
                let response = ui.interact(at, ui.scope_id().with(*pin), Sense::click());
                let on = *pin == now;
                let info = egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, words(pin));
                response.widget_info(|| info.clone());
                let hot = response.hovered() || response.has_focus();
                let color = if on {
                    t.accent
                } else if hot {
                    t.text
                } else {
                    t.text_faint
                };
                let long = if on { 7.0 } else { 4.0 };
                ui.painter()
                    .rect_filled(Rect::from_center_size(at.center(), Vec2::splat(long)), 1.5, color);
                if response.on_hover_text(words(pin)).clicked() && !on {
                    let set = vec![("layout.pin", Some(json!(pin))), ("layout.offset", inward(pin))];
                    panel.edit = Some(Edit::once(&format!("Pin to {}", words(pin)), set));
                }
            }
        }
        ui.add_space(space::M);
        let fill = now == "fill";
        let text = format!("{}  Fill", icons::ARROWS_OUT);
        if ui
            .selectable_label(fill, text)
            .on_hover_text("Cover all of its box")
            .clicked()
            && !fill
        {
            let set = vec![
                ("layout.pin", Some(json!("fill"))),
                ("layout.offset", None),
                ("layout.width", None),
                ("layout.height", None),
            ];
            panel.edit = Some(Edit::once("Cover the Box", set));
        }
    });
}

/// A little away from the sides it is pinned to.
fn inward(pin: &str) -> Option<Value> {
    let part = canvas::part_of(pin);
    canvas::offset((Vec2::splat(0.5) - part) * 32.0)
}

fn row_high(ui: &mut Ui, name: &str, help: &str, high: f32, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let rect = ui.available_rect_before_wrap();
    let wide = (rect.width() * 0.36).clamp(70.0, 170.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(14.0);
        let (place, title) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
        let font = theme::regular(size::BODY);
        let at = pos2(place.left(), place.top() + space::ROW / 2.0);
        ui.painter().text(at, Align2::LEFT_CENTER, name, font, t.text_dim);
        title.on_hover_text(help);
        add(ui);
    });
}

/// A width or height: as its content wants, all there is, or a number.
fn length(ui: &mut Ui, panel: &mut Panel, key: &str, now: Option<f32>) {
    panel.mark(ui, ui.cursor().top(), key);
    let value = tree::get(panel.node, key).cloned().unwrap_or_default();
    let which = match &value {
        Value::Null => 0,
        Value::String(text) if text == "auto" => 0,
        Value::String(text) if text == "fill" => 1,
        Value::String(_) => 3,
        _ => 2,
    };
    let mut out = None;
    let help = "Fit: as its content needs. Fill: all the room there is. px: a size that stays. %: a share of its box.";
    row(ui, &label(key), !value.is_null(), help, |ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        let number = which >= 2;
        let wide = ui.available_width();
        let choices = if number { (wide * 0.62).max(112.0) } else { wide };
        let picked = ui
            .allocate_ui(vec2(choices, space::ROW), |ui| {
                segments(ui, &["Fit", "Fill", "px", "%"], Some(which))
            })
            .inner;
        let measured = now.unwrap_or(100.0).round();
        match picked {
            Some(0) => out = Some((false, None)),
            Some(1) => out = Some((false, Some(json!("fill")))),
            Some(2) => out = Some((false, Some(tree::number(measured)))),
            Some(_) => out = Some((false, Some(json!("50%")))),
            None => {}
        }
        if number {
            let share = which == 3;
            let said = value
                .as_f64()
                .or_else(|| value.as_str()?.trim_end_matches('%').trim().parse().ok());
            let mut n = said.unwrap_or(0.0);
            let kind = Number {
                least: 0.0,
                unit: if share { "%".into() } else { String::new() },
                ..Number::default()
            };
            let wide = ui.available_width();
            if number::edit(ui, 0, wide, &kind, &mut panel.env, &mut n) {
                let n = tree::number(n as f32);
                out = Some((true, Some(if share { json!(format!("{n}%")) } else { n })));
            }
        }
    });
    if let Some((live, value)) = out {
        panel.edit = Some(if live {
            Edit::live(key, value)
        } else {
            Edit::once(&format!("Change {}", label(key)), vec![(key, value)])
        });
    }
}

/// Where things are across the flow, or along it, as pictures.
fn align(ui: &mut Ui, panel: &mut Panel, key: &str, sideways: bool, usual_align: &str) {
    panel.mark(ui, ui.cursor().top(), key);
    let along = key == "layout.spread";
    // Across a column is from left to right.
    let level = sideways != along;
    let choices: [(&str, &str, &str); 4] = match (along, level) {
        (false, true) => [
            ("start", icons::ALIGN_LEFT, "Left"),
            ("center", icons::ALIGN_CENTER_HORIZONTAL, "Middle"),
            ("end", icons::ALIGN_RIGHT, "Right"),
            ("stretch", icons::ARROWS_OUT_LINE_HORIZONTAL, "As wide as there is room"),
        ],
        (false, false) => [
            ("start", icons::ALIGN_TOP, "Top"),
            ("center", icons::ALIGN_CENTER_VERTICAL, "Middle"),
            ("end", icons::ALIGN_BOTTOM, "Bottom"),
            ("stretch", icons::ARROWS_OUT_LINE_VERTICAL, "As high as there is room"),
        ],
        (true, true) => [
            ("start", icons::ALIGN_LEFT, "At the left"),
            ("center", icons::ALIGN_CENTER_HORIZONTAL, "In the middle"),
            ("end", icons::ALIGN_RIGHT, "At the right"),
            (
                "between",
                icons::ARROWS_OUT_LINE_HORIZONTAL,
                "Apart: the room between them",
            ),
        ],
        (true, false) => [
            ("start", icons::ALIGN_TOP, "At the top"),
            ("center", icons::ALIGN_CENTER_VERTICAL, "In the middle"),
            ("end", icons::ALIGN_BOTTOM, "At the bottom"),
            (
                "between",
                icons::ARROWS_OUT_LINE_VERTICAL,
                "Apart: the room between them",
            ),
        ],
    };
    let now = tree::get(panel.node, key).and_then(Value::as_str).map(str::to_string);
    let help = help_of(panel, key);
    let usual = if along { "start" } else { usual_align };
    let name = if level { "Horizontal" } else { "Vertical" };
    row(ui, name, now.is_some(), &help, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        for (word, icon, hint) in choices {
            let on = now.as_deref().unwrap_or(usual) == word;
            if widgets::icon_button(ui, icon, on, hint).clicked() {
                let value = (word != usual).then(|| json!(word));
                panel.edit = Some(Edit::once(&format!("Change {}", label(key)), vec![(key, value)]));
            }
        }
    });
}

/// How what is in it is laid out.
fn inside(ui: &mut Ui, panel: &mut Panel, own: Option<Rect>) {
    let _ = own;
    if !part_head(ui, panel, "inside", icons::STACK, "What Is in It", true) {
        return;
    }
    let node = panel.node;
    let flow = tree::flow(node);
    body(ui, |ui| {
        let now = match flow {
            Flow::Row => 0,
            Flow::Column => 1,
            Flow::Grid => 2,
        };
        let help = "How the things in it follow each other";
        panel.mark(ui, ui.cursor().top(), "layout.flow");
        let picked = row(ui, "Goes", false, help, |ui| {
            segments(ui, &["Across", "Down", "Grid"], Some(now))
        });
        if let Some(i) = picked {
            // A row that goes down is a column.
            let kind = ["row", "column", "grid"][i];
            let plain = matches!(tree::kind(node), "row" | "column" | "grid");
            let set = if plain {
                vec![("kind", Some(json!(kind))), ("layout.flow", None)]
            } else {
                vec![("layout.flow", Some(json!(kind)))]
            };
            panel.edit = Some(Edit::once(&format!("Turn into a {}", kinds::name(kind)), set));
        }
        if flow == Flow::Grid {
            key_row(ui, panel, "layout.columns");
        }
        key_row(ui, panel, "layout.gap");
        key_row(ui, panel, "layout.padding");
        align(ui, panel, "layout.align", flow != Flow::Row, "stretch");
        if flow != Flow::Grid {
            align(ui, panel, "layout.spread", flow != Flow::Row, "start");
        }
        let rare: &[&str] = match flow {
            Flow::Row => &["layout.wrap"],
            Flow::Grid => &["layout.row_height"],
            Flow::Column => &[],
        };
        for key in rare {
            key_row(ui, panel, key);
        }
    });
}

fn section_of(ui: &mut Ui, panel: &mut Panel, section: &Section) {
    let has = |key: &&&str| panel.schema.get(**key).is_some();
    let keys: Vec<&str> = section.keys.iter().filter(has).copied().collect();
    let rare: Vec<&str> = section.rare.iter().filter(has).copied().collect();
    let said = keys.iter().chain(&rare).any(|key| !panel.node[*key].is_null());
    if keys.is_empty() && rare.is_empty() {
        return;
    }
    if !part_head(
        ui,
        panel,
        section.key,
        section.icon,
        section.title,
        section.open || said,
    ) {
        return;
    }
    body(ui, |ui| {
        for key in keys {
            key_row(ui, panel, key);
        }
        more(ui, panel, section.key, &rare);
    });
}

/// Settings that few need: those that are said, and the others on demand.
fn more(ui: &mut Ui, panel: &mut Panel, section: &str, rare: &[&str]) {
    if rare.is_empty() {
        return;
    }
    let id = format!("menu/{section}/more");
    let open = panel.env.kept.open.get(&id).copied().unwrap_or(false);
    let mut hidden = 0;
    let is_said = |key: &str| tree::get(panel.node, key).is_some();
    let rare: Vec<(&str, bool)> = rare
        .iter()
        // The key of a text stands where the text would.
        .filter(|key| !(is_said(key) && READ.iter().any(|read| by_key(read) == **key)))
        .map(|key| (*key, is_said(key) || is_said(&by_key(key))))
        .collect();
    for (key, said) in rare {
        if open || said {
            key_row(ui, panel, key);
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
        let link = egui::Label::new(RichText::new(text).size(size::SMALL).color(color)).sense(Sense::click());
        if ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            panel.env.kept.open.insert(id, !open);
        }
    });
}

fn schema_for<'p>(panel: &Panel<'p, '_>, key: &str) -> &'p Value {
    match key.strip_prefix("layout.") {
        Some(key) => &panel.layout[key],
        None => &panel.schema[key],
    }
}

fn help_of(panel: &Panel, key: &str) -> String {
    let schema = schema_for(panel, key);
    schema["description"].as_str().unwrap_or("").to_string()
}

/// Whether a key can be a value of the game.
fn can_be_bound(key: &str) -> bool {
    matches!(
        key,
        "shown"
            | "enabled"
            | "value"
            | "selected"
            | "texture"
            | "color"
            | "background"
            | "hover"
            | "pressed"
            | "disabled"
            | "accent"
            | "border"
    )
}

fn is_color(key: &str) -> bool {
    matches!(
        key,
        "color" | "background" | "hover" | "pressed" | "disabled" | "accent" | "border"
    )
}

/// One setting by its key.
fn key_row(ui: &mut Ui, panel: &mut Panel, key: &str) {
    if schema_for(panel, key).is_null() {
        return;
    }
    panel.mark(ui, ui.cursor().top(), key);
    let value = tree::get(panel.node, key).cloned().unwrap_or_default();
    let bound = value
        .as_str()
        .is_some_and(|text| text.starts_with('{') && text.ends_with('}'));
    if can_be_bound(key) {
        // At the right, whether the game says it.
        let whole = ui.available_rect_before_wrap();
        let button = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
        ui.scope(|ui| {
            ui.set_max_width(whole.width() - 26.0);
            if bound {
                bound_row(ui, panel, key, &value);
            } else {
                plain_row(ui, panel, key, value.clone());
            }
        });
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(button).id_salt(("bound", key)));
        let hint = if bound {
            "The game says it while it runs. Click to say it here"
        } else {
            "Let the game say it while it runs"
        };
        if widgets::icon_button(&mut corner, icons::BRACKETS_CURLY, bound, hint).clicked() {
            let value = if bound {
                None
            } else {
                let name = panel.node["name"].as_str().unwrap_or(match key {
                    "shown" => "visible",
                    "enabled" => "usable",
                    other => other,
                });
                Some(json!(format!("{{{name}}}")))
            };
            panel.edit = Some(Edit::once(&format!("Change {}", label(key)), vec![(key, value)]));
        }
    } else {
        plain_row(ui, panel, key, value);
    }
}

/// The name of the value that the game gives.
fn bound_row(ui: &mut Ui, panel: &mut Panel, key: &str, value: &Value) {
    let t = theme(ui);
    let mut name = value.as_str().unwrap_or("").trim_matches(['{', '}']).to_string();
    let help = help_of(panel, key);
    row(ui, &label(key), true, &help, |ui| {
        let edit = egui::TextEdit::singleline(&mut name)
            .prefix(RichText::new("ui.set  ").size(size::SMALL).color(t.text_faint))
            .font(theme::mono(size::BODY))
            .margin(egui::Margin::symmetric(8, 4))
            .desired_width(ui.available_width());
        if ui.add(edit).changed() {
            let clean: String = name
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '/'))
                .collect();
            if !clean.is_empty() {
                panel.edit = Some(Edit::live(key, Some(json!(format!("{{{clean}}}")))));
            }
        }
    });
}

/// What a setting is when nobody says it, where the editor knows.
fn usual(kind: &str, key: &str) -> Value {
    match (key, kind) {
        ("shown" | "enabled" | "pointer_events" | "closable" | "resizable", _) => json!(true),
        ("closes_screen" | "silent" | "draggable" | "drop_target" | "rich" | "italic" | "tiled" | "clip", _)
        | ("collapsible" | "wrap" | "layout.wrap", _) => json!(false),
        ("value", "toggle") => json!(false),
        ("value" | "min", "number_field") => json!(0),
        ("max", "number_field") => json!(100),
        ("value", "slider" | "progress") => json!(0.0),
        ("value", "split") => json!(0.5),
        ("selected", _) => json!(0),
        ("columns", "list") => json!(1),
        ("text_size", "title") => json!(28.8),
        ("text_size", _) => json!(18),
        ("layout.gap", "row" | "column" | "grid" | "panel" | "button") => json!(10),
        ("layout.padding", "panel") => json!(20),
        ("layout.columns", _) => json!(2),
        ("border_width", _) => json!(0),
        ("radius", "button" | "panel" | "text_input" | "dropdown") => json!(6),
        ("turn" | "layout.grow", _) => json!(0),
        _ => Value::Null,
    }
}

fn plain_row(ui: &mut Ui, panel: &mut Panel, key: &str, value: Value) {
    if is_color(key) {
        color_row(ui, panel, key, &value);
        return;
    }
    let kind = tree::kind(panel.node);
    let read = READ.contains(&key);
    let value = match &panel.node[by_key(key).as_str()] {
        Value::String(key) if read => json!(key),
        _ => value,
    };
    let own = schema_for(panel, key);
    let help = own["description"].clone();
    let base = usual(kind, key);
    // What it is now says which of several forms it has.
    let sides = value.as_array().map(Vec::len);
    let schema = match key {
        "layout.columns" | "layout.span" if sides.is_none() => json!({ "type": "integer", "minimum": 1 }),
        "value" => match kind {
            "toggle" => json!({ "type": "boolean" }),
            "number_field" => json!({ "type": "number" }),
            _ => json!({ "type": "number", "minimum": 0, "maximum": 1 }),
        },
        "layout.gap" | "layout.padding" | "layout.margin" | "radius" => match sides {
            Some(count) => {
                several(ui, panel, key, &value, count);
                return;
            }
            None => json!({ "type": "number", "minimum": 0 }),
        },
        "region" => {
            part_of_picture(ui, panel, &value);
            return;
        }
        "text_align" => {
            text_align(ui, panel, &value);
            return;
        }
        "shown" | "enabled" => json!({ "type": "boolean" }),
        "style" => {
            style_row(ui, panel, &value);
            return;
        }
        "neighbors" => {
            neighbors(ui, panel, &value);
            return;
        }
        "fine" => {
            fine(ui, panel, &value);
            return;
        }
        "file" | "row" => json!({ "type": "string", "x-ponko-asset": "menu" }),
        _ => crate::schema::always(own),
    };
    let mut schema = schema;
    if schema["description"].is_null() {
        schema["description"] = help;
    }
    let splits = matches!(key, "layout.gap" | "layout.padding" | "layout.margin" | "radius");
    let mut now = if value.is_null() { base.clone() } else { value.clone() };
    if now.is_null() {
        now = match schema["type"].as_str() {
            Some("string") if schema["enum"].is_null() => json!(""),
            Some("boolean") => json!(false),
            Some("array") => json!([]),
            Some("number" | "integer") => json!(0),
            _ => Value::Null,
        };
    }
    // What it is about has no usual value that a dot would tell it from.
    let about = matches!(
        key,
        "text" | "action" | "texture" | "file" | "row" | "items" | "headers" | "value"
    );
    let mark = if about || (base.is_null() && value.is_null()) {
        now.clone()
    } else {
        base.clone()
    };
    // Beside the menu's own file, or from the assets folder.
    let named = matches!(key, "file" | "row" | "texture" | "font" | "sound");
    if let Some(file) = now.as_str().filter(|_| named) {
        now = json!(super::file_from(panel.name, file));
    }
    let whole = ui.available_rect_before_wrap();
    let mut changed = false;
    ui.scope(|ui| {
        if splits {
            ui.set_max_width(whole.width() - 26.0);
        }
        panel.env.line_up(ui);
        panel.env.texts = read.then_some(panel.texts);
        let mut field = Field::new(super::FORMAT, &schema, Some(&mark), &mut panel.env);
        field.path = key.to_string();
        field.label = Some(label(key));
        changed = fields::show(ui, &mut field, &mut now);
        panel.env.texts = None;
    });
    if splits {
        let button = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(button).id_salt(("sides", key)));
        let hint = if key == "layout.gap" {
            "Another number across than down"
        } else {
            "A number for each side"
        };
        if widgets::icon_button(&mut corner, icons::DOTS_THREE, false, hint).clicked() {
            let n = now.as_f64().map_or(json!(0), |n| tree::number(n as f32));
            let count = if key == "layout.gap" { 2 } else { 4 };
            let value = Value::Array(vec![n; count]);
            panel.edit = Some(Edit::once(&format!("Change {}", label(key)), vec![(key, Some(value))]));
        }
    }
    if changed {
        let nothing = now.is_null() || (now == "" && key != "text") || now == json!([]);
        let usual = !base.is_null() && !fields::differs(&base, &now);
        // A key of the translations was typed, or taken out.
        let is_key = read && now.as_str().is_some_and(|text| panel.texts.said(text).is_some());
        let value = match now {
            _ if nothing || usual => None,
            Value::Number(n) => Some(n.as_f64().map_or(json!(n), |n| tree::number(n as f32))),
            other => Some(other),
        };
        let (text, named) = if is_key { (None, value) } else { (value, None) };
        let mut edit = Edit::live(key, text);
        if read {
            edit.set.push((by_key(key), named));
        }
        panel.edit = Some(edit);
    }
}

/// Where the arrow keys and a controller lead from it.
fn neighbors(ui: &mut Ui, panel: &mut Panel, value: &Value) {
    let help = help_of(panel, "neighbors");
    let own = panel.node["name"].as_str();
    let mut all = vec![String::new()];
    all.extend(panel.controls.iter().filter(|name| Some(name.as_str()) != own).cloned());
    for (key, title) in [
        ("up", "Up To"),
        ("down", "Down To"),
        ("left", "Left To"),
        ("right", "Right To"),
    ] {
        let now = value[key].as_str();
        if let Some(new) = choice(ui, title, &help, &all, now, "The nearest") {
            let mut ways = value.as_object().cloned().unwrap_or_default();
            match new {
                Some(new) => drop(ways.insert(key.to_string(), new)),
                None => drop(ways.remove(key)),
            }
            let ways = (!ways.is_empty()).then_some(Value::Object(ways));
            panel.edit = Some(Edit::once("Change Where a Controller Goes", vec![("neighbors", ways)]));
        }
    }
}

/// What the page doesn't warn of any more.
fn fine(ui: &mut Ui, panel: &mut Panel, value: &Value) {
    let help = help_of(panel, "fine");
    let words = value.as_array().cloned().unwrap_or_default();
    if words.is_empty() {
        return;
    }
    row(ui, "Is Fine", true, &help, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            for (i, word) in words.iter().enumerate() {
                let title = match word.as_str().unwrap_or("") {
                    "cut" => "Text Cut",
                    "outside" => "Sticks Out",
                    "covered" => "Under the Camera",
                    "letters" => "Small Letters",
                    "unreachable" => "Not Reached",
                    "target" => "Small for a Finger",
                    "action" => "Unknown Action",
                    other => other,
                };
                let button = widgets::small_button(ui, &format!("{title}  {}", icons::X));
                if button.on_hover_text("Warn of it again").clicked() {
                    let mut left = words.clone();
                    left.remove(i);
                    let left = (!left.is_empty()).then_some(Value::Array(left));
                    panel.edit = Some(Edit::once("Warn Again", vec![("fine", left)]));
                }
            }
        });
    });
}

/// Where the lines of a text are.
fn text_align(ui: &mut Ui, panel: &mut Panel, value: &Value) {
    let help = help_of(panel, "text_align");
    let usual = if matches!(
        tree::kind(panel.node),
        "button" | "tab" | "number_field" | "key_binding"
    ) {
        "center"
    } else {
        "start"
    };
    row(ui, "Lines", !value.is_null(), &help, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        for (word, icon, hint) in [
            ("start", icons::TEXT_ALIGN_LEFT, "At the left"),
            ("center", icons::TEXT_ALIGN_CENTER, "In the middle"),
            ("end", icons::TEXT_ALIGN_RIGHT, "At the right"),
        ] {
            let on = value.as_str().unwrap_or(usual) == word;
            if widgets::icon_button(ui, icon, on, hint).clicked() && !on {
                let value = (word != usual).then(|| json!(word));
                panel.edit = Some(Edit::once("Change Where Lines Are", vec![("text_align", value)]));
            }
        }
    });
}

/// A number for each side.
fn several(ui: &mut Ui, panel: &mut Panel, key: &str, value: &Value, count: usize) {
    let tags: &[&str] = match (key, count) {
        ("radius", _) => &["\u{25dc}", "\u{25dd}", "\u{25de}", "\u{25df}"],
        (_, 2) => &["\u{2194}", "\u{2195}"],
        _ => &["L", "T", "R", "B"],
    };
    let mut new: Vec<f64> = (0..count).map(|i| value[i].as_f64().unwrap_or(0.0)).collect();
    let old = new.clone();
    let help = help_of(panel, key);
    let whole = ui.available_rect_before_wrap();
    let t = theme(ui);
    row(ui, &label(key), true, &help, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let wide = (ui.available_width() - 26.0) / count as f32 - space::XS;
        for (i, n) in new.iter_mut().enumerate() {
            let number = Number {
                least: 0.0,
                tag: tags.get(i).map(|tag| (*tag, t.text_faint)),
                ..Number::default()
            };
            number::edit(ui, i, wide, &number, &mut panel.env, n);
        }
    });
    let button = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(button).id_salt(("one", key)));
    if widgets::icon_button(&mut corner, icons::DOTS_THREE, true, "The same number for all").clicked() {
        let one = tree::number(old[0] as f32);
        panel.edit = Some(Edit::once(&format!("Change {}", label(key)), vec![(key, Some(one))]));
    } else if new != old {
        let all: Vec<Value> = new.iter().map(|n| tree::number(*n as f32)).collect();
        panel.edit = Some(Edit::live(key, Some(all.into())));
    }
}

/// Which part of its picture it shows: where that begins, and how large it
/// is. A part without a size is the whole picture.
fn part_of_picture(ui: &mut Ui, panel: &mut Panel, value: &Value) {
    let mut new: [f64; 4] = std::array::from_fn(|i| value[i].as_f64().unwrap_or(0.0));
    let old = new;
    let help = help_of(panel, "region");
    let own = !value.is_null();
    let t = theme(ui);
    let whole = ui.available_rect_before_wrap();
    let named = label("region");
    for (title, first, tags) in [(named.as_str(), 0, ["X", "Y"]), ("Its Size", 2, ["W", "H"])] {
        row(ui, title, own, &help, |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let wide = (ui.available_width() - 26.0) / 2.0 - space::XS;
            for (i, tag) in tags.into_iter().enumerate() {
                let number = Number {
                    least: 0.0,
                    tag: Some((tag, t.text_faint)),
                    ..Number::default()
                };
                number::edit(ui, first + i, wide, &number, &mut panel.env, &mut new[first + i]);
            }
        });
    }
    let button = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(button).id_salt("whole picture"));
    let clear = own && widgets::icon_button(&mut corner, icons::X, false, "The whole picture").clicked();
    if clear || new != old {
        let part: Vec<Value> = new.iter().map(|n| tree::number(*n as f32)).collect();
        let part = (!clear && new != [0.0; 4]).then(|| part.into());
        panel.edit = Some(Edit::live("region", part));
    }
}

/// The style that it has, and what can be done with one: its look goes into
/// a style, or becomes one.
fn style_row(ui: &mut Ui, panel: &mut Panel, value: &Value) {
    let t = theme(ui);
    let now = value.as_str().unwrap_or("").to_string();
    let mut all = vec![String::new()];
    // Those named like a kind of widget are for every one of that kind.
    let rows = look::tree(&panel.theme.1).into_iter().map(|(name, _)| name);
    all.extend(rows.filter(|name| !look::is_widget(name)));
    let help = help_of(panel, "style");
    let title = |name: &str| {
        if name.is_empty() {
            "As usual".to_string()
        } else {
            look::title(name)
        }
    };
    let whole = ui.available_rect_before_wrap();
    let picked = ui
        .scope(|ui| {
            ui.set_max_width(whole.width() - 26.0);
            row(ui, "Style", !now.is_empty(), &help, |ui| {
                let at = all.iter().position(|name| *name == now);
                let text = RichText::new(format!("{}  {}", title(&now), icons::CARET_DOWN));
                let text = if at.is_none() { text.color(t.warn) } else { text };
                let button = egui::Button::new(text)
                    .fill(t.field)
                    .truncate()
                    .min_size(vec2(ui.available_width(), space::ROW));
                let button = ui.add(button);
                let list = pick::List {
                    count: all.len(),
                    now: at,
                    name: &|i| title(&all[i]),
                    about: &|i| {
                        if all[i] == "primary" {
                            "the one button a menu is about".into()
                        } else {
                            String::new()
                        }
                    },
                    icon: None,
                };
                pick::list(ui, &button, list)
            })
        })
        .inner;
    if let Some(i) = picked {
        let value = (!all[i].is_empty()).then(|| json!(all[i]));
        panel.edit = Some(Edit::once("Change Style", vec![("style", value)]));
    }
    let corner = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner).id_salt("of the look"));
    let has = !look::of_node(panel.node, panel.name).is_empty();
    let help = "Make a style of this look, or put it into one";
    let more = widgets::icon_button(&mut corner, icons::PALETTE, has, help);
    Popup::menu(&more).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if widgets::menu_item(ui, icons::PLUS, "Make a New Style\u{2026}", None, has).clicked() {
            panel.look = Some(ForLook::New);
            ui.close();
        }
        if !now.is_empty() {
            let text = format!("Put into the Style {}", title(&now));
            let help = "Everything with this style looks like it then";
            let line = widgets::menu_item(ui, icons::STACK, &text, None, has);
            if line.on_hover_text(help).clicked() {
                panel.look = Some(ForLook::Into(now.clone()));
                ui.close();
            }
        }
        if let Some(kind) = styles::widget_of(tree::kind(panel.node)) {
            let text = format!("For Every {}", look::title(kind));
            let line = widgets::menu_item(ui, kinds::icon(kind), &text, None, has);
            if line.on_hover_text("All of them look like this one then").clicked() {
                panel.look = Some(ForLook::Into(kind.to_string()));
                ui.close();
            }
        }
        ui.separator();
        if !now.is_empty() && widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Change the Style", None, true).clicked() {
            panel.goes = Some(Some(now.clone()));
            ui.close();
        }
        let help = "It looks then as its style says";
        let line = widgets::menu_item(ui, icons::ARROW_COUNTER_CLOCKWISE, "Take Its Own Look Away", None, has);
        if line.on_hover_text(help).clicked() {
            panel.look = Some(ForLook::Away);
            ui.close();
        }
    });
}

/// A colour: one that the theme names, or one of its own. Without one it is
/// said what it is then, and by whom.
fn color_row(ui: &mut Ui, panel: &mut Panel, key: &str, value: &Value) {
    let help = help_of(panel, key);
    let name = label(key);
    let state = if matches!(key, "hover" | "pressed" | "disabled") {
        key
    } else {
        ""
    };
    let of = if state.is_empty() { key } else { "background" };
    // While it is shown in a state, its colours are those of the state.
    let seen = panel.seen.filter(|_| panel.pose.is_none() && state.is_empty());
    let color = seen.map(|seen| match key {
        "background" => seen.background,
        "border" => seen.border,
        "accent" => seen.accent,
        _ => seen.color,
    });
    let order = panel.seen.map_or(&[][..], |seen| &seen.order);
    let own = |key: &str| !panel.node[key].is_null();
    let origin = if (key == "color" || matches!(key, "hover" | "pressed")) && own("background") {
        look::Origin::Made
    } else {
        look::origin_seen(&panel.theme.1, order, state, of, panel.colors, color)
    };
    // Nothing fills a box that only holds others together.
    let none = color.is_some_and(|color| color.a() == 0) && matches!(origin, look::Origin::Theme(_));
    let from = if none { "None".to_string() } else { origin.title() };
    let whole = ui.available_rect_before_wrap();
    let colored = Colored {
        name: &name,
        named: panel.colors,
        now: value.as_str(),
        seen: color.filter(|color| color.a() > 0),
        from: &from,
        own: true,
    };
    let env = &mut panel.env;
    let goes = value.is_null()
        && panel.theme.0.is_some()
        && !none
        && matches!(origin, look::Origin::Style(_) | look::Origin::Theme(Some(_)));
    let done = ui
        .scope(|ui| {
            ui.set_max_width(whole.width() - if goes { 26.0 } else { 0.0 });
            row(ui, &name, !value.is_null(), &help, |ui| ink::field(ui, env, &colored))
        })
        .inner;
    match done {
        Some(Ink::Once(value)) => panel.edit = Some(Edit::once(&format!("Change {name}"), vec![(key, value)])),
        Some(Ink::Live(value)) => panel.edit = Some(Edit::live(key, Some(value))),
        None => {}
    }
    if goes {
        let corner = Rect::from_min_size(pos2(whole.right() - 22.0, whole.top()), Vec2::splat(space::ROW));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(corner).id_salt(("origin", key)));
        let help = format!("{}. Go there", origin.help());
        if widgets::icon_button(&mut corner, icons::ARROW_BEND_UP_LEFT, false, &help).clicked() {
            panel.goes = Some(match origin {
                look::Origin::Style(name) => Some(name),
                _ => None,
            });
        }
    }
}

/// The values of the file that a part is, as fields.
fn part_values(ui: &mut Ui, panel: &mut Panel, name: &str, _kind: &str) {
    let file = panel.node["file"].as_str().unwrap_or("");
    let Some(project) = panel.env.project else { return };
    let inner = preview::json(project, &super::file_from(name, file));
    let wanted = preview::wanted(&inner);
    if wanted.is_empty() || !part_head(ui, panel, "set", icons::BRACKETS_CURLY, "Its Values", true) {
        return;
    }
    body(ui, |ui| {
        for (value, guess) in wanted {
            let example = inner["examples"].get(&value).cloned().unwrap_or(guess);
            let own = panel.node["set"][&value].clone();
            let schema = schema_of_value(if own.is_null() { &example } else { &own });
            let mut now = if own.is_null() { example.clone() } else { own.clone() };
            panel.env.line_up(ui);
            let mut field = Field::new(super::FORMAT, &schema, Some(&example), &mut panel.env);
            field.path = format!("set.{value}");
            field.label = Some(words(&value));
            if fields::show(ui, &mut field, &mut now) {
                panel.edit = Some(Edit::live(&format!("set.{value}"), Some(now)));
            }
        }
        hint(ui, "A value you leave alone is said by the game.");
    });
}

/// The widget for an example value: by what it is.
fn schema_of_value(value: &Value) -> Value {
    match value {
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) if n.is_f64() && n.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)) => {
            json!({ "type": "number", "x-ponko-range": [0, 1] })
        }
        Value::Number(_) => json!({ "type": "number" }),
        Value::String(text) if text.starts_with('#') => json!({ "type": "string", "format": "color" }),
        _ => json!({ "type": "string" }),
    }
}

/// What the file says that this editor, or this engine, doesn't know.
fn others(ui: &mut Ui, panel: &mut Panel) {
    let known = |key: &str| {
        let shown = SECTIONS.iter().any(|s| s.keys.contains(&key) || s.rare.contains(&key));
        ELSEWHERE.contains(&key) || (shown && panel.schema.get(key).is_some())
    };
    let node = panel.node.as_object().into_iter().flatten();
    let mut all: Vec<(String, Value, bool)> = node
        .filter(|(key, _)| !known(key))
        .map(|(key, value)| (key.clone(), value.clone(), panel.schema.get(key).is_some()))
        .collect();
    let layout = panel.node["layout"].as_object().into_iter().flatten();
    all.extend(
        layout
            .filter(|(key, _)| panel.layout.get(key).is_none())
            .map(|(key, value)| (format!("layout.{key}"), value.clone(), false)),
    );
    if all.is_empty() || !part_head(ui, panel, "other", icons::QUESTION, "Other", true) {
        return;
    }
    let unknown = all.iter().any(|(_, _, known)| !known);
    body(ui, |ui| {
        for (key, value, _) in &all {
            row(ui, &words(key.rsplit('.').next().unwrap_or(key)), true, key, |ui| {
                let text = RichText::new(value.to_string()).font(theme::mono(size::SMALL));
                ui.add(egui::Label::new(text).truncate());
            });
        }
        if unknown {
            hint(
                ui,
                "The engine doesn't know some of these. They stay in the file as they are.",
            );
        }
    });
}

// The menu itself ---------------------------------------------------------

fn menu_settings(ui: &mut Ui, editor: &mut Editor, name: &str, json: &Value) {
    let t = theme(ui);
    let title = name
        .rsplit('/')
        .next()
        .unwrap_or(name)
        .trim_end_matches(".json")
        .to_string();
    let problems = state(editor, name).problems.clone();
    body(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(icons::LAYOUT).size(18.0).color(t.kind_2d));
            ui.label(RichText::new(words(&title)).font(theme::semibold(size::TITLE)));
        });
        for problem in &problems {
            note(ui, icons::WARNING, t.warn, problem);
        }
    });
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let open = |ui: &mut Ui, kept: &mut fields::Kept, key: &str, icon: &str, title: &str| {
        let key = format!("menu/{key}");
        let part = Part {
            key: &key,
            icon,
            title,
            about: "",
            reset: None,
            open: true,
        };
        sections::head(ui, &mut kept.open, &part).open
    };
    // What each change is of: a key of the file.
    let mut set: Option<(String, bool, String, Option<Value>)> = None;
    let mut translate = false;
    let names = names(json);
    if open(ui, &mut kept, "file", icons::SLIDERS_HORIZONTAL, "This Menu") {
        body(ui, |ui| {
            let acting = super::route::controls(json);
            let help = "What a controller stands on when the menu opens";
            let choices: Vec<String> = std::iter::once(String::new()).chain(acting).collect();
            if let Some(value) = choice(
                ui,
                "First Focus",
                help,
                &choices,
                json["focus"].as_str(),
                "The first there is",
            ) {
                set = Some(("Change First Focus".into(), false, "focus".into(), value));
            }
            let themes = editor
                .project
                .as_ref()
                .map_or_else(Vec::new, |p| p.of_kind(AssetKind::Theme));
            let choices: Vec<String> = std::iter::once(String::new()).chain(themes).collect();
            let help = "The theme file of this menu alone";
            if let Some(value) = choice(ui, "Theme", help, &choices, json["theme"].as_str(), "The game's") {
                set = Some(("Change Theme".into(), false, "theme".into(), value));
            }
            let mut safe = json["safe_area"]
                .as_bool()
                .unwrap_or(tree::kind(&json["root"]) != "panel");
            let help = "Whether it keeps clear of a phone's camera and round corners";
            let ticked = row(ui, "Safe Area", !json["safe_area"].is_null(), help, |ui| {
                fields::tick(ui, &mut safe, false)
            });
            if ticked {
                set = Some(("Change Safe Area".into(), false, "safe_area".into(), Some(json!(safe))));
            }
            let left = untranslated(json).len();
            if left > 0 && !editor.texts.book.tables.is_empty() {
                let help = "Texts that stand in the menu itself are the same in every language";
                translate = row(ui, "Languages", false, help, |ui| {
                    let texts = if left == 1 {
                        "1 Text".into()
                    } else {
                        format!("{left} Texts")
                    };
                    widgets::small_button(ui, &format!("Translate {texts}"))
                        .on_hover_text("Puts them among the translations, each under a key")
                        .clicked()
                });
            }
        });
    }
    let wanted = preview::wanted(json);
    let mut lists = Vec::new();
    tree::each(json, &mut |_, node| {
        if tree::kind(node) == "list" && node["row"].is_string() {
            lists.extend(node["name"].as_str().map(str::to_string));
        }
    });
    let (playing, mut takes) = (editor.runner.is_playing(), false);
    if !(wanted.is_empty() && lists.is_empty()) && open(ui, &mut kept, "examples", icons::SPARKLE, "Example Values") {
        body(ui, |ui| {
            let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
            env.line_up(ui);
            for (value, guess) in &wanted {
                let mut now = json["examples"].get(value).cloned().unwrap_or_else(|| guess.clone());
                let schema = schema_of_value(&now);
                let mut field = Field::new("examples", &schema, None, &mut env);
                field.path.clone_from(value);
                field.label = Some(value.clone());
                if fields::show(ui, &mut field, &mut now) {
                    if let Value::Number(n) = &now
                        && let Some(n) = n.as_f64()
                    {
                        now = tree::number(n as f32);
                    }
                    set = Some((
                        format!("Change Example {value}"),
                        true,
                        format!("examples.{value}"),
                        Some(now),
                    ));
                }
            }
            for list in &lists {
                let given = &json["examples"][list];
                let mut now = json!(
                    given
                        .as_array()
                        .map_or_else(|| given.as_u64().unwrap_or(5), |r| r.len() as u64)
                );
                let schema = json!({ "type": "integer", "minimum": 0, "maximum": 500,
                    "description": "How many rows of the list are shown here" });
                let mut field = Field::new("examples", &schema, None, &mut env);
                field.path.clone_from(list);
                field.label = Some(format!("Rows of {list}"));
                if fields::show(ui, &mut field, &mut now) {
                    let count = now.as_u64().unwrap_or(0).min(500) as usize;
                    let value = match given.as_array() {
                        // Rows that say something are kept, and go on.
                        Some(rows) if !rows.is_empty() && count > 0 => {
                            Value::Array(rows.iter().cycle().take(count.max(1)).cloned().collect())
                        }
                        _ => json!(count),
                    };
                    set = Some((
                        format!("Change Rows of {list}"),
                        true,
                        format!("examples.{list}"),
                        Some(value),
                    ));
                }
            }
            hint(ui, "Only the editor shows these. In the game, code says them.");
            takes = playing
                && widgets::button(ui, icons::DOWNLOAD_SIMPLE, "Take Them from the Game")
                    .on_hover_text("What the running game shows in this menu now")
                    .clicked();
        });
    }
    if open(ui, &mut kept, "code", icons::CODE, "For the Code") {
        body(ui, |ui| code(ui, editor, name, &names));
    }
    editor.workspace.fields = kept;
    if takes {
        editor.runner.call(editor.running.player, "ui.values", json!({}));
    }
    if translate {
        translate_all(editor, name, json);
    }
    if let Some((label, live, key, value)) = set {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let joins = live.then(|| hasher.finish());
        change(editor, name, &label, joins, |json| {
            match key.split_once('.') {
                Some((outer, inner)) => json[outer][inner] = value.unwrap_or_default(),
                None => match value {
                    Some(value) => json[&key] = value,
                    None => drop(json.as_object_mut()?.remove(&key)),
                },
            }
            Some(Vec::new())
        });
    }
}

/// One of several names, the first being none; what was picked.
#[expect(clippy::option_option, reason = "nothing was picked, or none of them was")]
fn choice(ui: &mut Ui, name: &str, help: &str, all: &[String], now: Option<&str>, none: &str) -> Option<Option<Value>> {
    let t = theme(ui);
    let title = |i: usize| if i == 0 { none.to_string() } else { all[i].clone() };
    let at = all.iter().position(|one| one == now.unwrap_or("")).unwrap_or(0);
    row(ui, name, now.is_some(), help, |ui| {
        let text = RichText::new(format!("{}  {}", title(at), icons::CARET_DOWN));
        let text = if now.is_none() { text.color(t.text_dim) } else { text };
        let button = egui::Button::new(text)
            .fill(t.field)
            .truncate()
            .min_size(vec2(ui.available_width(), space::ROW));
        let button = ui.add(button);
        let list = pick::List {
            count: all.len(),
            now: Some(at),
            name: &title,
            about: &|_| String::new(),
            icon: None,
        };
        let picked = pick::list(ui, &button, list)?;
        Some((picked > 0).then(|| json!(all[picked])))
    })
}

/// The names that a programmer needs, with one button to copy them all.
fn code(ui: &mut Ui, editor: &mut Editor, name: &str, names: &ponko::ui::UiFileNames) {
    let t = theme(ui);
    // Most buttons are called what they do.
    let nodes: Vec<String> = names
        .nodes
        .iter()
        .filter(|name| !names.actions.contains(name))
        .cloned()
        .collect();
    let groups = [
        ("Values it shows", &names.values),
        ("What it can be told", &names.actions),
        ("Things by name", &nodes),
    ];
    let mut any = false;
    for (title, list) in groups {
        if list.is_empty() {
            continue;
        }
        any = true;
        hint(ui, title);
        let around = egui::Frame::new().inner_margin(egui::Margin {
            left: 14,
            ..egui::Margin::ZERO
        });
        around.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                for word in list {
                    let text = RichText::new(word).font(theme::mono(size::SMALL)).color(t.text);
                    let chip = egui::Button::new(text).fill(t.field).min_size(vec2(0.0, 20.0));
                    if ui.add(chip).on_hover_text("Click to copy").clicked() {
                        ui.ctx().copy_text(word.clone());
                        editor.toast(Weight::Info, format!("Copied {word}"));
                    }
                }
            })
        });
    }
    if !any {
        hint(
            ui,
            "Give a button an action, or write {coins} in a text: what code needs is listed here.",
        );
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        if widgets::button(ui, icons::COPY, "Copy as Code").clicked() {
            ui.ctx().copy_text(as_code(name, names));
            editor.toast(Weight::Info, "Copied: the lines that open this menu and answer it");
        }
    });
}

/// The code that opens the menu, gives it its values and hears its buttons.
fn as_code(name: &str, names: &ponko::ui::UiFileNames) -> String {
    let title = name.rsplit('/').next().unwrap_or(name).trim_end_matches(".json");
    let screen = tree::name_of_text(title);
    let mut text = format!("let {screen} = ctx.ui.open(\"{name}\", ScreenMode::Modal);\n");
    if !names.values.is_empty() {
        text.push_str("\n// Every frame, or when they change:\n");
    }
    for value in &names.values {
        let own = value.rsplit('/').next().unwrap_or(value);
        text.push_str(&format!("ctx.ui.set({screen}, \"{value}\", {own});\n"));
    }
    for action in &names.actions {
        text.push_str(&format!("if ctx.ui.action({screen}, \"{action}\") {{\n}}\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_of_every_node_is_somewhere_in_the_panel() {
        let mut catalog = crate::schema::Catalog::default();
        catalog.add(&crate::stage::components(), false);
        let nodes = &catalog.file(super::super::FORMAT).unwrap()["properties"]["root"]["anyOf"];
        for node in nodes.as_array().unwrap() {
            for key in node["properties"].as_object().unwrap().keys() {
                let shown = SECTIONS
                    .iter()
                    .any(|s| s.keys.contains(&key.as_str()) || s.rare.contains(&key.as_str()));
                let elsewhere = ELSEWHERE.contains(&key.as_str()) || key == "change";
                assert!(shown || elsewhere, "{} of {}", key, node["properties"]["kind"]);
            }
        }
    }

    #[test]
    fn the_words_of_a_menu_are_found_and_named_for_translating() {
        let json = json!({ "root": { "kind": "column", "children": [
            { "kind": "title", "text": "Firefly Pond: a game" },
            { "kind": "button", "name": "go on", "text": "Continue", "tooltip": "Back" },
            { "kind": "label", "text": "{caught}/{all}" },
            { "kind": "label", "text_key": "pause.help" } ] } });
        let found = untranslated(&json);
        let wishes: Vec<String> = found
            .iter()
            .map(|(path, of, text)| wish("ui/pause.json", tree::node(&json, path).unwrap(), of, text))
            .collect();
        assert_eq!(
            wishes,
            ["pause.firefly_pond_a_game", "pause.go_on", "pause.go_on_tooltip"]
        );
    }

    #[test]
    fn the_code_opens_the_menu_and_hears_it() {
        let json = json!({ "format": "ponko-ui", "version": 1, "root": { "kind": "panel", "children": [
            { "kind": "label", "text": "{coins} coins" }, { "kind": "button", "action": "buy" } ] } });
        let text = as_code("menus/shop.json", &names(&json));
        assert!(text.starts_with("let shop = ctx.ui.open(\"menus/shop.json\", ScreenMode::Modal);\n"));
        assert!(text.contains("ctx.ui.set(shop, \"coins\", coins);"));
        assert!(text.contains("if ctx.ui.action(shop, \"buy\")"));
    }
}
