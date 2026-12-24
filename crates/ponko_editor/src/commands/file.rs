//! The File menu: projects and levels.

use eframe::egui::{Key, Modifiers};
use serde_json::Value;

use super::{COMMAND_SHIFT, Command, Menu};
use crate::editor::{Editor, Leaving, Request};
use crate::{icons, rearrange};

fn has_project(editor: &Editor) -> bool {
    editor.project.is_some()
}

fn has_level(editor: &Editor) -> bool {
    editor.level().is_some()
}

inventory::submit! {
    Command::new("settings.open", "Settings…", icons::GEAR, |editor| editor.request(Request::Panel("settings")))
        .menu(Menu::Edit, 100)
        .keys(Modifiers::COMMAND, Key::Comma)
        .when(|editor| editor.project.is_some())
}

inventory::submit! {
    Command::new("help.keys", "Keys of This Tool", icons::KEYBOARD, |editor| editor.shows_keys = !editor.shows_keys)
        .menu(Menu::Help, 2)
        .keys(Modifiers::NONE, Key::Questionmark)
        .when(|editor| editor.level().is_some())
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
    Command::new("project.settings", "Project Settings…", icons::GEAR, crate::editors::project::open)
        .menu(Menu::File, 30)
        .keys(Modifiers::COMMAND.plus(Modifiers::ALT), Key::Comma)
        .when(has_project)
}

inventory::submit! {
    Command::new("project.controls", "Controls…", icons::KEYBOARD, crate::editors::controls::open)
        .menu(Menu::File, 31)
        .when(has_project)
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
        editor.save_front();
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
        if let Some(name) = editor.level().map(|l| editor.tab_of(&l.name)) {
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
    Command::new("project.check", "Check Project", icons::CHECK_CIRCLE, |editor| {
        editor.request(Request::Panel("check"));
    })
    .menu(Menu::File, 81)
    .when(has_project)
}

inventory::submit! {
    Command::new("files.uses", "Find Uses", icons::LINK, |editor| {
        if let Some(name) = shown_file(editor) {
            editor.files.uses_of = Some(name);
        }
        editor.request(Request::Panel("uses"));
    })
    .menu(Menu::Edit, 62)
    .keys(Modifiers::ALT, Key::F12)
    .when(has_project)
}

inventory::submit! {
    Command::new("files.undo", "Undo the Last Change of Files", icons::ARROW_COUNTER_CLOCKWISE, |editor| {
        rearrange::undo(editor, false);
    })
    .when(rearrange::can_undo)
}

inventory::submit! {
    Command::new("files.redo", "Redo the Last Change of Files", icons::ARROW_CLOCKWISE, |editor| {
        rearrange::undo(editor, true);
    })
    .when(rearrange::can_redo)
}

/// The file that the selected entity is made of or shows.
fn shown_file(editor: &Editor) -> Option<String> {
    fn first(value: &Value, is_file: &dyn Fn(&str) -> bool) -> Option<String> {
        match value {
            Value::String(text) => is_file(text).then(|| text.clone()),
            Value::Array(list) => list.iter().find_map(|value| first(value, is_file)),
            Value::Object(map) => map.values().find_map(|value| first(value, is_file)),
            _ => None,
        }
    }
    let (level, project) = (editor.level()?, editor.project.as_ref()?);
    let entity = level.doc.entity(level.selection.primary()?)?;
    let is_file = |name: &str| project.asset(name).is_some_and(|a| !a.folder);
    let shown = || entity.components.values().find_map(|value| first(value, &is_file));
    entity.prefab().map(str::to_string).or_else(shown)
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
