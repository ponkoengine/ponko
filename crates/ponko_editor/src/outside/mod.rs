//! The way in for scripts and agents: what a person does here, a program
//! can do too, over the engine's control endpoint (`ponko::endpoint`), with
//! the names a running game has for the same things.
//!
//! Each thing that can be asked for is a [`Method`], registered with
//! `inventory::submit!` from a file of this folder or beside the code it
//! calls. What a method changes in the level is one step of its history,
//! called "Script: …"; one that fails leaves nothing behind.
//!
//! Off until somebody turns it on, in the Settings or with
//! `PONKO_EDITOR_CONTROL=1` (not `PONKO_CONTROL`: that is for games, and the
//! editor runs parts of some).

mod assets;
mod batch;
mod entities;
mod game;
pub mod own;
mod params;
mod place;
pub mod run;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui};
use ponko::endpoint::{About, Asked, Endpoint};
use serde_json::{Value, json};

use crate::document::{Begun, Id};
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::prefabs::Prefabs;
use crate::theme::{size, space, theme};
use crate::{commands, icons, live, widgets};

/// What a method does to the level in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    /// Nothing.
    Reads,
    /// Changes it, as one step.
    Changes,
    /// Something that is no step of its history: saves, undoes, opens.
    Acts,
}

/// Something that can be asked for from outside.
pub struct Method {
    pub name: &'static str,
    /// What it does, for who looks for it.
    pub about: &'static str,
    /// The names of what it takes.
    pub params: &'static [&'static str],
    pub does: Does,
    pub run: fn(&mut Editor, &Value) -> Result<Value, String>,
}

inventory::collect!(Method);

impl Method {
    pub const fn new(
        name: &'static str,
        does: Does,
        params: &'static [&'static str],
        about: &'static str,
        run: fn(&mut Editor, &Value) -> Result<Value, String>,
    ) -> Self {
        Self {
            name,
            about,
            params,
            does,
            run,
        }
    }
}

pub fn methods() -> Vec<&'static Method> {
    let mut all: Vec<_> = inventory::iter::<Method>.into_iter().collect();
    all.sort_by_key(|method| method.name);
    all
}

/// "; did you mean `Crab`?", if one of `known` is like `name`.
fn near(name: &str, known: &[&str]) -> String {
    let near = ponko::suggestions(name, known);
    if near.is_empty() {
        return String::new();
    }
    format!("; did you mean `{}`?", near.join("` or `"))
}

/// The method, once `params` are what it takes.
fn method(name: &str, params: &Value) -> Result<&'static Method, String> {
    let all = methods();
    let Some(method) = all.iter().find(|method| method.name == name) else {
        let names: Vec<&str> = all.iter().map(|method| method.name).collect();
        let game = "`methods` lists what the editor does; what only a running game can do is asked of the game";
        return Err(format!(
            "the editor has no method `{name}`{} ({game})",
            near(name, &names)
        ));
    };
    let given = match params {
        Value::Null => return Ok(method),
        Value::Object(given) => given,
        _ => return Err("`params` must be an object".into()),
    };
    // What starts with a line is the endpoint's.
    for given in given.keys().filter(|given| !given.starts_with('_')) {
        if !method.params.contains(&given.as_str()) {
            let takes = match method.params {
                [] => "takes nothing".to_string(),
                params => format!("takes `{}`", params.join("`, `")),
            };
            return Err(format!(
                "`{name}` has no param `{given}`{} (it {takes})",
                near(given, method.params)
            ));
        }
    }
    Ok(method)
}

/// Carries out one thing that was asked for.
///
/// # Errors
/// Says why it can't be done. Then nothing in the level is changed.
pub fn call(editor: &mut Editor, name: &str, params: &Value) -> Result<Value, String> {
    let method = method(name, params)?;
    know_prefabs(editor);
    let mut answer = match method.does {
        Does::Reads | Does::Acts => (method.run)(editor, params),
        Does::Changes => in_one_step(editor, None, |editor| (method.run)(editor, params)),
    }?;
    if method.does != Does::Reads {
        editor.write_files();
        editor.ctx.request_repaint();
    }
    if let Some(answer) = answer.as_object_mut() {
        answer.insert("from".into(), "editor".into());
        if method.does == Does::Changes {
            answer.extend(history(editor));
        }
    }
    Ok(answer)
}

/// Does `change` as one step of the level in front, called after `name` or
/// after what it did. If it fails, the level is as before.
fn in_one_step(
    editor: &mut Editor,
    name: Option<&str>,
    change: impl FnOnce(&mut Editor) -> Result<Value, String>,
) -> Result<Value, String> {
    editor.seal();
    let level = editor.level_mut().ok_or(NO_LEVEL)?;
    let (at, selected) = (level.name.clone(), level.selection.ids().to_vec());
    let begun: Begun = level.doc.begin();
    let done = change(editor);
    let Some(level) = editor.level_named_mut(&at) else {
        return done;
    };
    match &done {
        Ok(_) => {
            let any = level.doc.end(&begun, |doc| {
                let what = name.or(doc.undo_label()).unwrap_or_default();
                match doc.touched(doc.steps()).len() {
                    many @ 2.. if name.is_some() => format!("Script: {what} ({many})"),
                    _ => format!("Script: {what}"),
                }
            });
            if any {
                show_changed(level);
            }
        }
        Err(_) => {
            level.doc.take_all_back(begun);
            level.selection.set(selected);
        }
    }
    done
}

/// Selects what the last step changed, so that it is seen.
fn show_changed(level: &mut Level) {
    let mut touched = level.doc.touched(level.doc.steps());
    touched.retain(|&id| level.doc.entity(id).is_some());
    if !touched.is_empty() {
        level.selection.set(touched);
    }
}

pub const NO_LEVEL: &str = "no level is open; `editor.document` with `open` opens one";

/// What is selected: the first of many.
fn selected(level: &Level) -> Value {
    let ids = level.selection.ids();
    json!({ "count": ids.len(), "entities": &ids[..ids.len().min(100)] })
}

/// What can be undone now, and what is unsaved, for every answer to a
/// change.
fn history(editor: &Editor) -> serde_json::Map<String, Value> {
    let Some(doc) = editor.level().map(|level| &level.doc) else {
        return serde_json::Map::new();
    };
    let answer = json!({
        "can_undo": doc.undo_label().is_some(),
        "can_redo": doc.redo_label().is_some(),
        "dirty": doc.is_dirty(),
        "undo": doc.undo_label(),
    });
    match answer {
        Value::Object(answer) => answer,
        _ => serde_json::Map::new(),
    }
}

/// Has the level know what its prefabs give, if nothing draws it: that is
/// where the rest is looked up.
fn know_prefabs(editor: &mut Editor) {
    let (Some(level), Some(project)) = editor.level_and_project() else {
        return;
    };
    if level.stage_now().is_some() {
        return;
    }
    let used = level.doc.ids().iter().filter_map(|&id| level.doc.entity(id)?.prefab());
    let used: BTreeSet<String> = used
        .filter(|file| !level.doc.is_given(file))
        .map(String::from)
        .collect();
    let read = |name: &str| live::read(&project.file(name)).map_err(|e| format!("{name}: {e}"));
    let mut prefabs = Prefabs::default();
    for file in used {
        let given = prefabs.given(&file, &read).ok();
        level.doc.give(&file, given);
    }
}

/// Who may ask, and what is on its way.
#[derive(Default)]
pub struct Outside {
    endpoint: Option<Endpoint>,
    /// It couldn't be opened, or somebody closed it: not again by itself.
    shut: bool,
    /// Whether `PONKO_EDITOR_CONTROL=1` asks for it.
    asked: bool,
    /// Where games that are played from here were written down for others.
    told: Vec<(PathBuf, PathBuf)>,
    looked: Option<Instant>,
    pub own: own::Own,
}

impl Outside {
    /// As this run was told to begin.
    pub fn from_env() -> Self {
        Self {
            asked: std::env::var("PONKO_EDITOR_CONTROL").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
            ..Self::default()
        }
    }

    /// Whether programs can connect now.
    pub fn is_open(&self) -> bool {
        self.endpoint.is_some()
    }

    /// Whether it wrote `file` itself, for a game that Play started.
    pub fn has_told(&self, file: &std::path::Path) -> bool {
        self.told.iter().any(|(told, _)| told == file)
    }

    fn connections(&self) -> usize {
        self.endpoint.as_ref().map_or(0, Endpoint::connections)
    }
}

/// How the registry describes this editor.
fn about(editor: &Editor) -> About {
    let project = editor.project.as_ref();
    About {
        name: project.map_or_else(|| "Ponko Editor".into(), |p| format!("Editor: {}", p.name)),
        kind: "editor".into(),
        headless: false,
        folder: project.map(|p| p.root.clone()),
    }
}

/// Lets programs in or shuts them out.
pub fn allow(editor: &mut Editor, on: bool) {
    editor.settings.outside = on;
    editor.settings.save();
    editor.outside.asked = false;
    editor.outside.shut = false;
    if !on {
        editor.outside.endpoint = None;
    }
}

/// Opens and closes the way in, and does what was asked for; once a frame.
pub fn update(editor: &mut Editor) {
    let wanted = editor.settings.outside || editor.outside.asked;
    if wanted && !editor.outside.shut && editor.outside.endpoint.is_none() {
        let ctx = editor.ctx.clone();
        match Endpoint::open(&about(editor), "the editor", move || ctx.request_repaint()) {
            Ok(endpoint) => editor.outside.endpoint = Some(endpoint),
            Err(error) => {
                editor.outside.shut = true;
                let text = format!("Scripts can't drive the editor: {error}");
                editor.toast(crate::log::Level::Error, text);
            }
        }
    }
    let now = about(editor);
    if let Some(endpoint) = &mut editor.outside.endpoint {
        endpoint.say(&now);
    }
    game::tell(editor);
    own::update(editor);
    // Not into the middle of what somebody does with the mouse: it is
    // answered when the button is let go.
    if editor.tool_busy || editor.ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    // Many at once share a frame, but not for longer than one is seen.
    let since = Instant::now();
    let mut any = false;
    while since.elapsed().as_millis() < 30 {
        // One that has its answer often asks for the next thing at once: that
        // needn't wait for another frame.
        let patience = Duration::from_millis(if any { 2 } else { 0 });
        let Some(asked) = editor.outside.endpoint.as_ref().and_then(|e| e.wait(patience)) else {
            return;
        };
        any = true;
        answer(editor, asked);
    }
    editor.ctx.request_repaint();
}

fn answer(editor: &mut Editor, asked: Asked) {
    if asked.method() == assets::SCREENSHOT {
        assets::ask_for_picture(editor, asked);
        return;
    }
    // Scripts read and change the level itself.
    crate::timelines::lift(editor);
    let done = call(editor, asked.method(), asked.params());
    asked.answer(done);
}

/// What the status bar says of it, with a switch to end it.
pub fn chip(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    own::chip(ui, editor);
    if !editor.outside.is_open() {
        return;
    }
    let many = editor.outside.connections();
    let (text, color) = match many {
        0 => (icons::PLUGS.to_string(), t.text_faint),
        1 => (format!("{} A script is connected", icons::PLUGS_CONNECTED), t.accent),
        many => (
            format!("{} {many} scripts are connected", icons::PLUGS_CONNECTED),
            t.accent,
        ),
    };
    let label = egui::Label::new(RichText::new(text).size(size::SMALL).color(color)).sense(egui::Sense::click());
    let label = ui
        .add(label)
        .on_hover_text("Scripts and agents on this computer can use the editor");
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, "Scripts and agents");
    label.widget_info(|| info.clone());
    egui::Popup::menu(&label).show(|ui| {
        ui.set_max_width(260.0);
        let text = "Scripts and agents on this computer can do here what you can. What they change is in the History, \
                    and Undo takes it back.";
        ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        ui.add_space(space::S);
        if widgets::menu_item(ui, icons::X_CIRCLE, "Shut Them Out", None, true).clicked() {
            allow(editor, false);
            ui.close();
        }
    });
}

// What the editor says of itself -------------------------------------------

inventory::submit! {
    Method::new("info", Does::Reads, &[], "The open project and level, what is selected, what can be undone", |editor, _| {
        let mut answer = json!({
            "pid": std::process::id(),
            "headless": editor.gpu.is_none(),
            "project": editor.project.as_ref().map(|p| json!({ "name": p.name, "folder": p.root })),
            "playing": editor.runner.is_playing(),
            "tool": editor.tool,
        });
        if let Some(level) = editor.level() {
            answer["level"] = json!(level.name);
            answer["kind"] = json!(if place::is_solid(level) { "3d" } else { "2d" });
            answer["entities"] = json!(level.doc.len());
            answer["selection"] = selected(level);
        }
        if let Some(answer) = answer.as_object_mut() {
            answer.extend(history(editor));
        }
        Ok(answer)
    })
}

/// All methods, with what each takes.
fn listed(does: impl Fn(&Method) -> Value) -> Value {
    methods().into_iter().map(does).collect()
}

inventory::submit! {
    Method::new("methods", Does::Reads, &[], "Every method the editor has, with what it takes", |_, _| {
        Ok(listed(|m| json!({ "name": m.name, "about": m.about, "params": m.params })))
    })
}

inventory::submit! {
    Method::new("capabilities", Does::Reads, &[], "What the editor can do, as a running game says it", |editor, _| {
        let components = editor.catalog.iter().map(|c| json!({
            "name": c.name,
            "from_game": c.from_game,
            "schema": c.schema,
        }));
        Ok(json!({
            "format": "ponko-capabilities",
            "version": 1,
            "supported": true,
            "kind": "editor",
            "engine_version": env!("CARGO_PKG_VERSION"),
            "mode": if editor.gpu.is_none() { "headless" } else { "windowed" },
            "methods": listed(|m| json!({
                "name": m.name,
                "about": m.about,
                "params": m.params,
                "available": true,
            })),
            "reflection": { "components": components.collect::<Vec<_>>() },
        }))
    })
}

// Commands -----------------------------------------------------------------

inventory::submit! {
    Method::new(
        "editor.commands",
        Does::Reads,
        &["search"],
        "Everything in the menus and on the keys: its id, name, menu, keys, and whether it can run now",
        |editor, params| {
            let search = params::text(params, "search")?.unwrap_or_default().to_lowercase();
            let fits = |id: &str, name: &str| {
                id.to_lowercase().contains(&search) || name.to_lowercase().contains(&search)
            };
            let mut all: Vec<_> = commands::all().filter(|c| fits(c.id, c.name)).collect();
            all.sort_by_key(|c| (c.menu.is_none(), c.menu, c.id));
            let mut list: Vec<Value> = all.into_iter().map(|c| {
                let mut said = json!({
                    "command": c.id,
                    "name": c.name,
                    "menu": c.menu.map(|(menu, _)| menu.name()),
                    "keys": c.shortcut().map(|keys| keys.format(&egui::ModifierNames::NAMES, cfg!(target_os = "macos"))),
                    "possible": c.can(editor),
                });
                if c.name.ends_with('…') {
                    // Somebody has to be there.
                    said["asks"] = json!("opens a form or a list for a person");
                }
                said
            }).collect();
            list.extend(own::names(editor).iter().filter(|name| fits(name, name)).map(|name| json!({
                "command": format!("{}{name}", own::PREFIX),
                "name": name,
                "menu": "Project",
                "possible": own::can(editor),
            })));
            Ok(json!({ "commands": list }))
        },
    )
}

/// Runs a command as a menu does.
fn run_command(editor: &mut Editor, params: &Value) -> Result<Value, String> {
    let id = params::needed_text(params, "command")?;
    if let Some(ids) = params::entities(editor, params, "entities", false)? {
        let level = editor.level_mut().ok_or(NO_LEVEL)?;
        level.selection.set(ids);
    }
    if let Some(name) = id.strip_prefix(own::PREFIX) {
        own::start(editor, name)?;
        return Ok(json!({ "started": id }));
    }
    let Some(command) = commands::find(id) else {
        let ids: Vec<&str> = commands::all().map(|c| c.id).collect();
        return Err(format!(
            "there is no command `{id}`{} (`editor.commands` lists them)",
            near(id, &ids)
        ));
    };
    if !command.can(editor) {
        let selected = editor.level().map_or(0, |level| level.selection.len());
        return Err(format!(
            "`{id}` ({}) can't run now, with {selected} entities selected; `entities` selects some first",
            command.name
        ));
    }
    let since = Instant::now();
    editor.run(id);
    // What it couldn't do it says in the corner of the window.
    let said = || editor.toasts.iter().filter(|toast| toast.since >= since);
    if let Some(failed) = said().find(|toast| toast.weight == crate::log::Level::Error) {
        return Err(failed.text.clone());
    }
    Ok(json!({ "ran": id, "said": said().map(|toast| &toast.text).collect::<Vec<_>>() }))
}

inventory::submit! {
    Method::new(
        "editor.run",
        Does::Acts,
        &["command", "entities"],
        "Runs a command of the menus by its id, on what is selected or on `entities`",
        |editor, params| {
            // One that changes the level is a step like any other change.
            let changes = params["command"].as_str().and_then(commands::find).is_some_and(commands::is_for_level);
            let mut answer = if changes && editor.level().is_some() {
                in_one_step(editor, None, |editor| run_command(editor, params))?
            } else {
                run_command(editor, params)?
            };
            if let Some(answer) = answer.as_object_mut() {
                answer.extend(history(editor));
                answer.insert("selection".into(), editor.level().map_or(Value::Null, selected));
            }
            Ok(answer)
        },
    )
}

inventory::submit! {
    Method::new(
        "editor.panel",
        Does::Acts,
        &["panel"],
        "Brings a panel to the front, such as `history`; without `panel` it lists them",
        |editor, params| {
            let Some(id) = params::text(params, "panel")? else {
                let all = crate::panels::all();
                let list = all.iter().map(|p| json!({ "panel": p.id, "title": p.title }));
                return Ok(json!({ "panels": list.collect::<Vec<_>>() }));
            };
            let Some(panel) = crate::panels::find(id) else {
                let ids: Vec<&str> = crate::panels::all().iter().map(|p| p.id).collect();
                return Err(format!("there is no panel `{id}`{}", near(id, &ids)));
            };
            editor.request(Request::Panel(panel.id));
            Ok(json!({ "panel": panel.id }))
        },
    )
}

/// Selects `ids`, and looks at them if that is asked for.
fn select(editor: &mut Editor, ids: Vec<Id>, look: bool) -> Result<(), String> {
    let level = editor.level_mut().ok_or(NO_LEVEL)?;
    let any = !ids.is_empty();
    level.selection.set(ids);
    if look && any {
        level.framing = Some(crate::level::Framing::Selection);
    }
    editor.ctx.request_repaint();
    Ok(())
}

inventory::submit! {
    Method::new(
        "editor.select",
        Does::Acts,
        &["entities", "look"],
        "What is selected; with `entities` selects them (none: `[]`), and with `look: true` turns the view to them",
        |editor, params| {
            let ids = params::entities(editor, params, "entities", true)?;
            let look = params["look"] == true;
            if ids.is_some() || look {
                let now = || editor.level().map(|l| l.selection.ids().to_vec()).unwrap_or_default();
                let ids = ids.unwrap_or_else(now);
                select(editor, ids, look)?;
            }
            let level = editor.level().ok_or(NO_LEVEL)?;
            let list = level.selection.ids().iter();
            let list = list.map(|&id| json!({ "entity": id, "name": level.doc.label(id) }));
            Ok(json!({ "selection": list.collect::<Vec<_>>() }))
        },
    )
}
