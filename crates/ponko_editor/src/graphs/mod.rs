//! Animation graphs: which clip of a character plays when. The page of a
//! graph file (`page.rs`) has its states as boxes with arrows between them
//! (`canvas.rs`), the character that moves by it (`preview.rs`), and what is
//! picked beside it (`detail.rs`). A graph is a file of its own, or in the
//! file of a 2D skeleton: both are the same page.

mod canvas;
mod checks;
mod detail;
pub mod file;
mod page;
mod preview;
pub mod ready;
mod start;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::editor::Editor;
use crate::live;
use crate::project::{AssetKind, Project};

/// What a file with a graph says its format is.
pub const FORMAT: &str = "ponko-graph";

/// A clip that is dragged from the list.
#[derive(Debug, Clone)]
pub struct DraggedClip(pub String);

/// What is picked in a graph.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Picked {
    #[default]
    Nothing,
    /// States by name, at least one.
    States(Vec<String>),
    Transition(usize),
}

impl Picked {
    pub fn has(&self, name: &str) -> bool {
        matches!(self, Self::States(all) if all.iter().any(|n| n == name))
    }

    /// `name` was clicked; with `more` it is picked too, or not any more.
    pub fn click(&mut self, name: &str, more: bool) {
        match self {
            Self::States(all) if more => match all.iter().position(|n| n == name) {
                Some(_) if all.len() == 1 => *self = Self::Nothing,
                Some(at) => drop(all.remove(at)),
                None => all.push(name.into()),
            },
            _ => *self = Self::States(vec![name.into()]),
        }
    }
}

/// How each open graph is looked at.
#[derive(Default)]
pub struct Graphs {
    open: BTreeMap<String, State>,
    copied: Option<Copied>,
    /// Characters are still being loaded, for tests.
    pub busy: bool,
}

/// States that were copied, and how often they were pasted since.
struct Copied {
    states: Value,
    values: Vec<Value>,
    pasted: usize,
}

#[derive(Default)]
pub struct State {
    /// The layer that is shown; none for the graph itself.
    pub layer: Option<usize>,
    pub picked: Picked,
    /// All of it is to be looked at.
    pub framing: bool,
    /// The name of the picked state is to have the keys.
    pub renaming: bool,
}

/// The graph of a file as it is now: all of it, or a part of a skeleton.
pub fn of(json: &Value) -> &Value {
    if is_flat(json) { &json["graph"] } else { json }
}

fn of_mut(json: &mut Value) -> &mut Value {
    if is_flat(json) { &mut json["graph"] } else { json }
}

/// Whether the file is a 2D skeleton.
pub fn is_flat(json: &Value) -> bool {
    json["format"] == "ponko-skeleton2d"
}

/// The graph whose page is in front.
pub fn front(editor: &Editor) -> Option<String> {
    let name = editor.sheets.front.as_ref()?;
    let kind = editor.project.as_ref()?.kind(name);
    matches!(kind, AssetKind::Graph | AssetKind::Skeleton).then(|| name.clone())
}

pub fn state<'e>(editor: &'e mut Editor, name: &str) -> &'e mut State {
    editor.graphs.open.entry(name.to_string()).or_default()
}

fn json(editor: &mut Editor, name: &str) -> Value {
    editor
        .sheet(name)
        .map(|sheet| sheet.value().clone())
        .unwrap_or_default()
}

/// Changes graph `name`; whether anything did.
pub fn change<R>(
    editor: &mut Editor,
    name: &str,
    label: impl Into<String>,
    joins: Option<u64>,
    change: impl FnOnce(&mut Value) -> R,
) -> Option<R> {
    let sheet = editor.sheet(name).ok()?;
    let mut json = sheet.value().clone();
    let done = change(of_mut(&mut json));
    if json == *sheet.value() {
        return None;
    }
    sheet.edit(label, joins, json);
    editor.ctx.request_repaint();
    Some(done)
}

/// The clips a character has, as the project says it is used, and its
/// joints with how deep each is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cast {
    /// With their lengths in seconds.
    pub clips: Vec<(String, f32)>,
    pub joints: Vec<(String, usize)>,
}

impl Cast {
    /// Of model or skeleton `character`.
    pub fn of(editor: &Editor, character: &str) -> Option<Self> {
        let project = editor.project.as_ref()?;
        let file = project.file(character);
        if project.kind(character) == AssetKind::Skeleton {
            let json: Value = serde_json::from_slice(&live::read(&file).ok()?).ok()?;
            return Some(Self::flat(&json));
        }
        let contents = crate::pieces::Contents::read(&file)?;
        let said = crate::asset_settings::said(
            project,
            &editor.asset_settings,
            crate::asset_settings::In::Use,
            character,
        );
        let said = said.map(|said| said.all).unwrap_or_default();
        Some(Self {
            clips: crate::editors::clips(&contents, &said),
            joints: contents.joints,
        })
    }

    /// Of a 2D skeleton in Ponko's own format.
    fn flat(json: &Value) -> Self {
        let clips = file::list(json, "clips").iter();
        let clips = clips.filter_map(|c| {
            let long = c["duration"].as_f64().unwrap_or(1.0) as f32;
            Some((c["name"].as_str()?.to_string(), long))
        });
        Self {
            clips: clips.collect(),
            joints: Vec::new(),
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.clips.iter().map(|(name, _)| name.clone()).collect()
    }

    /// How long the clip is that goes by the name `clip`.
    pub fn length(&self, clip: &str) -> Option<f32> {
        let is = |c: &&(String, f32)| checks::has(std::slice::from_ref(&c.0), clip);
        self.clips.iter().find(is).map(|(_, long)| *long)
    }
}

/// The models of the project that have clips, those most likely a character
/// first.
pub fn characters(project: &Project) -> Vec<String> {
    let models = project.of_kind(AssetKind::Model).into_iter();
    let mut found: Vec<(usize, String)> = models
        .filter(|name| !name.starts_with("shape:"))
        .filter_map(|name| {
            let contents = crate::pieces::Contents::read(&project.file(&name))?;
            let clips: Vec<String> = contents.clips.into_iter().map(|(clip, _)| clip).collect();
            let known = ready::known(&clips);
            (!clips.is_empty()).then_some((usize::MAX - known, name))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

inventory::submit! {
    crate::panels::files::FileAction {
        name: "Make Animation Graph",
        icon: crate::icons::GRAPH,
        fits: |kinds| kinds == [AssetKind::Model],
        run: |editor, names| {
            let Some(name) = names.first() else { return };
            let clips = Cast::of(editor, name).map_or(0, |cast| cast.clips.len());
            if clips == 0 {
                let title = name.rsplit('/').next().unwrap_or(name);
                editor.toast(crate::log::Level::Info, format!("{title} has no clips to play"));
                return;
            }
            for_character(editor, name);
        },
    }
}

/// Makes a graph for `character` beside it and opens it, or opens the one
/// there is.
pub fn for_character(editor: &mut Editor, character: &str) {
    let Some(project) = &mut editor.project else { return };
    let there = project.of_kind(AssetKind::Graph).into_iter().find(|name| {
        let text = live::read(&project.file(name)).unwrap_or_default();
        serde_json::from_slice::<Value>(&text).is_ok_and(|graph| graph["character"] == character)
    });
    if let Some(name) = there {
        editor.request(crate::editor::Request::Open(name));
        return;
    }
    let (folder, title) = character.rsplit_once('/').unwrap_or(("", character));
    let stem = title.rsplit_once('.').map_or(title, |(stem, _)| stem);
    let name = project.free_name(folder, &format!("{stem}-moves"), ".json");
    let text = crate::json::write(&json!({ "format": FORMAT, "character": character, "states": [] }));
    if let Err(error) = crate::settings::write_file(&project.file(&name), &text) {
        editor.toast(crate::log::Level::Error, format!("{name} can't be written: {error}"));
        return;
    }
    project.rescan();
    editor.request(crate::editor::Request::Open(name));
}

/// What `name` has as an entity of a level: its character, moved by it.
pub fn entity(name: &str, json: &Value) -> Option<Value> {
    if is_flat(json) {
        return Some(json!({ "Skeleton2D": { "skeleton": name } }));
    }
    let character = json["character"].as_str().filter(|c| !c.is_empty())?;
    Some(json!({
        "Model": { "mesh": character },
        "CharacterAnimator": { "file": character, "graph": name },
    }))
}

/// Puts the character of graph `name` where the view of the level in front
/// looks, and opens that level.
fn put_into_level(editor: &mut Editor, name: &str) {
    crate::entities::add_file(editor, name, None);
    if let Some(level) = editor.level() {
        let level = level.name.clone();
        editor.request(crate::editor::Request::Open(level));
    }
}

// Commands --------------------------------------------------------------

/// Whether command `id` can run on the graph in front; `None` if it is one
/// that has nothing to do with what is in front.
pub fn can(editor: &Editor, id: &str) -> Option<bool> {
    let group = id.split('.').next().unwrap_or("");
    let window = ["theme", "larger", "smaller", "usual_size", "layout", "new_inspector"];
    let about_it = matches!(group, "edit" | "entity" | "prefab" | "tool")
        || group == "view" && !window.contains(&id.trim_start_matches("view."));
    if !about_it || matches!(id, "edit.undo" | "edit.redo") {
        return None;
    }
    let name = front(editor)?;
    let picked = editor.graphs.open.get(&name).map(|s| &s.picked);
    let states = matches!(picked, Some(Picked::States(_)));
    let any = picked.is_some_and(|p| *p != Picked::Nothing);
    Some(match id {
        "edit.cut" | "edit.copy" | "edit.duplicate" | "entity.rename" => states,
        "edit.delete" | "edit.delete_back" | "edit.select_none" => any,
        "edit.paste" => editor.graphs.copied.is_some(),
        "edit.select_all" | "view.frame" | "view.frame_all" => true,
        _ => false,
    })
}

/// Runs command `id` on the graph in front; whether there is one that it is
/// for.
pub fn run(editor: &mut Editor, id: &str) -> bool {
    if can(editor, id).is_none() {
        return false;
    }
    let Some(name) = front(editor) else { return false };
    match id {
        "edit.copy" => copy(editor, &name),
        "edit.cut" => {
            copy(editor, &name);
            delete(editor, &name);
        }
        "edit.delete" | "edit.delete_back" => delete(editor, &name),
        "edit.duplicate" => {
            let before = editor.graphs.copied.take();
            copy(editor, &name);
            paste(editor, &name, None);
            editor.graphs.copied = before;
        }
        "edit.paste" => {
            editor.paste_text = None;
            paste(editor, &name, None);
        }
        "edit.select_none" => state(editor, &name).picked = Picked::Nothing,
        "edit.select_all" => {
            let json = json(editor, &name);
            let state = state(editor, &name);
            let all = file::names(&file::machine(of(&json), state.layer)["states"]);
            state.picked = if all.is_empty() {
                Picked::Nothing
            } else {
                Picked::States(all)
            };
        }
        "entity.rename" => state(editor, &name).renaming = true,
        "view.frame" | "view.frame_all" => state(editor, &name).framing = true,
        _ => {}
    }
    true
}

fn copy(editor: &mut Editor, name: &str) {
    let json = json(editor, name);
    let state = state(editor, name);
    let Picked::States(names) = &state.picked else { return };
    let graph = of(&json);
    let copied = Copied {
        states: file::copied(file::machine(graph, state.layer), names),
        values: file::list(graph, "parameters").to_vec(),
        pasted: 0,
    };
    editor.graphs.copied = Some(copied);
}

/// Puts what was copied into graph `name`: at a place, or beside where it
/// was.
fn paste(editor: &mut Editor, name: &str, at: Option<[f32; 2]>) {
    let Some(copied) = &mut editor.graphs.copied else {
        return;
    };
    copied.pasted += 1;
    let states = file::names(&copied.states["states"]);
    let by = match at.zip(states.first().and_then(|first| file::placed(&copied.states, first))) {
        Some((to, from)) => [to[0] - from[0], to[1] - from[1]],
        None => [40.0 * copied.pasted as f32; 2],
    };
    let (copy, values) = (copied.states.clone(), copied.values.clone());
    let layer = state(editor, name).layer;
    let label = match states.len() {
        1 => format!("Paste {}", states[0]),
        many => format!("Paste {many} States"),
    };
    if let Some(new) = change(editor, name, label, None, |graph| {
        file::paste(graph, layer, &copy, &values, by)
    }) {
        state(editor, name).picked = Picked::States(new);
    }
}

fn delete(editor: &mut Editor, name: &str) {
    let state = state(editor, name);
    let (layer, picked) = (state.layer, std::mem::take(&mut state.picked));
    match picked {
        Picked::Nothing => {}
        Picked::States(names) => {
            let label = match names.as_slice() {
                [one] => format!("Delete {one}"),
                many => format!("Delete {} States", many.len()),
            };
            change(editor, name, label, None, |graph| {
                file::remove_states(file::machine_mut(graph, layer), &names);
            });
        }
        Picked::Transition(i) => {
            change(editor, name, "Delete Transition", None, |graph| {
                let all = file::list_mut(file::machine_mut(graph, layer), "transitions");
                if i < all.len() {
                    all.remove(i);
                }
            });
        }
    }
}

/// Forgets what is picked and isn't there any more, as after an undo.
fn tidy(editor: &mut Editor, name: &str, graph: &Value) {
    let state = state(editor, name);
    if state.layer.is_some_and(|i| i >= file::list(graph, "layers").len()) {
        state.layer = None;
        state.picked = Picked::Nothing;
    }
    let machine = file::machine(graph, state.layer);
    match &mut state.picked {
        Picked::States(all) => {
            all.retain(|name| file::state(machine, name).is_some());
            if all.is_empty() {
                state.picked = Picked::Nothing;
            }
        }
        Picked::Transition(i) if *i >= file::list(machine, "transitions").len() => state.picked = Picked::Nothing,
        _ => {}
    }
}
