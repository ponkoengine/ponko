//! The layout editor: menus and HUDs (`"format": "ponko-ui"`) put together
//! by hand. The page shows a menu as the game draws it (`preview.rs`) and
//! lets everything in it be dragged (`canvas.rs`); while it is in front, the
//! hierarchy has its nodes (`outline.rs`) and the inspector their settings
//! (`inspect.rs`). What is changed goes through the menu's sheet, so undo
//! and saving are those of every other page.

mod canvas;
mod checks;
pub mod frames;
mod ink;
mod inspect;
pub mod kinds;
mod outline;
mod page;
pub mod preview;
mod route;
mod rules;
pub mod styles;
pub mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ponko::ui::{UiFile, UiPose};
use serde_json::{Value, json};

pub use self::frames::Screens;
pub use self::inspect::inspect;
pub use self::outline::outline;
pub use self::page::blank;
use self::page::broken;
use self::preview::Placed;
use self::tree::{Flow, Path};
use crate::editor::Editor;
use crate::fields::number::serial;
use crate::log::Level as Weight;
use crate::project::AssetKind as Kind;
use crate::{icons, index};

/// What a menu file says its format is.
pub const FORMAT: &str = "ponko-ui";

/// How each open menu is looked at.
#[derive(Default)]
pub struct Menus {
    open: BTreeMap<String, State>,
    /// The nodes copied last.
    copied: Option<Vec<Value>>,
    /// Pictures that are still being drawn, for tests.
    pub busy: bool,
    pub styles: styles::Styles,
}

/// How one menu is looked at.
#[derive(Default)]
pub struct State {
    pub picked: Vec<Path>,
    /// What the pointer is over, in the tree or in the picture.
    pub over: Option<Path>,
    /// The frame in which it last was.
    over_at: u64,
    /// All that is where the menu of the right button was opened.
    pub here: Vec<Path>,
    /// The menu that this one is a part of, and was opened from.
    pub from: Option<String>,
    /// Closed in the tree.
    pub closed: BTreeSet<Path>,
    pub renaming: Option<Path>,
    /// A text is to be written, in the picture.
    pub writing: Option<Path>,
    /// The list of things to add is to have the keys.
    pub adds: bool,
    /// What the picked node is shown as.
    pub pose: Option<UiPose>,
    /// The rule that changes go into, of those in the menu's `"when"`.
    pub rule: Option<usize>,
    /// Pressed instead of changed.
    pub tried: bool,
    /// The view is to show the picked, or everything.
    pub framing: Option<bool>,
    /// Where everything is, as it was drawn last, and what is wrong.
    pub placed: Vec<Placed>,
    pub problems: Vec<String>,
    /// What the nodes are drawn with.
    pub seen: Arc<BTreeMap<Path, preview::Seen>>,
    /// The colours that the theme names.
    pub colors: Vec<(String, eframe::egui::Color32)>,
    /// The game's window, in its points.
    pub window: Option<eframe::egui::Rect>,
}

impl State {
    /// The one picked last.
    pub fn primary(&self) -> Option<&Path> {
        self.picked.last()
    }

    pub fn is_picked(&self, path: &[usize]) -> bool {
        self.picked.iter().any(|p| p == path)
    }

    pub fn pick(&mut self, path: Path) {
        self.picked = vec![path];
        self.pose = None;
    }

    /// Picks `path` too, or not any more.
    pub fn toggle(&mut self, path: Path) {
        match self.picked.iter().position(|p| *p == path) {
            Some(at) => drop(self.picked.remove(at)),
            None => self.picked.push(path),
        }
        self.pose = None;
    }

    /// The pointer is over `path` now.
    pub fn points_at(&mut self, ui: &eframe::egui::Ui, path: Path) {
        self.over = Some(path);
        self.over_at = ui.cumulative_frame_nr();
    }

    /// Forgets what the pointer was over, unless something else said just now
    /// that it still is.
    pub fn points_no_more(&mut self, ui: &eframe::egui::Ui) {
        if ui.cumulative_frame_nr() > self.over_at + 1 {
            self.over = None;
        }
    }

    pub fn placed(&self, path: &[usize]) -> Option<&Placed> {
        self.placed.iter().find(|p| p.path == path)
    }
}

/// `name` as file `base` means it: from the assets folder, or with a dot
/// from the file's own.
pub fn file_from(base: &str, name: &str) -> String {
    if name.starts_with("./") || name.starts_with("../") {
        index::beside(base, name).unwrap_or_else(|| name.to_string())
    } else {
        name.to_string()
    }
}

/// The menu whose page is in front.
pub fn front(editor: &Editor) -> Option<String> {
    let name = editor.sheets.front.as_ref()?;
    let project = editor.project.as_ref()?;
    (project.kind(name) == Kind::Menu).then(|| name.clone())
}

/// Whether the hierarchy and the inspector show what is in front, and not
/// the level.
pub fn has_panels(editor: &Editor) -> bool {
    front(editor).is_some() || styles::front(editor).is_some()
}

/// Menu `name` as it is now, with the rule that is chosen.
pub fn json(editor: &mut Editor, name: &str) -> Value {
    let rule = editor.menus.open.get(name).and_then(|state| state.rule);
    let Ok(sheet) = editor.sheet(name) else {
        return Value::Null;
    };
    match rule {
        Some(at) => rules::shown(sheet.value(), at),
        None => sheet.value().clone(),
    }
}

pub fn state<'e>(editor: &'e mut Editor, name: &str) -> &'e mut State {
    editor.menus.open.entry(name.to_string()).or_default()
}

/// Changes menu `name`, or the rule of it that is chosen. What `change` gives
/// is picked then; with nothing, the menu stays as it was. Whether it changed.
pub fn change(
    editor: &mut Editor,
    name: &str,
    label: &str,
    joins: Option<u64>,
    change: impl FnOnce(&mut Value) -> Option<Vec<Path>>,
) -> bool {
    let view = json(editor, name);
    let mut json = view.clone();
    let focus = json["focus"].as_str().map(str::to_string);
    let focus = focus.filter(|focus| tree::names(&json).contains(focus));
    let Some(picked) = change(&mut json) else { return false };
    // What had the first focus is gone: whatever is first has it.
    if focus.is_some_and(|focus| json["focus"] == *focus && !tree::names(&json).contains(&focus)) {
        json.as_object_mut().map(|json| json.remove("focus"));
    }
    if json == view {
        return false;
    }
    let rule = state(editor, name).rule;
    let Ok(sheet) = editor.sheet(name) else { return false };
    let mut label = label.to_string();
    if let Some(at) = rule {
        label = format!("{label}, {}", rules::title(&view["when"][at]));
        match rules::store(sheet.value(), at, &view, &json) {
            Ok(stored) => json = stored,
            Err(why) => {
                editor.toast(Weight::Info, why);
                return false;
            }
        }
    }
    sheet.edit(label, joins, json);
    state(editor, name).picked = picked;
    editor.ctx.request_repaint();
    true
}

/// Makes the values that the running game shows the examples of the menu in
/// front: `answer` is that of `ui.values`.
pub fn take_values(editor: &mut Editor, answer: &Value) {
    let Some(name) = front(editor) else { return };
    let shown = answer.as_array().into_iter().flatten();
    let Some(shown) = shown.into_iter().find(|one| one["file"] == *name) else {
        editor.toast(Weight::Info, "This menu isn't on the screen in the game now");
        return;
    };
    let given = shown["values"].as_object().cloned().unwrap_or_default();
    let json = json(editor, &name);
    let mut known: Vec<String> = preview::wanted(&json).into_iter().map(|(name, _)| name).collect();
    known.extend(tree::names(&json));
    let given: Vec<_> = given.into_iter().filter(|(name, _)| known.contains(name)).collect();
    if given.is_empty() {
        editor.toast(Weight::Info, "The game gave this menu no values");
        return;
    }
    let count = given.len();
    let picked = state(editor, &name).picked.clone();
    change(editor, &name, "Take Values from the Game", None, |json| {
        if !json["examples"].is_object() {
            json["examples"] = json!({});
        }
        for (name, value) in given {
            json["examples"][name] = value;
        }
        Some(picked)
    });
    let values = if count == 1 { "value" } else { "values" };
    editor.toast(Weight::Info, format!("Took {count} {values} from the game"));
}

/// Forgets what is picked and isn't there any more, as after an undo.
pub fn tidy(editor: &mut Editor, name: &str, json: &Value) {
    let state = state(editor, name);
    if state.rule.is_some_and(|at| at >= rules::all(json).len()) {
        state.rule = None;
    }
    state.picked.retain(|path| tree::node(json, path).is_some());
    if state.over.as_ref().is_some_and(|path| tree::node(json, path).is_none()) {
        state.over = None;
    }
}

// Adding ----------------------------------------------------------------

/// What is put into a menu.
#[derive(Debug, Clone)]
pub enum Load {
    /// Nodes that are in it already.
    Nodes(Vec<Path>),
    /// The same, which stay where they are: copies go.
    Copies(Vec<Path>),
    New(Value),
}

/// Something of the Add list that is being dragged.
#[derive(Debug, Clone)]
pub struct Adding(pub Value);

/// Puts `load` into the node at `parent`, before its child `at`.
pub fn put(editor: &mut Editor, name: &str, load: &Load, parent: &[usize], at: usize) -> bool {
    let json = json(editor, name);
    let all = |paths: &[Path]| match paths {
        [one] => tree::node(&json, one).map_or_else(String::new, tree::title),
        many => format!("{} Things", many.len()),
    };
    match load {
        Load::Nodes(paths) => {
            let label = format!("Move {}", all(paths));
            change(editor, name, &label, None, |json| {
                // Pinned, it would stay where it is on the screen.
                for path in paths
                    .iter()
                    .filter(|path| path[..path.len().saturating_sub(1)] != *parent)
                {
                    tree::set(json, path, "layout.pin", None);
                    tree::set(json, path, "layout.offset", None);
                }
                tree::shift(json, paths, parent, at)
            })
        }
        Load::Copies(paths) => {
            let label = format!("Copy {}", all(paths));
            let new: Vec<Value> = tree::tops(paths)
                .iter()
                .filter_map(|p| tree::node(&json, p).cloned())
                .collect();
            change(editor, name, &label, None, |json| insert(json, new, parent, at))
        }
        Load::New(node) => {
            let label = format!("Add {}", kinds::name(tree::kind(node)));
            let node = node.clone();
            change(editor, name, &label, None, |json| insert(json, vec![node], parent, at))
        }
    }
}

/// Puts `new` in, under names that nothing else has.
fn insert(json: &mut Value, new: Vec<Value>, parent: &[usize], at: usize) -> Option<Vec<Path>> {
    let mut now = Vec::new();
    for (i, mut node) in new.into_iter().enumerate() {
        tree::fresh_names(json, &mut node);
        now.push(tree::insert(json, parent, at + i, node)?);
    }
    Some(now)
}

/// Where something new of `kind` goes: into what is picked, or after it.
fn place_for(json: &Value, picked: Option<&Path>, kind: &str) -> Option<(Path, usize)> {
    let mut at = picked.cloned().unwrap_or_default();
    if let Some(node) = tree::node(json, &at)
        && tree::takes(node, kind)
        && !matches!(tree::kind(node), "button" | "part")
    {
        return Some((at, tree::children(node).len()));
    }
    while let Some(i) = at.pop() {
        if tree::node(json, &at).is_some_and(|node| tree::takes(node, kind)) {
            return Some((at, i + 1));
        }
    }
    None
}

/// Adds `node` where it fits best. A text can be written at once.
pub fn add(editor: &mut Editor, name: &str, node: Value) {
    let json = json(editor, name);
    let kind = tree::kind(&node).to_string();
    let picked = state(editor, name).primary().cloned();
    let Some((parent, at)) = place_for(&json, picked.as_ref(), &kind) else {
        let text = format!("A {} can't be put here", kinds::name(&kind));
        editor.toast(Weight::Warn, text);
        return;
    };
    if put(editor, name, &Load::New(node), &parent, at) && kinds::has_text(&kind) {
        let state = state(editor, name);
        state.writing = state.primary().cloned();
    }
}

/// The node for asset `file` in menu `name`: a picture, or another menu as a
/// part.
pub fn node_of_file(editor: &Editor, name: &str, file: &str) -> Option<Value> {
    let project = editor.project.as_ref()?;
    match project.kind(file) {
        Kind::Image => Some(json!({ "kind": "image", "texture": file })),
        Kind::Menu if file != name => Some(json!({ "kind": "part", "file": file })),
        _ => None,
    }
}

// Commands --------------------------------------------------------------

/// Whether command `id` can run on the menu in front; `None` if it is one
/// that has nothing to do with what is in front.
pub fn can(editor: &Editor, id: &str) -> Option<bool> {
    let group = id.split('.').next().unwrap_or("");
    let own = matches!(group, "edit" | "entity" | "prefab" | "tool" | "view");
    if !own || matches!(id, "edit.undo" | "edit.redo") {
        return None;
    }
    // What is about the window, not about a level.
    if matches!(
        id,
        "view.theme" | "view.larger" | "view.smaller" | "view.usual_size" | "view.layout" | "view.new_inspector"
    ) {
        return None;
    }
    // A theme has nothing of a level in it, and keys of its own.
    if styles::front(editor).is_some() {
        return Some(false);
    }
    let name = front(editor)?;
    let state = editor.menus.open.get(&name);
    let picked = state.map_or(&[][..], |s| &s.picked);
    let inner = picked.iter().any(|path| !path.is_empty());
    let tried = state.is_some_and(|s| s.tried);
    Some(match id {
        _ if tried => false,
        "edit.cut" | "edit.copy" | "edit.duplicate" | "edit.delete" | "edit.delete_back" => inner,
        "entity.group" | "prefab.make" => inner,
        "entity.ungroup" => inner,
        "edit.paste" => editor.menus.copied.is_some() || editor.paste_text.is_some(),
        "edit.paste_child" => editor.menus.copied.is_some() && !picked.is_empty(),
        "edit.select_none" => !picked.is_empty(),
        "entity.rename" => !picked.is_empty(),
        "edit.select_all" | "entity.add" | "view.frame" | "view.frame_all" => true,
        // Pinned, or in the flow: the key for "edit where it stands".
        "prefab.edit" => inner,
        _ => false,
    })
}

/// Runs command `id` on the menu in front; whether there is one that it is
/// for.
pub fn run(editor: &mut Editor, id: &str) -> bool {
    if can(editor, id).is_none() {
        return false;
    }
    let Some(name) = front(editor) else { return false };
    let picked = tree::tops(&state(editor, &name).picked);
    let inner: Vec<Path> = picked.iter().filter(|path| !path.is_empty()).cloned().collect();
    match id {
        "edit.copy" => copy(editor, &name, &inner),
        "edit.cut" => {
            copy(editor, &name, &inner);
            delete(editor, &name, &inner, "Cut");
        }
        "edit.delete" | "edit.delete_back" => delete(editor, &name, &inner, "Delete"),
        "edit.duplicate" => {
            if let Some((&at, parent)) = inner.last().and_then(|path| path.split_last()) {
                put(editor, &name, &Load::Copies(inner.clone()), parent, at + 1);
            }
        }
        "edit.paste" | "edit.paste_child" => paste(editor, &name),
        "edit.select_none" => state(editor, &name).picked.clear(),
        "edit.select_all" => select_all(editor, &name),
        "entity.group" => group(editor, &name, &inner, None),
        "entity.ungroup" => ungroup(editor, &name, &inner),
        "entity.rename" => state(editor, &name).renaming = picked.last().cloned(),
        "entity.add" => state(editor, &name).adds = true,
        "prefab.edit" => flip_pin(editor, &name),
        "prefab.make" => make_part(editor, &name),
        "view.frame" => state(editor, &name).framing = Some(true),
        "view.frame_all" => state(editor, &name).framing = Some(false),
        _ => {}
    }
    true
}

fn copy(editor: &mut Editor, name: &str, paths: &[Path]) {
    let json = json(editor, name);
    let nodes: Vec<Value> = paths.iter().filter_map(|p| tree::node(&json, p).cloned()).collect();
    if nodes.is_empty() {
        return;
    }
    // As text it can go into another program and back.
    editor.ctx.copy_text(crate::json::write(&Value::Array(nodes.clone())));
    editor.menus.copied = Some(nodes);
}

fn paste(editor: &mut Editor, name: &str) {
    let text = editor.paste_text.take();
    let read = text.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let nodes = match read {
        Some(Value::Array(nodes)) => nodes,
        Some(node @ Value::Object(_)) => vec![node],
        _ => editor.menus.copied.clone().unwrap_or_default(),
    };
    let known = |node: &Value| kinds::find(tree::kind(node)).is_some() || tree::kind(node) == "part";
    if nodes.is_empty() || !nodes.iter().all(known) {
        return;
    }
    let json = json(editor, name);
    let picked = state(editor, name).primary().cloned();
    let Some((parent, at)) = place_for(&json, picked.as_ref(), tree::kind(&nodes[0])) else {
        return;
    };
    change(editor, name, "Paste", None, |json| insert(json, nodes, &parent, at));
}

pub fn delete(editor: &mut Editor, name: &str, paths: &[Path], what: &str) {
    let json = json(editor, name);
    let label = match paths {
        [one] => tree::node(&json, one).map_or_else(String::new, tree::title),
        many => format!("{} Things", many.len()),
    };
    change(editor, name, &format!("{what} {label}"), None, |json| {
        for path in paths.iter().rev() {
            tree::remove(json, path)?;
        }
        // What came after it is picked, so that Delete goes on.
        let (&at, parent) = paths.first()?.split_last()?;
        let left = tree::children(tree::node(json, parent)?).len();
        Some(vec![match left {
            0 => parent.to_vec(),
            left => [parent, &[at.min(left - 1)]].concat(),
        }])
    });
}

fn select_all(editor: &mut Editor, name: &str) {
    let json = json(editor, name);
    let state = state(editor, name);
    // Everything beside what is picked.
    let parent = state
        .primary()
        .map_or_else(Path::new, |path| path[..path.len().saturating_sub(1)].to_vec());
    let count = tree::node(&json, &parent).map_or(0, |node| tree::children(node).len());
    state.picked = (0..count).map(|i| [&parent[..], &[i]].concat()).collect();
}

/// Puts the picked into a box of their own: a row if they are side by side.
pub fn group(editor: &mut Editor, name: &str, paths: &[Path], kind: Option<&str>) {
    let rects: Vec<_> = paths
        .iter()
        .filter_map(|p| Some(state(editor, name).placed(p)?.rect))
        .collect();
    let beside = rects
        .windows(2)
        .all(|two| two[0].y_range().intersects(two[1].y_range()));
    let json = json(editor, name);
    let parent = paths
        .first()
        .and_then(|p| tree::node(&json, &p[..p.len().saturating_sub(1)]));
    let flow = parent.map(tree::flow);
    let kind = kind.unwrap_or(match (rects.len(), flow) {
        (0 | 1, Some(Flow::Row)) => "column",
        (0 | 1, _) => "row",
        _ if beside => "row",
        _ => "column",
    });
    let label = format!("Put into a {}", kinds::name(kind));
    let done = change(editor, name, &label, None, |json| {
        tree::group(json, paths, kind).map(|path| vec![path])
    });
    if !done {
        editor.toast(Weight::Info, "Only things in the same box can be put together");
    }
}

pub fn ungroup(editor: &mut Editor, name: &str, paths: &[Path]) {
    change(editor, name, "Ungroup", None, |json| {
        let mut out = Vec::new();
        for path in paths.iter().rev() {
            if !matches!(
                tree::kind(tree::node(json, path)?),
                "row" | "column" | "grid" | "panel" | "scroll"
            ) {
                continue;
            }
            out = tree::ungroup(json, path).unwrap_or(out);
        }
        (!out.is_empty()).then_some(out)
    });
}

/// Pins the picked where they are, or puts them back into the flow.
pub fn flip_pin(editor: &mut Editor, name: &str) {
    let json = json(editor, name);
    let paths: Vec<Path> = state(editor, name)
        .picked
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect();
    let pinned = paths
        .iter()
        .any(|p| tree::node(&json, p).is_some_and(|n| tree::pin(n).is_some()));
    let mut places = Vec::new();
    for path in &paths {
        let state = state(editor, name);
        let (own, around) = (state.placed(path), state.placed(&path[..path.len() - 1]));
        if let (Some(own), Some(around)) = (own, around) {
            let width = tree::node(&json, path).and_then(|node| {
                let parent = tree::node(&json, &path[..path.len() - 1]);
                kept_width(parent, node, own.rect)
            });
            places.push((path.clone(), canvas::pin_for(own.rect, around.room), width));
        }
    }
    let label = if pinned { "Put into the Flow" } else { "Pin" };
    change(editor, name, label, None, |json| {
        for (path, (pin, offset), width) in &places {
            let (pin, offset) = if pinned {
                (None, None)
            } else {
                (Some(json!(pin)), canvas::offset(*offset))
            };
            tree::set(json, path, "layout.pin", pin);
            tree::set(json, path, "layout.offset", offset);
            if let Some((key, width)) = width.clone().filter(|_| !pinned) {
                tree::set(json, path, key, width);
            }
        }
        Some(paths)
    });
}

/// What was as wide as its column would shrink once it is pinned: it keeps
/// its width as a number.
fn kept_width(parent: Option<&Value>, node: &Value, own: eframe::egui::Rect) -> Option<(&'static str, Option<Value>)> {
    let parent = parent.filter(|parent| tree::flow(parent) != Flow::Row)?;
    let align = node["layout"]["align_self"]
        .as_str()
        .or_else(|| parent["layout"]["align"].as_str());
    let wide = align.is_none_or(|align| align == "stretch") && !kinds::is_words(tree::kind(node));
    (wide && node["layout"]["width"].is_null()).then(|| ("layout.width", Some(tree::number(own.width().round()))))
}

/// Makes a file of its own of what is picked and puts that in its place.
fn make_part(editor: &mut Editor, name: &str) {
    let json = json(editor, name);
    let Some(path) = state(editor, name).primary().cloned().filter(|p| !p.is_empty()) else {
        return;
    };
    let Some(node) = tree::node(&json, &path).cloned() else {
        return;
    };
    let title = match tree::name_of_text(&tree::title(&node)) {
        name if name.is_empty() => tree::kind(&node).to_string(),
        name => name,
    };
    let Some(project) = &mut editor.project else { return };
    let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
    let file = project.free_name(folder, &title, ".json");
    // Where it is stays here; the part is the thing itself.
    let mut inner = node.clone();
    let mut outer = json!({ "kind": "part", "file": index::path_beside(name, &file) });
    if !outer["file"].as_str().is_some_and(|f| f.starts_with('.')) {
        outer["file"] = format!("./{}", outer["file"].as_str().unwrap_or("")).into();
    }
    if let Some(own) = node["name"].as_str() {
        outer["name"] = own.into();
        inner.as_object_mut().map(|map| map.remove("name"));
    }
    for key in ["pin", "offset", "grow", "align_self", "span", "margin"] {
        if let Some(value) = node["layout"].get(key) {
            outer["layout"][key] = value.clone();
            inner["layout"].as_object_mut().map(|map| map.remove(key));
        }
    }
    if inner["layout"].as_object().is_some_and(serde_json::Map::is_empty) {
        inner.as_object_mut().map(|map| map.remove("layout"));
    }
    let mut whole = kinds::whole(json!({ "root": inner }));
    // The examples of the values in it go along.
    for (value, _) in preview::wanted(&whole) {
        if let Some(example) = json["examples"].get(&value) {
            whole["examples"][&value] = example.clone();
        }
    }
    let text = crate::json::write(&whole);
    let text = ponko::ui::patched_text("{}", &whole).unwrap_or(text);
    if let Err(error) = crate::settings::write_file(&project.file(&file), &text) {
        editor.toast(Weight::Error, format!("{file} can't be written: {error}"));
        return;
    }
    project.rescan();
    change(editor, name, "Make a Part", None, |json| {
        let mut at = path.clone();
        let place = at.pop()?;
        tree::remove(json, &path)?;
        tree::insert(json, &at, place, outer).map(|path| vec![path])
    });
    editor.toast(
        Weight::Info,
        format!("{file} is a part now: a change in it shows wherever it is used"),
    );
}

/// Names that code uses, as [`ponko::ui::UiFileNames`] has them.
pub fn names(json: &Value) -> ponko::ui::UiFileNames {
    UiFile::parse(&json.to_string())
        .map(|file| file.names())
        .unwrap_or_default()
}

/// Writes what text the node at `path` has: into the menu, or into the file
/// of the language that is shown.
pub fn write_text(editor: &mut Editor, name: &str, path: &[usize], text: &str, joins: u64) {
    let picked = vec![path.to_vec()];
    change(editor, name, "Write Text", Some(joins), |json| {
        let before = tree::node(json, path)?;
        let was = before["text"].as_str().unwrap_or("").to_string();
        let kind = tree::kind(before).to_string();
        let follows = |key: &str| match before[key].as_str() {
            Some(own) => is_name_of(own, &was),
            None => key == "name" && kind == "button" && before["action"].is_null(),
        };
        let (named, acts) = (
            follows("name"),
            follows("action") || (kind == "button" && before["action"].is_null()),
        );
        let closes = before["closes_screen"] == true;
        tree::set(json, path, "text", Some(text.into()));
        // A new button is called what it says; an old one keeps its name,
        // which code uses.
        if kind == "button" && named {
            let taken: Vec<String> = {
                let own = tree::node(json, path)?["name"].as_str().map(str::to_string);
                let mut taken = tree::names(json);
                if let Some(at) = own.and_then(|own| taken.iter().position(|t| *t == own)) {
                    taken.remove(at);
                }
                taken
            };
            let new = tree::name_of_text(text);
            if !new.is_empty() {
                let new = tree::free(&new, &taken);
                tree::set(json, path, "name", Some(new.clone().into()));
                if acts && !closes {
                    tree::set(json, path, "action", Some(new.into()));
                }
            }
        }
        Some(picked)
    });
}

/// Whether `name` was made of `text`, maybe with a number behind it.
fn is_name_of(name: &str, text: &str) -> bool {
    let made = tree::name_of_text(text);
    let rest = name.strip_prefix(&made).unwrap_or("?");
    !made.is_empty() && rest.trim_start_matches('_').chars().all(|c| c.is_ascii_digit())
}

/// Ends what goes on: a drag or the writing of a text is one step.
pub fn seal(editor: &mut Editor, name: &str) {
    if let Ok(sheet) = editor.sheet(name) {
        sheet.seal();
    }
}

/// A number that joins the changes of one drag.
pub fn step() -> u64 {
    serial()
}

/// The lines of the menu that a right click opens.
pub fn context_menu(ui: &mut eframe::egui::Ui, editor: &mut Editor, name: &str) {
    use crate::commands::COMMAND_SHIFT;
    use crate::editor::Request;
    use crate::widgets::menu_item;
    use eframe::egui::{Key, KeyboardShortcut, Modifiers};
    ui.spacing_mut().item_spacing.y = 0.0;
    let json = json(editor, name);
    let picked = state(editor, name).picked.clone();
    let node = picked
        .last()
        .and_then(|p| tree::node(&json, p))
        .cloned()
        .unwrap_or_default();
    let inner = picked.iter().any(|p| !p.is_empty());
    let key = |modifiers, key| Some(KeyboardShortcut::new(modifiers, key));
    let mut line = |ui: &mut eframe::egui::Ui, icon, text: &str, keys: Option<KeyboardShortcut>, on, id| {
        if menu_item(ui, icon, text, keys.as_ref(), on).clicked() {
            editor.request(Request::Command(id));
            ui.close();
        }
    };
    line(
        ui,
        icons::PLUS,
        "Add\u{2026}",
        key(Modifiers::NONE, Key::A),
        true,
        "entity.add",
    );
    ui.separator();
    let plain = Modifiers::COMMAND;
    line(ui, icons::SCISSORS, "Cut", key(plain, Key::X), inner, "edit.cut");
    line(ui, icons::COPY, "Copy", key(plain, Key::C), inner, "edit.copy");
    line(ui, icons::CLIPBOARD, "Paste", key(plain, Key::V), true, "edit.paste");
    line(
        ui,
        icons::COPY_SIMPLE,
        "Duplicate",
        key(plain, Key::D),
        inner,
        "edit.duplicate",
    );
    line(
        ui,
        icons::PENCIL_SIMPLE,
        "Rename",
        key(Modifiers::NONE, Key::F2),
        true,
        "entity.rename",
    );
    ui.separator();
    line(
        ui,
        icons::STACK,
        "Put into a Box Together",
        key(plain, Key::G),
        inner,
        "entity.group",
    );
    let holds = kinds::holds(tree::kind(&node)) && !tree::children(&node).is_empty();
    line(
        ui,
        icons::SQUARES_FOUR,
        "Take the Box Away",
        key(COMMAND_SHIFT, Key::G),
        inner && holds,
        "entity.ungroup",
    );
    let pinned = tree::pin(&node).is_some();
    let text = if pinned { "Put into the Flow" } else { "Pin Where It Is" };
    line(
        ui,
        icons::PUSH_PIN,
        text,
        key(Modifiers::NONE, Key::P),
        inner,
        "prefab.edit",
    );
    line(ui, icons::PUZZLE_PIECE, "Make a Part", None, inner, "prefab.make");
    ui.separator();
    line(
        ui,
        icons::TRASH,
        "Delete",
        key(Modifiers::NONE, Key::Delete),
        inner,
        "edit.delete",
    );
    // What lies in front of something else is no obstacle here.
    let here = state(editor, name).here.clone();
    if here.len() > 1 {
        ui.separator();
        for path in here {
            let Some(node) = tree::node(&json, &path) else { continue };
            let icon = if picked.contains(&path) {
                icons::CHECK
            } else {
                kinds::icon(tree::kind(node))
            };
            if menu_item(ui, icon, &tree::title(node), None, true).clicked() {
                state(editor, name).pick(path);
                ui.close();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn something_new_goes_into_the_picked_box_or_after_the_picked_thing() {
        let json = json!({ "root": { "kind": "column", "children": [
            { "kind": "button" }, { "kind": "row", "children": [{ "kind": "label" }] },
            { "kind": "tabs", "children": [{ "kind": "tab" }] } ] } });
        let place = |path: &[usize], kind: &str| place_for(&json, Some(&path.to_vec()), kind);
        assert_eq!(place(&[], "label"), Some((vec![], 3)));
        assert_eq!(place(&[0], "label"), Some((vec![], 1)));
        assert_eq!(place(&[1], "label"), Some((vec![1], 1)));
        assert_eq!(place(&[1, 0], "label"), Some((vec![1], 1)));
        assert_eq!(place(&[2], "label"), Some((vec![], 3)), "not beside the pages");
        assert_eq!(place(&[2], "tab"), Some((vec![2], 1)));
        assert_eq!(place(&[1], "tab"), None);
    }

    #[test]
    fn a_name_follows_the_text_only_while_it_was_made_of_it() {
        assert!(is_name_of("new_game", "New Game"));
        assert!(is_name_of("button_2", "Button"));
        assert!(!is_name_of("start", "New Game"));
        assert!(!is_name_of("anything", ""));
    }
}
