//! The Entity menu.

use eframe::egui::{Key, Modifiers};

use super::edit::has_selection;
use super::{COMMAND_SHIFT, Command, Menu};
use crate::arrange;
use crate::editor::Editor;
use crate::entities;
use crate::folders::Item;
use crate::icons;
use crate::palette::Palette;

inventory::submit! {
    Command::new("entity.add", "Add Entity…", icons::PLUS, |editor| editor.palette = Some(Palette::entities()))
        .menu(Menu::Entity, 0)
        .keys(Modifiers::SHIFT, Key::A)
        .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("entity.child", "Add Empty Child", icons::TREE_STRUCTURE, |editor| {
        if let Some(level) = editor.level_mut() {
            editor.renaming = arrange::add_child(level).map(Item::Entity);
        }
    })
    .menu(Menu::Entity, 1)
    .keys(COMMAND_SHIFT, Key::N)
    .when(|editor| editor.level().is_some_and(|l| l.selection.primary().is_some_and(|id| {
        l.doc.entity(id).is_some_and(|e| e.has("Transform2D") || e.has("Transform3D"))
    })))
}

inventory::submit! {
    Command::new("entity.add_component", "Add Component…", icons::PUZZLE_PIECE, |editor| {
        editor.palette = Some(Palette::components());
    })
    .menu(Menu::Entity, 2)
    .keys(COMMAND_SHIFT, Key::A)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.rename", "Rename", icons::PENCIL_SIMPLE, |editor| {
        editor.renaming = editor.level().and_then(|l| {
            let folder = l.selection.folder().map(Item::Folder);
            folder.or_else(|| l.selection.primary().map(Item::Entity))
        });
    })
    .menu(Menu::Entity, 20)
    .keys(Modifiers::NONE, Key::F2)
    .when(|editor| editor.level().is_some_and(|l| !l.selection.is_empty() || l.selection.folder().is_some()))
}

inventory::submit! {
    Command::new("entity.group", "Group", icons::BOUNDING_BOX, |editor| {
        if let Some(level) = editor.level_mut() {
            arrange::group(level);
        }
    })
    .menu(Menu::Entity, 21)
    .keys(Modifiers::COMMAND, Key::G)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.ungroup", "Ungroup", icons::SELECTION, |editor| {
        if let Some(level) = editor.level_mut() {
            arrange::ungroup(level);
        }
    })
    .menu(Menu::Entity, 22)
    .keys(COMMAND_SHIFT, Key::G)
    .when(|editor| editor.level().is_some_and(arrange::can_ungroup))
}

inventory::submit! {
    Command::new("entity.folder", "New Folder", icons::FOLDER_PLUS, |editor| {
        if let Some(level) = editor.level_mut() {
            editor.renaming = Some(Item::Folder(arrange::new_folder(level)));
        }
    })
    .menu(Menu::Entity, 23)
    .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("entity.attach", "Attach to Last Selected", icons::LINK, |editor| {
        if let Some(level) = editor.level_mut()
            && let [ids @ .., parent] = level.selection.ids()
        {
            let (ids, parent) = (ids.to_vec(), *parent);
            arrange::set_parent(level, &ids, Some(parent));
        }
    })
    .menu(Menu::Entity, 24)
    .when(|editor| editor.level().is_some_and(|l| l.selection.len() > 1))
}

inventory::submit! {
    Command::new("entity.detach", "Detach from Parent", icons::LINK_BREAK, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.selection.ids().to_vec();
            arrange::set_parent(level, &ids, None);
        }
    })
    .menu(Menu::Entity, 25)
    .when(|editor| {
        editor.level().is_some_and(|l| {
            let attached = |id: &u64| l.doc.entity(*id).is_some_and(|e| e.parent().is_some());
            l.selection.ids().iter().any(attached)
        })
    })
}

inventory::submit! {
    Command::new("entity.hide", "Hide or Show in the View", icons::EYE_SLASH, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.selection.ids().to_vec();
            let hide = ids.iter().any(|id| !level.hidden.contains(id));
            level.hide(&ids, hide);
        }
    })
    .menu(Menu::Entity, 40)
    .keys(Modifiers::NONE, Key::H)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.only", "Show Only This in the View", icons::EYE, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.selection.ids().to_vec();
            level.show_only(&ids);
        }
    })
    .menu(Menu::Entity, 41)
    .keys(Modifiers::ALT, Key::H)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.lock", "Lock or Unlock", icons::LOCK, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.selection.ids().to_vec();
            let lock = ids.iter().any(|id| !level.locked.contains(id));
            level.lock(&ids, lock);
        }
    })
    .menu(Menu::Entity, 42)
    .keys(Modifiers::NONE, Key::L)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.disabled", "Switch Off or On in the Game", icons::POWER, |editor| switch(editor, "Disabled"))
        .menu(Menu::Entity, 60)
        .when(has_selection)
}

inventory::submit! {
    Command::new("entity.hidden", "Hide or Show in the Game", icons::GAME_CONTROLLER, |editor| switch(editor, "Hidden"))
        .menu(Menu::Entity, 61)
        .when(has_selection)
}

/// Sets `component` of the selected entities, or takes it from all if all
/// have it.
fn switch(editor: &mut Editor, component: &str) {
    if let Some(level) = editor.level_mut() {
        let ids = level.selection.ids().to_vec();
        let off = ids.iter().any(|&id| !entities::off(&level.doc, id, component).itself);
        entities::set_off(level, &ids, component, off);
    }
}
