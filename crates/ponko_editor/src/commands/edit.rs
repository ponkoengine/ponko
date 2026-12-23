//! The Edit menu.

use eframe::egui::{Key, Modifiers};

use super::{COMMAND_SHIFT, Command, Menu};
use crate::editor::Editor;
use crate::tools::arrange;
use crate::{entities, icons};

pub fn has_selection(editor: &Editor) -> bool {
    editor.level().is_some_and(|l| !l.selection.is_empty())
}

inventory::submit! {
    Command::new("edit.undo", "Undo", icons::ARROW_COUNTER_CLOCKWISE, |editor| {
        if let Some(level) = editor.level_mut() {
            let touched = level.doc.undo();
            level.select_touched(touched);
        }
    })
    .menu(Menu::Edit, 0)
    .keys(Modifiers::COMMAND, Key::Z)
    .when(|editor| editor.level().is_some_and(|l| l.doc.undo_label().is_some()))
}

inventory::submit! {
    Command::new("edit.redo", "Redo", icons::ARROW_CLOCKWISE, |editor| {
        if let Some(level) = editor.level_mut() {
            let touched = level.doc.redo();
            level.select_touched(touched);
        }
    })
    .menu(Menu::Edit, 1)
    .keys(COMMAND_SHIFT, Key::Z)
    .when(|editor| editor.level().is_some_and(|l| l.doc.redo_label().is_some()))
}

inventory::submit! {
    Command::new("edit.cut", "Cut", icons::SCISSORS, |editor| {
        copy(editor);
        if let Some(level) = editor.level_mut() {
            entities::delete(level);
        }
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
        let (level, catalog) = editor.level_and_catalog();
        if let (Some(level), Some(text)) = (level, text) {
            entities::paste(level, catalog, &text);
        }
    })
    .menu(Menu::Edit, 22)
    .keys(Modifiers::COMMAND, Key::V)
    .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("edit.duplicate", "Duplicate", icons::COPY_SIMPLE, |editor| {
        if let (Some(level), catalog) = editor.level_and_catalog() {
            entities::duplicate(level, catalog);
        }
    })
    .menu(Menu::Edit, 23)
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
    Command::new("edit.delete", "Delete", icons::TRASH, |editor| {
        if let Some(level) = editor.level_mut() {
            entities::delete(level);
        }
    })
    .menu(Menu::Edit, 25)
    .keys(Modifiers::NONE, Key::Delete)
    .when(has_selection)
}

// The key above Return on a Mac's keyboard.
inventory::submit! {
    Command::new("edit.delete_back", "Delete", icons::TRASH, |editor| editor.run("edit.delete"))
        .keys(Modifiers::NONE, Key::Backspace)
        .when(has_selection)
}

inventory::submit! {
    Command::new("edit.select_all", "Select All", icons::SELECTION, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.doc.ids().to_vec();
            level.selection.set(ids);
        }
    })
    .menu(Menu::Edit, 40)
    .keys(Modifiers::COMMAND, Key::A)
    .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("edit.select_none", "Select Nothing", icons::CIRCLE_DASHED, |editor| {
        if let Some(level) = editor.level_mut() {
            level.selection.clear();
        }
    })
    .menu(Menu::Edit, 41)
    .keys(Modifiers::NONE, Key::Escape)
    .when(has_selection)
}

fn copy(editor: &mut Editor) {
    if let Some(text) = editor.level().and_then(entities::copy) {
        editor.ctx.copy_text(text.clone());
        editor.copied = Some(text);
    }
}
