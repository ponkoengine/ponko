//! Moving, renaming, replacing and deleting files from the editor: what is
//! asked first, what is done to open levels, how it is taken back, and
//! following files that something else moved.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use eframe::egui::{
    self, Align, Align2, Area, Color32, CornerRadius, Frame, Id, Key, Label, Layout, Margin, Order, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2,
};

use crate::document::Renamed;
use crate::editor::Editor;
use crate::fields::pick;
use crate::files::{self, split};
use crate::log::Level as Weight;
use crate::moving::{self, Change, Line, Maybe, Plan, Step, Unsaved, What};
use crate::panels::files::parent;
use crate::problems::Place;
use crate::project::{AssetKind, Project};
use crate::references::{Reader, Renames, Sure};
use crate::theme::{self, size, space, theme};
use crate::{icons, settings, widgets};

/// Something done with files, and what it did to the levels open then.
struct Done {
    step: Step,
    /// By the name a level has after it.
    levels: Vec<(String, Vec<Renamed>)>,
    /// The level in front afterwards and its revision: while that is so,
    /// it is the last thing that was done.
    at: (String, u64),
}

/// Asked before something is done with files.
pub enum Asking {
    Move {
        plan: Plan,
        ticked: BTreeSet<Maybe>,
        title: String,
        label: String,
        /// Show the file afterwards.
        show: bool,
    },
    Delete {
        names: Vec<String>,
        changes: Vec<Change>,
        code: Vec<Line>,
        /// Used in their place.
        instead: Option<String>,
    },
}

/// What the editor remembers of its files.
#[derive(Default)]
pub struct Files {
    undo: Vec<Done>,
    redo: Vec<Done>,
    pub asking: Option<Asking>,
    /// What was in the files that something names, for finding them again.
    known: BTreeMap<String, u64>,
    /// Files that something else moved, and what they are called now.
    pub moved: Option<Renames>,
    /// Those the person doesn't want to follow.
    left: HashSet<String>,
    /// The file whose uses the panel lists.
    pub uses_of: Option<String>,
}

pub fn title(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// The levels with changes that aren't in their files.
pub fn unsaved(editor: &Editor) -> Unsaved {
    let levels = editor.levels().filter(|l| l.doc.is_dirty());
    levels.map(|l| (l.name.clone(), l.doc.text())).collect()
}

fn plan(editor: &Editor, what: What, renames: Renames) -> Option<Plan> {
    let project = editor.project.as_ref()?;
    Some(Plan::new(project, &editor.catalog, &unsaved(editor), what, renames))
}

/// Puts `names` into `folder`, asking first if something names them.
pub fn move_into(editor: &mut Editor, names: &[String], folder: &str) {
    let inside = |name: &str, of: &str| name.strip_prefix(of).is_some_and(|rest| rest.starts_with('/'));
    if names.iter().any(|n| n == folder || inside(folder, n)) {
        editor.toast(Weight::Error, "A folder can't go into itself");
        return;
    }
    let mut renames = Vec::new();
    for name in names {
        // What is in a folder that goes along is no move of its own.
        let along = names.iter().any(|other| inside(name, other));
        if !along && parent(name) != folder {
            let to = if folder.is_empty() {
                title(name).to_string()
            } else {
                format!("{folder}/{}", title(name))
            };
            renames.push((name.clone(), to));
        }
    }
    let what = match renames.as_slice() {
        [] => return,
        [(one, _)] => title(one).to_string(),
        many => format!("{} files", many.len()),
    };
    let to = if folder.is_empty() {
        "the top folder".to_string()
    } else {
        format!("{folder}/")
    };
    let titles: HashSet<String> = renames.iter().map(|(from, _)| title(from).to_lowercase()).collect();
    if titles.len() < renames.len() {
        editor.toast(Weight::Error, "Two of them have the same name");
        return;
    }
    start(
        editor,
        Renames(renames),
        format!("Move {what} to {to}"),
        format!("{what} moved to {to}"),
        false,
    );
}

/// Gives `from` the new name `to`, both from the assets folder on, asking
/// first if something names it.
pub fn rename(editor: &mut Editor, from: &str, to: &str) {
    let label = format!("{} is {} now", title(from), title(to));
    let question = format!("Rename {} to {}", title(from), title(to));
    start(editor, Renames(vec![(from.into(), to.into())]), question, label, true);
}

/// Gives collision layer `from` the name `to` in the project file and
/// wherever something is on it, asking first if that is more than the file.
pub fn rename_layer(editor: &mut Editor, from: &str, to: &str) {
    // What was just changed on the page goes into the file first.
    editor.sheets.seal();
    editor.go_on_with_sheets();
    let Some(plan) = plan(editor, What::Layer, Renames(vec![(from.into(), to.into())])) else {
        return;
    };
    let label = format!("Layer {from} is {to} now");
    let only = plan.code.is_empty() && plan.changes.iter().all(|c| c.file == "assets/project.json");
    if only {
        carry_out(editor, &plan, &BTreeSet::new(), label, false);
    } else {
        ask(editor, plan, format!("Rename layer {from} to {to}"), label, false);
    }
}

fn start(editor: &mut Editor, renames: Renames, title: String, label: String, show: bool) {
    let Some(plan) = plan(editor, What::Move, renames) else {
        return;
    };
    if plan.is_simple() {
        carry_out(editor, &plan, &BTreeSet::new(), label, show);
    } else {
        ask(editor, plan, title, label, show);
    }
}

fn ask(editor: &mut Editor, plan: Plan, title: String, label: String, show: bool) {
    editor.files.asking = Some(Asking::Move {
        plan,
        ticked: BTreeSet::new(),
        title,
        label,
        show,
    });
}

/// Uses other files wherever those of `renames` are named, which may be
/// missing. Then those in `gone` go to the trash.
pub fn use_instead(editor: &mut Editor, renames: Renames, gone: Vec<String>) {
    let Some(mut plan) = plan(editor, What::Replace, renames) else {
        return;
    };
    plan.gone = gone;
    let (places, _) = plan.count();
    let label = match plan.renames.0.as_slice() {
        [(from, to)] => format!("{to} is used instead of {}", title(from)),
        many => format!("{} files are used in {} places", many.len(), count(places)),
    };
    if plan.code.is_empty() && plan.maybes().is_empty() {
        carry_out(editor, &plan, &BTreeSet::new(), label, false);
        return;
    }
    let question = match plan.renames.0.as_slice() {
        [(from, to)] => format!("Use {to} instead of {}", title(from)),
        many => format!("Use other files instead of {}", many.len()),
    };
    ask(editor, plan, question, label, false);
}

/// Moves `names` to the trash, after saying what uses them.
pub fn delete(editor: &mut Editor, names: Vec<String>) {
    let Some(project) = &editor.project else { return };
    let all: HashSet<String> = files::with_contents(project, &names).into_iter().collect();
    let (changes, code) = moving::uses(project, &editor.catalog, &unsaved(editor), &all);
    if changes.is_empty() && code.is_empty() {
        delete_now(editor, &names);
    } else {
        editor.files.asking = Some(Asking::Delete {
            names,
            changes,
            code,
            instead: None,
        });
    }
}

fn delete_now(editor: &mut Editor, names: &[String]) {
    let Some(project) = &mut editor.project else { return };
    let inside = |name: &str| {
        let of = |n: &String| name.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with('/'));
        names.iter().any(of)
    };
    let top: Vec<String> = names.iter().filter(|n| !inside(n)).cloned().collect();
    let closed = files::with_contents(project, names);
    let what = match top.as_slice() {
        [one] => title(one).to_string(),
        many => format!("{} files", many.len()),
    };
    let done = moving::delete(project, &top, format!("{what} moved to the trash"));
    project.rescan();
    match done {
        Ok(step) => {
            close_gone(editor, &step);
            let looks = &mut editor.workspace.files;
            looks.recent.retain(|n| !closed.contains(n));
            looks.favourites.retain(|n| !closed.contains(n));
            finished(editor, step, Vec::new());
        }
        Err(error) => editor.toast(Weight::Error, format!("Not deleted: {error}")),
    }
}

/// Closes the levels whose files `step` took away. One with changes that
/// aren't saved stays: they are only there.
fn close_gone(editor: &mut Editor, step: &Step) {
    let gone = editor
        .levels
        .iter()
        .filter(|l| !l.doc.is_dirty() && step.took_away(&l.path));
    let gone: Vec<String> = gone.map(|l| l.name.clone()).collect();
    for name in &gone {
        editor.close_level(name);
    }
}

/// Does `plan` on the disk and in the open levels.
fn carry_out(editor: &mut Editor, plan: &Plan, ticked: &BTreeSet<Maybe>, label: String, show: bool) {
    let Some(project) = &editor.project else { return };
    let step = match moving::apply(project, &editor.catalog, plan, ticked, label) {
        Ok(step) => step,
        Err(error) => {
            editor.toast(Weight::Error, format!("Nothing was changed. {error}"));
            return;
        }
    };
    let levels = rename_in_levels(editor, plan.what, &plan.renames, ticked);
    let levels = go_on(
        editor,
        &step,
        levels.into_iter().map(|(name, done)| (name, vec![done])).collect(),
    );
    if let (true, [(_, to)]) = (show, plan.renames.0.as_slice()) {
        editor.show_in_files = Some(to.clone());
    }
    finished(editor, step, levels);
}

/// Changes the names in the open levels, by the names they have now.
fn rename_in_levels(
    editor: &mut Editor,
    what: What,
    renames: &Renames,
    ticked: &BTreeSet<Maybe>,
) -> Vec<(String, Renamed)> {
    let Some(project) = &editor.project else {
        return Vec::new();
    };
    let names = moving::names_before(project, what, renames);
    let reader = Reader {
        names: names.iter().map(String::as_str).collect(),
        catalog: &editor.catalog,
        renames,
        stays: what == What::Replace,
        layers: what == What::Layer,
    };
    let mut changed = Vec::new();
    for level in &mut editor.levels {
        let before = moving::name_before(what, renames, &level.name);
        let path = format!("assets/{before}");
        let done = level.doc.rename(&mut |way, text| {
            let (_, new, sure) = reader.change(&path, AssetKind::Level, way, "ponko-world", text)?;
            let place = (path.clone(), crate::references::way_in_words(way));
            (sure == Sure::Yes || ticked.contains(&place)).then_some(new)
        });
        if !done.is_empty() {
            changed.push((level.name.clone(), done));
        }
    }
    changed
}

/// Has everything open go on after `step`: tabs under their new names, and
/// levels knowing what is in their files. Gives `levels` those names, too.
fn go_on(editor: &mut Editor, step: &Step, levels: Vec<(String, Vec<Renamed>)>) -> Vec<(String, Vec<Renamed>)> {
    let renames = if step.what.moves() { &step.renames.0 } else { &[][..] };
    for (from, to) in renames {
        editor.workspace.files.renamed(from, to);
        editor.renamed(from, to);
    }
    for (file, old, new) in step.written() {
        for level in editor.levels.iter_mut().filter(|l| l.path == file) {
            level.file_rewritten(old, new);
        }
    }
    if let Some(project) = &mut editor.project {
        project.rescan();
    }
    let new_name = |name: String| {
        let new = (step.what.moves()).then(|| step.renames.new_name(&name)).flatten();
        new.unwrap_or(name)
    };
    levels.into_iter().map(|(name, done)| (new_name(name), done)).collect()
}

/// What is in front, and how often it or a page was changed.
fn now(editor: &Editor) -> (String, u64) {
    let sheets = editor.sheets.changes;
    let level = editor.level();
    level.map_or_else(
        || (String::new(), sheets),
        |l| (l.name.clone(), l.doc.revision() + sheets),
    )
}

/// Writes files of the assets, or takes them away, as something that can be
/// undone.
pub fn write_files(editor: &mut Editor, files: Vec<(String, Option<Vec<u8>>)>, label: String) {
    let Some(project) = &editor.project else { return };
    match moving::write(project, files, label) {
        Ok(step) => {
            go_on(editor, &step, Vec::new());
            let at = now(editor);
            editor.files.redo.clear();
            editor.files.undo.push(Done {
                step,
                levels: Vec::new(),
                at,
            });
        }
        Err(why) => editor.toast(Weight::Error, format!("Nothing was changed. {why}")),
    }
}

fn finished(editor: &mut Editor, step: Step, levels: Vec<(String, Vec<Renamed>)>) {
    editor.toast_with(Weight::Info, step.label.clone(), Some(("Undo", "files.undo")));
    let at = now(editor);
    editor.files.redo.clear();
    editor.files.undo.push(Done { step, levels, at });
}

/// Whether the last thing that was done, here or in the level in front, is
/// a step of files.
pub fn is_last(editor: &Editor, redo: bool) -> bool {
    let list = if redo { &editor.files.redo } else { &editor.files.undo };
    list.last().is_some_and(|done| done.at == now(editor))
}

/// What was last done with files, if that is what is undone next, or done
/// again.
pub fn last_label(editor: &Editor, redo: bool) -> Option<&str> {
    let list = if redo { &editor.files.redo } else { &editor.files.undo };
    list.last()
        .filter(|_| is_last(editor, redo))
        .map(|done| done.step.label.as_str())
}

pub fn can_undo(editor: &Editor) -> bool {
    !editor.files.undo.is_empty()
}

pub fn can_redo(editor: &Editor) -> bool {
    !editor.files.redo.is_empty()
}

/// Takes the last step back, or does it again.
pub fn undo(editor: &mut Editor, redo: bool) {
    let list = if redo {
        &mut editor.files.redo
    } else {
        &mut editor.files.undo
    };
    let Some(done) = list.pop() else { return };
    let Some(project) = &editor.project else { return };
    let step = match moving::undo(project, &editor.catalog, &done.step) {
        Ok(step) => step,
        Err(error) => {
            let what = if redo { "Not done again" } else { "Not undone" };
            editor.toast(Weight::Error, format!("{what}: {error}"));
            let list = if redo {
                &mut editor.files.redo
            } else {
                &mut editor.files.undo
            };
            list.push(done);
            return;
        }
    };
    let mut levels = Vec::new();
    for (name, renamed) in &done.levels {
        if let Some(level) = editor.levels.iter_mut().find(|l| l.name == *name) {
            let back = renamed.iter().rev().map(|r| level.doc.rename_back(r)).collect();
            levels.push((name.clone(), back));
        }
    }
    if step.is_clear() && step.what == What::Move && !step.renames.0.is_empty() {
        // What was made to use them since.
        for (name, more) in rename_in_levels(editor, What::Move, &step.renames, &step.ticked) {
            match levels
                .iter_mut()
                .find(|(of, _): &&mut (String, Vec<Renamed>)| *of == name)
            {
                Some((_, all)) => all.push(more),
                None => levels.push((name, vec![more])),
            }
        }
    }
    let levels = go_on(editor, &step, levels);
    close_gone(editor, &step);
    let text = if redo { "Done again" } else { "Undone" };
    editor.toast(Weight::Info, format!("{text}: {}", step.label));
    let at = now(editor);
    let done = Done { step, levels, at };
    if redo {
        editor.files.undo.push(done);
    } else {
        editor.files.redo.push(done);
    }
}

/// Finds files again that something else moved, by what is in them. Called
/// whenever the project was looked through.
pub fn look(editor: &mut Editor) {
    let Some(project) = &editor.project else { return };
    let index = &project.index;
    if !index.ready {
        return;
    }
    let lost = editor.levels.iter().map(|l| l.name.as_str());
    let lost = lost.filter(|name| project.asset(name).is_none());
    let lost: BTreeSet<&str> = index.missing.keys().map(String::as_str).chain(lost).collect();
    let mut found = Vec::new();
    for name in &lost {
        if editor.files.left.contains(*name) {
            continue;
        }
        let same = editor
            .files
            .known
            .get(*name)
            .map_or(&[][..], |print| index.with_print(*print));
        let there = || same.iter().filter(|n| project.asset(n).is_some());
        let best = there().find(|n| title(n) == title(name)).or_else(|| there().next());
        found.extend(best.map(|to| ((*name).to_string(), to.clone())));
    }
    editor.files.moved = (!found.is_empty()).then(|| Renames(with_folders(project, found)));
    // The lost ones stay known, until they are found or nothing names them.
    let mut known = BTreeMap::new();
    for asset in project.assets.iter().filter(|a| !a.folder) {
        if (asset.kind == AssetKind::Level || !index.uses(&asset.name).is_empty())
            && let Some(print) = index.print(&asset.name)
        {
            known.insert(asset.name.clone(), print);
        }
    }
    for (name, print) in &editor.files.known {
        // The index may not know yet that it is gone.
        let named = lost.contains(name.as_str()) || !index.uses(name).is_empty();
        if named && project.asset(name).is_none() {
            known.insert(name.clone(), *print);
        }
    }
    if known != editor.files.known {
        if let Ok(text) = serde_json::to_string(&known) {
            // Without it only what is moved while the editor runs is found.
            let _ = settings::write_file(&project.root.join(KNOWN), &text);
        }
        editor.files.known = known;
    }
}

/// Where that is kept, for what is moved while the editor is closed.
const KNOWN: &str = "target/ponko-editor/known.json";

/// Begins with a project that was just opened.
pub fn opened(editor: &mut Editor) {
    editor.files = Files::default();
    let Some(project) = &editor.project else { return };
    moving::forget_kept(project);
    let known = std::fs::read(project.root.join(KNOWN)).ok();
    let known = known.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    editor.files.known = known.unwrap_or_default();
}

/// `moved` with whole folders instead of all that is in them, where the
/// folder is gone.
fn with_folders(project: &Project, moved: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (from, to) in moved {
        let (mut a, mut b) = (from.as_str(), to.as_str());
        while title(a) == title(b) && !parent(a).is_empty() && !parent(b).is_empty() {
            let gone = project.asset(parent(a)).is_none();
            if !gone {
                break;
            }
            (a, b) = (parent(a), parent(b));
        }
        let one = (a.to_string(), b.to_string());
        if !out.contains(&one) {
            out.push(one);
        }
    }
    out
}

/// Files that could be meant by the name of a missing one, the best first.
pub fn matches(editor: &Editor, missing: &str) -> Vec<String> {
    let Some(project) = &editor.project else {
        return Vec::new();
    };
    let kind = crate::project::kind_of(missing);
    let print = editor.files.known.get(missing);
    let same = print.map_or(&[][..], |print| project.index.with_print(*print));
    let mut list: Vec<String> = same.to_vec();
    let (small, stem) = (title(missing).to_lowercase(), split(title(missing)).0.to_lowercase());
    let files = || {
        project
            .assets
            .iter()
            .filter(|a| !a.folder && crate::project::kind_of(&a.name) == kind)
    };
    let by_title = files().filter(|a| a.title().to_lowercase() == small);
    let by_stem = files().filter(|a| split(a.title()).0.to_lowercase() == stem);
    for asset in by_title.chain(by_stem) {
        if !list.contains(&asset.name) {
            list.push(asset.name.clone());
        }
    }
    list
}

fn count(places: usize) -> String {
    if places == 1 {
        "1 place".into()
    } else {
        format!("{places} places")
    }
}

/// The bar that offers to follow files something else moved.
pub fn bar(ui: &mut Ui, editor: &mut Editor) {
    let Some(moved) = editor.files.moved.clone() else {
        return;
    };
    if editor.files.asking.is_some() {
        return;
    }
    let t = theme(ui);
    let places: usize = editor.project.as_ref().map_or(0, |p| {
        let named = p
            .index
            .missing
            .iter()
            .filter(|(name, _)| moved.new_name(name).is_some());
        named.flat_map(|(_, uses)| uses).map(|u| u.times as usize).sum()
    });
    let all = if places == 1 {
        "in the 1 place".to_string()
    } else {
        format!("in all {places} places")
    };
    let text = match (moved.0.as_slice(), places) {
        ([(from, to)], 0) => format!("{from} is now {to}."),
        ([(from, to)], _) => format!("{from} is now {to}. Use it {all} that name it?"),
        (many, _) => format!(
            "{} files are somewhere else now, {} as {}. Use them {all} that name them?",
            many.len(),
            many[0].0,
            many[0].1
        ),
    };
    let mut answer = None;
    widgets::bar(ui, "moved files", |ui| {
        ui.label(widgets::icon(icons::FOLDER_OPEN).color(t.accent));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let verb = if places == 0 {
                "Go on with it"
            } else {
                "Use the new place"
            };
            if widgets::main_button(ui, "", verb).clicked() {
                answer = Some(true);
            }
            if ui.button("Not now").clicked() {
                answer = Some(false);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(text).truncate());
            });
        });
    });
    match answer {
        Some(true) => {
            editor.files.moved = None;
            follow(editor, moved);
        }
        Some(false) => {
            editor.files.moved = None;
            let index = editor.project.as_ref().map(|p| p.index.clone());
            let names = index.iter().flat_map(|i| i.missing.keys());
            let left = names.filter(|n| moved.new_name(n).is_some()).cloned();
            let left: Vec<String> = left.chain(moved.0.iter().map(|(from, _)| from.clone())).collect();
            editor.files.left.extend(left);
        }
        None => {}
    }
}

fn follow(editor: &mut Editor, moved: Renames) {
    let Some(plan) = plan(editor, What::Follow, moved) else {
        return;
    };
    let label = match plan.renames.0.as_slice() {
        [(_, to)] => format!("{to} is used now"),
        many => format!("{} files are used at their new places", many.len()),
    };
    if plan.code.is_empty() && plan.maybes().is_empty() {
        carry_out(editor, &plan, &BTreeSet::new(), label, false);
    } else {
        ask(editor, plan, "Use the files at their new places".into(), label, false);
    }
}

/// What the window ends with.
enum Answer {
    Cancel,
    Do,
    KeepBoth,
    /// Another file is to be used instead of the deleted one.
    Instead(String),
}

/// The question, over everything else.
pub fn window(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut asking) = editor.files.asking.take() else {
        return;
    };
    let t = theme::of(ctx);
    let screen = ctx.content_rect();
    let shade = Area::new(Id::unique("asking shade"))
        .order(Order::Foreground)
        .fixed_pos(screen.min);
    shade.show(ctx, |ui| {
        ui.allocate_rect(screen, Sense::click_and_drag());
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(120));
    });
    let mut answer = None;
    let width = (screen.width() - 40.0).min(560.0);
    let window = Area::new(Id::unique("asking"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO);
    let shown = window.show(ctx, |ui| {
        Frame::new()
            .fill(t.panel)
            .stroke(Stroke::new(1.0, t.active))
            .corner_radius(CornerRadius::same(space::ROUND_LARGE))
            .shadow(ui.visuals().window_shadow)
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                ui.set_width(width - 36.0);
                answer = match &mut asking {
                    Asking::Move { .. } => ask_move(ui, editor, &mut asking, screen.height() * 0.5),
                    Asking::Delete { .. } => ask_delete(ui, editor, &mut asking, screen.height() * 0.5),
                };
            });
    });
    // Nothing but a list of its own is over it.
    let list = egui::Popup::is_any_open(ctx);
    if !list {
        ctx.move_to_top(shown.response.layer_id);
    }
    let keys = !list && !ctx.text_edit_focused();
    if keys && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        answer = Some(Answer::Cancel);
    }
    if keys && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
        answer = answer.or(Some(Answer::Do));
    }
    match answer {
        None => editor.files.asking = Some(asking),
        Some(Answer::Cancel) => {}
        Some(answer) => answered(editor, asking, answer),
    }
}

fn answered(editor: &mut Editor, asking: Asking, answer: Answer) {
    match (asking, answer) {
        (
            Asking::Move {
                plan,
                ticked,
                label,
                show,
                ..
            },
            Answer::Do,
        ) => carry_out(editor, &plan, &ticked, label, show),
        (
            Asking::Move {
                plan,
                ticked,
                label,
                show,
                ..
            },
            Answer::KeepBoth,
        ) => {
            let Some(project) = &editor.project else { return };
            let free = |(from, to): &(String, String)| {
                if !plan.over.contains(to) {
                    return (from.clone(), to.clone());
                }
                let folder = project.asset(from).is_some_and(|a| a.folder);
                let (stem, ending) = if folder { (title(to), "") } else { split(title(to)) };
                (from.clone(), project.free_name(parent(to), stem, ending))
            };
            let renames = Renames(plan.renames.0.iter().map(free).collect());
            if let Some(plan) = self::plan(editor, plan.what, renames) {
                carry_out(editor, &plan, &ticked, label, show);
            }
        }
        (Asking::Delete { names, .. }, Answer::Do) => delete_now(editor, &names),
        (Asking::Delete { names, .. }, Answer::Instead(other)) => {
            let renames = names.iter().map(|name| (name.clone(), other.clone())).collect();
            use_instead(editor, Renames(renames), names);
        }
        _ => {}
    }
}

/// The names of files and how often each has something to change.
fn list_files(ui: &mut Ui, project: Option<&Project>, changes: &[Change], all: bool) {
    let t = theme(ui);
    for change in changes {
        let places = if all { change.found.len() } else { change.sure() };
        if places == 0 {
            continue;
        }
        let name = change.file.strip_prefix("assets/").unwrap_or(&change.file);
        let kind = project.map_or(change.kind, |p| p.kind(name));
        ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            ui.label(widgets::icon(kind.icon()).color(t.text_dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(places.to_string()).color(t.text_dim));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(name).truncate());
                });
            });
        });
    }
}

/// Lines of code; a click opens one.
pub fn list_code(ui: &mut Ui, editor: &mut Editor, code: &[Line]) {
    let t = theme(ui);
    for line in code {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(
                rect.expand2(Vec2::new(4.0, 0.0)),
                CornerRadius::same(space::ROUND),
                t.hover,
            );
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let font = theme::mono(size::SMALL + 0.5);
        let place = painter.text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            format!("{}:{}", line.file, line.line),
            font.clone(),
            t.accent,
        );
        let at = egui::pos2((place.right() + space::L).max(rect.left() + 150.0), rect.center().y);
        painter.text(at, Align2::LEFT_CENTER, &line.text, font, t.text_dim);
        if response.on_hover_text(format!("{}\n\nOpen it", line.text)).clicked() {
            open_code(editor, line);
        }
    }
}

/// Opens a line of code in the person's editor.
pub fn open_code(editor: &mut Editor, line: &Line) {
    let Some(file) = editor.project.as_ref().map(|p| p.root.join(&line.file)) else {
        return;
    };
    editor.open_code(&Place {
        file,
        line: line.line,
        column: 1,
    });
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::medium(size::TITLE)));
    ui.add_space(space::S);
}

fn ask_move(ui: &mut Ui, editor: &mut Editor, asking: &mut Asking, room: f32) -> Option<Answer> {
    let Asking::Move {
        plan,
        ticked,
        title: words,
        ..
    } = asking
    else {
        return None;
    };
    let t = theme(ui);
    let mut answer = None;
    heading(ui, words);
    let (places, in_files) = plan.count();
    let maybes = plan.maybes();
    ScrollArea::vertical()
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for over in &plan.over {
                let place = if parent(over).is_empty() {
                    "the top folder".to_string()
                } else {
                    format!("{}/", parent(over))
                };
                let text = format!("There is another {} in {place} already.", title(over));
                ui.label(RichText::new(format!("{}  {text}", icons::WARNING)).color(t.warn));
            }
            if places > 0 {
                let files = if in_files == 1 {
                    "1 file".to_string()
                } else {
                    format!("{in_files} files")
                };
                ui.label(RichText::new(format!("{} in {files} will be changed:", count(places))).color(t.text_dim));
                list_files(ui, editor.project.as_ref(), &plan.changes, false);
            }
            if !maybes.is_empty() {
                ui.add_space(space::M);
                let text = match plan.what {
                    What::Layer => "The layer may be meant here. Tick what is to be changed, too:",
                    _ => "The game may mean the file here. Tick what is to be changed, too:",
                };
                ui.add(Label::new(RichText::new(text).color(t.text_dim)).wrap());
                for (maybe, (text, times)) in &maybes {
                    let mut on = ticked.contains(maybe);
                    let file = maybe.0.strip_prefix("assets/").unwrap_or(&maybe.0);
                    let times = if *times > 1 {
                        format!(" ({times} times)")
                    } else {
                        String::new()
                    };
                    let label = format!("{file} · {}: \"{text}\"{times}", maybe.1);
                    if ui.checkbox(&mut on, label).changed() {
                        if on {
                            ticked.insert(maybe.clone());
                        } else {
                            ticked.remove(maybe);
                        }
                    }
                }
            }
            if !plan.code.is_empty() {
                ui.add_space(space::M);
                ui.label(RichText::new("In code, change these yourself:").color(t.text_dim));
                list_code(ui, editor, &plan.code);
            }
        });
    ui.add_space(space::L);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let verb = match plan.what {
            What::Replace => "Use it",
            What::Follow => "Use them",
            What::Move if words.starts_with("Rename") => "Rename",
            What::Layer => "Rename",
            What::Move => "Move",
        };
        if plan.over.is_empty() {
            if widgets::main_button(ui, "", verb).clicked() {
                answer = Some(Answer::Do);
            }
        } else {
            if widgets::main_button(ui, "", "Keep both")
                .on_hover_text("With a number in the name")
                .clicked()
            {
                answer = Some(Answer::KeepBoth);
            }
            let folder = |name: &String| {
                editor
                    .project
                    .as_ref()
                    .is_some_and(|p| p.asset(name).is_some_and(|a| a.folder))
            };
            if !plan.over.iter().any(folder)
                && ui
                    .button("Replace")
                    .on_hover_text("The old one goes to the trash")
                    .clicked()
            {
                answer = Some(Answer::Do);
            }
        }
        if ui.button("Cancel").clicked() {
            answer = Some(Answer::Cancel);
        }
    });
    answer
}

fn ask_delete(ui: &mut Ui, editor: &mut Editor, asking: &mut Asking, room: f32) -> Option<Answer> {
    let Asking::Delete {
        names,
        changes,
        code,
        instead,
    } = asking
    else {
        return None;
    };
    let t = theme(ui);
    let mut answer = None;
    let what = match names.as_slice() {
        [one] => title(one).to_string(),
        many => format!("{} files", many.len()),
    };
    heading(ui, &format!("Move {what} to the trash?"));
    ScrollArea::vertical()
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let still = if names.len() == 1 {
                "It is still used here:"
            } else {
                "They are still used here:"
            };
            ui.label(RichText::new(still).color(t.text_dim));
            list_files(ui, editor.project.as_ref(), changes, true);
            if !code.is_empty() {
                ui.add_space(space::S);
                list_code(ui, editor, code);
            }
        });
    // Another of the same kind in its place, or in the place of all.
    let project = editor.project.as_ref();
    let folder = |name: &String| project.is_some_and(|p| p.asset(name).is_some_and(|a| a.folder));
    let kinds: BTreeSet<AssetKind> = names.iter().filter_map(|n| Some(project?.kind(n))).collect();
    if let (Some(kind), 1, false) = (kinds.first(), kinds.len(), names.iter().any(folder)) {
        let mut others = project.map_or_else(Vec::new, |p| p.of_kind(*kind));
        others.retain(|n| !names.contains(n));
        ui.add_space(space::L);
        ui.horizontal(|ui| {
            ui.label("Use instead:");
            let shown = instead.clone().unwrap_or_else(|| "Nothing".into());
            let field = pick::head(ui, 260.0, &shown, instead.is_none());
            let list = pick::List {
                count: others.len(),
                now: others.iter().position(|n| Some(n) == instead.as_ref()),
                name: &|i| title(&others[i]).to_string(),
                about: &|i| parent(&others[i]).to_string(),
                icon: None,
            };
            if let Some(i) = pick::list(ui, &field, list) {
                *instead = Some(others[i].clone());
            }
        });
    }
    ui.add_space(space::L);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if let Some(other) = instead {
            if widgets::main_button(ui, "", "Use it instead")
                .on_hover_text("Then move it to the trash")
                .clicked()
            {
                answer = Some(Answer::Instead(other.clone()));
            }
        } else if widgets::main_button(ui, "", "Move to trash").clicked() {
            answer = Some(Answer::Do);
        }
        if ui.button("Cancel").clicked() {
            answer = Some(Answer::Cancel);
        }
    });
    answer
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::document::Entity;
    use crate::settings::{Settings, write_file};

    /// A project with fifty images in `sea`, used by files of every kind.
    fn reef(name: &str) -> Editor {
        let root = settings::folder().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&root);
        let write = |file: &str, text: &str| write_file(&root.join(file), text).unwrap();
        write("Cargo.toml", "[package]\nname = \"reef\"\n");
        write("src/main.rs", "fn main() {\n    load(\"sea/7.png\");\n}\n");
        let sprite =
            |i: usize| json!({ "entity": i, "components": { "Sprite": { "texture": format!("sea/{i}.png") } } });
        for i in 0..50 {
            write(&format!("assets/sea/{i}.png"), &format!("picture {i}"));
        }
        let all: Vec<Value> = (0..50).map(sprite).collect();
        let level = json!({ "format": "ponko-world", "version": 1, "entities": all, "mine": 1.50 });
        write("assets/levels/one.json", &level.to_string());
        let crab = json!({ "format": "ponko-prefab", "version": 1, "entities": [sprite(3)], "note": "kept" });
        write("assets/crab.json", &crab.to_string());
        write(
            "assets/maps/a.tmj",
            r#"{ "tilesets": [{ "image": "..\/sea\/4.png" }], "layers": [] }"#,
        );
        let sand = r#"{ "format": "ponko-material", "version": 1, "texture": "sea/5.png" }"#;
        write("assets/sand.json", sand);
        write(
            "assets/cook.json",
            r#"{ "assets": { "sea/*.png": { "skip": false }, "sea/6.png": {} } }"#,
        );
        let mut editor = Editor::new(&egui::Context::default(), None, Settings::default());
        editor.builds_ahead = false;
        editor.open_project(&root);
        editor.load_level("levels/one.json").unwrap();
        editor
    }

    /// All files of the project with their contents.
    fn files_of(editor: &Editor) -> BTreeMap<String, String> {
        let project = editor.project.as_ref().unwrap();
        let read = |name: &str| std::fs::read_to_string(project.file(name)).unwrap();
        let files = project.assets.iter().filter(|a| !a.folder);
        files.map(|a| (a.name.clone(), read(&a.name))).collect()
    }

    fn answer(editor: &mut Editor, answer: Answer) {
        let asking = editor.files.asking.take().expect("a question");
        answered(editor, asking, answer);
    }

    #[test]
    fn a_folder_that_is_used_everywhere_moves_as_one_step() {
        let mut editor = reef("moved_folder");
        // Something unsaved stays so.
        let level = editor.level_mut().unwrap();
        let more = Entity::new(json!({ "Sprite": { "texture": "sea/9.png" } }));
        level.doc.edit("Add", |tx| tx.spawn(more));
        let before = files_of(&editor);
        move_into(&mut editor, &["sea".into()], "maps");
        let Some(Asking::Move { plan, .. }) = &editor.files.asking else {
            panic!("no question")
        };
        assert_eq!((plan.count(), plan.code.len(), plan.code[0].line), ((56, 5), 1, 2));
        answer(&mut editor, Answer::Do);

        let after = files_of(&editor);
        assert!(after.contains_key("maps/sea/49.png") && !after.contains_key("sea/49.png"));
        for (file, new) in [
            ("levels/one.json", "\"maps/sea/49.png\""),
            ("levels/one.json", "\"mine\":1.5"),
            ("crab.json", "\"maps/sea/3.png\""),
            ("maps/a.tmj", "\"sea/4.png\""),
            ("sand.json", "\"maps/sea/5.png\""),
            ("cook.json", "\"maps/sea/*.png\""),
            ("cook.json", "\"maps/sea/6.png\""),
        ] {
            assert!(after[file].contains(new), "{file}: {}", after[file]);
        }
        let level = editor.level().unwrap();
        assert!(level.doc.is_dirty() && level.doc.text().contains("maps/sea/9.png"));
        assert!(!level.doc.text().contains("\"sea/"));
        let saved = after["levels/one.json"].matches("maps/sea/9.png").count();
        assert_eq!(saved, 1, "what is unsaved stays so");

        // Used by its new name since: goes back with it.
        let project = editor.project.as_ref().unwrap();
        write_file(
            &project.file("new.json"),
            &before["crab.json"].replace("sea/", "maps/sea/"),
        )
        .unwrap();
        editor.project.as_mut().unwrap().rescan();
        assert!(is_last(&editor, false));
        undo(&mut editor, false);
        let mut back = files_of(&editor);
        assert_eq!(back.remove("new.json").as_ref(), before.get("crab.json"));
        assert_eq!(back, before);
        assert!(!editor.project.as_ref().unwrap().file("maps/sea").exists());
        assert!(editor.level().unwrap().doc.text().contains("\"sea/9.png\""));

        undo(&mut editor, true);
        let mut again = files_of(&editor);
        again.remove("new.json");
        assert_eq!(again, after);
        assert!(editor.save("levels/one.json"), "it knows its file");
    }

    #[test]
    fn nothing_changes_if_one_file_is_locked() {
        let mut editor = reef("locked_file");
        let before = files_of(&editor);
        let file = editor.project.as_ref().unwrap().file("sand.json");
        let lock = |on: bool| {
            let mut about = file.metadata().unwrap().permissions();
            about.set_readonly(on);
            std::fs::set_permissions(&file, about).unwrap();
        };
        lock(true);
        files::rename(&mut editor, "sea", "lake").unwrap();
        answer(&mut editor, Answer::Do);
        lock(false);
        assert_eq!(files_of(&editor), before);
        assert!(editor.toasts[0].text.contains("sand.json"), "{}", editor.toasts[0].text);
        assert!(!can_undo(&editor));
    }

    #[test]
    fn a_used_file_is_deleted_only_after_saying_so_and_can_be_replaced() {
        let mut editor = reef("deleted_file");
        let before = files_of(&editor);
        delete(&mut editor, vec!["sea/5.png".into()]);
        let Some(Asking::Delete { changes, .. }) = &editor.files.asking else {
            panic!("no question")
        };
        let files: Vec<&str> = changes.iter().map(|c| c.file.as_str()).collect();
        assert_eq!(files, ["assets/levels/one.json", "assets/sand.json"]);
        answer(&mut editor, Answer::Instead("sea/8.png".into()));
        let after = files_of(&editor);
        assert!(!after.contains_key("sea/5.png") && after["sand.json"].contains("sea/8.png"));
        undo(&mut editor, false);
        assert_eq!(files_of(&editor), before);
    }

    /// Waits until the project was looked through again.
    fn look_through(editor: &mut Editor, until: impl Fn(&Editor) -> bool) {
        for _ in 0..1000 {
            editor.update();
            if editor.project.as_ref().unwrap().index.ready && until(editor) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the index doesn't come");
    }

    #[test]
    fn deleting_a_file_again_closes_it_again() {
        let mut editor = reef("deleted_again");
        editor.load_level("crab.json").unwrap();
        delete(&mut editor, vec!["crab.json".into()]);
        assert!(editor.level_named("crab.json").is_none(), "its file is gone");
        undo(&mut editor, false);
        editor.load_level("crab.json").unwrap();
        undo(&mut editor, true);
        assert!(
            editor.level_named("crab.json").is_none(),
            "nothing says saved without a file"
        );

        // What isn't saved is only here.
        undo(&mut editor, false);
        editor.load_level("crab.json").unwrap();
        let level = editor.level_mut().unwrap();
        level.doc.edit("Add", |tx| tx.spawn(Entity::new(json!({}))));
        undo(&mut editor, true);
        assert!(editor.level_named("crab.json").is_some());
    }

    #[test]
    fn files_moved_by_another_program_are_found_again() {
        let mut editor = reef("moved_outside");
        look_through(&mut editor, |e| !e.files.known.is_empty());
        let project = editor.project.as_ref().unwrap();
        let (from, to) = (project.file("sea"), project.file("lake"));
        std::fs::rename(&from, &to).unwrap();
        std::fs::rename(project.file("levels/one.json"), project.file("levels/two.json")).unwrap();
        editor.project.as_mut().unwrap().rescan();
        look_through(&mut editor, |e| e.files.moved.as_ref().is_some_and(|m| m.0.len() == 2));
        let moved = editor.files.moved.take().unwrap();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            moved.0,
            [pair("levels/one.json", "levels/two.json"), pair("sea", "lake")]
        );
        follow(&mut editor, moved);
        answer(&mut editor, Answer::Do);
        let after = files_of(&editor);
        for file in ["levels/two.json", "crab.json", "sand.json", "maps/a.tmj", "cook.json"] {
            assert!(after[file].contains("lake"), "{file}: {}", after[file]);
        }
        assert_eq!(editor.level().unwrap().name, "levels/two.json");
        assert!(editor.save("levels/two.json"));
        assert!(!to.with_file_name("sea").exists() && !after.contains_key("levels/one.json"));
    }

    #[test]
    fn a_collision_layer_is_renamed_wherever_something_is_on_it() {
        let root = settings::folder().unwrap().join("renamed_layer");
        let _ = std::fs::remove_dir_all(&root);
        let write = |file: &str, text: &str| write_file(&root.join(file), text).unwrap();
        write("Cargo.toml", "[package]\nname = \"reef\"\n");
        let code = "fn main() {\n    say(\"crab\");\n    let near = QueryFilter::default().layers([\"crab\"]);\n}\n";
        write("src/main.rs", code);
        let project = json!({
            "title": "crab", "physics": { "layers": ["crab", "wall"], "apart": [["crab", "wall"]] },
        });
        write(
            "assets/project.json",
            &ponko::project::file_text(project.as_object().unwrap()),
        );
        let on = |layer: &str| {
            json!({ "entity": 1, "components": {
                "Name": "crab", "Collider": { "shape": { "Ball": { "radius": 4.0 } }, "layer": layer },
            } })
        };
        let level = |layer: &str| json!({ "format": "ponko-world", "version": 1, "entities": [on(layer)] });
        write("assets/levels/one.json", &level("crab").to_string());
        let mut editor = Editor::new(&egui::Context::default(), None, Settings::default());
        editor.builds_ahead = false;
        editor.open_project(&root);
        // The names are known without the game having run.
        let schema = editor
            .catalog
            .get("Collider")
            .unwrap()
            .schema
            .clone()
            .unwrap()
            .to_string();
        assert!(schema.contains(r#"["crab","wall","default"]"#), "{schema}");
        assert!(editor.catalog.touches_nothing(&json!("wall")).is_none());

        let before = files_of(&editor);
        rename_layer(&mut editor, "crab", "enemy");
        let Some(Asking::Move { plan, .. }) = &editor.files.asking else {
            panic!("no question")
        };
        assert_eq!((plan.code.len(), plan.code[0].line), (1, 3), "the line about layers");
        answer(&mut editor, Answer::Do);
        let after = files_of(&editor);
        let now: Value = serde_json::from_str(&after["project.json"]).unwrap();
        assert_eq!(
            now["physics"],
            json!({ "layers": ["enemy", "wall"], "apart": [["enemy", "wall"]] })
        );
        assert_eq!(now["title"], "crab");
        let one: Value = serde_json::from_str(&after["levels/one.json"]).unwrap();
        assert_eq!(one, level("enemy"));
        assert_eq!(std::fs::read_to_string(root.join("src/main.rs")).unwrap(), code);
        undo(&mut editor, false);
        assert_eq!(files_of(&editor), before);
    }
}
