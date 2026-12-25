//! A project's own commands: programs that the project file names, in the
//! Project menu and the palette. One is given the level as JSON and prints
//! what is to be done with it, as the requests of `editor.batch`; that
//! becomes one step to undo.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use eframe::egui::{self, RichText, TextEdit, Ui, Vec2};
use serde_json::{Value, json};

use super::{batch, entities, near, place};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::theme::{size, space, theme};
use crate::{icons, runner, widgets};

/// Before its name, where commands are called by their ids.
pub const PREFIX: &str = "project:";

#[derive(Default)]
pub struct Own {
    /// What the project file says: a name, and a program with its arguments.
    pub commands: BTreeMap<String, Vec<String>>,
    running: Option<Running>,
}

/// One that is at work.
struct Running {
    name: String,
    /// The level it was given.
    level: Option<String>,
    stop: Arc<AtomicBool>,
    done: Receiver<Result<String, String>>,
}

pub fn names(editor: &Editor) -> Vec<String> {
    editor.outside.own.commands.keys().cloned().collect()
}

/// Whether one can start: they run one at a time.
pub fn can(editor: &Editor) -> bool {
    editor.project.is_some() && editor.outside.own.running.is_none()
}

/// Starts the command called `name`.
///
/// # Errors
/// If there is none, or another is at work.
pub fn start(editor: &mut Editor, name: &str) -> Result<(), String> {
    let own = &editor.outside.own;
    let Some(line) = own.commands.get(name) else {
        let all: Vec<&str> = own.commands.keys().map(String::as_str).collect();
        return Err(format!("the project has no command `{name}`{}", near(name, &all)));
    };
    if let Some(running) = &own.running {
        return Err(format!("{} is still running", running.name));
    }
    let (Some(project), Some((program, args))) = (&editor.project, line.split_first()) else {
        return Err(format!("project.json says no program for `{name}`"));
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(&project.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = command
        .spawn()
        .map_err(|error| format!("{program} can't be started: {error}"))?;
    let given = given(editor).to_string();
    let (send, done) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let (stops, ctx) = (Arc::clone(&stop), editor.ctx.clone());
    runner::spawn("project command", move || {
        let _ = send.send(wait_for(child, &given, &stops));
        ctx.request_repaint();
    });
    editor.outside.own.running = Some(Running {
        name: name.to_string(),
        level: editor.level().map(|level| level.name.clone()),
        stop,
        done,
    });
    editor.ctx.request_repaint();
    Ok(())
}

/// What a command reads: the project, the level in front with all that is
/// in it, and what is selected.
fn given(editor: &Editor) -> Value {
    let mut said = json!({
        "project": editor.project.as_ref().map(|p| json!({ "name": p.name, "folder": p.root })),
        "level": null,
        "selection": [],
        "entities": [],
    });
    if let Some(level) = editor.level() {
        said["level"] = json!(level.name);
        said["kind"] = json!(if place::is_solid(level) { "3d" } else { "2d" });
        said["selection"] = json!(level.selection.ids());
        let all = level
            .doc
            .ids()
            .iter()
            .map(|&id| entities::described(&editor.catalog, &level.doc, id));
        said["entities"] = all.collect();
    }
    said
}

/// What it printed, once it is over.
fn wait_for(mut child: Child, given: &str, stop: &AtomicBool) -> Result<String, String> {
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        // One that doesn't care for the level closes it unread.
        scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(given.as_bytes())));
        let read = |from: Option<Box<dyn Read + Send>>| {
            scope.spawn(move || {
                let mut bytes = Vec::new();
                let _ = from.map(|mut from| from.read_to_end(&mut bytes));
                String::from_utf8_lossy(&bytes).into_owned()
            })
        };
        let printed = read(stdout.map(|from| Box::new(from) as _));
        let failed = read(stderr.map(|from| Box::new(from) as _));
        let status = loop {
            if stop.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("stopped".to_string());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(error) => return Err(error.to_string()),
            }
        };
        let (printed, failed) = (printed.join().unwrap_or_default(), failed.join().unwrap_or_default());
        if status.success() {
            return Ok(printed);
        }
        // The end of it says what was wrong.
        let last: Vec<&str> = failed.trim().lines().rev().take(3).collect();
        let last = last.into_iter().rev().collect::<Vec<_>>().join("\n");
        Err(if last.is_empty() {
            format!("it ended with {status}")
        } else {
            last
        })
    })
}

/// Takes in what the one at work printed; once a frame.
pub fn update(editor: &mut Editor) {
    let busy = editor.tool_busy || editor.ctx.input(|i| i.pointer.any_down());
    let Some(running) = editor.outside.own.running.as_ref().filter(|_| !busy) else {
        return;
    };
    let Ok(printed) = running.done.try_recv() else { return };
    let Some(running) = editor.outside.own.running.take() else {
        return;
    };
    let name = running.name.clone();
    match take_in(editor, &running, printed) {
        Ok(0) => editor.toast(Weight::Info, format!("{name}: nothing to change")),
        Ok(many) => editor.done(format!(
            "{name}: {many} {}",
            if many == 1 { "change" } else { "changes" }
        )),
        Err(error) => {
            let text = format!("{name}: {error}");
            editor.log.say(Weight::Error, text.clone());
            editor.toast(Weight::Error, text);
        }
    }
}

/// Waits for the one at work, if there is one, where no window goes on
/// meanwhile.
///
/// # Errors
/// If it failed.
pub(super) fn finish(editor: &mut Editor) -> Result<(), String> {
    let Some(running) = editor.outside.own.running.take() else {
        return Ok(());
    };
    let printed = running
        .done
        .recv()
        .unwrap_or_else(|_| Err("it ended without an answer".into()));
    take_in(editor, &running, printed)
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", running.name))
}

/// Does what it printed in the level that it was given.
fn take_in(editor: &mut Editor, running: &Running, printed: Result<String, String>) -> Result<usize, String> {
    printed.and_then(|printed| {
        // Somebody may have gone on to another level.
        let front = editor.level().map(|level| level.name.clone());
        if let Some(level) = &running.level {
            if editor.level_named(level).is_none() {
                return Err(format!("{level} was closed meanwhile"));
            }
            editor.set_active(level);
        }
        let done = take(editor, &running.name, &printed);
        if let Some(front) = front {
            editor.set_active(&front);
        }
        done
    })
}

/// Does what a command printed, as one step; how many requests that were.
pub(super) fn take(editor: &mut Editor, name: &str, printed: &str) -> Result<usize, String> {
    if printed.trim().is_empty() {
        return Ok(0);
    }
    let said: Value = serde_json::from_str(printed).map_err(|error| {
        let first = printed.trim().lines().next().unwrap_or_default();
        format!("it must print JSON, a list of requests, but printed “{first}” ({error})")
    })?;
    let list = said.as_array().or_else(|| said["do"].as_array());
    let list =
        list.ok_or("it must print a list of requests, `[{ \"method\", \"params\" }]`, or `{ \"name\", \"do\" }`")?;
    if !list.is_empty() {
        batch::run(editor, Some(said["name"].as_str().unwrap_or(name)), list)?;
        editor.write_files();
    }
    Ok(list.len())
}

/// Which one is at work, for the status bar; a click ends it.
pub fn chip(ui: &mut Ui, editor: &Editor) {
    let Some(running) = &editor.outside.own.running else {
        return;
    };
    ui.ctx().request_repaint_after(Duration::from_millis(100));
    let t = theme(ui);
    let text = RichText::new(format!("{} {}…", icons::TERMINAL_WINDOW, running.name));
    let label = egui::Label::new(text.size(size::SMALL).color(t.accent)).sense(egui::Sense::click());
    if ui.add(label).on_hover_text("Click to stop it").clicked() {
        running.stop.store(true, Ordering::Relaxed);
    }
}

/// The rows of the Project menu.
pub fn menu(ui: &mut Ui, editor: &mut Editor) {
    let can = can(editor);
    for (name, line) in editor.outside.own.commands.clone() {
        let item = widgets::menu_item(ui, icons::TERMINAL_WINDOW, &name, None, can);
        if item.on_hover_text(line.join(" ")).clicked() {
            run(editor, &name);
            ui.close();
        }
    }
}

/// Starts it, or says why not.
pub fn run(editor: &mut Editor, name: &str) {
    if let Err(error) = start(editor, name) {
        editor.toast(Weight::Error, error);
    }
}

// Their page in the project's settings --------------------------------------

/// A program with its arguments as one line, and back.
fn line_of(words: &[String]) -> String {
    let quoted = words.iter().map(|word| {
        if word.is_empty() || word.contains([' ', '\t', '\'', '"']) {
            // A quote of this kind goes into some of the other.
            format!("\"{}\"", word.replace('"', "\"'\"'\""))
        } else {
            word.clone()
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

/// A field that takes over what was typed when it is left.
fn typed(ui: &mut Ui, id: egui::Id, now: &str, hint: &str, width: f32) -> Option<String> {
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| now.to_string());
    let edit = TextEdit::singleline(&mut text).id(id).hint_text(hint);
    let edit = ui.add_sized(Vec2::new(width, space::ROW), edit);
    if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    (edit.lost_focus() && text != now).then_some(text)
}

/// The commands as they are after a change, if there was one.
pub fn page(ui: &mut Ui, now: &Value) -> Option<Value> {
    let t = theme(ui);
    let none = serde_json::Map::new();
    let list = now.as_object().unwrap_or(&none);
    let mut change = None;
    let id = egui::Id::unique("commands of the project");
    for (i, (name, line)) in list.iter().enumerate() {
        let words: Vec<String> = serde_json::from_value(line.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            let wide = (ui.available_width() - 40.0).max(120.0);
            if let Some(new) = typed(ui, id.with((i, "name")), name, "Put Lamps beside Doors", wide * 0.4)
                && !new.trim().is_empty()
                && !list.contains_key(new.trim())
            {
                // Where it was.
                let all = list.iter().map(|(old, line)| {
                    let called = if old == name {
                        new.trim().to_string()
                    } else {
                        old.clone()
                    };
                    (called, line.clone())
                });
                change = Some(Value::Object(all.collect()));
            }
            if let Some(new) = typed(
                ui,
                id.with((i, "line")),
                &line_of(&words),
                "python3 tools/lamps.py",
                wide * 0.6,
            ) {
                let mut all = list.clone();
                all.insert(name.clone(), json!(runner::words(&new)));
                change = Some(Value::Object(all));
            }
            if widgets::icon_button(ui, icons::X, false, "Take it out of the menu").clicked() {
                let mut all = list.clone();
                all.remove(name);
                change = Some(if all.is_empty() {
                    Value::Null
                } else {
                    Value::Object(all)
                });
            }
        });
    }
    if widgets::button(ui, icons::PLUS, "Add a Command").clicked() {
        let names = (1..).map(|n| {
            if n == 1 {
                "New Command".to_string()
            } else {
                format!("New Command {n}")
            }
        });
        let mut all = list.clone();
        if let Some(name) = names.into_iter().find(|name| !all.contains_key(name)) {
            all.insert(name, json!([]));
        }
        change = Some(Value::Object(all));
    }
    let text = "A program in the project's folder, such as a Python script. It reads the level as JSON and prints what \
                to do with it; that is one step to undo. The guide has an example.";
    ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(t.text_faint)).wrap());
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_comes_back_as_the_words_it_was_made_of() {
        for words in [vec!["python3", "tools/lamps.py"], vec!["a b", "", "it's", "say \"hi\""]] {
            let words: Vec<String> = words.into_iter().map(String::from).collect();
            assert_eq!(runner::words(&line_of(&words)), words);
        }
    }
}
