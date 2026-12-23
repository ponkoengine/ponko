//! The File menu: projects and levels.

use eframe::egui::{Key, Modifiers};

use super::{COMMAND_SHIFT, Command, Menu};
use crate::editor::{Editor, Leaving, Request};
use crate::icons;

fn has_project(editor: &Editor) -> bool {
    editor.project.is_some()
}

fn has_level(editor: &Editor) -> bool {
    editor.level().is_some()
}

inventory::submit! {
    Command::new("project.new", "New Project…", icons::FOLDER_PLUS, |editor| {
        editor.leave(Leaving::NewProject);
    })
    .menu(Menu::File, 0)
}

inventory::submit! {
    Command::new("project.open", "Open Project…", icons::FOLDER_OPEN, |editor| {
        editor.pick_project();
    })
    .menu(Menu::File, 1)
    .keys(COMMAND_SHIFT, Key::O)
}

inventory::submit! {
    Command::new("project.close", "Close Project", icons::HOUSE, |editor| editor.leave(Leaving::Project))
        .menu(Menu::File, 2)
        .when(has_project)
}

inventory::submit! {
    Command::new("level.new", "New Level", icons::FILE_PLUS, |editor| editor.new_level("levels"))
        .menu(Menu::File, 20)
        .keys(Modifiers::COMMAND, Key::N)
        .when(has_project)
}

inventory::submit! {
    Command::new("level.open", "Open…", icons::MAGNIFYING_GLASS, |editor| {
        editor.palette = Some(crate::palette::Palette::assets());
    })
    .menu(Menu::File, 21)
    .keys(Modifiers::COMMAND, Key::O)
    .when(has_project)
}

inventory::submit! {
    Command::new("files.drawer", "Files over the View", icons::FOLDER_OPEN, |editor| editor.drawer = !editor.drawer)
        .menu(Menu::View, 4)
        .keys(Modifiers::CTRL, Key::Space)
        .when(has_project)
}

inventory::submit! {
    Command::new("level.save", "Save", icons::FLOPPY_DISK, |editor| {
        if let Some(name) = editor.level().map(|l| l.name.clone()) {
            editor.save(&name);
        }
    })
    .menu(Menu::File, 40)
    .keys(Modifiers::COMMAND, Key::S)
    .when(has_level)
}

inventory::submit! {
    Command::new("level.save_all", "Save All", icons::FLOPPY_DISK, |editor| {
        editor.save_all();
    })
    .menu(Menu::File, 41)
    .keys(COMMAND_SHIFT, Key::S)
    .when(|editor| editor.levels().any(|l| l.doc.is_dirty()))
}

inventory::submit! {
    Command::new("level.close", "Close Level", icons::X, |editor| {
        if let Some(name) = editor.level().map(|l| l.name.clone()) {
            editor.leave(Leaving::Level(name));
        }
    })
    .menu(Menu::File, 60)
    .keys(Modifiers::COMMAND, Key::W)
    .when(has_level)
}

inventory::submit! {
    Command::new("project.reveal", "Show Project Folder", icons::ARROW_SQUARE_OUT, |editor| {
        if let Some(root) = editor.project.as_ref().map(|p| p.root.clone()) {
            editor.request(Request::Reveal(root));
        }
    })
    .menu(Menu::File, 80)
    .when(has_project)
}

inventory::submit! {
    Command::new("help.guide", "Guide", icons::BOOK_OPEN, |editor| {
        editor.open_url("https://ponko.dev/guide/");
    })
    .menu(Menu::Help, 0)
}

inventory::submit! {
    Command::new("help.report", "Report a Problem", icons::BUG, |editor| {
        editor.open_url("https://github.com/ponkoengine/ponko/issues/new");
    })
    .menu(Menu::Help, 1)
}
