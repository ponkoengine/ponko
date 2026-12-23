//! The Entity menu.

use eframe::egui::{Key, Modifiers};

use super::edit::has_selection;
use super::{COMMAND_SHIFT, Command, Menu};
use crate::editor::Editor;
use crate::tools::arrange::{self, Line};
use crate::view::Kind;
use crate::{entities, icons, palette::Palette};

inventory::submit! {
    Command::new("entity.add", "Add Entity…", icons::PLUS, |editor| editor.palette = Some(Palette::entities()))
        .menu(Menu::Entity, 0)
        .keys(Modifiers::SHIFT, Key::A)
        .when(|editor| editor.level().is_some())
}

inventory::submit! {
    Command::new("entity.add_component", "Add Component…", icons::PUZZLE_PIECE, |editor| {
        editor.palette = Some(Palette::components());
    })
    .menu(Menu::Entity, 1)
    .keys(COMMAND_SHIFT, Key::A)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.rename", "Rename", icons::PENCIL_SIMPLE, |editor| {
        editor.renaming = editor.level().and_then(|l| l.selection.primary());
    })
    .menu(Menu::Entity, 20)
    .keys(Modifiers::NONE, Key::F2)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.group", "Group", icons::BOUNDING_BOX, |editor| {
        if let Some(level) = editor.level_mut() {
            entities::group(level);
        }
    })
    .menu(Menu::Entity, 21)
    .keys(Modifiers::COMMAND, Key::G)
    .when(has_selection)
}

inventory::submit! {
    Command::new("entity.attach", "Attach to Last Selected", icons::LINK, |editor| {
        if let Some(level) = editor.level_mut()
            && let [ids @ .., parent] = level.selection.ids()
        {
            let (ids, parent) = (ids.to_vec(), *parent);
            entities::set_parent(level, &ids, Some(parent));
        }
    })
    .menu(Menu::Entity, 22)
    .when(|editor| editor.level().is_some_and(|l| l.selection.len() > 1))
}

inventory::submit! {
    Command::new("entity.detach", "Detach from Parent", icons::LINK_BREAK, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.selection.ids().to_vec();
            entities::set_parent(level, &ids, None);
        }
    })
    .menu(Menu::Entity, 23)
    .when(|editor| {
        editor.level().is_some_and(|l| {
            let attached = |id: &u64| l.doc.entity(*id).is_some_and(|e| e.parent().is_some());
            l.selection.ids().iter().any(attached)
        })
    })
}

inventory::submit! {
    Command::new("entity.drop", "Drop to the Ground", icons::ARROW_LINE_DOWN, |editor| {
        if let Some(level) = editor.level_mut() {
            arrange::drop(level);
        }
    })
    .menu(Menu::Entity, 24)
    .keys(Modifiers::NONE, Key::End)
    .when(|editor| has_selection(editor) && editor.level().is_some_and(|l| l.camera.kind == Kind::Solid))
}

fn several(editor: &Editor, least: usize) -> bool {
    let flat = |l: &&crate::level::Level| l.camera.kind == Kind::Flat;
    editor.level().filter(flat).is_some_and(|l| l.selection.len() >= least)
}

/// What puts several 2D things in line with the one selected last.
macro_rules! align {
    ($($id:literal $name:literal $icon:ident $axis:literal $line:ident;)*) => {
        $(inventory::submit! {
            Command::new($id, $name, icons::$icon, |editor| {
                if let Some(level) = editor.level_mut() {
                    arrange::in_line(level, $name, |areas| arrange::align(areas, $axis, Line::$line), $axis);
                }
            })
            .when(|editor| several(editor, 2))
        })*
    };
}

align! {
    "arrange.left" "Align Left" ALIGN_LEFT 0 Start;
    "arrange.center" "Align Centers" ALIGN_CENTER_HORIZONTAL 0 Middle;
    "arrange.right" "Align Right" ALIGN_RIGHT 0 End;
    "arrange.top" "Align Top" ALIGN_TOP 1 Start;
    "arrange.middle" "Align Middles" ALIGN_CENTER_VERTICAL 1 Middle;
    "arrange.bottom" "Align Bottom" ALIGN_BOTTOM 1 End;
}

macro_rules! distribute {
    ($($id:literal $name:literal $icon:ident $axis:literal;)*) => {
        $(inventory::submit! {
            Command::new($id, $name, icons::$icon, |editor| {
                if let Some(level) = editor.level_mut() {
                    arrange::in_line(level, $name, |areas| arrange::distribute(areas, $axis), $axis);
                }
            })
            .when(|editor| several(editor, 3))
        })*
    };
}

distribute! {
    "arrange.gaps_x" "Equal Gaps Across" ARROWS_OUT_LINE_HORIZONTAL 0;
    "arrange.gaps_y" "Equal Gaps Down" ARROWS_OUT_LINE_VERTICAL 1;
}

inventory::submit! {
    Command::new("entity.hide", "Hide or Show", icons::EYE_SLASH, |editor| {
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
    Command::new("entity.lock", "Lock or Unlock", icons::LOCK, |editor| {
        if let Some(level) = editor.level_mut() {
            let ids = level.selection.ids().to_vec();
            let lock = ids.iter().any(|id| !level.locked.contains(id));
            level.lock(&ids, lock);
        }
    })
    .menu(Menu::Entity, 41)
    .keys(Modifiers::NONE, Key::L)
    .when(has_selection)
}
