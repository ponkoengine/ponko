//! The page of a theme file (`"format": "ponko-ui-theme"`): the colours that
//! have names, and the styles, each in all its states and in the menus that
//! use it. While it is in front, the hierarchy has the styles (`outline.rs`)
//! and the inspector the values of the picked one (`inspect.rs`), each with
//! where it comes from. A look made on a node of a menu becomes a style from
//! there ([`Asking::New`], [`put_into`]).

mod asking;
mod board;
mod inspect;
pub mod look;
mod outline;
mod page;
mod slice;

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::Color32;
use serde_json::{Value, json};

pub use self::asking::{Asking, ask};
pub use self::board::{Board, Cell};
pub use self::inspect::{ask_for_new, inspect};
use self::look::STATES;
pub use self::outline::outline;
pub use self::page::picture;
use super::preview::{self, Seen};
use super::{file_from, frames, kinds, tree};
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::project::{AssetKind, PROJECT, Project};
use crate::rearrange;

/// How the open themes are looked at.
#[derive(Default)]
pub struct Styles {
    open: BTreeMap<String, State>,
    uses: Option<Arc<Uses>>,
    pub asking: Option<Asking>,
}

/// How one theme is looked at.
#[derive(Default)]
pub struct State {
    /// The style that is picked, or the theme itself.
    pub picked: Option<String>,
    /// Which of its [`STATES`] is changed.
    pub state: usize,
    /// The colours that have names, and what each state of the picked style
    /// is drawn with.
    pub colors: Vec<(String, Color32)>,
    pub seen: [Option<Seen>; STATES.len()],
    /// A colour whose name is being typed.
    pub naming: Option<String>,
}

impl State {
    pub fn pick(&mut self, name: Option<String>) {
        if self.picked != name {
            (self.picked, self.state) = (name, 0);
            self.seen = Default::default();
        }
    }
}

/// The theme whose page is in front.
pub fn front(editor: &Editor) -> Option<String> {
    let name = editor.sheets.front.as_ref()?;
    let project = editor.project.as_ref()?;
    (project.kind(name) == AssetKind::Theme).then(|| name.clone())
}

pub fn state<'e>(editor: &'e mut Editor, name: &str) -> &'e mut State {
    editor.menus.styles.open.entry(name.to_string()).or_default()
}

/// Changes theme `name`; whether it did.
pub fn change(
    editor: &mut Editor,
    name: &str,
    label: &str,
    joins: Option<u64>,
    change: impl FnOnce(&mut Value),
) -> bool {
    let Ok(sheet) = editor.sheet(name) else { return false };
    let mut json = sheet.value().clone();
    change(&mut json);
    if json == *sheet.value() {
        return false;
    }
    sheet.edit(label, joins, json);
    editor.ctx.request_repaint();
    true
}

/// The theme that menu `name` has: its own, or that of the game.
pub fn theme_for(project: &Project, name: &str) -> Option<String> {
    let own = preview::json(project, name)["theme"]
        .as_str()
        .map(|own| file_from(name, own));
    own.or_else(|| frames::theme_of(project))
}

/// Opens theme `name` with `style` picked.
pub fn go_to(editor: &mut Editor, name: &str, style: Option<&str>) {
    state(editor, name).pick(style.map(str::to_string));
    editor.request(Request::Open(name.to_string()));
}

// Who uses what ----------------------------------------------------------

/// Nodes by the menu they are in.
pub type Places = Vec<(String, Vec<tree::Path>)>;

/// Which nodes have which style, in all menus of the project.
#[derive(Default)]
pub struct Uses {
    /// The changes of files that it has seen.
    at: (u64, u64),
    /// Theme, style and where.
    of: BTreeMap<(String, String), Places>,
    /// The menus and the theme that each has.
    menus: Vec<(String, String)>,
}

impl Uses {
    /// Where style `name` of theme `file` is used.
    pub fn of(&self, file: &str, name: &str) -> &[(String, Vec<tree::Path>)] {
        let key = (file.to_string(), name.to_string());
        self.of.get(&key).map_or(&[], Vec::as_slice)
    }

    /// The menus that have theme `file`.
    pub fn menus(&self, file: &str) -> Vec<String> {
        let has = self.menus.iter().filter(|(_, theme)| theme == file);
        has.map(|(menu, _)| menu.clone()).collect()
    }
}

/// The style that is the look of all nodes of `kind`.
pub fn widget_of(kind: &str) -> Option<&str> {
    match kind {
        "title" => Some("label"),
        "color_button" => Some("button"),
        "row" | "column" | "grid" | "part" | "slot" => None,
        kind => look::is_widget(kind).then_some(kind),
    }
}

/// The styles that are the looks of what is in every node of `kind`.
fn parts_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "list" => &["list_item"],
        "dropdown" => &["menu", "menu_item"],
        "split" => &["splitter"],
        "window" => &["window_bar"],
        "color_picker" => &["color_area", "color_slider"],
        _ => &[],
    }
}

/// Which nodes have which style now.
pub fn uses(editor: &mut Editor) -> Arc<Uses> {
    let Some(project) = &editor.project else {
        return Arc::default();
    };
    let at = (editor.sheets.changes, project.revision);
    if let Some(known) = editor.menus.styles.uses.as_ref().filter(|uses| uses.at == at) {
        return known.clone();
    }
    let mut of: BTreeMap<(String, String), Places> = BTreeMap::new();
    let mut menus = Vec::new();
    let game = frames::theme_of(project);
    for menu in project.of_kind(AssetKind::Menu) {
        let json = preview::json(project, &menu);
        let own = json["theme"].as_str().map(|own| file_from(&menu, own));
        let Some(theme) = own.or_else(|| game.clone()) else {
            continue;
        };
        menus.push((menu.clone(), theme.clone()));
        tree::each(&json, &mut |path, node| {
            let kind = tree::kind(node);
            let title = (kind == "title").then_some("title");
            let names = [node["style"].as_str(), title, widget_of(kind)];
            for name in names.into_iter().flatten().chain(parts_of(kind).iter().copied()) {
                let places = of.entry((theme.clone(), name.to_string())).or_default();
                match places.last_mut().filter(|(last, _)| *last == menu) {
                    Some((_, paths)) if paths.last().is_some_and(|last| last == path) => {}
                    Some((_, paths)) => paths.push(path.to_vec()),
                    None => places.push((menu.clone(), vec![path.to_vec()])),
                }
            }
        });
    }
    let uses = Arc::new(Uses { at, of, menus });
    editor.menus.styles.uses = Some(uses.clone());
    uses
}

/// "4 things in 2 menus".
pub fn count(places: &[(String, Vec<tree::Path>)]) -> String {
    let things: usize = places.iter().map(|(_, paths)| paths.len()).sum();
    let several = |n: usize, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    format!("{} in {}", several(things, "thing"), several(places.len(), "menu"))
}

/// The files of the project's code, and of its texts, that say `word`. Only
/// people know whether they mean a style by it.
pub fn said_elsewhere(project: &Project, word: &str) -> Vec<String> {
    let mut found = Vec::new();
    for file in crate::index::code_files(&project.root) {
        if !file.name.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(project.root.join(&file.name)).unwrap_or_default();
        if text.contains(&format!("\"{word}\"")) || text.contains(&format!("[color={word}]")) {
            found.push(file.name);
        }
    }
    for table in project.of_kind(AssetKind::Text) {
        let text = preview::read(project, &table).unwrap_or_default();
        if text.contains(&format!("[color={word}]")) {
            found.push(format!("assets/{table}"));
        }
    }
    found
}

// Across files -----------------------------------------------------------

/// Changes theme `name` and every menu that has it, as one step.
fn change_all(editor: &mut Editor, name: &str, label: &str, change: impl Fn(&str, &mut Value)) {
    // What was just changed goes into the files first.
    editor.sheets.seal();
    editor.go_on_with_sheets();
    let menus = uses(editor).menus(name);
    let Some(project) = &editor.project else { return };
    let mut files = Vec::new();
    for file in std::iter::once(name.to_string()).chain(menus) {
        let Some(text) = preview::read(project, &file) else {
            continue;
        };
        let Ok(mut json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let before = json.clone();
        change(&file, &mut json);
        if json == before {
            continue;
        }
        match ponko::ui::patched_text(&text, &json) {
            Ok(text) => files.push((file, Some(text.into_bytes()))),
            Err(why) => {
                editor.toast(Weight::Error, format!("Nothing was changed. {file}: {why}"));
                return;
            }
        }
    }
    let names: Vec<String> = files.iter().map(|(file, _)| file.clone()).collect();
    rearrange::write_files(editor, files, label.to_string());
    editor.sheets.look_at(&names);
    editor.ctx.request_repaint();
}

/// Gives a style another name, in the theme and in all menus that have it.
pub fn rename(editor: &mut Editor, name: &str, from: &str, to: &str) {
    let label = format!("Rename {} to {}", look::title(from), look::title(to));
    change_all(editor, name, &label, |file, json| {
        if file == name {
            look::rename(json, from, to);
        } else {
            replace_style(json, from, Some(to));
        }
    });
    state(editor, name).pick(Some(to.to_string()));
}

/// Takes a style away. What has it gets style `instead`, or none.
pub fn delete(editor: &mut Editor, name: &str, style: &str, instead: Option<&str>) {
    let label = format!("Delete {}", look::title(style));
    change_all(editor, name, &label, |file, json| {
        if file == name {
            look::remove(json, style);
        } else {
            replace_style(json, style, instead);
        }
    });
    state(editor, name).pick(instead.map(str::to_string));
}

fn replace_style(json: &mut Value, from: &str, to: Option<&str>) {
    let mut paths = Vec::new();
    tree::each(json, &mut |path, node| {
        if node["style"] == from {
            paths.push(path.to_vec());
        }
    });
    for path in paths {
        tree::set(json, &path, "style", to.map(Into::into));
    }
}

/// Gives a colour another name wherever it is used; without one it is
/// written as what it is.
pub fn rename_color(editor: &mut Editor, name: &str, from: &str, to: Option<&str>) {
    let label = match to {
        Some(to) => format!("Rename the Color {from} to {to}"),
        None => format!("Delete the Color {from}"),
    };
    let code = json(editor, name)["colors"][from]
        .as_str()
        .unwrap_or("#ffffff")
        .to_string();
    change_all(editor, name, &label, |file, json| {
        if file == name
            && let Some(colors) = json["colors"].as_object().cloned()
        {
            // At its place in the file.
            let kept = colors.into_iter().filter_map(|(own, code)| {
                let own = if own == from { to?.to_string() } else { own };
                Some((own, code))
            });
            json["colors"] = Value::Object(kept.collect());
        }
        let new = to.unwrap_or(&code);
        look::each_color(json, &mut |color| {
            if color == from {
                *color = new.into();
            }
        });
        let mut texts = Vec::new();
        tree::each(json, &mut |path, node| {
            let text = node["text"].as_str().filter(|_| node["rich"] == true);
            texts.extend(
                text.and_then(|t| look::renamed_marks(t, from, new))
                    .map(|t| (path.to_vec(), t)),
            );
        });
        for (path, text) in texts {
            tree::set(json, &path, "text", Some(text.into()));
        }
    });
}

/// The theme as it is now.
pub fn json(editor: &mut Editor, name: &str) -> Value {
    super::json(editor, name)
}

// From a node ------------------------------------------------------------

/// Makes the look of the node at `path` of `menu` style `name`, a new one or
/// one there is, which then changes for everything that has it. The node has
/// the style instead of the values.
pub fn put_into(editor: &mut Editor, menu: &str, path: &[usize], name: &str) {
    let Some(theme) = editor.project.as_ref().and_then(|p| theme_for(p, menu)) else {
        return;
    };
    let json = super::json(editor, menu);
    let Some(node) = tree::node(&json, path) else { return };
    let taken = look::of_node(node, menu);
    let was = node["style"].as_str().map(str::to_string);
    let is_new = json_has_no(&self::json(editor, &theme), name);
    editor.sheets.seal();
    editor.go_on_with_sheets();
    let title = look::title(name);
    let label = if is_new {
        format!("Make the Style {title}")
    } else {
        format!("Put into the Style {title}")
    };
    change_all(editor, &theme, &label, |file, json| {
        if file == theme {
            if is_new {
                look::set(json, name, "", "based_on", was.clone().map(Value::from));
            }
            for (key, value) in &taken {
                match key.as_str() {
                    // A colour for a state, among what else it changes.
                    "hover" | "pressed" | "disabled" => {
                        look::set(json, name, key, "background", Some(value.clone()));
                    }
                    key => look::set(json, name, "", key, Some(value.clone())),
                }
            }
        } else if file == menu {
            look::give(json, path, name, &taken);
        }
    });
    let picked = vec![path.to_vec()];
    super::state(editor, menu).picked = picked;
    editor.toast(
        Weight::Info,
        if is_new {
            format!("{title} is a style now. Everything can have it")
        } else {
            format!("Everything with the style {title} looks like this now")
        },
    );
}

/// Takes the look away that the picked nodes of `menu` have of their own, so
/// that they look as their styles say.
pub fn take_away(editor: &mut Editor, menu: &str) {
    let picked = super::state(editor, menu).picked.clone();
    super::change(editor, menu, "Take Its Own Look Away", None, |json| {
        for path in &picked {
            let own = look::of_node(tree::node(json, path)?, menu);
            for key in own.keys() {
                let key = if key == "padding" { "layout.padding" } else { key };
                tree::set(json, path, key, None);
            }
        }
        Some(picked)
    });
}

fn json_has_no(theme: &Value, name: &str) -> bool {
    theme["styles"].get(name).is_none() && !look::ALWAYS.contains(&name)
}

/// Makes a theme file that the game uses from now on; whether that worked.
pub fn make_theme(editor: &mut Editor, file: &str) -> bool {
    let Some(project) = &editor.project else { return false };
    if project.asset(file).is_none() {
        let text = crate::json::write(&look::blank());
        rearrange::write_files(
            editor,
            vec![(file.into(), Some(text.into_bytes()))],
            format!("Made {file}"),
        );
    }
    use_it(editor, file);
    editor.project.as_ref().is_some_and(|p| p.file(file).exists())
}

/// Whether the game says somewhere that it has theme `file`.
pub fn is_used(project: &Project, file: &str) -> bool {
    let by = |u: &crate::index::Use| u.file.ends_with(".rs") || u.file == format!("assets/{PROJECT}");
    preview::json(project, PROJECT)["theme"] == *file || project.index.uses(file).iter().any(by)
}

/// Has the game use theme `file`: the settings of the project say so.
pub fn use_it(editor: &mut Editor, file: &str) {
    let Some(project) = &editor.project else { return };
    if is_used(project, file) {
        return;
    }
    if !project.file(PROJECT).exists() {
        let text = format!("The game has it once its code says: ctx.ui.load_theme(\"{file}\");");
        editor.toast(Weight::Info, text);
        return;
    }
    if let Ok(sheet) = editor.sheet(PROJECT) {
        let mut json = sheet.value().clone();
        json["theme"] = json!(file);
        sheet.edit("Choose the Theme", None, json);
    }
}

/// What kind of node shows style `name` best: what has it, or what it is the
/// look of.
fn shown_on(editor: &mut Editor, file: &str, name: &str) -> Vec<String> {
    fn whole(name: &str) -> Option<&str> {
        Some(match name {
            "list_item" => "list",
            "menu" | "menu_item" => "dropdown",
            "splitter" => "split",
            "window_bar" => "window",
            "color_area" | "color_slider" => "color_picker",
            "tab" => "tabs",
            "radio" => "radio_group",
            "prompt" => "panel",
            name if look::is_widget(name) || name == "title" => name,
            _ => return None,
        })
    }
    if let Some(kind) = whole(name) {
        return vec![kind.to_string()];
    }
    let uses = uses(editor);
    let mut kinds: Vec<(String, usize)> = Vec::new();
    if let Some(project) = &editor.project {
        for (menu, paths) in uses.of(file, name) {
            let json = preview::json(project, menu);
            for path in paths {
                let Some(node) = tree::node(&json, path) else { continue };
                let kind = tree::kind(node);
                match kinds.iter_mut().find(|(known, _)| known == kind) {
                    Some((_, count)) => *count += 1,
                    None => kinds.push((kind.to_string(), 1)),
                }
            }
        }
    }
    kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let kinds: Vec<String> = kinds.into_iter().map(|(kind, _)| kind).take(3).collect();
    if !kinds.is_empty() {
        return kinds;
    }
    let json = json(editor, file);
    let chain = look::chain(&json, name);
    let base = chain.iter().find_map(|name| whole(name)).unwrap_or("button");
    vec![base.to_string()]
}

/// The node of `kind` that shows style `name`.
fn sample(name: &str, kind: &str) -> Value {
    let mut node = kinds::new(kind);
    if !look::is_widget(name) && name != "title" {
        node["style"] = name.into();
    }
    let short = look::title(name);
    match kind {
        "button" | "label" | "title" | "toggle" => node["text"] = short.into(),
        // Their parts are named after the states that they are shown in.
        "list" => {
            node["items"] = STATES.map(|(_, title)| title).into();
            node["selected"] = json!(STATES.len() - 1);
            node["layout"] = json!({ "width": 180, "height": 210 });
        }
        "dropdown" if matches!(name, "menu" | "menu_item") => {
            node["items"] = STATES.map(|(_, title)| title).into();
            node["selected"] = json!(STATES.len() - 1);
            node["layout"] = json!({ "width": 180 });
        }
        "tabs" | "radio_group" => {
            let inner = if kind == "tabs" { "tab" } else { "radio" };
            node["children"] = STATES.map(|(_, title)| json!({ "kind": inner, "text": title })).into();
            node["selected"] = json!(STATES.len() - 1);
        }
        "panel" | "scroll" | "column" | "row" | "grid" => {
            node["children"] = json!([{ "kind": "label", "text": short }]);
            node["layout"] = json!({ "min_width": 150, "min_height": 70 });
        }
        "slider" | "progress" | "dropdown" | "text_input" | "number_field" => node["layout"]["width"] = json!(116),
        "image" => node["layout"] = json!({ "width": 56, "height": 56 }),
        _ => {}
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_is_replaced_only_where_it_is() {
        let mut json = json!({ "root": { "kind": "column", "children": [
            { "kind": "button", "style": "danger" }, { "kind": "button", "style": "primary" } ] } });
        replace_style(&mut json, "danger", Some("alarm"));
        assert_eq!(json["root"]["children"][0]["style"], "alarm");
        replace_style(&mut json, "alarm", None);
        assert!(json["root"]["children"][0].get("style").is_none());
        assert_eq!(json["root"]["children"][1]["style"], "primary");
    }

    #[test]
    fn it_is_said_how_much_uses_a_style() {
        let places = vec![
            ("a.json".into(), vec![vec![0], vec![1]]),
            ("b.json".into(), vec![vec![]]),
        ];
        assert_eq!(count(&places), "3 things in 2 menus");
        assert_eq!(count(&places[1..]), "1 thing in 1 menu");
    }
}
