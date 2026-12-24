//! The Entity menu.

use eframe::egui::{Key, Modifiers};

use super::edit::has_selection;
use super::{COMMAND_SHIFT, Command, Menu};
use crate::arrange;
use crate::editor::Editor;
use crate::entities;
use crate::folders::Item;
use crate::icons;
use crate::new_component::Form;
use crate::order;
use crate::palette::Palette;
use crate::tools::arrange::{self as line_up, Line};
use crate::view::Kind;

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
    Command::new("entity.new_component", "New Component…", icons::FILE_CODE, |editor| {
        editor.new_component = Some(Form::new(editor, "", None));
    })
    .menu(Menu::Entity, 3)
    .when(|editor| editor.project.is_some())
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
    Command::new("entity.drop", "Drop to the Ground", icons::ARROW_LINE_DOWN, |editor| {
        if let Some(level) = editor.level_mut() {
            line_up::drop(level);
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
                    line_up::in_line(level, $name, |areas| line_up::align(areas, $axis, Line::$line), $axis);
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
                    line_up::in_line(level, $name, |areas| line_up::distribute(areas, $axis), $axis);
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

macro_rules! bring {
    ($($id:literal $name:literal $icon:ident $way:ident $end:literal $keys:expr, $place:literal;)*) => {
        $(inventory::submit! {
            Command::new($id, $name, icons::$icon, |editor| {
                let (Some(level), catalog, _) = editor.level_and_layers() else { return };
                if let Err(why) = order::bring(level, catalog, order::Way::$way, $end) {
                    editor.done(why);
                }
            })
            .menu(Menu::Entity, $place)
            .keys($keys, if matches!(order::Way::$way, order::Way::Front) { Key::PageUp } else { Key::PageDown })
            .when(is_flat)
        })*
    };
}

bring! {
    "order.forward" "Bring Forward" ARROW_UP Front false Modifiers::NONE, 30;
    "order.back" "Send Back" ARROW_DOWN Back false Modifiers::NONE, 31;
    "order.front" "Bring to Front" ARROW_LINE_UP Front true Modifiers::SHIFT, 32;
    "order.last" "Send to Back" ARROW_LINE_DOWN Back true Modifiers::SHIFT, 33;
}

/// Whether something is selected in 2D, where `z` says what is in front.
fn is_flat(editor: &Editor) -> bool {
    has_selection(editor) && editor.level().is_some_and(|l| l.camera.kind == Kind::Flat)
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
