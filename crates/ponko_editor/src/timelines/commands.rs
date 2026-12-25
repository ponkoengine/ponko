//! Commands on the keys that are picked, and those of the panel.

use std::collections::BTreeSet;

use eframe::egui::{Key, Modifiers};
use serde_json::{Value, json};

use super::{Timelines, edit, file, key_now};
use crate::commands::Command;
use crate::editor::Editor;
use crate::icons;

/// What copied keys say their format is.
const COPIED: &str = "ponko-keys";

/// The keys that were copied last, if that was the last copy.
fn copied(editor: &Editor) -> Option<Value> {
    let text = editor.paste_text.as_ref().or(editor.copied.as_ref())?;
    let json: Value = text.contains(COPIED).then(|| serde_json::from_str(text).ok())??;
    (json["format"] == COPIED).then(|| json["tracks"].clone())
}

/// Whether command `id` can run on the picked keys; `None` if it isn't about
/// them.
pub fn can(editor: &Editor, id: &str) -> Option<bool> {
    let open = editor.timelines.open.as_ref()?;
    match id {
        "edit.cut" | "edit.copy" | "edit.duplicate" | "edit.delete" | "edit.delete_back" | "edit.select_none"
            if open.has_keys && !open.picks.is_empty() =>
        {
            Some(true)
        }
        "edit.paste" if copied(editor).is_some() => Some(true),
        "edit.select_all" if open.has_keys => Some(true),
        _ => None,
    }
}

/// Runs command `id` on the picked keys; whether it is about them.
pub fn run(editor: &mut Editor, id: &str) -> bool {
    if can(editor, id).is_none() {
        // What is for the level is done to the level, not to what is shown.
        let group = id.split('.').next().unwrap_or("");
        if matches!(group, "edit" | "entity" | "prefab" | "level") {
            super::lift(editor);
        }
        return false;
    }
    match id {
        "edit.copy" => copy(editor),
        "edit.cut" => {
            copy(editor);
            delete(editor);
        }
        "edit.delete" | "edit.delete_back" => delete(editor),
        "edit.paste" => {
            if let Some(tracks) = copied(editor) {
                editor.paste_text = None;
                paste(editor, &tracks, "Paste Keys");
            }
        }
        "edit.duplicate" => {
            let Some(open) = &mut editor.timelines.open else {
                return true;
            };
            let tracks = file::copied(&open.json, &open.picks);
            paste(editor, &tracks, "Duplicate Keys");
        }
        "edit.select_none" => {
            if let Some(open) = &mut editor.timelines.open {
                open.picks.clear();
            }
        }
        "edit.select_all" => {
            if let Some(open) = &mut editor.timelines.open {
                let tracks = file::tracks(&open.json).iter().enumerate();
                let all = tracks.flat_map(|(t, track)| (0..file::on(track).len()).map(move |i| (t, i)));
                open.picks = all.collect::<BTreeSet<_>>();
            }
        }
        _ => {}
    }
    true
}

fn copy(editor: &mut Editor) {
    let Some(open) = &editor.timelines.open else { return };
    let tracks = file::copied(&open.json, &open.picks);
    let text = crate::json::write(&json!({ "format": COPIED, "tracks": tracks }));
    editor.ctx.copy_text(text.clone());
    editor.copied = Some(text);
}

fn delete(editor: &mut Editor) {
    edit(editor, "Delete Keys", None, |json, picks| {
        file::remove(json, picks);
        file::Picks::new()
    });
}

/// Puts `tracks` at the cursor.
fn paste(editor: &mut Editor, tracks: &Value, label: &str) {
    let Some(time) = editor.timelines.open.as_ref().map(|open| open.time) else {
        return;
    };
    edit(editor, label, None, |json, _| file::paste(json, tracks, time, None));
}

/// Starts it or stops it; at its end, from the start.
pub fn play(editor: &mut Editor) {
    let Some(open) = &mut editor.timelines.open else { return };
    open.playing = !open.playing;
    if open.playing && open.time >= file::seconds(&open.json) - file::SAME {
        open.go_to(0.0);
    }
}

pub fn record(editor: &mut Editor) {
    let Some(open) = &mut editor.timelines.open else { return };
    open.recording = !open.recording && open.root.is_some();
    if open.recording {
        open.playing = false;
        editor.sheets.front = Some(open.file.clone());
        if !open.loose.is_empty() {
            key_now(editor);
        }
    }
}

fn is_open(editor: &Editor) -> bool {
    editor.timelines.open.is_some()
}

inventory::submit! {
    Command::new("timeline.play", "Play or Stop the Animation", icons::PLAY, play)
        .when(is_open)
}

inventory::submit! {
    Command::new("timeline.record", "Record an Animation", icons::CIRCLE, record)
        .keys(Modifiers::SHIFT, Key::K)
        .when(|editor| editor.timelines.open.as_ref().is_some_and(|open| open.root.is_some()))
}

inventory::submit! {
    Command::new("timeline.key", "Set Keys for the Selected", icons::PLUS, key_now)
        .keys(Modifiers::NONE, Key::K)
        .when(is_open)
}

inventory::submit! {
    Command::new("timeline.start", "Go to the Start of the Animation", icons::SKIP_BACK, |editor| go(editor, false))
        .when(is_open)
}

inventory::submit! {
    Command::new("timeline.end", "Go to the End of the Animation", icons::SKIP_FORWARD, |editor| go(editor, true))
        .when(is_open)
}

inventory::submit! {
    Command::new("timeline.curves", "Show an Animation as Curves", icons::ACTIVITY, |editor| {
        editor.timelines.curves = !editor.timelines.curves;
    })
    .when(is_open)
}

inventory::submit! {
    Command::new("timeline.close", "Close the Animation", icons::X, super::close).when(is_open)
}

inventory::submit! {
    Command::new("timeline.animate", "Animate", icons::FILM_STRIP, |editor| {
        editor.request(crate::editor::Request::Panel(super::PANEL));
    })
    .when(|editor| editor.level().is_some())
}

fn go(editor: &mut Editor, to_end: bool) {
    if let Some(open) = &mut editor.timelines.open {
        let end = file::seconds(&open.json);
        open.go_to(if to_end { end } else { 0.0 });
    }
}

/// The state is made with the editor, and stays while projects change.
impl Timelines {
    /// Nothing of a project that is closed is left.
    pub fn forget(&mut self) {
        *self = Self {
            snaps: self.snaps,
            curves: self.curves,
            ..Self::default()
        };
    }
}
