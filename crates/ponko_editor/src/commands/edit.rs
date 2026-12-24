//! The Edit menu.

use eframe::egui::{Key, Modifiers};

use super::{COMMAND_SHIFT, Command, Menu, prefab};
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::painter::takes;
use crate::tools::arrange;
use crate::{entities, icons, overrides, rearrange, similar};

pub fn has_selection(editor: &Editor) -> bool {
    editor.level().is_some_and(|l| !l.selection.is_empty())
}

inventory::submit! {
    Command::new("edit.undo", "Undo", icons::ARROW_COUNTER_CLOCKWISE, |editor| {
        if rearrange::is_last(editor, false) {
            rearrange::undo(editor, false);
        } else if let Some(sheet) = editor.sheets.front() {
            sheet.undo();
        } else if let Some(level) = editor.level_mut() {
            let touched = level.doc.undo();
            level.select_touched(touched);
        }
    })
    .menu(Menu::Edit, 0)
    .keys(Modifiers::COMMAND, Key::Z)
    .when(|editor| {
        let level = || editor.level().is_some_and(|l| l.doc.undo_label().is_some());
        let sheet = editor.sheets.in_front().map(|s| s.undo_label().is_some());
        rearrange::is_last(editor, false) || sheet.unwrap_or_else(level)
    })
}

inventory::submit! {
    Command::new("edit.redo", "Redo", icons::ARROW_CLOCKWISE, |editor| {
        if rearrange::is_last(editor, true) {
            rearrange::undo(editor, true);
        } else if let Some(sheet) = editor.sheets.front() {
            sheet.redo();
        } else if let Some(level) = editor.level_mut() {
            let touched = level.doc.redo();
            level.select_touched(touched);
        }
    })
    .menu(Menu::Edit, 1)
    .keys(COMMAND_SHIFT, Key::Z)
    .when(|editor| {
        let level = || editor.level().is_some_and(|l| l.doc.redo_label().is_some());
        let sheet = editor.sheets.in_front().map(|s| s.redo_label().is_some());
        rearrange::is_last(editor, true) || sheet.unwrap_or_else(level)
    })
}

fn paste(editor: &mut Editor, text: Option<String>, parent: Option<u64>) {
    let (Some(level), catalog) = editor.level_and_catalog() else {
        return;
    };
    let Some(text) = text else { return };
    if let Some(why) = overrides::refuses(level, &text) {
        editor.toast(Weight::Warn, why);
        return;
    }
    entities::paste(level, catalog, &text, parent);
}

inventory::submit! {
    Command::new("edit.cut", "Cut", icons::SCISSORS, |editor| {
        if takes(editor, Key::X) {
            return;
        }
        copy(editor);
        delete(editor);
    })
    .menu(Menu::Edit, 20)
    .keys(Modifiers::COMMAND, Key::X)
    .when(has_selection)
}

inventory::submit! {
    Command::new("edit.copy", "Copy", icons::COPY, copy)
        .menu(Menu::Edit, 21)
        .keys(Modifiers::COMMAND, Key::C)
        .when(has_selection)
}

inventory::submit! {
    Command::new("edit.paste", "Paste", icons::CLIPBOARD, |editor| {
        let text = editor.paste_text.take().or_else(|| editor.copied.clone());
        if takes(editor, Key::V) {
            return;
        }
        paste(editor, text, None);
    })
    .menu(Menu::Edit, 22)
    .keys(Modifiers::COMMAND, Key::V)
    .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("edit.paste_child", "Paste as Child", icons::TREE_STRUCTURE, |editor| {
        let parent = editor.level().and_then(|l| l.selection.primary());
        paste(editor, editor.copied.clone().filter(|_| parent.is_some()), parent);
    })
    .menu(Menu::Edit, 23)
    .keys(COMMAND_SHIFT, Key::V)
    .when(|editor| has_selection(editor) && editor.copied.is_some())
}

inventory::submit! {
    Command::new("edit.duplicate", "Duplicate", icons::COPY_SIMPLE, |editor| {
        if let (Some(level), catalog) = editor.level_and_catalog() {
            entities::duplicate(level, catalog);
        }
    })
    .menu(Menu::Edit, 24)
    .keys(Modifiers::COMMAND, Key::D)
    .when(has_selection)
}

inventory::submit! {
    Command::new("edit.repeat_copy", "Copy Once More", icons::COPY, |editor| {
        if let (Some(level), catalog) = editor.level_and_catalog() {
            arrange::copy_again(level, catalog);
        }
    })
    .menu(Menu::Edit, 24)
    .keys(Modifiers::SHIFT, Key::D)
    .when(|editor| has_selection(editor) && editor.level().is_some_and(|l| l.again.is_some()))
}

inventory::submit! {
    Command::new("edit.delete", "Delete", icons::TRASH, delete)
        .menu(Menu::Edit, 25)
        .keys(Modifiers::NONE, Key::Delete)
        .when(|editor| has_selection(editor) || editor.level().is_some_and(|l| l.selection.folder().is_some()))
}

// The key above Return on a Mac's keyboard.
inventory::submit! {
    Command::new("edit.delete_back", "Delete", icons::TRASH, |editor| editor.run("edit.delete"))
        .keys(Modifiers::NONE, Key::Backspace)
        .when(has_selection)
}

inventory::submit! {
    Command::new("edit.select_all", "Select All", icons::SELECTION, |editor| {
        if takes(editor, Key::A) {
            return;
        }
        // Over the hierarchy, all that is found there.
        let found = editor.found.clone();
        if let Some(level) = editor.level_mut() {
            level.selection.set(found.unwrap_or_else(|| level.doc.ids().to_vec()));
        }
    })
    .menu(Menu::Edit, 40)
    .keys(Modifiers::COMMAND, Key::A)
    .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("edit.find", "Find in the Level", icons::MAGNIFYING_GLASS, |editor| {
        editor.request(Request::Panel("hierarchy"));
        editor.finding = true;
    })
    .menu(Menu::Edit, 39)
    .keys(Modifiers::COMMAND, Key::F)
    .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("edit.select_similar", "Select Similar", icons::SELECTION_ALL, similar::select)
        .menu(Menu::Edit, 42)
        .keys(COMMAND_SHIFT, Key::L)
        .when(has_selection)
}

inventory::submit! {
    Command::new("edit.select_none", "Select Nothing", icons::CIRCLE_DASHED, |editor| {
        if let Some(level) = editor.level_mut() {
            level.selection.clear();
        }
    })
    .menu(Menu::Edit, 41)
    .keys(Modifiers::NONE, Key::Escape)
    // In a prefab it leads back to the level.
    .when(|editor| has_selection(editor) && !prefab::is_within(editor))
}

fn delete(editor: &mut Editor) {
    if takes(editor, Key::Delete) {
        return;
    }
    // The point of a polygon that was clicked, not what it is of.
    if crate::level_view::remove_point(editor) {
        return;
    }
    let more = editor.level_mut().and_then(entities::delete);
    if let Some(more) = more {
        editor.toast(Weight::Info, more);
    }
}

fn copy(editor: &mut Editor) {
    if takes(editor, Key::C) {
        return;
    }
    if let Some(text) = editor.level().and_then(entities::copy) {
        editor.ctx.copy_text(text.clone());
        editor.copied = Some(text);
    }
}
