//! Everything the editor can be told to do. A command has a name, maybe a
//! shortcut and a place in a menu, and runs on the [`Editor`]; menus,
//! toolbar buttons, shortcuts and the palette all go through the same list.
//!
//! To add one: put `inventory::submit! { Command { .. } }` in a file of
//! this folder (or beside the code it calls), and name the file below.

mod edit;
mod entity;
mod file;
mod play;
pub mod prefab;
mod view;

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

use crate::editor::Editor;
use crate::{graphs, keys, level_view, menus, rearrange, timelines};

/// The menus at the top of the window, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Menu {
    File,
    Edit,
    Entity,
    View,
    Play,
    /// The project's own commands, if it has some.
    Project,
    Help,
}

impl Menu {
    pub const ALL: [Self; 7] = [
        Self::File,
        Self::Edit,
        Self::Entity,
        Self::View,
        Self::Play,
        Self::Project,
        Self::Help,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::Entity => "Entity",
            Self::View => "View",
            Self::Play => "Play",
            Self::Project => "Project",
            Self::Help => "Help",
        }
    }
}

pub struct Command {
    /// `level.save`: how code names it.
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    /// Its menu, and its place there: a gap in the numbers of ten or more
    /// draws a line between two commands.
    pub menu: Option<(Menu, i32)>,
    /// The shortcut it starts with; what counts is [`Command::shortcut`].
    pub keys: Option<KeyboardShortcut>,
    pub enabled: fn(&Editor) -> bool,
    pub run: fn(&mut Editor),
}

inventory::collect!(Command);

impl Command {
    /// The parts that most commands leave alone.
    pub const fn new(id: &'static str, name: &'static str, icon: &'static str, run: fn(&mut Editor)) -> Self {
        Self {
            id,
            name,
            icon,
            menu: None,
            keys: None,
            enabled: |_| true,
            run,
        }
    }

    pub const fn menu(mut self, menu: Menu, at: i32) -> Self {
        self.menu = Some((menu, at));
        self
    }

    pub const fn keys(mut self, modifiers: Modifiers, key: Key) -> Self {
        self.keys = Some(KeyboardShortcut::new(modifiers, key));
        self
    }

    pub const fn when(mut self, enabled: fn(&Editor) -> bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Its shortcut, which people can change.
    pub fn shortcut(&self) -> Option<KeyboardShortcut> {
        keys::of(self.id)
    }
}

/// Command and Shift.
pub const COMMAND_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: true,
};

pub fn all() -> impl Iterator<Item = &'static Command> {
    inventory::iter::<Command>.into_iter()
}

pub fn find(id: &str) -> Option<&'static Command> {
    all().find(|c| c.id == id)
}

impl Command {
    /// Whether it can run now: on the menu or graph in front, if there is one.
    pub fn can(&self, editor: &Editor) -> bool {
        let there = menus::can(editor, self.id).or_else(|| graphs::can(editor, self.id));
        let there = there.or_else(|| timelines::can(editor, self.id));
        there.unwrap_or_else(|| (self.enabled)(editor))
    }
}

/// The name of `command` with what it would do now: Undo Move Crab.
pub fn says(editor: &Editor, command: &Command) -> String {
    let redo = command.id == "edit.redo";
    let what = match command.id {
        "edit.undo" | "edit.redo" => rearrange::last_label(editor, redo).or_else(|| {
            if let Some(sheet) = editor.sheets.in_front() {
                return if redo { sheet.redo_label() } else { sheet.undo_label() };
            }
            let doc = &editor.level()?.doc;
            if redo { doc.redo_label() } else { doc.undo_label() }
        }),
        _ => None,
    };
    what.map_or_else(|| command.name.to_string(), |what| format!("{} {what}", command.name))
}

/// The commands of `menu` in their order.
pub fn of_menu(menu: Menu) -> Vec<(i32, &'static Command)> {
    let mut list: Vec<_> = all()
        .filter_map(|c| c.menu.filter(|(m, _)| *m == menu).map(|(_, at)| (at, c)))
        .collect();
    list.sort_by_key(|(at, c)| (*at, c.name));
    list
}

/// A shortcut as the system writes it.
pub fn keys_text(ctx: &egui::Context, keys: &KeyboardShortcut) -> String {
    ctx.format_shortcut(keys)
}

/// The commands that count what is still being typed.
const TAKES_ALL: [&str; 7] = [
    "level.save",
    "level.save_all",
    "level.close",
    "project.close",
    "play.start",
    "play.here",
    "play.beginning",
];

/// Whether `command` does something to what is selected in the level.
pub fn is_for_level(command: &Command) -> bool {
    let menu = command.menu.map(|(menu, _)| menu);
    let undoes = matches!(command.id, "edit.undo" | "edit.redo");
    command.id == "edit.delete_back" || (matches!(menu, Some(Menu::Edit | Menu::Entity)) && !undoes)
}

/// Runs the commands whose shortcuts were pressed.
pub fn handle_shortcuts(ctx: &egui::Context, editor: &mut Editor) {
    if let Some((field, asked)) = editor.after_typing.take() {
        for id in asked {
            editor.run(id);
        }
        // Whoever was typing goes on.
        ctx.memory_mut(|m| m.request_focus(field));
    }
    if editor.asks_for_key() {
        return;
    }
    let typing = ctx.text_edit_focused();
    // Escape closes a menu and ends a drag before it means anything else.
    let busy = egui::Popup::is_any_open(ctx) || ctx.input(|i| i.pointer.any_down());
    // Then files are selected, duplicated and deleted, not entities.
    let files = editor.panel_has_keys() && !editor.page_has_keys();
    let page = editor.page_has_keys();
    // A press anywhere takes them from the list of the running game; the
    // list takes them again when it was there.
    let game = editor.running.keys && editor.running.shown;
    if ctx.input(|i| i.pointer.any_pressed()) {
        editor.running.keys = false;
    }
    // Or they are a tool's: letters, and copying what it has selected.
    let tool = !files && level_view::with_tool(editor.tool, |tool| tool.has_keys()).unwrap_or(false);
    let mut pressed: Vec<&Command> = Vec::new();
    let asks = |event: &egui::Event| {
        use egui::Event;
        let key = matches!(event, Event::Key { pressed: true, .. });
        key || matches!(event, Event::Copy | Event::Cut | Event::Paste(_))
    };
    ctx.input_mut(|input| {
        if !input.events.iter().any(asks) {
            return;
        }
        // While the right button flies the camera, W, E and the like steer.
        // And a tool in the middle of something has the keys for itself.
        let flying = input.pointer.secondary_down() || editor.tool_busy || tool;
        let mut list: Vec<_> = all().filter_map(|c| Some((c, c.shortcut()?))).collect();
        // Those with more keys first: Shift+Command+Z is not Command+Z.
        list.sort_by_key(|(_, k)| std::cmp::Reverse(u8::from(k.modifiers.shift) + u8::from(k.modifiers.alt)));
        for (command, keys) in list {
            let plain = !keys.modifiers.command && !keys.modifiers.ctrl;
            // What a text box does itself with these.
            let edits = matches!(
                keys.logical_key,
                Key::A | Key::C | Key::V | Key::X | Key::Z | Key::Y | Key::Backspace
            );
            let page = page && crate::editors::controls::is_plain(keys.logical_key, keys.modifiers);
            let ends = busy && keys.logical_key == Key::Escape;
            let files = files && (plain || edits || keys.logical_key == Key::D);
            let undoes = matches!(keys.logical_key, Key::Z | Key::Y);
            let tool = tool && edits && !undoes;
            // What is selected in the level isn't on show then.
            let game = game && is_for_level(command);
            if (typing && (plain || edits)) || (flying && plain) || ends || files || tool || page || game {
                continue;
            }
            if command.can(editor) && input.consume_shortcut(&keys) {
                pressed.push(command);
            }
        }
        // The system turns these three into events of their own.
        if !typing && !files && !tool && !game {
            let mut paste = None;
            input.events.retain(|event| match event {
                egui::Event::Copy => {
                    pressed.extend(find("edit.copy"));
                    false
                }
                egui::Event::Cut => {
                    pressed.extend(find("edit.cut"));
                    false
                }
                egui::Event::Paste(text) => {
                    paste = Some(text.clone());
                    false
                }
                _ => true,
            });
            if let Some(text) = paste {
                editor.paste_text = Some(text);
                pressed.extend(find("edit.paste"));
            }
        }
    });
    // Many fields only take over what is typed once they lose the keys:
    // saving would miss it.
    let field = ctx.memory(egui::Memory::focused).filter(|_| typing);
    if let Some(field) = field.filter(|_| pressed.iter().any(|c| TAKES_ALL.contains(&c.id))) {
        ctx.memory_mut(|m| m.surrender_focus(field));
        editor.after_typing = Some((field, pressed.iter().map(|c| c.id).collect()));
        ctx.request_repaint();
        pressed.clear();
    }
    for command in pressed {
        editor.run(command.id);
    }
    // The hierarchy says it again if it is still there.
    editor.found = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn no_two_commands_share_a_name() {
        // That no two share a shortcut is looked after in `keys.rs`.
        let mut ids = HashSet::new();
        for command in all() {
            assert!(ids.insert(command.id), "{} is there twice", command.id);
        }
        assert!(ids.len() > 30, "they registered themselves");
    }
}
