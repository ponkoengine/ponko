//! What is said of the project's files: how each is used, in the
//! `import.json` of its folder, which the engine reads too, and how it is
//! packed, in `cook.json`. Read as it is on the disk each time and written
//! at once, as one step to undo; whatever else is in the file stays.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;

use ponko::import;
use serde_json::{Map, Value, json};

use crate::editor::Editor;
use crate::index;
use crate::log::Level as Weight;
use crate::project::{AssetKind, Project};
use crate::rearrange;

/// A file of settings as it was read, and what that belongs to.
type Text = (Option<(u64, Option<SystemTime>)>, Option<Rc<str>>);

/// A value that is being typed or dragged. It is written once that ends,
/// also when what shows it goes away in the middle of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Typing {
    pub of: In,
    pub names: Vec<String>,
    pub path: Vec<String>,
    pub value: Value,
    pub label: String,
    /// The frame it was last shown in.
    pub frame: u64,
}

/// The files of settings that were read.
#[derive(Default)]
pub struct Texts {
    known: RefCell<HashMap<String, Text>>,
    pub typing: RefCell<Option<Typing>>,
}

impl Texts {
    /// What is in settings file `name`; `None` if there is none.
    fn get(&self, project: &Project, name: &str) -> Option<Rc<str>> {
        let stamp = project.asset(name).map(|a| (a.size, a.changed));
        let mut known = self.known.borrow_mut();
        if let Some((of, text)) = known.get(name)
            && *of == stamp
        {
            return text.clone();
        }
        let text = stamp.and_then(|_| std::fs::read_to_string(project.file(name)).ok());
        let text: Option<Rc<str>> = text.map(Into::into);
        known.insert(name.to_string(), (stamp, text.clone()));
        text
    }

    /// `said` with what is being typed for `name` right now.
    pub fn with_typing(&self, of: In, name: &str, all: &mut Map<String, Value>) {
        if let Some(typing) = &*self.typing.borrow()
            && typing.of == of
            && typing.names.iter().any(|n| n == name)
        {
            let path: Vec<&str> = typing.path.iter().map(String::as_str).collect();
            put(all, &path, Some(typing.value.clone()));
        }
    }
}

/// Which file of settings something is said in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum In {
    /// How the game uses it: `import.json`.
    Use,
    /// How it is packed: `cook.json`.
    Pack,
}

impl In {
    /// The file, and the name of the asset in it.
    fn place(self, name: &str) -> (String, &str) {
        match self {
            Self::Use => {
                let at = name.rfind('/').map_or(0, |at| at + 1);
                (format!("{}{}", &name[..at], import::FILE), &name[at..])
            }
            Self::Pack => (index::COOK.to_string(), name),
        }
    }

    /// The object in the file that has an entry for each asset.
    fn list(self) -> &'static str {
        match self {
            Self::Use => "files",
            Self::Pack => "assets",
        }
    }
}

/// What is said of one asset, by all rules and entries together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub all: Map<String, Value>,
    /// What its own entry says, which can be taken away.
    pub own: Map<String, Value>,
}

/// The value there, by keys into objects.
pub fn at<'v>(map: &'v Map<String, Value>, path: &[&str]) -> Option<&'v Value> {
    let (first, rest) = path.split_first()?;
    let start = map.get(*first)?;
    rest.iter().try_fold(start, |value, key| value.get(key))
}

/// Puts `value` there, or takes away what is there, with the objects that
/// are empty then.
pub fn put(map: &mut Map<String, Value>, path: &[&str], value: Option<Value>) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    if rest.is_empty() {
        match value {
            Some(value) => drop(map.insert((*first).to_string(), value)),
            None => drop(map.remove(*first)),
        }
        return;
    }
    let inner = map.entry((*first).to_string()).or_insert_with(|| json!({}));
    if !inner.is_object() {
        *inner = json!({});
    }
    if let Some(inner) = inner.as_object_mut() {
        put(inner, rest, value);
        if inner.is_empty() {
            map.remove(*first);
        }
    }
}

/// What the files say of asset `name`.
///
/// # Errors
/// Says what is wrong with one of them.
pub fn said(project: &Project, texts: &Texts, of: In, name: &str) -> Result<Said, String> {
    let (file, key) = of.place(name);
    let text = texts.get(project, &file);
    let whole = |text: &str| serde_json::from_str::<Value>(text).map_err(|e| format!("{file} has a mistake: {e}"));
    let whole = text.as_deref().map(whole).transpose()?.unwrap_or_default();
    let own = whole[of.list()].get(key);
    let own = own.and_then(Value::as_object).cloned().unwrap_or_default();
    let all = match of {
        In::Use => {
            let read = |file: &str| texts.get(project, file).map(|text| text.to_string());
            import::settings_of(name, read).map_err(|e| e.to_string())?
        }
        In::Pack => packed(&whole, name),
    };
    Ok(Said { all, own })
}

/// The rule of `cook.json` for `name`, as the packer finds it: its own,
/// else the longest pattern.
fn packed(whole: &Value, name: &str) -> Map<String, Value> {
    let Some(rules) = whole["assets"].as_object() else {
        return Map::new();
    };
    let rule = rules.get(name).or_else(|| {
        let mut fits: Vec<_> = rules
            .iter()
            .filter(|(key, _)| key.contains('*') && index::glob(key.as_bytes(), name.as_bytes()))
            .collect();
        fits.sort_by_key(|(key, _)| key.len());
        fits.last().map(|(_, rule)| *rule)
    });
    match rule {
        Some(Value::Object(rule)) => rule.clone(),
        // "keep" and "skip" are the whole rule.
        Some(Value::String(word)) => Map::from_iter([("rule".to_string(), json!(word))]),
        _ => Map::new(),
    }
}

/// Writes what was being typed once its box is gone, or `now`.
pub fn settle(editor: &mut Editor, now: bool) {
    let frame = editor.ctx.cumulative_frame_nr();
    let mut typing = editor.asset_settings.typing.borrow_mut();
    if !typing.as_ref().is_some_and(|t| now || t.frame + 2 < frame) {
        return;
    }
    let Some(t) = typing.take() else { return };
    drop(typing);
    let path: Vec<&str> = t.path.iter().map(String::as_str).collect();
    change(editor, t.of, &t.names, t.label, &|_| {
        vec![(&path, Some(t.value.clone()))]
    });
}

/// One value that is set, or taken away.
pub type Set<'a> = (&'a [&'a str], Option<Value>);

/// The files of settings while they are changed: all are written, or none.
struct Change<'p> {
    project: &'p Project,
    files: BTreeMap<String, Value>,
}

impl Change<'_> {
    /// The entries of the settings file `file`, read from the disk as it is
    /// now.
    fn entries(&mut self, of: In, file: &str) -> Result<&mut Map<String, Value>, String> {
        if !self.files.contains_key(file) {
            let path = self.project.file(file);
            let whole = if path.exists() {
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{file} can't be read: {e}"))?;
                serde_json::from_str(&text).map_err(|e| format!("{file} has a mistake: {e}"))?
            } else {
                match of {
                    In::Use => json!({ "format": import::FORMAT, "version": import::VERSION, "files": {} }),
                    In::Pack => json!({ "assets": {} }),
                }
            };
            self.files.insert(file.to_string(), whole);
        }
        let whole = self.files.get_mut(file).and_then(Value::as_object_mut);
        let list = whole.map(|whole| whole.entry(of.list()).or_insert_with(|| json!({})));
        list.and_then(Value::as_object_mut)
            .ok_or_else(|| format!("{file} is no file of settings"))
    }

    fn entry(&mut self, of: In, file: &str, key: &str) -> Result<&mut Map<String, Value>, String> {
        let entries = self.entries(of, file)?;
        let entry = entries.entry(key.to_string()).or_insert_with(|| json!({}));
        if let Value::String(word) = entry {
            // "keep" says that nothing of it is done.
            *entry = json!({ "rule": word });
        }
        entry
            .as_object_mut()
            .ok_or_else(|| format!("what {file} says of {key} isn't an object"))
    }
}

/// What is written into each file of settings; one that says nothing any
/// more goes, if nothing else is in it.
fn texts(files: BTreeMap<String, Value>) -> Vec<(String, Option<Vec<u8>>)> {
    let texts = files.into_iter().map(|(file, mut whole)| {
        let list = if file == index::COOK { "assets" } else { "files" };
        let entries = whole.get_mut(list).and_then(Value::as_object_mut);
        if let Some(entries) = entries {
            entries.retain(|_, entry| entry.as_object().is_none_or(|e| !e.is_empty()));
            for entry in entries.values_mut() {
                if let Some(word) = entry.get("rule").cloned() {
                    *entry = word;
                }
            }
        }
        let empty = whole[list].as_object().is_some_and(Map::is_empty);
        let ours = |key: &String| ["format", "version", list].contains(&key.as_str());
        let gone = empty && whole.as_object().is_some_and(|w| w.keys().all(ours));
        let text = (!gone).then(|| crate::json::write(&whole).into_bytes());
        (file, text)
    });
    texts.collect()
}

/// Changes what is said of `names`, as one step to undo. `sets` gives the
/// values of each.
pub fn change<'a>(editor: &mut Editor, of: In, names: &[String], label: String, sets: &dyn Fn(&str) -> Vec<Set<'a>>) {
    change_with(editor, of, names, label, sets, Vec::new());
}

/// [`change`] that writes some more files in the same step.
pub fn change_with<'a>(
    editor: &mut Editor,
    of: In,
    names: &[String],
    label: String,
    sets: &dyn Fn(&str) -> Vec<Set<'a>>,
    more: Vec<(String, Option<Vec<u8>>)>,
) {
    let Some(project) = &editor.project else { return };
    let mut change = Change {
        project,
        files: BTreeMap::new(),
    };
    let mut fill = || {
        for name in names {
            let (file, key) = of.place(name);
            if of == In::Pack {
                // One of its own counts alone: it begins with what the
                // pattern said that counted so far.
                let before = {
                    change.entries(of, &file)?;
                    packed(&change.files[&file], name)
                };
                *change.entry(of, &file, key)? = before;
            }
            for (path, value) in sets(name) {
                put(change.entry(of, &file, key)?, path, value);
            }
        }
        Ok::<(), String>(())
    };
    let filled = fill();
    let files = change.files;
    match filled {
        Ok(()) => write(editor, of, files, names, label, more),
        Err(why) => editor.toast(Weight::Error, format!("Nothing was changed. {why}")),
    }
}

/// Says of the second of each pair what is said of the first alone.
pub fn copy(editor: &mut Editor, pairs: &[(String, String)]) {
    for of in [In::Use, In::Pack] {
        let Some(project) = &editor.project else { return };
        let own = |(from, to): &(String, String)| {
            let own = said(project, &editor.asset_settings, of, from).ok()?.own;
            (!own.is_empty()).then(|| (to.clone(), own))
        };
        let all: HashMap<String, Map<String, Value>> = pairs.iter().filter_map(own).collect();
        let names: Vec<String> = all.keys().cloned().collect();
        if names.is_empty() {
            continue;
        }
        let keys: BTreeSet<&str> = all.values().flat_map(|own| own.keys().map(String::as_str)).collect();
        let paths: Vec<[&str; 1]> = keys.into_iter().map(|key| [key]).collect();
        change(editor, of, &names, "Settings of the copy".into(), &|name| {
            let value = |path: &[&str; 1]| all[name].get(path[0]).cloned();
            paths.iter().map(|path| (&path[..], value(path))).collect()
        });
    }
}

/// Makes what is said of `names` a rule for all files of their kind in
/// their folder and those in it. `not` are settings of one file alone.
pub fn use_for_folder(editor: &mut Editor, names: &[String], not: &[&[&str]]) {
    let Some(project) = &editor.project else { return };
    let mut change = Change {
        project,
        files: BTreeMap::new(),
    };
    let mut told = BTreeSet::new();
    let mut fill = || {
        for name in names {
            let mut all = said(project, &editor.asset_settings, In::Use, name)?.all;
            for path in not {
                put(&mut all, path, None);
            }
            let (file, own) = In::Use.place(name);
            let folder = file.strip_suffix(import::FILE).unwrap_or("");
            let kind = project.kind(name);
            // Rules go by the endings of the files.
            let endings: BTreeSet<&str> = project
                .assets
                .iter()
                .filter(|a| !a.folder && a.kind == kind && a.name.starts_with(folder))
                .filter_map(|a| a.name.rsplit_once('.').map(|(_, ending)| ending))
                .collect();
            for ending in endings {
                let rule = change.entry(In::Use, &file, &format!("**/*.{ending}"))?;
                for (key, value) in &all {
                    rule.insert(key.clone(), value.clone());
                }
            }
            let entry = change.entry(In::Use, &file, own)?;
            for key in all.keys() {
                let kept = not.iter().find(|path| path[0] == key && path.len() > 1);
                match kept.and_then(|path| at(entry, path).cloned().map(|v| (path, v))) {
                    Some((path, value)) => {
                        entry.remove(key);
                        put(entry, path, Some(value));
                    }
                    None => drop(entry.remove(key)),
                }
            }
            told.insert(if folder.is_empty() {
                "the assets folder".to_string()
            } else {
                folder.trim_end_matches('/').to_string()
            });
        }
        Ok::<(), String>(())
    };
    let filled = fill();
    let files = change.files;
    match filled {
        Ok(()) => {
            let folders = told.into_iter().collect::<Vec<_>>().join(", ");
            let label = format!("Use for all in {folders}");
            write(editor, In::Use, files, names, label.clone(), Vec::new());
            editor.toast_with(Weight::Info, label, Some(("Undo", "files.undo")));
        }
        Err(why) => editor.toast(Weight::Error, format!("Nothing was changed. {why}")),
    }
}

fn write(
    editor: &mut Editor,
    of: In,
    files: BTreeMap<String, Value>,
    names: &[String],
    label: String,
    more: Vec<(String, Option<Vec<u8>>)>,
) {
    let Some(project) = &editor.project else { return };
    let mut texts = texts(files);
    if of == In::Use {
        // What the engine would refuse isn't written.
        let after = |file: &str| match texts.iter().find(|(f, _)| f == file) {
            Some((_, text)) => text.as_ref().map(|t| String::from_utf8_lossy(t).into_owned()),
            None => editor.asset_settings.get(project, file).map(|t| t.to_string()),
        };
        for name in names {
            let wrong = import::settings_of(name, after)
                .map_err(|e| e.to_string())
                .and_then(|all| import::check(name, &Value::Object(all)));
            if let Err(why) = wrong {
                editor.toast(Weight::Error, format!("Nothing was changed. {why}"));
                return;
            }
        }
    }
    texts.extend(more);
    rearrange::write_files(editor, texts, label);
}

/// What the files of settings have to say once files have other names, by
/// the name each file of settings has then. `names` gives the old and the
/// new name of a file that is in the project now.
pub fn follow(
    project: &Project,
    names: &dyn Fn(&str) -> (String, String),
    new_name: &dyn Fn(&str) -> String,
) -> Vec<(String, Option<Vec<u8>>)> {
    let folder = |file: &str| file[..file.rfind('/').map_or(0, |at| at + 1)].to_string();
    let mut files: BTreeMap<String, Value> = BTreeMap::new();
    let mut changed = BTreeSet::new();
    let mut moved: Vec<(String, String, Value)> = Vec::new();
    for asset in project.assets.iter().filter(|a| index::is_settings(&a.name)) {
        let text = std::fs::read(project.file(&asset.name)).unwrap_or_default();
        let Ok(mut whole) = serde_json::from_slice::<Value>(&text) else {
            continue;
        };
        let (old, new) = names(&asset.name);
        let (before, after) = (folder(&old), folder(&new));
        if let Some(entries) = whole.get_mut("files").and_then(Value::as_object_mut) {
            for (key, says) in std::mem::take(entries) {
                // Of a pattern, the folder in front of the first star.
                let whole = match key.split_once('*') {
                    Some((start, _)) => start.rfind('/').map_or("", |at| &key[..at]),
                    None => key.as_str(),
                };
                let is = format!("{before}{whole}");
                let becomes = if whole.is_empty() { is.clone() } else { new_name(&is) };
                let stays = !key.contains('/') && folder(&becomes) == after;
                let key = match becomes.strip_prefix(&after) {
                    _ if becomes == is => key,
                    Some(rest) if stays || key.contains('/') => format!("{rest}{}", &key[whole.len()..]),
                    _ if key.contains('*') => key,
                    _ => {
                        let title = becomes.rsplit('/').next().unwrap_or(&becomes).to_string();
                        moved.push((format!("{}{}", folder(&becomes), import::FILE), title, says));
                        changed.insert(new.clone());
                        continue;
                    }
                };
                if becomes != is {
                    changed.insert(new.clone());
                }
                entries.insert(key, says);
            }
        }
        files.insert(new, whole);
    }
    for (file, title, says) in moved {
        let whole = files
            .entry(file.clone())
            .or_insert_with(|| json!({ "format": import::FORMAT, "version": import::VERSION, "files": {} }));
        if let Some(entries) = whole.get_mut("files").and_then(Value::as_object_mut) {
            entries.insert(title, says);
            changed.insert(file);
        }
    }
    files.retain(|name, _| changed.contains(name));
    texts(files)
}

/// What `import.json` is about: the assets that change with it.
pub fn assets_of<'p>(project: &'p Project, file: &str) -> impl Iterator<Item = &'p String> {
    let folder = Path::new(file).file_name().filter(|f| *f == import::FILE);
    let folder = folder.map(|_| file[..file.len() - import::FILE.len()].to_string());
    let used = |kind| {
        matches!(
            kind,
            AssetKind::Image | AssetKind::Model | AssetKind::Sound | AssetKind::Other
        )
    };
    let all = project.assets.iter().filter(move |a| !a.folder && used(a.kind));
    all.filter(move |a| folder.as_ref().is_some_and(|f| a.name.starts_with(f)))
        .map(|a| &a.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_what_the_editor_does_not_know() {
        let mut map = json!({ "mine": 1, "sheet": { "frame": [8, 8], "clips": { "run": { "frames": [1] } } } });
        let map = map.as_object_mut().unwrap();
        put(map, &["sheet", "clips", "run"], None);
        assert_eq!(
            Value::Object(map.clone()),
            json!({ "mine": 1, "sheet": { "frame": [8, 8] } })
        );
        put(map, &["sheet", "frame"], None);
        put(map, &["scale"], Some(json!(2)));
        assert_eq!(Value::Object(map.clone()), json!({ "mine": 1, "scale": 2 }));
    }
}
