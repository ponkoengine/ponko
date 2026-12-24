//! The View menu: what the views show and how the window looks. Panels
//! add themselves to the end of this menu.

use eframe::egui::{Key, KeyboardShortcut, Modifiers};

use super::edit::has_selection;
use super::{COMMAND_SHIFT, Command, Menu};
use crate::editor::{Editor, Request};
use crate::level::Framing;
use crate::options::Shading;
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
    Command::new("texts.open", "Translations…", icons::TRANSLATE, |editor| editor.request(Request::Panel("texts")))
        .menu(Menu::View, 2)
        .when(|editor| editor.project.is_some())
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
    Command::new("view.follow", "Follow Selection", icons::CROSSHAIR, |editor| {
        if let Some(level) = editor.level_mut() {
            level.follow(!level.is_following());
        }
    })
    .menu(Menu::View, 21)
    .keys(Modifiers::SHIFT, Key::F)
    .when(has_selection)
}

inventory::submit! {
    Command::new("view.frame_all", "Frame Everything", icons::ARROWS_OUT, |editor| {
        if let Some(level) = editor.level_mut() {
            level.framing = Some(Framing::Everything);
        }
    })
    .menu(Menu::View, 22)
    .keys(Modifiers::NONE, Key::Home)
    .when(has_level)
}

inventory::submit! {
    Command::new("view.start_here", "Start the Game from This View", icons::CAMERA, |editor| {
        let window = editor.project.as_ref().and_then(|p| p.sizes.world());
        if let Some(level) = editor.level_mut() {
            level.start_here(window.unwrap_or([800.0, 600.0]).into());
            editor.toast(crate::log::Level::Info, "The game now starts from this view");
        }
    })
    .menu(Menu::View, 24)
    .when(|editor| editor.level().is_some_and(|l| !l.doc.is_prefab()))
}

inventory::submit! {
    Command::new("view.dimension", "Switch between 2D and 3D", icons::CUBE_TRANSPARENT, |editor| {
        if let Some(level) = editor.level_mut() {
            level.camera.kind = match level.camera.kind {
                Kind::Flat => Kind::Solid,
                Kind::Solid => Kind::Flat,
            };
            level.framing = Some(Framing::Reveal);
        }
    })
    .menu(Menu::View, 23)
    .keys(Modifiers::NONE, Key::Num2)
    .when(has_level)
}

/// Switches among [`Options`](crate::options::Options).
macro_rules! switches {
    ($($id:literal $name:literal $icon:ident $field:ident $menu:expr, $key:expr;)*) => {
        $(inventory::submit! {
            Command {
                menu: $menu,
                keys: $key,
                enabled: has_level,
                ..Command::new($id, $name, icons::$icon, |editor| {
                    let options = &mut editor.workspace.options;
                    options.$field = !options.$field;
                })
            }
        })*
    };
}

const fn key(key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(Modifiers::NONE, key))
}

switches! {
    "view.grid" "Grid" GRID_FOUR grid Some((Menu::View, 30)), key(Key::G);
    "view.snap" "Snap to Steps" MAGNET snap Some((Menu::View, 31)), key(Key::N);
    "view.guides" "Line Up with Others" ALIGN_LEFT guides Some((Menu::View, 32)), None;
    "view.local" "Handles along Own Axes" GLOBE_SIMPLE own_axes Some((Menu::View, 33)), key(Key::X);
    "view.own_points" "Each about Its Own Point" CIRCLES_THREE own_points Some((Menu::View, 34)), key(Key::Z);
    "view.surface" "Stand on What Is Below" DOWNLOAD_SIMPLE surface Some((Menu::View, 35)), None;
    "view.lean" "Lean with the Slope" ANGLE lean None, None;
    "view.from_here" "Steps from Where It Stands" RULER from_here None, None;
    "view.names" "Names" TEXT_T names None, None;
    "view.backdrops" "Backdrops" MOUNTAINS backdrops None, None;
    "view.sounds" "Sounds" SPEAKER_HIGH sounds None, None;
    "view.lights" "Reach of Lights" LIGHTBULB lights None, None;
    "view.colliders" "Colliders" BOUNDING_BOX colliders None, None;
    "view.navigation" "Navigation" MAP_TRIFOLD navigation None, None;
    "view.start_camera" "Start Camera" CAMERA camera None, None;
    "view.sun" "Sun" SUN sun None, None;
    "view.inside" "See into Rooms" CUBE_TRANSPARENT inside Some((Menu::View, 36)), None;
}

macro_rules! shadings {
    ($($id:literal $name:literal $icon:ident $shading:ident;)*) => {
        $(inventory::submit! {
            Command::new($id, $name, icons::$icon, |editor| {
                editor.workspace.options.shading = Shading::$shading;
            })
            .when(has_level)
        })*
    };
}

shadings! {
    "view.lit" "Lit" LIGHTBULB Lit;
    "view.unlit" "Without Light" CIRCLE Unlit;
    "view.wireframe" "Wireframe" GLOBE Wireframe;
}

inventory::submit! {
    Command::new("view.show_all", "Show All Hidden", icons::EYE, |editor| {
        if let Some(level) = editor.level_mut() {
            level.show_everything();
        }
    })
    .menu(Menu::View, 50)
    .keys(Modifiers::SHIFT, Key::H)
    .when(|editor| editor.level().is_some_and(|l| !l.hidden.is_empty()))
}

inventory::submit! {
    Command::new("view.unlock_all", "Unlock Everything", icons::LOCK_OPEN, |editor| {
        if let Some(level) = editor.level_mut() {
            level.locked.clear();
        }
    })
    .menu(Menu::View, 51)
    .when(|editor| editor.level().is_some_and(|l| !l.locked.is_empty()))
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
    .menu(Menu::View, 70)
}

inventory::submit! {
    Command::new("view.larger", "Larger Interface", icons::PLUS, |editor| zoom(editor, 0.1))
        .menu(Menu::View, 71)
        .keys(Modifiers::COMMAND, Key::Equals)
}

inventory::submit! {
    Command::new("view.smaller", "Smaller Interface", icons::MINUS, |editor| zoom(editor, -0.1))
        .menu(Menu::View, 72)
        .keys(Modifiers::COMMAND, Key::Minus)
}

inventory::submit! {
    Command::new("view.usual_size", "Usual Size", icons::RESIZE, |editor| zoom(editor, 0.0))
        .menu(Menu::View, 73)
        .keys(Modifiers::COMMAND, Key::Num0)
}

inventory::submit! {
    Command::new("view.layout", "Reset Layout", icons::LAYOUT, |editor| editor.request(Request::ResetLayout))
        .menu(Menu::View, 90)
        .when(|editor| editor.project.is_some())
}

inventory::submit! {
    Command::new("view.new_inspector", "New Inspector", icons::SLIDERS_HORIZONTAL, |editor| {
        editor.request(Request::Another("inspector"));
    })
    .menu(Menu::View, 90)
    .when(|editor| editor.project.is_some())
}
