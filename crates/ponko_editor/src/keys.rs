//! Which key does what. Commands and tools say the keys they start with;
//! here is what else in a level view has one, what a person changed, and the
//! sets that move like other editors. [`of`] is what counts.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use eframe::egui::{Context, InputState, Key, KeyboardShortcut, Modifiers};
use serde::{Deserialize, Serialize};

use crate::commands::{self, Menu};
use crate::{icons, tools};

/// Sets of keys, and of what the mouse does, as in other editors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Like {
    #[default]
    Ponko,
    Godot,
    Unity,
    Blender,
}

impl Like {
    pub const ALL: [Self; 4] = [Self::Ponko, Self::Godot, Self::Unity, Self::Blender];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ponko => "Ponko",
            Self::Godot => "Godot",
            Self::Unity => "Unity",
            Self::Blender => "Blender",
        }
    }

    /// Whether the middle button turns around things in 3D, not slides.
    pub fn middle_turns(self) -> bool {
        matches!(self, Self::Godot | Self::Blender)
    }

    /// What is other than in Ponko; nothing for one without a key.
    fn changes(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Ponko => &[],
            Self::Godot => &[
                ("entity.add", "Command+A"),
                ("edit.select_all", "Command+Shift+A"),
                ("entity.add_component", ""),
                ("level.open", "Alt+Shift+O"),
                ("play.here", "F6"),
                ("play.beginning", ""),
                ("view.snap", "Shift+S"),
                ("view.local", "T"),
                ("tool.terrain", "Shift+T"),
            ],
            Self::Unity => &[
                ("play.start", "Command+P"),
                ("play.pause", "Command+Shift+P"),
                ("play.step", "Command+Alt+P"),
                ("palette.open", "Command+K"),
                ("palette.commands", "Command+Shift+K"),
                ("prefab.make", ""),
            ],
            Self::Blender => &[
                ("tool.select", "W"),
                ("tool.move", "G"),
                ("tool.rotate", "R"),
                ("tool.scale", "S"),
                ("view.grid", ""),
                ("view.local", "Comma"),
                ("view.own_points", "Period"),
                ("view.show_all", "Alt+H"),
                ("entity.only", "Shift+H"),
                ("entity.attach", "Command+P"),
                ("edit.duplicate", "Shift+D"),
                ("edit.repeat_copy", "Shift+R"),
                ("edit.delete_back", "X"),
                ("edit.select_all", "A"),
                ("palette.open", "F3"),
            ],
        }
    }
}

/// The keys as somebody wants them: a set, and what is other than in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub like: Like,
    /// `Command+Shift+P` by what it does; nothing for one without a key.
    /// What this version doesn't know stays.
    pub changed: BTreeMap<String, String>,
}

/// When a key counts. Two that never count at the same time can be the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum When {
    Always,
    /// While the right button is held in 3D.
    Flying,
    /// In the middle of a drag.
    Dragging,
}

/// Something in a level view that has a key and isn't a command: it counts
/// for as long as the key is held, or in the middle of a drag.
struct Held {
    id: &'static str,
    name: &'static str,
    key: Key,
    when: When,
}

const fn held(id: &'static str, name: &'static str, key: Key, when: When) -> Held {
    Held { id, name, key, when }
}

const HELD: [Held; 11] = [
    held(
        "view.hand",
        "Move the View, held while dragging",
        Key::Space,
        When::Always,
    ),
    held(
        "move.corner",
        "Take a Corner, held while dragging",
        Key::V,
        When::Always,
    ),
    held("fly.ahead", "Fly Ahead", Key::W, When::Flying),
    held("fly.back", "Fly Back", Key::S, When::Flying),
    held("fly.left", "Fly Left", Key::A, When::Flying),
    held("fly.right", "Fly Right", Key::D, When::Flying),
    held("fly.up", "Fly Up", Key::E, When::Flying),
    held("fly.down", "Fly Down", Key::Q, When::Flying),
    held("drag.x", "Keep to X", Key::X, When::Dragging),
    held("drag.y", "Keep to Y", Key::Y, When::Dragging),
    held("drag.z", "Keep to Z", Key::Z, When::Dragging),
];

/// What is always the same, with the keys it can be found by. In a level
/// view the first ones have the arrow keys for themselves.
const FIXED: &[(&str, &str, &[Key])] = &[
    ("Move by a Pixel, or a Step in 3D", "Arrow keys", ARROWS),
    ("Move by Ten", "Shift+Arrow keys", ARROWS),
    (
        "Move Up or Down by a Step, in 3D",
        "Page Up, Page Down",
        &[Key::PageUp, Key::PageDown],
    ),
    ("Turn the Steps On or Off, in a drag", "{command}", &[]),
    ("Finer, in a drag", "Shift", &[]),
    ("Leave It and Drag a Copy", "Alt+drag", &[]),
    (
        "Exactly This Far, in a drag",
        "0 to 9, Enter",
        &[
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
            Key::Enter,
        ],
    ),
    ("Put Everything Back, in a drag", "Escape", &[Key::Escape]),
    (
        "Go through a List: the hierarchy, files, the palette",
        "Arrow keys",
        ARROWS,
    ),
    ("Open or Rename What Is Chosen in a List", "Enter", &[Key::Enter]),
    (
        "One More, or One Less, in a number",
        "Up, Down",
        &[Key::ArrowUp, Key::ArrowDown],
    ),
    (
        "Ten More, or Ten Less, in a number",
        "Shift+Up, Down",
        &[Key::ArrowUp, Key::ArrowDown],
    ),
    ("Next or Previous Field", "Tab, Shift+Tab", &[Key::Tab]),
    ("The Menu of a Field", "Alt+Down", &[Key::ArrowDown]),
    ("Select Several, or Take One Out", "Shift, {command}", &[]),
    ("See It Large, in the files", "Space", &[Key::Space]),
    ("A Folder Up, in the files", "Backspace", &[Key::Backspace]),
    (
        "The First or the Last, in the files",
        "Home, End",
        &[Key::Home, Key::End],
    ),
    ("Take an Entry out of a List", "Delete", &[Key::Delete, Key::Backspace]),
    ("Play or Pause a Sound that is seen large", "P", &[Key::P]),
    ("Make It, in the form for a component", "{command}+Enter", &[Key::Enter]),
];

const ARROWS: &[Key] = &[Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight];

/// Commands that share a key, as only one of them can run at a time.
const APART: [[&str; 2]; 1] = [["edit.select_none", "prefab.back"]];

/// Commands whose keys the system has made its own: it says "copy", not
/// which keys were pressed.
const SYSTEM: [&str; 3] = ["edit.cut", "edit.copy", "edit.paste"];

thread_local! {
    /// What is other than what commands and tools say. Only the window's
    /// thread asks.
    static NOW: RefCell<HashMap<String, Option<KeyboardShortcut>>> = RefCell::default();
}

/// Has `keys` count from now on.
pub fn apply(keys: &Keys) {
    let set = keys.like.changes().iter().map(|&(id, keys)| (id, keys));
    let own = keys.changed.iter().map(|(id, keys)| (id.as_str(), keys.as_str()));
    let mut now = HashMap::new();
    for (id, text) in set.chain(own) {
        // One that can't be read is as if it weren't there.
        match read(text) {
            Some(keys) => now.insert(id.to_string(), Some(keys)),
            None if text.is_empty() => now.insert(id.to_string(), None),
            None => continue,
        };
    }
    NOW.set(now);
}

/// The key that does `id` now.
pub fn of(id: &str) -> Option<KeyboardShortcut> {
    NOW.with_borrow(|now| now.get(id).copied()).unwrap_or_else(|| usual(id))
}

/// The key that does it in Ponko, as long as nobody changes it.
fn usual(id: &str) -> Option<KeyboardShortcut> {
    let plain = |key| KeyboardShortcut::new(Modifiers::NONE, key);
    if let Some(command) = commands::find(id) {
        return command.keys;
    }
    if let Some(tool) = id.strip_prefix("tool.") {
        return tools::all().iter().find(|t| t.id == tool).map(|t| plain(t.key));
    }
    HELD.iter().find(|held| held.id == id).map(|held| plain(held.key))
}

/// The key that does `id` in the set that was chosen.
fn in_set(like: Like, id: &str) -> Option<KeyboardShortcut> {
    match like.changes().iter().find(|(of, _)| *of == id) {
        Some((_, text)) => read(text),
        None => usual(id),
    }
}

/// Whether the key for `id` is held down.
pub fn is_down(input: &InputState, id: &str) -> bool {
    of(id).is_some_and(|keys| input.key_down(keys.logical_key))
}

/// Whether the key for `id`, with just what belongs to it, was pressed.
pub fn is_pressed(input: &InputState, id: &str) -> bool {
    of(id).is_some_and(|keys| input.modifiers.matches_exact(keys.modifiers) && input.key_pressed(keys.logical_key))
}

/// The key for `id` as the system writes it; nothing if it has none.
pub fn text(ctx: &Context, id: &str) -> String {
    of(id).map_or_else(String::new, |keys| commands::keys_text(ctx, &keys))
}

/// Reads `Command+Shift+P`.
fn read(text: &str) -> Option<KeyboardShortcut> {
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = Key::from_name(parts.pop()?)?;
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        modifiers = modifiers.plus(match part {
            "Command" => Modifiers::COMMAND,
            "Ctrl" => Modifiers::CTRL,
            "Alt" => Modifiers::ALT,
            "Shift" => Modifiers::SHIFT,
            _ => return None,
        });
    }
    Some(KeyboardShortcut::new(modifiers, key))
}

/// The same for every system: Command is Ctrl where there is none.
fn write(keys: &KeyboardShortcut) -> String {
    let m = keys.modifiers;
    let parts = [
        (m.command || m.mac_cmd, "Command"),
        (m.ctrl && !m.command, "Ctrl"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
    ];
    let parts = parts.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
    parts.chain([keys.logical_key.name()]).collect::<Vec<_>>().join("+")
}

/// What was pressed, as commands say it.
pub fn pressed(modifiers: Modifiers, key: Key) -> KeyboardShortcut {
    let mut plain = Modifiers::NONE;
    plain.command = modifiers.command || modifiers.mac_cmd;
    plain.ctrl = modifiers.ctrl && !plain.command;
    plain.alt = modifiers.alt;
    // The question mark is what it is, whether Shift makes it or not.
    plain.shift = modifiers.shift && key != Key::Questionmark;
    KeyboardShortcut::new(plain, key)
}

/// Why something can't have `keys`, if it can't.
pub fn refuses(id: &str, keys: &KeyboardShortcut) -> Option<String> {
    let mac = cfg!(target_os = "macos");
    let taken: &[(&str, &str)] = if mac {
        &[
            ("Command+Q", "quits programs"),
            ("Command+H", "hides programs"),
            ("Command+M", "puts windows away"),
            ("Command+Space", "opens the search of the system"),
            ("Command+Tab", "switches between programs"),
            ("Command+Alt+Escape", "ends programs"),
        ]
    } else {
        &[
            ("Alt+F4", "closes windows"),
            ("Alt+Tab", "switches between programs"),
            ("Command+Alt+Delete", "is the system's own"),
            ("Command+Escape", "opens a menu of the system"),
        ]
    };
    if let Some((_, does)) = taken.iter().find(|(text, _)| read(text).as_ref() == Some(keys)) {
        return Some(format!("The system {does} with it").replace("The system is", "It is"));
    }
    let clip = [Key::C, Key::X, Key::V].contains(&keys.logical_key) && keys.modifiers == Modifiers::COMMAND;
    if clip {
        return Some("It copies, cuts and pastes everywhere".into());
    }
    if HELD.iter().any(|held| held.id == id) && !keys.modifiers.is_none() {
        return Some("One key alone: it is held, or pressed while dragging".into());
    }
    if keys.modifiers.is_none() && ARROWS.contains(&keys.logical_key) {
        return Some("The arrow keys move what is selected".into());
    }
    None
}

/// One row of the page about keys.
#[derive(Debug, Clone)]
pub struct Row {
    /// What it is of; nothing for one that can't be changed.
    pub id: Option<String>,
    pub name: String,
    pub icon: &'static str,
    pub group: &'static str,
    pub keys: Option<KeyboardShortcut>,
    /// What is written for one that is always the same.
    pub fixed: Option<String>,
    /// The keys such a one is found by.
    pub by: &'static [Key],
    when: When,
    /// Whether somebody changed it.
    pub changed: bool,
}

/// The groups in their order.
pub const TOOLS: &str = "Tools";
pub const VIEW: &str = "In the view";
pub const FLYING: &str = "With the right button held";
pub const DRAGGING: &str = "In the middle of a drag";
pub const SAME: &str = "Always the same";

/// Every key the editor reacts to.
pub fn all(ctx: &Context, keys: &Keys) -> Vec<Row> {
    let row = |id: &str, name: &str, icon: &'static str, group: &'static str, when: When| Row {
        keys: of(id),
        changed: keys.changed.contains_key(id) && of(id) != in_set(keys.like, id),
        id: Some(id.to_string()),
        name: name.to_string(),
        icon,
        group,
        fixed: None,
        by: &[],
        when,
    };
    let mut rows = Vec::new();
    for tool in tools::all() {
        let id = format!("tool.{}", tool.id);
        rows.push(row(&id, tool.name, tool.icon, TOOLS, When::Always));
    }
    for held in &HELD {
        let group = match held.when {
            When::Always => VIEW,
            When::Flying => FLYING,
            When::Dragging => DRAGGING,
        };
        rows.push(row(held.id, held.name, icons::HAND, group, held.when));
    }
    let of_command = |command: &'static commands::Command, group: &'static str| {
        let mut row = row(
            command.id,
            command.name.trim_end_matches('…'),
            command.icon,
            group,
            When::Always,
        );
        if SYSTEM.contains(&command.id) {
            row.fixed = row.keys.map(|keys| commands::keys_text(ctx, &keys));
            row.id = None;
        }
        row
    };
    for menu in Menu::ALL {
        let list = commands::of_menu(menu);
        rows.extend(list.into_iter().map(|(_, command)| of_command(command, menu.name())));
    }
    let mut others: Vec<_> = commands::all().filter(|c| c.menu.is_none()).collect();
    others.sort_by_key(|c| c.name);
    rows.extend(others.into_iter().map(|command| of_command(command, "Other commands")));
    let command = if cfg!(target_os = "macos") { "Command" } else { "Ctrl" };
    rows.extend(FIXED.iter().map(|(name, text, by)| Row {
        id: None,
        name: (*name).to_string(),
        icon: icons::LOCK,
        group: SAME,
        keys: None,
        fixed: Some(text.replace("{command}", command)),
        by,
        when: When::Always,
        changed: false,
    }));
    rows
}

impl Row {
    /// Whether pressing `keys` is a way to find it.
    pub fn has(&self, keys: &KeyboardShortcut) -> bool {
        self.keys.as_ref() == Some(keys) || self.by.contains(&keys.logical_key)
    }

    /// Whether both have the same keys and count at the same time.
    pub fn clashes(&self, other: &Self) -> bool {
        let apart = |two: &[&str; 2]| {
            let is = |row: &Self| row.id.as_deref().is_some_and(|id| two.contains(&id));
            is(self) && is(other)
        };
        self.keys.is_some() && self.keys == other.keys && self.when == other.when && !APART.iter().any(apart)
    }
}

/// Which rows have the keys of another one: for each the names of those.
pub fn clashes(rows: &[Row]) -> HashMap<usize, Vec<String>> {
    let mut by_keys: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if let Some(keys) = &row.keys {
            by_keys.entry(write(keys)).or_default().push(i);
        }
    }
    let mut out: HashMap<usize, Vec<String>> = HashMap::new();
    for same in by_keys.into_values().filter(|same| same.len() > 1) {
        for &i in &same {
            let others = same.iter().filter(|&&j| j != i && rows[i].clashes(&rows[j]));
            let names: Vec<String> = others.map(|&j| rows[j].name.clone()).collect();
            if !names.is_empty() {
                out.insert(i, names);
            }
        }
    }
    out
}

impl Keys {
    /// Gives `id` other keys, or none. Only what is other than in the set is
    /// kept.
    pub fn set(&mut self, id: &str, keys: Option<KeyboardShortcut>) {
        if keys == in_set(self.like, id) {
            self.changed.remove(id);
        } else {
            let text = keys.as_ref().map_or_else(String::new, write);
            self.changed.insert(id.to_string(), text);
        }
        apply(self);
    }

    pub fn reset(&mut self, id: &str) {
        self.changed.remove(id);
        apply(self);
    }
}

/// What the keys do while tool `id` is in use: the keys, and what for.
pub fn of_tool(ctx: &Context, id: &str, solid: bool) -> Vec<(String, &'static str)> {
    let key = |id: &str| text(ctx, id);
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    let mut rows: Vec<(String, &'static str)> = Vec::new();
    let axes = [key("drag.x"), key("drag.y"), key("drag.z")];
    let axes = axes[..if solid { 3 } else { 2 }].join(" ");
    match id {
        "ruler" => rows.extend([
            ("Drag".into(), "Measure from point to point"),
            (command.to_string(), "Let go of corners and edges"),
            ("Esc".into(), "Put it away"),
        ]),
        crate::painter::TILES => {
            rows.extend([
                ("B R L F S E".into(), "Brush to eraser, as in the bar"),
                ("Right click".into(), "Pick a tile, or several"),
                ("Shift click".into(), "A line from the last tile"),
                (format!("{command} Shift drag"), "A rectangle"),
                ("X Y Z".into(), "Flip and turn"),
                ("D".into(), "Chosen tiles by chance"),
                (format!("{command} 1 to 9"), "Keep the chosen tiles"),
                ("1 to 9".into(), "Take them again"),
                ("Alt wheel".into(), "The next layer"),
                ("H".into(), "Show the others clearly"),
                ("W".into(), "Select equal tiles that touch"),
                ("Shift, Alt".into(), "Select more, or less"),
                (format!("{command} C X V"), "Copy, cut and paste"),
                ("Delete".into(), "Empty the selected cells"),
                (format!("{} drag", key("view.hand")), "Move the view"),
                ("Esc".into(), "Stop painting"),
            ]);
            return rows;
        }
        crate::blocks::BLOCKS => {
            rows.extend([
                ("1 to 5".into(), "Brush to eraser, as in the bar"),
                ("Right click".into(), "Go on with the block there"),
                ("R, Shift R".into(), "Turn it"),
                ("Q E".into(), "One level down, or up"),
                ("H".into(), "Hide what is over the level"),
                ("Shift".into(), "In place of the block there"),
                ("Shift drag".into(), "Straight, or a square"),
                (format!("{command} click"), "Take away, with any tool"),
                ("Right drag".into(), "Look around; W A S D fly"),
                ("Esc".into(), "Stop building"),
            ]);
            return rows;
        }
        crate::land::TERRAIN => {
            rows.extend([
                ("1 to 5".into(), "Raise to paint, as in the bar"),
                ("Shift".into(), "Lower, or take paint away"),
                (command.to_string(), "Smooth, with any tool"),
                ("[ ]".into(), "The size of the brush"),
                ("Shift [ ]".into(), "How strong it is"),
                ("Right click".into(), "Take the height or layer there"),
                ("Wheel".into(), "How wide a ramp gets"),
                ("Right drag".into(), "Look around; W A S D fly"),
                ("Esc".into(), "Stop shaping"),
            ]);
            return rows;
        }
        crate::tools::path::PATH => {
            rows.extend([
                ("Click".into(), "One more point"),
                ("Drag".into(), "Bend it there, with handles"),
                ("Shift".into(), "Straight across, or half between"),
                (command.to_string(), "Let go of the grid and corners"),
                ("1 2 3".into(), "Straight, smooth, with handles"),
                ("O".into(), "Closed, or open"),
                ("Backspace".into(), "Take the last point back"),
                (format!("{} drag", key("view.hand")), "Move the view"),
                ("Enter, Esc".into(), "Done"),
            ]);
            return rows;
        }
        "select" => rows.extend([
            ("Click".into(), "Select; again for what is behind"),
            ("Drag →".into(), "Select what is all inside"),
            ("Drag ←".into(), "Select what it touches"),
            ("Shift".into(), "Add to the selection"),
            (command.to_string(), "Take out of the selection"),
        ]),
        _ => {
            rows.extend([
                (axes, "Keep to an axis, in a drag"),
                (format!("Shift {}", key("drag.x")), "Keep to the others"),
                ("0 to 9".into(), "Exactly that far"),
                (command.to_string(), "Steps on or off"),
                ("Shift".into(), "Ten times finer"),
                ("Alt".into(), "Drag a copy, by a handle"),
            ]);
            if id == "move" {
                rows.push((format!("{} drag", key("move.corner")), "Lay a corner on a corner"));
            }
            rows.push(("Esc".into(), "Put everything back"));
        }
    }
    if id != "ruler" {
        rows.push((key("view.frame"), "Show the selection large"));
        rows.push((key("view.local"), "Own axes, or the world's"));
    }
    if solid {
        let fly = ["fly.ahead", "fly.left", "fly.back", "fly.right"].map(key).concat();
        rows.push((format!("Right + {fly}"), "Fly"));
        rows.push(("Alt drag".into(), "Turn around it"));
    } else {
        rows.push((format!("{} drag", key("view.hand")), "Move the view"));
    }
    rows.retain(|(keys, _)| !keys.trim().is_empty());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_as_they_are_read_and_no_set_clashes() {
        for text in ["Command+Shift+P", "Ctrl+Space", "Alt+H", "Comma", "F10", "Questionmark"] {
            let keys = read(text).unwrap();
            assert_eq!(read(&write(&keys)), Some(keys), "{text}");
        }
        let ctx = Context::default();
        // Before the first frame it has no fonts.
        ctx.run_ui(eframe::egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        for like in Like::ALL {
            for (id, text) in like.changes() {
                assert!(usual(id).is_some() || commands::find(id).is_some(), "{id} is gone");
                assert!(text.is_empty() || read(text).is_some(), "{text}");
            }
            let keys = Keys {
                like,
                ..Keys::default()
            };
            apply(&keys);
            let rows = all(&ctx, &keys);
            let clashes = clashes(&rows);
            assert!(clashes.is_empty(), "{like:?}: {clashes:?}");
        }
        apply(&Keys::default());
    }

    #[test]
    fn only_what_is_other_is_kept_and_what_nobody_knows_stays() {
        let mut keys = Keys::default();
        keys.changed.insert("crab.pinch".into(), "Command+9".into());
        let to = read("Command+J");
        keys.set("play.start", to);
        assert_eq!(of("play.start"), to);
        assert_eq!(keys.changed.len(), 2);
        keys.set("play.start", usual("play.start"));
        assert_eq!(keys.changed.keys().collect::<Vec<_>>(), ["crab.pinch"]);
        assert_eq!(of("play.start"), read("F5"));
        apply(&Keys::default());
    }
}
