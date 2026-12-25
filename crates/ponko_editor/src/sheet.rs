//! Files that a page edits, such as a material or the project's settings:
//! JSON, or the text of a shader or a table, with undo and redo of its own. There is no button to save: what is
//! changed is written when the drag or the typing ends, and what shows the
//! file reads it from `live.rs` until then.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::project::{AssetKind, PROJECT};
use crate::{json, live, settings};

/// `value` as it is written: the project file with a setting per line and in
/// its own order.
fn text_of(value: &Value) -> String {
    match value.as_object() {
        Some(keys) if keys.get("format").is_some_and(|f| f == "ponko-project") => ponko::project::file_text(keys),
        _ => json::write(value),
    }
}

/// What `text` in file `path` comes to: a shader and a table are only text.
fn read(path: &std::path::Path, text: &str) -> Result<Value, String> {
    if path
        .extension()
        .is_some_and(|ending| ["wgsl", "csv", "tsv"].iter().any(|e| ending.eq_ignore_ascii_case(e)))
    {
        return Ok(Value::String(text.to_string()));
    }
    serde_json::from_str(text).map_err(|error| error.to_string())
}

/// One step to undo.
struct Step {
    label: String,
    before: Value,
    after: Value,
    /// The file before it, to give back as it was written.
    text: String,
}

pub struct Sheet {
    path: PathBuf,
    now: Value,
    /// What is in the file, as it was last read or written.
    disk: String,
    /// What was undone last, as somebody wrote it.
    undone: Option<String>,
    /// What is in it that can't be read, instead of `now`.
    pub broken: Option<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// What later changes must have to join the last step.
    open: Option<u64>,
    /// It is to be shown, and to be written, as it is now.
    unshown: bool,
    unsaved: bool,
    /// Other whenever what is in it is.
    pub version: u64,
}

impl Sheet {
    fn read(path: PathBuf) -> Result<Self, String> {
        let disk = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut sheet = Self {
            path,
            now: Value::Null,
            disk: String::new(),
            undone: None,
            broken: None,
            undo: Vec::new(),
            redo: Vec::new(),
            open: None,
            unshown: false,
            unsaved: false,
            version: 0,
        };
        sheet.take(disk);
        Ok(sheet)
    }

    /// Goes on from `text`, which something else wrote.
    fn take(&mut self, text: String) {
        match read(&self.path, &text) {
            Ok(value) => {
                self.now = value;
                self.broken = None;
            }
            Err(error) => self.broken = Some(error),
        }
        self.disk = text;
        self.version += 1;
        self.undone = None;
        self.undo.clear();
        self.redo.clear();
        self.open = None;
        (self.unshown, self.unsaved) = (false, false);
    }

    pub fn value(&self) -> &Value {
        &self.now
    }

    /// The file as it was last read or written.
    pub fn text(&self) -> &str {
        &self.disk
    }

    /// What is to be written. What people write by hand keeps its order, its
    /// lines and its spaces where nothing changed.
    fn new_text(&self) -> String {
        if let Some(text) = self.now.as_str() {
            return text.to_string();
        }
        let by_hand = self.now["format"].as_str().is_some_and(|f| f.starts_with("ponko-ui"));
        let from = self.undone.as_ref().unwrap_or(&self.disk);
        let kept = by_hand.then(|| ponko::ui::patched_text(from, &self.now).ok());
        kept.flatten().unwrap_or_else(|| text_of(&self.now))
    }

    /// Before it is written: what another program wrote since it was read
    /// stays, and what was changed here comes on top of it. Says so if there
    /// was something.
    fn catch_up(&mut self) -> Option<&'static str> {
        // A file that is gone is written again.
        let there = std::fs::read_to_string(&self.path).ok()?;
        if there == self.disk {
            return None;
        }
        let was = read(&self.path, &self.disk).unwrap_or_default();
        let mine = std::mem::take(&mut self.now);
        let text = there.clone();
        let label = self
            .undo
            .pop()
            .map_or_else(|| "Change the File".into(), |step| step.label);
        self.take(there);
        if self.broken.is_some() {
            return Some("another program wrote something that can't be read, so your change isn't in it");
        }
        let mut both = false;
        let before = self.now.clone();
        self.now = merged(&was, &mine, &before, &mut both);
        if self.now != before {
            self.undo.push(Step {
                label,
                before,
                after: self.now.clone(),
                text,
            });
        }
        self.changed();
        Some(if both {
            "another program changed the same as you. Yours counts, and undo brings back the other"
        } else {
            "another program changed it too, and both changes are in it now"
        })
    }

    /// Changes the file to `value`. With `joins`, one step with the changes
    /// before that had the same, until [`seal`](Self::seal).
    pub fn edit(&mut self, label: impl Into<String>, joins: Option<u64>, value: Value) {
        if value == self.now || self.broken.is_some() {
            return;
        }
        let before = std::mem::replace(&mut self.now, value);
        self.redo.clear();
        let joined = joins.is_some() && joins == self.open;
        match self.undo.last_mut().filter(|_| joined) {
            Some(last) => last.after = self.now.clone(),
            None => self.undo.push(Step {
                label: label.into(),
                before,
                after: self.now.clone(),
                text: self.disk.clone(),
            }),
        }
        self.open = joins;
        self.undone = None;
        self.changed();
    }

    const fn changed(&mut self) {
        (self.unshown, self.unsaved) = (true, true);
        self.version += 1;
    }

    /// Ends the step that changes join.
    pub const fn seal(&mut self) {
        self.open = None;
    }

    /// Takes back the drag that goes on.
    pub fn cancel(&mut self) {
        if self.open.take().is_some()
            && let Some(step) = self.undo.pop()
        {
            self.now = step.before;
            self.undone = Some(step.text);
            self.changed();
        }
    }

    pub fn undo_label(&self) -> Option<&str> {
        Some(&self.undo.last()?.label)
    }

    pub fn redo_label(&self) -> Option<&str> {
        Some(&self.redo.last()?.label)
    }

    pub fn undo(&mut self) {
        self.open = None;
        if let Some(step) = self.undo.pop() {
            self.now = step.before.clone();
            self.undone = Some(step.text.clone());
            self.redo.push(step);
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        self.open = None;
        if let Some(step) = self.redo.pop() {
            self.now = step.after.clone();
            self.undone = None;
            self.undo.push(step);
            self.changed();
        }
    }
}

/// `theirs` with what is different in `mine` from what both began with. `both`
/// is set where they changed the same: there `mine` counts.
fn merged(was: &Value, mine: &Value, theirs: &Value, both: &mut bool) -> Value {
    let (Value::Object(old), Value::Object(new), Value::Object(other)) = (was, mine, theirs) else {
        *both |= was != theirs && mine != theirs;
        return mine.clone();
    };
    let mut out = other.clone();
    for key in old.keys().filter(|key| !new.contains_key(*key)) {
        *both |= other.get(key).is_some_and(|theirs| *theirs != old[key]);
        out.remove(key);
    }
    for (key, mine) in new.iter().filter(|(key, mine)| old.get(*key) != Some(*mine)) {
        let of = |map: &serde_json::Map<String, Value>| map.get(key).cloned().unwrap_or_default();
        out.insert(key.clone(), merged(&of(old), mine, &of(other), both));
    }
    Value::Object(out)
}

/// All that were opened, by the names of the files.
#[derive(Default)]
pub struct Sheets {
    open: BTreeMap<String, Sheet>,
    /// The one that undo is for: its page was clicked last.
    pub front: Option<String>,
    /// Goes up with every change.
    pub changes: u64,
}

impl Sheets {
    pub fn get(&self, name: &str) -> Option<&Sheet> {
        self.open.get(name)
    }

    /// The one that undo is for.
    pub fn in_front(&self) -> Option<&Sheet> {
        self.get(self.front.as_ref()?)
    }

    pub fn front(&mut self) -> Option<&mut Sheet> {
        self.open.get_mut(self.front.as_ref()?)
    }

    /// Whether something is about to be written.
    pub fn is_busy(&self) -> bool {
        self.open.values().any(|sheet| sheet.unsaved)
    }

    pub fn seal(&mut self) {
        self.open.values_mut().for_each(Sheet::seal);
    }

    /// Has them go on under new names.
    pub fn renamed(&mut self, new_name: impl Fn(&str) -> Option<String>, file: impl Fn(&str) -> PathBuf) {
        let open = std::mem::take(&mut self.open).into_iter();
        let moved = open.map(|(name, mut sheet)| match new_name(&name) {
            Some(new) => {
                sheet.path = file(&new);
                (new, sheet)
            }
            None => (name, sheet),
        });
        self.open = moved.collect();
        if let Some(new) = self.front.as_deref().and_then(new_name) {
            self.front = Some(new);
        }
    }

    /// Looks at files that something else may have written.
    pub fn look_at(&mut self, names: &[String]) {
        for name in names {
            let Some(sheet) = self.open.get_mut(name).filter(|s| !s.unsaved) else {
                continue;
            };
            match std::fs::read_to_string(&sheet.path) {
                Ok(text) if text == sheet.disk => {}
                Ok(text) => sheet.take(text),
                Err(_) => drop(self.open.remove(name)),
            }
        }
    }
}

impl Editor {
    /// File `name` of the assets to edit, read when it is first asked for.
    ///
    /// # Errors
    /// Says why it can't be read.
    pub fn sheet(&mut self, name: &str) -> Result<&mut Sheet, String> {
        if !self.sheets.open.contains_key(name) {
            let project = self.project.as_ref().ok_or("No project is open")?;
            let sheet = Sheet::read(project.file(name))?;
            self.sheets.open.insert(name.to_string(), sheet);
        }
        self.sheets.open.get_mut(name).ok_or_else(|| "It is gone".to_string())
    }

    /// Shows the sheets as they are now, and writes those that nobody is in
    /// the middle of changing; once a frame.
    pub fn go_on_with_sheets(&mut self) {
        let mut shown = Vec::new();
        let mut written = Vec::new();
        let mut failed = Vec::new();
        let mut said = Vec::new();
        for (name, sheet) in &mut self.sheets.open {
            if std::mem::take(&mut sheet.unshown) {
                live::set(&sheet.path, Some(sheet.new_text()));
                shown.push(name.clone());
            }
            if !sheet.unsaved || sheet.open.is_some() {
                continue;
            }
            if let Some(news) = sheet.catch_up() {
                said.push(format!("{name}: {news}."));
            }
            sheet.unsaved = false;
            if sheet.broken.is_some() {
                live::set(&sheet.path, None);
                continue;
            }
            // It is written now, and so shown.
            sheet.unshown = false;
            let text = sheet.new_text();
            match settings::write_file(&sheet.path, &text) {
                Ok(()) => {
                    sheet.disk = text;
                    live::set(&sheet.path, None);
                    written.push(name.clone());
                }
                Err(error) => failed.push(format!("{name} can't be written: {error}")),
            }
        }
        for error in failed {
            self.toast(Weight::Error, error);
        }
        for news in said {
            self.toast(Weight::Warn, news);
        }
        for name in shown.iter().filter(|name| !written.contains(name)) {
            if name == PROJECT {
                self.know_project();
            } else if self
                .project
                .as_ref()
                .is_some_and(|p| p.kind(name) == AssetKind::Material)
            {
                self.material_shown(name);
            }
        }
        if !written.is_empty() {
            if let Some(project) = &mut self.project {
                project.rescan();
            }
            self.assets_changed(&written, &[]);
        }
        self.show_menus_in_game(&shown, &written);
        self.sheets.changes += shown.len() as u64;
        if !shown.is_empty() || !written.is_empty() {
            self.ctx.request_repaint();
        }
    }
}

impl Editor {
    /// The running games show menus and themes as they are being changed;
    /// from the files again once those are written.
    fn show_menus_in_game(&self, shown: &[String], written: &[String]) {
        let (Some(project), true) = (&self.project, self.runner.is_playing()) else {
            return;
        };
        let still = shown.iter().filter(|name| !written.contains(name));
        for name in still.chain(written) {
            if !matches!(project.kind(name), AssetKind::Menu | AssetKind::Theme) {
                continue;
            }
            let mut said = serde_json::json!({ "path": name });
            if !written.contains(name) {
                let Ok(text) = live::read(&project.file(name)) else {
                    continue;
                };
                said["text"] = String::from_utf8_lossy(&text).into();
            }
            for game in self.runner.games() {
                self.runner.call(game.player, "ui.file", said.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sheet(name: &str) -> Sheet {
        let file = std::env::temp_dir().join(format!("ponko-sheet-{name}-{}.json", std::process::id()));
        std::fs::write(&file, "{ \"roughness\": 0.5 }").unwrap();
        Sheet::read(file).unwrap()
    }

    #[test]
    fn a_drag_is_one_step_and_the_next_another() {
        let mut sheet = sheet("drag");
        for at in [0.4, 0.3, 0.2] {
            sheet.edit("Change Roughness", Some(1), json!({ "roughness": at }));
        }
        sheet.seal();
        sheet.edit("Change Roughness", Some(1), json!({ "roughness": 0.1 }));
        sheet.undo();
        assert_eq!(*sheet.value(), json!({ "roughness": 0.2 }));
        sheet.undo();
        assert_eq!(*sheet.value(), json!({ "roughness": 0.5 }));
        assert!(sheet.undo_label().is_none());
        sheet.redo();
        assert_eq!(*sheet.value(), json!({ "roughness": 0.2 }));
    }

    #[test]
    fn escape_takes_a_drag_back_but_not_what_was_before() {
        let mut sheet = sheet("escape");
        sheet.edit("Change Metal", None, json!({ "metallic": 1 }));
        sheet.edit("Change Roughness", Some(1), json!({ "roughness": 0.1 }));
        sheet.cancel();
        assert_eq!(*sheet.value(), json!({ "metallic": 1 }));
        sheet.cancel();
        assert_eq!(*sheet.value(), json!({ "metallic": 1 }));
    }

    #[test]
    fn what_is_undone_is_written_as_somebody_wrote_it() {
        let mut sheet = sheet("undone");
        let text = "{ \"format\": \"ponko-ui\",   \"focus\": \"play\", \"root\": {} }\n";
        sheet.take(text.into());
        sheet.edit("Delete Play", None, json!({ "format": "ponko-ui", "root": {} }));
        sheet.disk = sheet.new_text();
        assert!(!sheet.disk.contains("focus"));
        sheet.undo();
        assert_eq!(sheet.new_text(), text);
    }

    #[test]
    fn what_another_program_wrote_in_the_meantime_is_kept() {
        let mut sheet = sheet("meantime");
        assert!(sheet.catch_up().is_none());
        let write = |sheet: &Sheet, text: &str| std::fs::write(&sheet.path, text).unwrap();
        sheet.edit("Change Metal", None, json!({ "roughness": 0.5, "metallic": 1 }));
        write(&sheet, r#"{ "roughness": 0.9, "own": { "a": 1 } }"#);
        assert!(sheet.catch_up().unwrap().contains("both changes"));
        let all = json!({ "roughness": 0.9, "metallic": 1, "own": { "a": 1 } });
        assert_eq!(*sheet.value(), all);
        // Undo takes back what was done here, and nothing else.
        sheet.undo();
        assert_eq!(*sheet.value(), json!({ "roughness": 0.9, "own": { "a": 1 } }));
        sheet.redo();
        sheet.edit("Reset Roughness", None, json!({ "metallic": 1, "own": { "a": 2 } }));
        write(&sheet, r#"{ "roughness": 0.7, "own": { "a": 1, "b": 1 } }"#);
        assert!(sheet.catch_up().unwrap().contains("Yours counts"));
        assert_eq!(*sheet.value(), json!({ "metallic": 1, "own": { "a": 2, "b": 1 } }));
        write(&sheet, "{ \"roughness\": ");
        assert!(sheet.catch_up().is_some() && sheet.broken.is_some());
    }

    #[test]
    fn what_another_program_wrote_is_where_it_goes_on() {
        let mut sheet = sheet("outside");
        sheet.edit("Change Metal", None, json!({ "metallic": 1 }));
        sheet.take("{ \"metallic\": 0.5".into());
        assert!(sheet.broken.is_some());
        sheet.edit("Change Metal", None, json!({ "metallic": 0 }));
        sheet.take("{ \"metallic\": 0.25 }".into());
        assert_eq!(*sheet.value(), json!({ "metallic": 0.25 }));
        assert!(sheet.broken.is_none() && sheet.undo_label().is_none());
    }
}
