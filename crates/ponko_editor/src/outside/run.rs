//! `ponko editor <project> --run commands.json --save levels/main.json`:
//! what a script asks for, without a window and without a graphics card, as
//! on a server that builds levels.
//!
//! The file has the requests that programs send to an open editor, one
//! after another: `[{ "method": "editor.add", "params": { "name": "Cube" }
//! }]`, or `{ "name", "do" }` for all as one step. The answers are printed.
//! With the first that fails it ends, and the level isn't saved.

use std::io::Read;
use std::path::PathBuf;

use eframe::egui;
use serde_json::{Value, json};

use super::{call, own};
use crate::editor::{Editor, Request};
use crate::project::AssetKind;
use crate::settings::Settings;

#[derive(Debug, Default)]
pub struct Options {
    /// The file with the requests, or `-` for what is piped in.
    pub requests: PathBuf,
    pub save: Option<String>,
}

pub fn run(options: &Options, project: Option<PathBuf>, open: Option<String>) -> Result<(), String> {
    let text = if options.requests.as_os_str() == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map(|_| text)
    } else {
        std::fs::read_to_string(&options.requests)
    };
    let from = options.requests.display();
    let text = text.map_err(|error| format!("{from}: {error}"))?;
    let requests = serde_json::from_str(&text).map_err(|error| format!("{from}: {error}"))?;
    let project = project.ok_or("--run needs a project")?;
    let project = project
        .canonicalize()
        .map_err(|error| format!("{}: {error}", project.display()))?;
    let mut editor = editor(&project)?;
    let answers = carry_out(&mut editor, open.as_deref(), &requests, options.save.as_deref())?;
    println!("{answers:#}");
    let unsaved: Vec<&str> = editor
        .levels()
        .filter(|l| l.doc.is_dirty())
        .map(|l| l.name.as_str())
        .collect();
    if !unsaved.is_empty() {
        eprintln!("Not saved: {}. `--save <level>` saves it.", unsaved.join(", "));
    }
    Ok(())
}

/// An editor on `project` that nobody looks at. It changes nothing that the
/// person's own one remembers.
fn editor(project: &std::path::Path) -> Result<Editor, String> {
    let settings = Settings {
        forgets: true,
        ..Settings::load()
    };
    let mut editor = Editor::new(&egui::Context::default(), None, settings);
    editor.builds_ahead = false;
    editor.opens_programs = false;
    editor.open_project(project);
    if editor.project.is_none() {
        let why = editor.toasts.pop().map(|toast| toast.text);
        return Err(why.unwrap_or_else(|| "the project can't be opened".into()));
    }
    Ok(editor)
}

fn carry_out(editor: &mut Editor, open: Option<&str>, requests: &Value, save: Option<&str>) -> Result<Value, String> {
    let level = match open {
        Some(open) => Some(open.to_string()),
        None => main_level(editor),
    };
    if let Some(level) = level {
        call(editor, "editor.document", &json!({ "open": level }))?;
        follow(editor)?;
    }
    let answers = match requests {
        Value::Array(list) => {
            let mut answers = Vec::with_capacity(list.len());
            for (i, one) in list.iter().enumerate() {
                let name = one["method"].as_str().unwrap_or_default();
                let answer = call(editor, name, &one["params"]);
                let what = |error| {
                    format!(
                        "number {} of {} (`{name}`): {error}. Nothing after it was done",
                        i + 1,
                        list.len()
                    )
                };
                answers.push(answer.map_err(what)?);
                follow(editor).map_err(what)?;
            }
            Value::Array(answers)
        }
        Value::Object(whole) if whole.contains_key("do") => {
            let answer = call(editor, "editor.batch", requests)?;
            follow(editor)?;
            answer["answers"].clone()
        }
        _ => {
            return Err(
                "the requests must be a list, `[{ \"method\", \"params\" }]`, or `{ \"name\", \"do\" }`".into(),
            );
        }
    };
    if let Some(save) = save {
        call(editor, "editor.save", &json!({ "path": save, "overwrite": true }))?;
    }
    Ok(answers)
}

/// The one that a project opens with.
fn main_level(editor: &Editor) -> Option<String> {
    let mut levels = editor.project.as_ref()?.of_kind(AssetKind::Level);
    let main = levels.iter().position(|name| name.ends_with("main.json")).unwrap_or(0);
    (!levels.is_empty()).then(|| levels.swap_remove(main))
}

/// What the window would do after the request.
fn follow(editor: &mut Editor) -> Result<(), String> {
    for request in editor.take_requests() {
        match request {
            Request::Command(id) => editor.run(id),
            Request::Open(name) if editor.project.as_ref().is_some_and(|p| p.kind(&name).has_entities()) => {
                // It is open already, unless a command asked for it.
                let _ = editor.load_level(&name);
            }
            _ => {}
        }
    }
    editor.go_on_with_sheets();
    own::finish(editor)
}

/// For tests: a run on the project in `root`.
#[cfg(test)]
pub fn of(root: &std::path::Path, requests: &Value, save: Option<&str>) -> Result<Value, String> {
    let mut editor = editor(root)?;
    carry_out(&mut editor, None, requests, save)
}
