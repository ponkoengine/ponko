//! The View menu: what the views show and how the window looks. Panels
//! add themselves to the end of this menu.

use eframe::egui::{Key, Modifiers};

use super::edit::has_selection;
use super::{COMMAND_SHIFT, Command, Menu};
use crate::editor::{Editor, Request};
use crate::level::Framing;
use crate::palette::Palette;
use crate::theme::Mode;
use crate::view::Kind;
use crate::{icons, theme};

fn has_level(editor: &Editor) -> bool {
    editor.level().is_some()
}

fn zoom(editor: &mut Editor, by: f32) {
    let zoom = if by == 0.0 {
        1.0
    } else {
        (editor.ctx.zoom_factor() + by).clamp(0.6, 2.0)
    };
    editor.ctx.set_zoom_factor(zoom);
    editor.settings.zoom = zoom;
    editor.settings.save();
}

inventory::submit! {
    Command::new("palette.open", "Find Anything…", icons::MAGNIFYING_GLASS, |editor| {
        editor.palette = Some(Palette::everything());
    })
    .menu(Menu::View, 0)
    .keys(Modifiers::COMMAND, Key::P)
}

inventory::submit! {
    Command::new("palette.commands", "Commands…", icons::COMMAND, |editor| editor.palette = Some(Palette::commands()))
        .menu(Menu::View, 1)
        .keys(COMMAND_SHIFT, Key::P)
}

inventory::submit! {
    Command::new("view.frame", "Frame Selection", icons::FRAME_CORNERS, |editor| {
        if let Some(level) = editor.level_mut() {
            level.framing = Some(Framing::Selection);
        }
    })
    .menu(Menu::View, 20)
    .keys(Modifiers::NONE, Key::F)
    .when(has_selection)
}

inventory::submit! {
    Command::new("view.frame_all", "Frame Everything", icons::ARROWS_OUT, |editor| {
        if let Some(level) = editor.level_mut() {
            level.framing = Some(Framing::Everything);
        }
    })
    .menu(Menu::View, 21)
    .keys(Modifiers::NONE, Key::Home)
    .when(has_level)
}

inventory::submit! {
    Command::new("view.dimension", "Switch between 2D and 3D", icons::CUBE_TRANSPARENT, |editor| {
        if let Some(level) = editor.level_mut() {
            level.camera.kind = match level.camera.kind {
                Kind::Flat => Kind::Solid,
                Kind::Solid => Kind::Flat,
            };
        }
    })
    .menu(Menu::View, 22)
    .keys(Modifiers::NONE, Key::Num2)
    .when(has_level)
}

inventory::submit! {
    Command::new("view.grid", "Show or Hide Grid", icons::GRID_FOUR, |editor| editor.grid = !editor.grid)
        .menu(Menu::View, 23)
        .keys(Modifiers::NONE, Key::G)
        .when(has_level)
}

inventory::submit! {
    Command::new("view.snap", "Snap to Steps", icons::MAGNET, |editor| editor.snapping = !editor.snapping)
        .menu(Menu::View, 24)
        .keys(Modifiers::NONE, Key::N)
        .when(has_level)
}

inventory::submit! {
    Command::new("view.local", "Local or World Axes", icons::GLOBE_SIMPLE, |editor| editor.local_axes = !editor.local_axes)
        .menu(Menu::View, 25)
        .keys(Modifiers::NONE, Key::L)
        .when(has_level)
}

inventory::submit! {
    Command::new("view.theme", "Switch between Dark and Light", icons::SUN, |editor| {
        editor.settings.theme = match editor.settings.theme {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        };
        theme::apply(&editor.ctx, editor.settings.theme);
        editor.settings.save();
    })
    .menu(Menu::View, 40)
}

inventory::submit! {
    Command::new("view.larger", "Larger Interface", icons::PLUS, |editor| zoom(editor, 0.1))
        .menu(Menu::View, 41)
        .keys(Modifiers::COMMAND, Key::Equals)
}

inventory::submit! {
    Command::new("view.smaller", "Smaller Interface", icons::MINUS, |editor| zoom(editor, -0.1))
        .menu(Menu::View, 42)
        .keys(Modifiers::COMMAND, Key::Minus)
}

inventory::submit! {
    Command::new("view.usual_size", "Usual Size", icons::RESIZE, |editor| zoom(editor, 0.0))
        .menu(Menu::View, 43)
        .keys(Modifiers::COMMAND, Key::Num0)
}

inventory::submit! {
    Command::new("view.layout", "Reset Layout", icons::LAYOUT, |editor| editor.request(Request::ResetLayout))
        .menu(Menu::View, 60)
        .when(|editor| editor.project.is_some())
}
