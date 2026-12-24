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

/// The menus at the top of the window, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Menu {
    File,
    Edit,
    Entity,
    View,
    Play,
    Help,
}

impl Menu {
    pub const ALL: [Self; 6] = [Self::File, Self::Edit, Self::Entity, Self::View, Self::Play, Self::Help];

    pub fn name(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::Entity => "Entity",
            Self::View => "View",
            Self::Play => "Play",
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

/// Commands that share a shortcut, as only one of them can run at a time.
#[cfg(test)]
const APART: [[&str; 2]; 1] = [["edit.select_none", "prefab.back"]];

/// Runs the commands whose shortcuts were pressed.
pub fn handle_shortcuts(ctx: &egui::Context, editor: &mut Editor) {
    let typing = ctx.text_edit_focused();
    // Escape closes a menu and ends a drag before it means anything else.
    let busy = egui::Popup::is_any_open(ctx) || ctx.input(|i| i.pointer.any_down());
    // Then files are selected, duplicated and deleted, not entities.
    let files = editor.panel_has_keys();
    let mut pressed: Vec<&Command> = Vec::new();
    ctx.input_mut(|input| {
        // While the right button flies the camera, W, E and the like steer.
        // And a tool in the middle of something has the keys for itself.
        let flying = input.pointer.secondary_down() || editor.tool_busy;
        let mut list: Vec<_> = all().filter_map(|c| Some((c, c.keys?))).collect();
        // Those with more keys first: Shift+Command+Z is not Command+Z.
        list.sort_by_key(|(_, k)| std::cmp::Reverse(u8::from(k.modifiers.shift) + u8::from(k.modifiers.alt)));
        for (command, keys) in list {
            let plain = !keys.modifiers.command && !keys.modifiers.ctrl;
            // What a text box does itself with these.
            let edits = matches!(
                keys.logical_key,
                Key::A | Key::C | Key::V | Key::X | Key::Z | Key::Y | Key::Backspace
            );
            let ends = busy && keys.logical_key == Key::Escape;
            let files = files && (plain || edits || keys.logical_key == Key::D);
            if (typing && (plain || edits)) || (flying && plain) || ends || files {
                continue;
            }
            if (command.enabled)(editor) && input.consume_shortcut(&keys) {
                pressed.push(command);
            }
        }
        // The system turns these three into events of their own.
        if !typing && !files {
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
    for command in pressed {
        editor.run(command.id);
    }
    // The hierarchy says it again if it is still there.
    editor.found = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn no_two_commands_share_a_name_or_a_shortcut() {
        let (mut ids, mut keys) = (HashSet::new(), HashMap::new());
        for command in all() {
            assert!(ids.insert(command.id), "{} is there twice", command.id);
            if let Some(shortcut) = command.keys {
                let text = format!("{shortcut:?}");
                if let Some(other) = keys.insert(text, command.id) {
                    let apart = APART
                        .iter()
                        .any(|two| two.contains(&other) && two.contains(&command.id));
                    assert!(apart, "{} has the shortcut of {other}", command.id);
                }
            }
        }
        assert!(ids.len() > 30, "they registered themselves");
    }
}
