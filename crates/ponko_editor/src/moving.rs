//! Renaming, moving and replacing files together with all that names them:
//! first a [`Plan`] that can be looked at, then one [`Step`] that is done
//! whole or not at all, and can be taken back.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::asset_settings;
use crate::files::copy_all;
use crate::index::{COOK, code_files};
use crate::project::{Asset, AssetKind, Project};
use crate::references::{Found, Reader, Renames, Sure, replace, way_in_words};
use crate::schema::Catalog;
use crate::settings::write_bytes;

/// What is to be done with files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// They get other names or folders.
    Move,
    /// They have them already: something else moved them.
    Follow,
    /// Others are used in their place; they stay as they are.
    Replace,
    /// No files, but collision layers get other names.
    Layer,
}

impl What {
    /// Whether files have other names afterwards.
    pub fn moves(self) -> bool {
        matches!(self, Self::Move | Self::Follow)
    }
}

/// A file with texts that name others.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// From the project's folder on, as it is called before.
    pub file: String,
    pub kind: AssetKind,
    pub found: Vec<Found>,
}

impl Change {
    /// How many texts surely name one of the files.
    pub fn sure(&self) -> usize {
        self.found.iter().filter(|f| f.sure == Sure::Yes).count()
    }
}

/// A line of code that names a file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Line {
    /// From the project's folder on.
    pub file: String,
    pub line: u32,
    pub text: String,
}

/// A place that only might name a file, by its file and its field: it is
/// changed if it is ticked.
pub type Maybe = (String, String);

/// Levels that are open with unsaved changes, by name, as they are now.
pub type Unsaved = BTreeMap<String, String>;

/// Everything that a rename changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub what: What,
    pub renames: Renames,
    /// By file.
    pub changes: Vec<Change>,
    pub code: Vec<Line>,
    /// New names that other files have already.
    pub over: Vec<String>,
    /// What goes to the trash once nothing uses it any more.
    pub gone: Vec<String>,
}

impl Plan {
    pub fn new(project: &Project, catalog: &Catalog, unsaved: &Unsaved, what: What, renames: Renames) -> Self {
        let renames = if what == What::Move {
            with_companions(project, renames)
        } else {
            renames
        };
        let names = names_before(project, what, &renames);
        // Where others are used instead, files stay where they are.
        let reader = Reader {
            names: names.iter().map(String::as_str).collect(),
            catalog,
            renames: &renames,
            stays: what == What::Replace,
            layers: what == What::Layer,
        };
        let before = |asset: &str| name_before(what, &renames, asset);
        let (changes, mut code) = scan(project, &reader, unsaved, &before, &|_| true);
        if what == What::Layer {
            // "player" can be the name of anything in code.
            code.retain(|line| {
                let text = line.text.to_lowercase();
                ["layer", "touch", "ignore", "colli"]
                    .iter()
                    .any(|word| text.contains(word))
            });
        }
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let taken = |(from, to): &&(String, String)| !same(from, to) && project.file(to).exists();
        let over = match what {
            What::Move => renames.0.iter().filter(taken).map(|(_, to)| to.clone()).collect(),
            What::Follow | What::Replace | What::Layer => Vec::new(),
        };
        Self {
            what,
            renames,
            changes,
            code,
            over,
            gone: Vec::new(),
        }
    }

    /// How many texts are changed for sure, in how many files.
    pub fn count(&self) -> (usize, usize) {
        let sure = self.changes.iter().map(Change::sure).filter(|n| *n > 0);
        sure.fold((0, 0), |(places, files), n| (places + n, files + 1))
    }

    /// The places that might name a file, with its name there and how often
    /// each is there.
    pub fn maybes(&self) -> BTreeMap<Maybe, (String, usize)> {
        let mut all = BTreeMap::new();
        for change in &self.changes {
            for found in change.found.iter().filter(|f| f.sure == Sure::Maybe) {
                let entry = all.entry((change.file.clone(), place(found)));
                entry.or_insert((found.text.clone(), 0)).1 += 1;
            }
        }
        all
    }

    /// Whether there is nothing to ask about.
    pub fn is_simple(&self) -> bool {
        self.changes.is_empty() && self.code.is_empty() && self.over.is_empty()
    }
}

/// Everything that names one of `names`, which may be missing: in the
/// project's own files and in code.
pub fn uses(
    project: &Project,
    catalog: &Catalog,
    unsaved: &Unsaved,
    names: &HashSet<String>,
) -> (Vec<Change>, Vec<Line>) {
    let mut there: HashSet<&str> = names.iter().map(String::as_str).collect();
    there.extend(project.assets.iter().filter(|a| !a.folder).map(|a| a.name.as_str()));
    let reader = Reader {
        names: there,
        catalog,
        renames: &Renames::default(),
        stays: true,
        layers: false,
    };
    let (mut changes, code) = scan(project, &reader, unsaved, &str::to_string, &|name| names.contains(name));
    // A rule for the shipped game uses nothing.
    changes.retain(|c| {
        c.file
            .strip_prefix("assets/")
            .is_none_or(|a| a != COOK && !names.contains(a))
    });
    (changes, code)
}

/// The files that name one that `wanted` accepts, among those `reader`
/// finds.
fn scan(
    project: &Project,
    reader: &Reader,
    unsaved: &Unsaved,
    before: &dyn Fn(&str) -> String,
    wanted: &dyn Fn(&str) -> bool,
) -> (Vec<Change>, Vec<Line>) {
    let found_in = |file: &str, kind, bytes: &[u8]| {
        let mut found = reader.read(file, kind, bytes);
        found.retain(|f| wanted(&f.names));
        found
    };
    let mut changes = Vec::new();
    for asset in project.assets.iter().filter(|a| !a.folder) {
        let file = format!("assets/{}", before(&asset.name));
        let open = unsaved.get(&asset.name);
        if open.is_none() && !could_name(project, reader, asset, &file, wanted) {
            continue;
        }
        let mut found = open.map_or_else(Vec::new, |text| found_in(&file, asset.kind, text.as_bytes()));
        if found.is_empty()
            && let Ok(bytes) = std::fs::read(project.file(&asset.name))
        {
            found = found_in(&file, asset.kind, &bytes);
        }
        if !found.is_empty() {
            let kind = asset.kind;
            changes.push(Change { file, kind, found });
        }
    }
    let mut code = Vec::new();
    // Before the project was looked through, they have to be found first.
    let listed = || code_files(&project.root).into_iter().map(|file| file.name).collect();
    let sources: Vec<String> = if project.index.ready {
        project.index.code.clone()
    } else {
        listed()
    };
    for file in &sources {
        let Ok(bytes) = std::fs::read(project.root.join(file)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for found in found_in(file, AssetKind::Code, &bytes) {
            let line = text.lines().nth(found.line.saturating_sub(1) as usize);
            code.push(Line {
                file: file.clone(),
                line: found.line,
                text: line.unwrap_or_default().trim().to_string(),
            });
        }
    }
    code.dedup();
    (changes, code)
}

/// Whether a file has to be read: by what the index knows of it.
fn could_name(project: &Project, reader: &Reader, asset: &Asset, file: &str, wanted: &dyn Fn(&str) -> bool) -> bool {
    let name = file.strip_prefix("assets/").unwrap_or(file);
    if reader.layers {
        let kinds = [
            AssetKind::Level,
            AssetKind::Prefab,
            AssetKind::Effect,
            AssetKind::Tilemap,
            AssetKind::Model,
        ];
        return kinds.contains(&asset.kind) || name == "project.json";
    }
    if name == COOK || reader.renames.new_name(name).is_some() {
        return true;
    }
    let Some(mut texts) = project.index.texts(asset) else {
        return true;
    };
    let names = |text: &str| reader.change(file, asset.kind, &[], "", text);
    texts.any(|text| names(text).is_some_and(|(name, ..)| wanted(&name)))
}

/// What an asset that is called `name` now was called before.
pub fn name_before(what: What, renames: &Renames, name: &str) -> String {
    let moved = (what == What::Follow).then(|| renames.back().new_name(name)).flatten();
    moved.unwrap_or_else(|| name.to_string())
}

/// The names of all assets before.
pub fn names_before(project: &Project, what: What, renames: &Renames) -> HashSet<String> {
    let files = project.assets.iter().filter(|a| !a.folder);
    let mut names: HashSet<String> = match what {
        What::Follow => {
            let back = renames.back();
            files
                .map(|a| back.new_name(&a.name).unwrap_or_else(|| a.name.clone()))
                .collect()
        }
        What::Move | What::Replace | What::Layer => files.map(|a| a.name.clone()).collect(),
    };
    if what == What::Replace {
        // They may be gone.
        names.extend(renames.0.iter().map(|(from, _)| from.clone()));
    }
    names
}

/// Files that others find by name alone go along with them: the atlas of a
/// skeleton made with Spine.
fn with_companions(project: &Project, mut renames: Renames) -> Renames {
    let mut more = Vec::new();
    for (from, to) in &renames.0 {
        let (Some(from), Some(to)) = (from.strip_suffix(".json"), to.strip_suffix(".json")) else {
            continue;
        };
        let atlas = format!("{from}.atlas");
        if project.asset(&atlas).is_some() && renames.new_name(&atlas).is_none() {
            more.push((atlas, format!("{to}.atlas")));
        }
    }
    renames.0.extend(more);
    renames
}

/// Where a text is, in words.
pub fn place(found: &Found) -> String {
    let words = way_in_words(&found.way);
    if words.is_empty() {
        format!("line {}", found.line)
    } else {
        words
    }
}

/// Whether a text is to be changed.
fn is_chosen(file: &str, found: &Found, ticked: &BTreeSet<Maybe>) -> bool {
    match found.sure {
        Sure::Yes => true,
        Sure::Maybe => ticked.contains(&(file.to_string(), place(found))),
        Sure::Code => false,
    }
}

/// Says what a file becomes; `None` if it stays.
type Rewrite<'a> = dyn Fn(&Path, &[u8]) -> Option<Vec<u8>> + 'a;

/// One thing done on the disk.
#[derive(Debug, Clone, PartialEq)]
enum Op {
    Made(PathBuf),
    Unmade(PathBuf),
    Moved(PathBuf, PathBuf),
    /// The file, what it had, and what it has.
    Wrote(PathBuf, Vec<u8>, Vec<u8>),
    /// The same of a file that wasn't there before or isn't now.
    Put(PathBuf, Option<Vec<u8>>, Option<Vec<u8>>),
    /// It is in the trash, with a copy here to take it back.
    Trashed(PathBuf, Option<PathBuf>),
    /// It is back, from this copy.
    Back(PathBuf, PathBuf),
}

/// What was done, to take it back or do it again.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// "Move crab.png".
    pub label: String,
    pub what: What,
    pub renames: Renames,
    pub ticked: BTreeSet<Maybe>,
    ops: Vec<Op>,
}

impl Step {
    /// The files that were written, with what they had and what they have.
    pub fn written(&self) -> impl Iterator<Item = (&Path, &[u8], &[u8])> {
        self.ops.iter().filter_map(|op| match op {
            Op::Wrote(file, old, new) => Some((file.as_path(), old.as_slice(), new.as_slice())),
            _ => None,
        })
    }

    /// Whether it took `file` away, by itself or with its folder.
    pub fn took_away(&self, file: &Path) -> bool {
        let gone = |op: &Op| match op {
            Op::Trashed(gone, _) | Op::Unmade(gone) | Op::Put(gone, _, None) => file.starts_with(gone),
            _ => false,
        };
        self.ops.iter().any(gone) && !file.exists()
    }

    /// Whether each of its new names stands for one old name: not where a
    /// file took the place of another.
    pub fn is_clear(&self) -> bool {
        let trash = |op: &Op| matches!(op, Op::Trashed(..) | Op::Back(..));
        self.what != What::Replace && !self.ops.iter().any(trash)
    }
}

/// The title of a file, for messages.
fn title(file: &Path) -> std::path::Display<'_> {
    Path::new(file.file_name().unwrap_or(file.as_os_str())).display()
}

/// Does everything of a step, or nothing.
struct Doing<'p> {
    project: &'p Project,
    ops: Vec<Op>,
}

impl Doing<'_> {
    fn folder(&mut self, folder: &Path) -> Result<(), String> {
        let missing: Vec<&Path> = folder.ancestors().take_while(|f| !f.exists()).collect();
        for folder in missing.into_iter().rev() {
            std::fs::create_dir(folder).map_err(|e| format!("{}: {e}", title(folder)))?;
            self.ops.push(Op::Made(folder.to_path_buf()));
        }
        Ok(())
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if let Some(folder) = to.parent() {
            self.folder(folder)?;
        }
        if to.exists() && !is_same(from, to) {
            return Err(format!("There is another {} there now", title(to)));
        }
        std::fs::rename(from, to).map_err(|e| format!("{}: {e}", title(from)))?;
        self.ops.push(Op::Moved(from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }

    fn write(&mut self, file: &Path, old: Vec<u8>, new: Vec<u8>) -> Result<(), String> {
        // A new file could be put in the place of one that is locked.
        if file.metadata().is_ok_and(|about| about.permissions().readonly()) {
            return Err(format!("{} can't be written: it is locked", title(file)));
        }
        write_bytes(file, &new).map_err(|e| format!("{}: {e}", title(file)))?;
        self.ops.push(Op::Wrote(file.to_path_buf(), old, new));
        Ok(())
    }

    /// Has `file` hold `new`, or be gone.
    fn put(&mut self, file: &Path, new: Option<Vec<u8>>) -> Result<(), String> {
        let old = std::fs::read(file).ok();
        if old == new {
            return Ok(());
        }
        match (&old, &new) {
            (_, Some(new)) => {
                if let Some(folder) = file.parent() {
                    self.folder(folder)?;
                }
                if file.metadata().is_ok_and(|about| about.permissions().readonly()) {
                    return Err(format!("{} can't be written: it is locked", title(file)));
                }
                write_bytes(file, new)
            }
            (_, None) => std::fs::remove_file(file),
        }
        .map_err(|e| format!("{}: {e}", title(file)))?;
        self.ops.push(Op::Put(file.to_path_buf(), old, new));
        Ok(())
    }

    fn trash(&mut self, file: &Path, kept: Option<PathBuf>) -> Result<(), String> {
        let kept = kept.filter(|k| k.exists()).or_else(|| keep(self.project, file));
        crate::trash::put_one(file).map_err(|why| format!("{}: {why}", title(file)))?;
        self.ops.push(Op::Trashed(file.to_path_buf(), kept));
        Ok(())
    }

    /// Takes `op` back.
    fn reverse(&mut self, op: Op, rewrite: &Rewrite<'_>) -> Result<(), String> {
        match op {
            // Only if nothing else is in it by now.
            Op::Made(folder) => {
                if std::fs::remove_dir(&folder).is_ok() {
                    self.ops.push(Op::Unmade(folder));
                }
                Ok(())
            }
            Op::Unmade(folder) => self.folder(&folder),
            Op::Moved(from, to) => self.rename(&to, &from),
            Op::Wrote(file, old, new) => {
                let now = std::fs::read(&file).map_err(|e| format!("{}: {e}", title(&file)))?;
                if now == new {
                    return self.write(&file, now, old);
                }
                let changed = || format!("{} was changed since", title(&file));
                let old = rewrite(&file, &now).ok_or_else(changed)?;
                self.write(&file, now, old)
            }
            Op::Put(file, old, new) => {
                if std::fs::read(&file).ok() != new {
                    return Err(format!("{} was changed since", title(&file)));
                }
                self.put(&file, old)
            }
            Op::Trashed(file, kept) => {
                let gone = || format!("{} can only be taken back from the trash itself", title(&file));
                let kept = kept.filter(|k| k.exists()).ok_or_else(gone)?;
                if file.exists() {
                    return Err(format!("There is another {} now", title(&file)));
                }
                if let Some(folder) = file.parent() {
                    self.folder(folder)?;
                }
                copy_all(&kept, &file).map_err(|e| format!("{}: {e}", title(&file)))?;
                self.ops.push(Op::Back(file, kept));
                Ok(())
            }
            Op::Back(file, kept) => self.trash(&file, Some(kept)),
        }
    }

    /// Puts everything back as it was, as far as that goes.
    fn give_up(mut self) {
        for op in std::mem::take(&mut self.ops).into_iter().rev() {
            let _ = self.reverse(op, &|_, _| None);
        }
    }

    /// What was done, or why it wasn't, with everything as before.
    fn end(self, done: Result<(), String>) -> Result<Vec<Op>, String> {
        match done {
            Ok(()) => Ok(self.ops),
            Err(why) => {
                self.give_up();
                Err(why)
            }
        }
    }
}

/// Whether two paths are one file where capitals don't count.
fn is_same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Larger ones are only in the trash.
const MOST_KEPT: u64 = 1 << 30;

/// Where copies of what went to the trash are, to take it back: not every
/// system lets a program into its trash.
fn kept_folder(project: &Project) -> PathBuf {
    project.root.join("target/ponko-editor/undo")
}

/// Copies `file` there.
fn keep(project: &Project, file: &Path) -> Option<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if size_of(file) > MOST_KEPT {
        return None;
    }
    let folder = kept_folder(project).join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    let to = folder.join(file.file_name()?);
    std::fs::create_dir_all(&folder).ok()?;
    copy_all(file, &to).ok()?;
    Some(to)
}

fn size_of(file: &Path) -> u64 {
    let Ok(about) = file.symlink_metadata() else { return 0 };
    if !about.is_dir() {
        return about.len();
    }
    let inside = std::fs::read_dir(file).into_iter().flatten().flatten();
    inside.map(|entry| size_of(&entry.path())).sum()
}

/// Throws the copies away: nothing can be taken back any more.
pub fn forget_kept(project: &Project) {
    let _ = std::fs::remove_dir_all(kept_folder(project));
}

/// Does what `plan` says; nothing of it if a part fails.
///
/// # Errors
/// Says what failed.
pub fn apply(
    project: &Project,
    catalog: &Catalog,
    plan: &Plan,
    ticked: &BTreeSet<Maybe>,
    label: String,
) -> Result<Step, String> {
    let mut doing = Doing {
        project,
        ops: Vec::new(),
    };
    let done = all_of(&mut doing, catalog, plan, ticked);
    Ok(Step {
        label,
        what: plan.what,
        renames: plan.renames.clone(),
        ticked: ticked.clone(),
        ops: doing.end(done)?,
    })
}

fn all_of(doing: &mut Doing, catalog: &Catalog, plan: &Plan, ticked: &BTreeSet<Maybe>) -> Result<(), String> {
    let project = doing.project;
    let names = names_before(project, plan.what, &plan.renames);
    let reader = Reader {
        names: names.iter().map(String::as_str).collect(),
        catalog,
        renames: &plan.renames,
        stays: plan.what == What::Replace,
        layers: plan.what == What::Layer,
    };
    let after = |name: &str| plan.renames.new_name(name).unwrap_or_else(|| name.to_string());
    let mut texts = Vec::new();
    for change in &plan.changes {
        let before = change.file.strip_prefix("assets/").unwrap_or(&change.file);
        let now = if plan.what == What::Follow {
            after(before)
        } else {
            before.to_string()
        };
        // They may have changed since the question.
        let file = project.file(&now);
        let old = std::fs::read(&file).map_err(|e| format!("{}: {e}", title(&file)))?;
        let mut found = reader.read(&change.file, change.kind, &old);
        found.retain(|f| is_chosen(&change.file, f, ticked));
        if !found.is_empty() {
            let new = replace(&change.file, &old, &found);
            let to = if plan.what == What::Move { after(before) } else { now };
            texts.push((project.file(&to), old, new));
        }
    }
    let said = if plan.what == What::Replace {
        Vec::new()
    } else {
        let back = plan.renames.back();
        asset_settings::follow(
            project,
            &|now| match plan.what {
                What::Follow => (back.new_name(now).unwrap_or_else(|| now.to_string()), now.to_string()),
                _ => (now.to_string(), after(now)),
            },
            &after,
        )
    };
    if plan.what == What::Move {
        for over in &plan.over {
            doing.trash(&project.file(over), None)?;
        }
        for (from, to) in &plan.renames.0 {
            doing.rename(&project.file(from), &project.file(to))?;
        }
    }
    for (file, old, new) in texts {
        doing.write(&file, old, new)?;
    }
    for (file, new) in said {
        doing.put(&project.file(&file), new)?;
    }
    plan.gone
        .iter()
        .try_for_each(|name| doing.trash(&project.file(name), None))
}

/// Writes files as a step, each with what it has then, or takes it away.
///
/// # Errors
/// Says what failed; then all are as they were.
pub fn write(project: &Project, files: Vec<(String, Option<Vec<u8>>)>, label: String) -> Result<Step, String> {
    let mut doing = Doing {
        project,
        ops: Vec::new(),
    };
    let mut files = files.into_iter();
    let done = files.try_for_each(|(name, new)| doing.put(&project.file(&name), new));
    Ok(Step {
        label,
        what: What::Move,
        renames: Renames::default(),
        ticked: BTreeSet::new(),
        ops: doing.end(done)?,
    })
}

/// Moves files to the trash as a step.
///
/// # Errors
/// Says what failed; then all are still there.
pub fn delete(project: &Project, files: &[String], label: String) -> Result<Step, String> {
    let mut doing = Doing {
        project,
        ops: Vec::new(),
    };
    let done = files.iter().try_for_each(|name| doing.trash(&project.file(name), None));
    Ok(Step {
        label,
        what: What::Move,
        renames: Renames::default(),
        ticked: BTreeSet::new(),
        ops: doing.end(done)?,
    })
}

/// Takes `step` back; the step that does it again.
///
/// # Errors
/// Says what failed. Then everything is as it was before the call.
pub fn undo(project: &Project, catalog: &Catalog, step: &Step) -> Result<Step, String> {
    let mut doing = Doing {
        project,
        ops: Vec::new(),
    };
    let back = step.renames.back();
    let names: HashSet<&str> = project.assets.iter().map(|a| a.name.as_str()).collect();
    let reader = Reader {
        names,
        catalog,
        renames: &back,
        stays: false,
        layers: step.what == What::Layer,
    };
    // One that was edited since gets the old names in what it has now.
    let clear = step.is_clear();
    // So does one that names them only since.
    let mut since = Vec::new();
    if clear && step.what == What::Move && !back.0.is_empty() {
        let ours: HashSet<&Path> = step.written().map(|(file, ..)| file).collect();
        let plan = Plan::new(project, catalog, &Unsaved::new(), What::Move, back.clone());
        for change in &plan.changes {
            let name = change.file.strip_prefix("assets/").unwrap_or(&change.file);
            let mut found = change.found.clone();
            found.retain(|f| is_chosen(&change.file, f, &step.ticked));
            if !ours.contains(project.file(name).as_path()) && !found.is_empty() {
                let old = std::fs::read(project.file(name)).map_err(|e| format!("{name}: {e}"))?;
                let new = replace(&change.file, &old, &found);
                let there = back.new_name(name).unwrap_or_else(|| name.to_string());
                since.push((project.file(&there), old, new));
            }
        }
    }
    let assets = project.assets_folder();
    let rewrite = |file: &Path, now: &[u8]| {
        let name = file.strip_prefix(&assets).ok()?.to_string_lossy().replace('\\', "/");
        let path = format!("assets/{name}");
        let mut found = reader.read(&path, project.kind(&name), now);
        let before = format!("assets/{}", back.new_name(&name).unwrap_or(name));
        found.retain(|f| is_chosen(&path, f, &step.ticked) || is_chosen(&before, f, &step.ticked));
        clear.then(|| replace(&path, now, &found))
    };
    let mut ops = step.ops.iter().rev().cloned();
    let done = ops.try_for_each(|op| doing.reverse(op, &rewrite));
    let mut since = since.into_iter();
    let done = done.and_then(|()| since.try_for_each(|(file, old, new)| doing.write(&file, old, new)));
    Ok(Step {
        label: step.label.clone(),
        what: step.what,
        renames: back.clone(),
        ticked: step.ticked.clone(),
        ops: doing.end(done)?,
    })
}
