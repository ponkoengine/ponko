//! The things a menu is made of, as the Add list shows them, and what each
//! is when it is new.

use serde_json::{Value, json};

use crate::icons;

pub struct Kind {
    /// As it stands in the file.
    pub kind: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    /// Under which heading it is in the Add list.
    pub group: &'static str,
    /// What else somebody may call it, for the search.
    pub words: &'static str,
    pub help: &'static str,
    /// What is in a new one, besides its kind.
    new: fn() -> Value,
}

pub const GROUPS: [&str; 4] = ["Boxes", "Text and Pictures", "Controls", "Data"];

macro_rules! kinds {
    ($($kind:literal $name:literal $icon:ident $group:literal $words:literal $help:literal $new:tt;)*) => {
        pub const ALL: &[Kind] = &[$(Kind {
            kind: $kind, name: $name, icon: icons::$icon, group: GROUPS[$group], words: $words, help: $help,
            new: || json!($new),
        },)*];
    };
}

kinds! {
    "panel" "Box" SQUARE 0 "panel frame card background window" "A box with a background and room round what is in it." {};
    "row" "Row" COLUMNS 0 "horizontal side beside" "Things side by side." {};
    "column" "Column" ROWS 0 "vertical stack below" "Things below each other." {};
    "grid" "Grid" GRID_FOUR 0 "table cells inventory slots" "Things in columns and rows." { "layout": { "columns": 2 } };
    "scroll" "Scroll Box" ARROWS_OUT_LINE_VERTICAL 0 "scrolling long" "What is in it scrolls when it is longer."
        { "layout": { "height": 200 } };
    "tabs" "Tabs" BROWSERS 0 "tabs pages" "Pages with a row of names to switch between them."
        { "children": [
            { "kind": "tab", "text": "First", "children": [{ "kind": "label", "text": "The first page" }] },
            { "kind": "tab", "text": "Second", "children": [{ "kind": "label", "text": "The second page" }] }
        ] };
    "tab" "Page" FILE 0 "tab page" "One page; its text is the name of the tab." { "text": "Page" };
    "split" "Split" SQUARE_HALF 0 "divider two halves" "Two sides with a line between them to drag."
        { "children": [{ "kind": "panel" }, { "kind": "panel" }], "layout": { "height": 160 } };
    "window" "Window" APP_WINDOW 0 "move drag" "A window that the player moves about." { "text": "Window" };
    "slot" "Slot" SELECTION_PLUS 0 "place hole part" "In a part: where the things go that are put into it." {};

    "label" "Text" TEXT_T 1 "label words" "A line or a few of text." { "text": "Text" };
    "title" "Heading" TEXT_AA 1 "title headline big" "The heading of a screen." { "text": "Heading" };
    "image" "Picture" IMAGE 1 "image texture icon sprite" "A picture of your project."
        { "texture": "shape:square", "layout": { "width": 64, "height": 64 } };
    "progress" "Bar" BATTERY 1 "progress health loading mana" "A bar that is filled as far as a value: health, loading."
        { "value": 0.6, "layout": { "width": 180, "height": 14 } };
    "spinner" "Loading Dots" SPINNER_GAP 1 "spinner wait busy" "Dots that go round while something loads." {};

    "button" "Button" CURSOR_CLICK 2 "press click" "A button to press." { "text": "Button" };
    "toggle" "Tick Box" TOGGLE_LEFT 2 "toggle checkbox switch on off" "A box to tick, with a text beside it."
        { "text": "Switch it on", "value": true };
    "slider" "Slider" SLIDERS_HORIZONTAL 2 "volume range" "A handle to drag between nothing and all."
        { "value": 0.5, "layout": { "width": 200 } };
    "dropdown" "Choice" LIST 2 "dropdown select menu options" "One choice of several, which open when it is pressed."
        { "items": ["One", "Two", "Three"], "selected": 0, "layout": { "width": 200 } };
    "radio_group" "Radio Buttons" LIST_BULLETS 2 "radio group options" "One choice of several that are all seen."
        { "selected": 0, "children": [{ "kind": "radio", "text": "One" }, { "kind": "radio", "text": "Two" }] };
    "radio" "Radio Button" CIRCLE 2 "radio" "One of the things to choose from." { "text": "Another" };
    "text_input" "Text to Type" TEXTBOX 2 "input field name search" "A line that the player types in."
        { "placeholder": "Your name", "layout": { "width": 200 } };
    "number_field" "Number" HASH 2 "stepper amount count" "A number to type, or to step up and down."
        { "value": 1, "min": 0, "max": 10 };
    "key_binding" "Key to Press" KEYBOARD 2 "binding controls rebind" "Takes the next key or button that is pressed." {};
    "color_button" "Color" PALETTE 2 "colour picker" "Shows a colour, and opens a picker." { "value": "#ff8a3c" };
    "color_picker" "Color Picker" EYEDROPPER 2 "colour" "A square and strips to pick a colour from." { "value": "#ff8a3c" };

    "list" "List" LIST_BULLETS 3 "rows items shop inventory scores" "Rows that scroll, as many as the game has things."
        { "items": ["First", "Second", "Third"], "layout": { "height": 160 } };
    "table" "Table" TABLE 3 "columns scores" "Columns with names over them; code fills the rows."
        { "headers": ["Name", "Score"], "layout": { "height": 160 } };
    "chart" "Chart" ACTIVITY 3 "graph lines bars" "Lines or bars; code gives the numbers."
        { "layout": { "width": 240, "height": 120 } };
}

/// Things that can only be in one other kind, or that are added in another
/// way.
pub const INNER: [&str; 2] = ["tab", "radio"];

pub fn find(kind: &str) -> Option<&'static Kind> {
    ALL.iter().find(|k| k.kind == kind)
}

pub fn name(kind: &str) -> &'static str {
    match kind {
        "part" => "Part",
        _ => find(kind).map_or("Unknown", |k| k.name),
    }
}

pub fn icon(kind: &str) -> &'static str {
    match kind {
        "part" => icons::PUZZLE_PIECE,
        _ => find(kind).map_or(icons::QUESTION, |k| k.icon),
    }
}

/// Whether others can be in it.
pub fn holds(kind: &str) -> bool {
    matches!(
        kind,
        "panel"
            | "row"
            | "column"
            | "grid"
            | "button"
            | "scroll"
            | "tabs"
            | "tab"
            | "radio_group"
            | "split"
            | "window"
            | "part"
            | "slot"
    )
}

/// Whether it is a text and nothing around it.
pub fn is_words(kind: &str) -> bool {
    matches!(kind, "label" | "title")
}

/// Whether the player does something with it.
pub fn acts(kind: &str) -> bool {
    find(kind).is_some_and(|k| k.group == GROUPS[2] && k.kind != "radio") || matches!(kind, "list" | "tabs")
}

pub fn has_text(kind: &str) -> bool {
    matches!(
        kind,
        "label" | "title" | "button" | "toggle" | "radio" | "tab" | "text_input" | "window"
    )
}

/// A new node of `kind`.
pub fn new(kind: &str) -> Value {
    let mut node = json!({ "kind": kind });
    if let (Some(map), Some(Value::Object(more))) = (node.as_object_mut(), find(kind).map(|k| (k.new)())) {
        map.extend(more);
    }
    node
}

/// Those that `search` means, the ones whose names begin with it first.
pub fn search(search: &str) -> Vec<&'static Kind> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let fits = |k: &&Kind| {
        let all = format!("{} {} {}", k.name.to_lowercase(), k.kind, k.words);
        !INNER.contains(&k.kind) && words.iter().all(|word| all.contains(word.as_str()))
    };
    let mut found: Vec<_> = ALL.iter().filter(fits).collect();
    let first = words.first().cloned().unwrap_or_default();
    found.sort_by_key(|k| !k.name.to_lowercase().starts_with(&first));
    found
}

/// A screen to begin with.
pub struct Start {
    pub name: &'static str,
    pub icon: &'static str,
    pub help: &'static str,
    pub file: fn() -> Value,
}

pub const STARTS: &[Start] = &[
    Start {
        name: "Title Screen",
        icon: icons::HOUSE,
        help: "The name of the game and three buttons.",
        file: || {
            json!({ "focus": "play", "root": {
                "kind": "column",
                "layout": { "align": "center", "spread": "center", "gap": 32 },
                "children": [
                    { "kind": "column", "layout": { "align": "center", "gap": 6 }, "children": [
                        { "kind": "title", "text": "My Game", "text_size": 64 },
                        { "kind": "label", "text": "One line that makes people want to play." }
                    ] },
                    { "kind": "column", "layout": { "width": 260 }, "children": [
                        { "kind": "button", "name": "play", "text": "Play", "style": "primary", "action": "play" },
                        { "kind": "button", "name": "options", "text": "Options", "action": "options" },
                        { "kind": "button", "name": "quit", "text": "Quit", "action": "quit" }
                    ] }
                ]
            } })
        },
    },
    Start {
        name: "Pause",
        icon: icons::PAUSE,
        help: "A box over the game: go on, options, leave.",
        file: || {
            json!({ "focus": "continue", "root": { "kind": "panel", "children": [
                { "kind": "title", "text": "Paused" },
                { "kind": "button", "name": "continue", "text": "Continue", "style": "primary", "closes_screen": true },
                { "kind": "button", "name": "options", "text": "Options", "action": "options" },
                { "kind": "button", "name": "leave", "text": "Back to the title", "action": "leave" }
            ] } })
        },
    },
    Start {
        name: "Options",
        icon: icons::SLIDERS_HORIZONTAL,
        help: "Volume, language, full screen.",
        file: || {
            json!({
                "focus": "music",
                "examples": { "music": 0.7, "sounds": 0.9, "language": 0, "fullscreen": true },
                "root": { "kind": "panel", "layout": { "width": 480, "gap": 16 }, "children": [
                    { "kind": "title", "text": "Options" },
                    { "kind": "grid", "layout": { "columns": [1, 2], "align": "center", "gap": [16, 12] }, "children": [
                        { "kind": "label", "text": "Music" },
                        { "kind": "slider", "name": "music", "action": "music", "value": "{music}",
                          "accessible_name": "Music" },
                        { "kind": "label", "text": "Sounds" },
                        { "kind": "slider", "name": "sounds", "action": "sounds", "value": "{sounds}",
                          "accessible_name": "Sounds" },
                        { "kind": "label", "text": "Language" },
                        { "kind": "dropdown", "name": "language", "action": "language",
                          "items": ["English", "Deutsch", "Español"], "selected": "{language}",
                          "accessible_name": "Language" },
                        { "kind": "label", "text": "Full screen" },
                        { "kind": "toggle", "name": "fullscreen", "action": "fullscreen", "value": "{fullscreen}",
                          "accessible_name": "Full screen" }
                    ] },
                    { "kind": "row", "layout": { "spread": "end" }, "children": [
                        { "kind": "button", "name": "done", "text": "Done", "style": "primary",
                          "closes_screen": true, "layout": { "min_width": 120 } }
                    ] }
                ] }
            })
        },
    },
    Start {
        name: "HUD",
        icon: icons::GAUGE,
        help: "Health and a counter over the running game.",
        file: || {
            json!({
                "examples": { "health": 0.7, "coins": 24, "goal": "Find the way out" },
                "root": { "kind": "column", "children": [
                    { "kind": "row", "name": "life", "layout": { "pin": "top_left", "offset": [24, 24] }, "children": [
                        { "kind": "label", "text": "Health" },
                        { "kind": "progress", "value": "{health}", "accent": "#e5484d",
                          "layout": { "width": 220, "height": 16 } }
                    ] },
                    { "kind": "row", "name": "money", "layout": { "pin": "top_right", "offset": [-24, 24] }, "children": [
                        { "kind": "label", "text": "Coins" },
                        { "kind": "label", "text": "{coins}", "text_size": 28, "color": "accent" }
                    ] },
                    { "kind": "label", "name": "goal", "text": "{goal}",
                      "layout": { "pin": "bottom", "offset": [0, -28] } }
                ] }
            })
        },
    },
    Start {
        name: "Dialogue",
        icon: icons::CHAT_TEXT,
        help: "Who speaks, what they say, and two answers.",
        file: || {
            json!({
                "focus": "yes",
                "examples": { "who": "Mira", "words": "The bridge is gone. Will you help me build a new one?" },
                "root": { "kind": "column", "children": [
                    { "kind": "panel", "layout": { "pin": "bottom", "offset": [0, -32], "width": 720, "gap": 10 },
                      "children": [
                        { "kind": "label", "text": "{who}", "text_size": 22, "color": "accent" },
                        { "kind": "label", "text": "{words}", "wrap": true, "layout": { "min_height": 56 } },
                        { "kind": "row", "layout": { "spread": "end" }, "children": [
                            { "kind": "button", "name": "yes", "text": "I will help", "style": "primary",
                              "action": "yes" },
                            { "kind": "button", "name": "no", "text": "Not now", "action": "no" }
                        ] }
                    ] }
                ] }
            })
        },
    },
    Start {
        name: "List",
        icon: icons::LIST_BULLETS,
        help: "Things to choose from: saved games, levels, scores.",
        file: || {
            json!({ "focus": "things", "root": { "kind": "panel", "layout": { "width": 480 }, "children": [
                { "kind": "title", "text": "Choose One" },
                { "kind": "list", "name": "things", "items": ["The first", "The second", "The third"],
                  "action": "choose", "layout": { "height": 220 } },
                { "kind": "row", "layout": { "spread": "end" }, "children": [
                    { "kind": "button", "name": "back", "text": "Back", "closes_screen": true },
                    { "kind": "button", "name": "open", "text": "Open", "style": "primary", "action": "open" }
                ] }
            ] } })
        },
    },
];

/// A whole file with what `start` says in it.
pub fn whole(start: Value) -> Value {
    let mut file = json!({ "format": "ponko-ui", "version": 1 });
    if let (Some(map), Value::Object(more)) = (file.as_object_mut(), start) {
        map.extend(more);
    }
    file
}

/// A menu with nothing in it.
pub fn blank() -> Value {
    whole(json!({ "root": { "kind": "column" } }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::ui::UiFile;

    fn problems(file: &Value) -> Vec<String> {
        let file = UiFile::parse(&file.to_string()).unwrap();
        file.problems().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn everything_in_the_add_list_is_right_for_the_engine() {
        for kind in ALL {
            let node = new(kind.kind);
            let inside = match kind.kind {
                "tab" => json!({ "kind": "tabs", "children": [node] }),
                "radio" => json!({ "kind": "radio_group", "children": [node] }),
                _ => node,
            };
            let file = whole(json!({ "root": { "kind": "column", "children": [inside] } }));
            assert_eq!(problems(&file), Vec::<String>::new(), "{}", kind.kind);
        }
    }

    #[test]
    fn the_ready_screens_are_right_and_can_be_used_with_a_controller() {
        for start in STARTS {
            let file = whole((start.file)());
            assert_eq!(problems(&file), Vec::<String>::new(), "{}", start.name);
            let names = crate::menus::tree::names(&file);
            if let Some(focus) = file["focus"].as_str() {
                assert!(names.iter().any(|name| name == focus), "{}", start.name);
            }
        }
    }

    #[test]
    fn everybody_finds_a_thing_by_their_own_word_for_it() {
        for (word, kind) in [
            ("health", "progress"),
            ("checkbox", "toggle"),
            ("but", "button"),
            ("text", "label"),
        ] {
            assert_eq!(search(word)[0].kind, kind, "{word}");
        }
    }
}
