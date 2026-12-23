//! What can be done with prefabs and their instances.

use eframe::egui::{Key, Modifiers};

use super::{Command, Menu};
use crate::document::Id;
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::palette::Palette;
use crate::{entities, icons, inside, overrides};

/// Those of the selected that are made from a prefab.
fn instances(editor: &Editor) -> Vec<Id> {
    let Some(level) = editor.level() else { return Vec::new() };
    let is = |id: &Id| level.doc.entity(*id).is_some_and(|e| e.prefab().is_some());
    level.selection.ids().iter().copied().filter(is).collect()
}

/// Whether a prefab is edited where one of its instances stands.
pub fn is_within(editor: &Editor) -> bool {
    editor.level().is_some_and(|l| l.within.is_some())
}

fn has_instance(editor: &Editor) -> bool {
    !instances(editor).is_empty()
}

/// The prefab of the instance selected last.
fn chosen(editor: &Editor) -> Option<(Id, String)> {
    let id = *instances(editor).last()?;
    let file = editor.level()?.doc.entity(id)?.prefab()?.to_string();
    Some((id, file))
}

fn say(editor: &mut Editor, done: Result<(), String>) {
    if let Err(why) = done {
        editor.toast(Weight::Warn, why);
    }
}

inventory::submit! {
    Command::new("prefab.make", "Make a Prefab", icons::PACKAGE, make)
        .menu(Menu::Entity, 80)
        .keys(Modifiers::COMMAND.plus(Modifiers::ALT), Key::P)
        .when(super::edit::has_selection)
}

inventory::submit! {
    Command::new("prefab.edit", "Edit Prefab Here", icons::PENCIL_SIMPLE, |editor| {
        if let Some((id, _)) = chosen(editor) {
            inside::enter(editor, id, None);
        }
    })
    .menu(Menu::Entity, 81)
    .keys(Modifiers::NONE, Key::P)
    .when(has_instance)
}

inventory::submit! {
    Command::new("prefab.open", "Open Prefab in a Tab", icons::ARROW_SQUARE_OUT, |editor| {
        if let Some((_, file)) = chosen(editor) {
            editor.request(Request::Open(file));
        }
    })
    .menu(Menu::Entity, 82)
    .when(has_instance)
}

inventory::submit! {
    Command::new("prefab.back", "Back from the Prefab", icons::ARROW_LEFT, inside::back)
        .menu(Menu::Entity, 83)
        .keys(Modifiers::NONE, Key::Escape)
        .when(is_within)
}

inventory::submit! {
    Command::new("prefab.swap", "Use Another Prefab…", icons::SHUFFLE, |editor| {
        let ids = instances(editor);
        editor.palette = Some(Palette::prefabs().to(ids));
    })
    .menu(Menu::Entity, 84)
    .when(has_instance)
}

inventory::submit! {
    Command::new("prefab.variant", "Make a Variant", icons::STACK, |editor| {
        let Some((id, _)) = chosen(editor) else { return };
        let (Some(level), Some(project)) = (editor.level(), &editor.project) else { return };
        let file = overrides::free_file(project, &level.doc.label(id));
        let Some(level) = editor.level_mut() else { return };
        let done = overrides::make_variant(level, id, &file);
        if done.is_ok() {
            editor.toast(Weight::Info, format!("{file} is a variant: what it doesn't change follows its prefab."));
        }
        say(editor, done);
    })
    .menu(Menu::Entity, 85)
    .when(|editor| instances(editor).len() == 1)
}

inventory::submit! {
    Command::new("prefab.unpack", "Unpack", icons::BOUNDING_BOX, |editor| unpack(editor, false))
        .menu(Menu::Entity, 86)
        .when(has_instance)
}

inventory::submit! {
    Command::new("prefab.unpack_all", "Unpack with Those Inside", icons::SHAPES, |editor| unpack(editor, true))
        .menu(Menu::Entity, 87)
        .when(has_instance)
}

/// Makes a prefab of the selected entity and what hangs off it, in a file of
/// its name.
pub fn make(editor: &mut Editor) {
    let (Some(level), Some(project)) = (editor.level(), &editor.project) else {
        return;
    };
    let tops = entities::topmost(&level.doc, level.selection.ids());
    let [id] = tops[..] else {
        let text = "A prefab hangs together: group these first, then make the group a prefab.";
        editor.toast(Weight::Info, text);
        return;
    };
    if level.doc.is_prefab() && level.doc.root() == Some(id) {
        editor.toast(Weight::Info, "This is the prefab already.");
        return;
    }
    let file = overrides::free_file(project, &level.doc.label(id));
    let (Some(level), catalog) = editor.level_and_catalog() else {
        return;
    };
    let done = overrides::make(level, catalog, id, &file);
    if done.is_ok() {
        level.selection.set([id]);
        editor.toast(Weight::Info, format!("Made {file}"));
    }
    say(editor, done);
}

fn unpack(editor: &mut Editor, all: bool) {
    let ids = instances(editor);
    let (Some(level), catalog) = editor.level_and_catalog() else {
        return;
    };
    let done = overrides::unpack(level, catalog, &ids, all);
    say(editor, done);
}

/// Has `ids` be instances of prefab `file`; all that miss the same file as
/// one of them, too.
pub fn swap(editor: &mut Editor, ids: &[Id], file: &str) {
    let Some(level) = editor.level_mut() else { return };
    let mut ids = ids.to_vec();
    let lost = ids.iter().find_map(|&id| level.stage_now()?.missing_of(id));
    if let Some(lost) = lost {
        let doc = &level.doc;
        let same = doc
            .ids()
            .iter()
            .copied()
            .filter(|&id| doc.entity(id).is_some_and(|e| e.prefab() == Some(lost)));
        let same: Vec<Id> = same.filter(|id| !ids.contains(id)).collect();
        ids.extend(same);
    }
    let done = overrides::swap(level, &ids, file);
    say(editor, done);
}
