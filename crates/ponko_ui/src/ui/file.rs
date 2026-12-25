//! UI files (`"format": "ponko-ui"`): menus and HUDs that are data. This is
//! the format: which kinds of node there are and which keys each has. One
//! table says it, and reading a file, what is said of a wrong one, and what
//! an editor is told ([`schema`]) all come from it. `file_tree` makes nodes
//! of what is read here.

use serde_json::{Map, Value};

use super::file_text::{self, Spot};
use super::file_when::{self, CONDITIONS, Rule};
use crate::color::Color;
use crate::error::{Error, ErrorKind};
use ponko_reflect::FieldNotes;
use ponko_reflect::parts::Part;
use ponko_reflect::{ValueSchema, schema_item};

/// What a file says first, to be known as a UI.
#[doc(hidden)]
pub const FORMAT: &str = "ponko-ui";
pub(crate) const VERSION: u64 = 1;

::inventory::submit! { Part::File(|| schema_item(FORMAT, Some(&schema()), None)) }

/// How deep nodes may be in each other.
const DEEPEST: usize = 48;

macro_rules! kinds {
    ($($kind:ident $name:literal $help:literal,)*) => {
        /// What a node of a UI file is.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[doc(hidden)]
        pub enum Kind { $($kind,)* }
        impl Kind {
            pub const ALL: &[Kind] = &[$(Kind::$kind,)*];
            pub fn name(self) -> &'static str {
                match self { $(Kind::$kind => $name,)* }
            }
            pub fn help(self) -> &'static str {
                match self { $(Kind::$kind => $help,)* }
            }
        }
    };
}

kinds! {
    Panel "panel" "A box with a background and room round what is in it.",
    Row "row" "Children side by side, with nothing drawn.",
    Column "column" "Children below each other, with nothing drawn.",
    Grid "grid" "Children in columns, with nothing drawn.",
    Label "label" "Text.",
    Title "title" "The heading of a screen.",
    Button "button" "A button. What is in it belongs to it.",
    Image "image" "A picture, as large as its file unless a size is given.",
    Scroll "scroll" "A box whose content scrolls when it is longer.",
    TextInput "text_input" "A line the player types in.",
    Toggle "toggle" "A box to tick, with a text beside it.",
    Slider "slider" "A handle to drag from 0 to 1.",
    Dropdown "dropdown" "One choice of several, which open when it is pressed.",
    Tabs "tabs" "Pages with a row of names to switch between them. Its children are `tab`s.",
    Tab "tab" "One page of `tabs`; its text is the name.",
    RadioGroup "radio_group" "One choice of several that are all seen. Its children are `radio`s.",
    Radio "radio" "One choice of a `radio_group`.",
    Progress "progress" "A bar filled from 0 to 1: health, loading.",
    Spinner "spinner" "Dots going round while something loads.",
    NumberField "number_field" "A number to type, or to step up and down.",
    KeyBinding "key_binding" "A field that takes the next key or button pressed.",
    List "list" "Rows that scroll; only those seen are nodes.",
    Split "split" "Two children with a line between them to drag.",
    Window "window" "A window the player moves and resizes.",
    ColorPicker "color_picker" "A square and strips to pick a colour from.",
    ColorButton "color_button" "A button that shows a colour and opens a picker.",
    Table "table" "Columns with headers; code fills the rows.",
    Chart "chart" "Lines or bars; code gives the numbers.",
    Part "part" "Another UI file, put in here: a card, a button with an icon, a frame.",
    Slot "slot" "In a file that is used as a part: where the `children` go that it is given. What is in it stands there without any.",
}

impl Kind {
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == name)
    }

    pub(super) fn has_text(self) -> bool {
        use Kind::*;
        matches!(self, Label | Title | Button | Toggle | Radio | Tab | TextInput | Window)
    }

    /// Whether other nodes can be in it.
    pub(super) fn holds(self) -> bool {
        use Kind::*;
        matches!(
            self,
            Panel | Row | Column | Grid | Button | Scroll | Tabs | Tab | RadioGroup | Split | Window | Part | Slot
        )
    }

    /// Whether it can be a whole screen. Another kind stands in a box then,
    /// when its file isn't used as a part.
    pub(super) fn can_be_screen(self) -> bool {
        matches!(self, Kind::Panel | Kind::Row | Kind::Column | Kind::Grid)
    }

    /// Whether the player does something with it.
    pub(super) fn acts(self) -> bool {
        acts(self) && self != Kind::Split
    }

    fn has_value(self) -> bool {
        use Kind::*;
        matches!(
            self,
            Toggle | Slider | Progress | NumberField | Split | ColorPicker | ColorButton
        )
    }

    fn chooses(self) -> bool {
        matches!(self, Kind::Dropdown | Kind::Tabs | Kind::RadioGroup | Kind::List)
    }
}

/// What a key takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Takes {
    /// Yes or no.
    Flag,
    Number,
    /// A number from 0 on.
    Positive,
    Count,
    Text,
    /// The name of a file of this kind.
    File(&'static str),
    Color,
    /// One of these words.
    Word(&'static [&'static str]),
    /// A list of these words.
    Words(&'static [&'static str]),
    /// The names of nodes by the directions they are in.
    Neighbors,
    /// A number, a share of the parent, `fill` or `auto`.
    Length,
    /// `[x, y]`.
    Pair,
    /// One number, or one across and one down.
    OneOrTwo,
    /// One number, one across and one down, or left, top, right, bottom.
    Sides,
    /// `[left, top, width, height]`.
    Region,
    /// One radius, or four clockwise from the top left.
    Corners,
    /// How many columns, or the shares of their widths.
    Columns,
    /// Columns and rows it covers.
    Span,
    Texts,
    /// A number, yes or no, or a colour, by the kind.
    Value,
    Layout,
    Children,
    KindName,
    /// What a part's values are.
    Set,
    /// What is different in a part, by the names of its nodes.
    Changes,
    /// The colours that a theme names.
    Colors,
    /// The styles of a theme.
    Styles,
    /// The sounds of a theme.
    Sounds,
}

pub(super) struct Key {
    pub name: &'static str,
    pub takes: Takes,
    /// It can also be a value of the game, `"{name}"`.
    pub bound: bool,
    pub kinds: fn(Kind) -> bool,
    pub help: &'static str,
}

/// Every kind of node there is once parts are in place.
fn all(k: Kind) -> bool {
    !matches!(k, Kind::Part | Kind::Slot)
}
/// Those that have a place of their own.
fn placed(k: Kind) -> bool {
    k != Kind::Slot
}
fn drawn(k: Kind) -> bool {
    all(k) && k != Kind::Tab
}
fn boxed(k: Kind) -> bool {
    drawn(k) && !matches!(k, Kind::Row | Kind::Column | Kind::Grid)
}
fn texts(k: Kind) -> bool {
    k.has_text() || matches!(k, Kind::Dropdown | Kind::NumberField | Kind::KeyBinding | Kind::List)
}
fn words(k: Kind) -> bool {
    matches!(k, Kind::Label | Kind::Title | Kind::Button)
}
fn stated(k: Kind) -> bool {
    use Kind::*;
    boxed(k) && !matches!(k, Progress | Spinner | Chart | Table | Image)
}
fn acts(k: Kind) -> bool {
    use Kind::*;
    matches!(
        k,
        Button
            | TextInput
            | Toggle
            | Slider
            | Dropdown
            | Tabs
            | RadioGroup
            | NumberField
            | KeyBinding
            | List
            | Split
            | ColorPicker
            | ColorButton
    )
}

macro_rules! keys {
    ($($name:literal $takes:expr, $bound:literal, $kinds:expr, $help:literal;)*) => {
        &[$(Key { name: $name, takes: $takes, bound: $bound, kinds: $kinds, help: $help },)*]
    };
}

const PINS: &[&str] = &[
    "top_left",
    "top",
    "top_right",
    "left",
    "center",
    "right",
    "bottom_left",
    "bottom",
    "bottom_right",
    "fill",
];
/// The directions of `neighbors`, as [`UiDirection`](super::UiDirection) has
/// them.
pub(super) const WAYS: &[&str] = &["up", "down", "left", "right"];
const ALIGNS: &[&str] = &["start", "center", "end", "stretch"];

/// The keys of a node, in the order they are written.
pub(super) const NODE_KEYS: &[Key] = {
    use Takes::*;
    keys! {
        "kind" KindName, false, |_| true, "What it is.";
        "name" Text, false, placed, "What code calls it. One of a kind in the file.";
        "file" File("ui"), false, |k| k == Kind::Part, "The UI file it is.";
        "set" Set, false, |k| k == Kind::Part,
            "What the values of that file are: `{ \"price\": 30 }`, or a value of this file, `{ \"price\": \"{best_price}\" }`.";
        "change" Changes, false, |k| k == Kind::Part,
            "What is different here, by the names of the nodes in that file: `{ \"icon\": { \"layout\": { \"width\": 48 } } }`.";
        "text" Text, false, Kind::has_text,
            "What it says. `{coins}` is a value of the game, `{seconds:1}` a number with one decimal; `{{` is a brace.";
        "text_key" Text, false, Kind::has_text, "Its text by its name in the string tables, instead of `text`.";
        "style" Text, false, drawn,
            "The look it has, by its name in the theme file. `primary` is the one button a screen is about, and is always there.";
        "action" Text, false, acts, "The word code asks for when the player used it.";
        "sound" File("sound"), false, acts, "What is heard when it is used, instead of the sound that the theme has for all.";
        "silent" Flag, false, drawn, "Whether it, and what is in it, makes no sound.";
        "closes_screen" Flag, false, |k| k == Kind::Button, "Pressing it closes the screen, as Escape does.";
        "neighbors" Neighbors, false, acts,
            "Which node has the focus next, up, down, left or right of it, with the arrow keys or a controller: `{ \"down\": \"quit\" }`. The nearest one where it says nothing.";
        "shown" Flag, true, placed, "Whether it is there. One that isn't takes no room.";
        "enabled" Flag, true, acts, "Whether it can be used.";
        "value" Value, true, Kind::has_value,
            "What it stands at: 0 to 1 for a slider, a bar and a split's first share, `true` for a ticked box, the number of a number field, a colour.";
        "min" Number, false, |k| k == Kind::NumberField, "The least number.";
        "max" Number, false, |k| k == Kind::NumberField, "The largest number.";
        "step" Number, false, |k| k == Kind::NumberField, "How far one press goes.";
        "items" Texts, false, |k| matches!(k, Kind::Dropdown | Kind::List), "What there is to choose from.";
        "item_keys" Texts, false, |k| matches!(k, Kind::Dropdown | Kind::List),
            "The same by their names in the string tables.";
        "selected" Count, true, Kind::chooses, "Which one is chosen, the first being 0.";
        "row" File("ui"), false, |k| k == Kind::List, "The UI file that draws a row. Code says what each shows.";
        "empty" Text, false, |k| k == Kind::List, "What a list that code fills says when it has no rows.";
        "empty_key" Text, false, |k| k == Kind::List, "The same by its name in the string tables.";
        "columns" Count, false, |k| k == Kind::List, "How many are side by side in a row.";
        "row_height" Positive, false, |k| matches!(k, Kind::List | Kind::Table), "How high a row is.";
        "headers" Texts, false, |k| k == Kind::Table, "The names over the columns.";
        "chart" Word(&["line", "bars", "sparkline"]), false, |k| k == Kind::Chart, "How the numbers are drawn.";
        "placeholder" Text, false, |k| matches!(k, Kind::TextInput | Kind::KeyBinding), "What it shows, faintly, until something is typed; what a key_binding shows while it waits for a key.";
        "placeholder_key" Text, false, |k| matches!(k, Kind::TextInput | Kind::KeyBinding), "The same by its name in the string tables.";
        "max_length" Count, false, |k| k == Kind::TextInput, "The most characters the player can type.";
        "texture" File("image"), true, boxed, "The picture it shows, or that is its background.";
        "region" Region, false, boxed,
            "The part of the picture that is shown, in its pixels: `[left, top, width, height]`. A card out of the image that holds all of them.";
        "slice" Positive, false, boxed,
            "How many pixels of the picture's edge keep their size when it is stretched.";
        "tiled" Flag, false, boxed, "The picture, or what is between its edges, repeats instead of being stretched.";
        "layout" Layout, false, placed, "Where it is and how large, and how its children are laid out.";
        "color" Color, true, |k| texts(k) || k == Kind::Image || k == Kind::Spinner,
            "The colour of its text or of what tints its picture.";
        "text_size" Positive, false, texts, "How high a line of its text is.";
        "font" File("font"), false, texts, "The font of its text.";
        "text_align" Word(&["start", "center", "end"]), false, texts, "Where each line of its text is.";
        "wrap" Flag, false, words, "Whether long text goes on in the next line.";
        "fit" Positive, false, |k| matches!(k, Kind::Label | Kind::Title),
            "Text that is too long gets smaller, down to this size.";
        "rich" Flag, false, words, "Its text has marks in it: `[b]bold[/b]`, `[color=#f80]`.";
        "italic" Flag, false, words, "Whether its text is slanted.";
        "background" Color, true, drawn, "The colour of its box.";
        "hover" Color, true, stated, "The colour of its box under the pointer.";
        "pressed" Color, true, stated, "The colour of its box while it is pressed.";
        "disabled" Color, true, stated, "The colour of its box when it can't be used.";
        "accent" Color, true, |k| stated(k) || matches!(k, Kind::Progress | Kind::Chart), "The colour of what it marks or fills, and of the ring when it has the focus.";
        "border" Color, true, boxed, "The colour of its edge.";
        "border_width" Positive, false, boxed, "How wide its edge is.";
        "radius" Corners, false, boxed, "How round its corners are: one number, or four clockwise from the top left.";
        "turn" Number, false, |k| matches!(k, Kind::Label | Kind::Title | Kind::Image | Kind::Panel | Kind::Button),
            "How far it, and what is in it, is turned, in degrees clockwise. It is pressed where it is drawn.";
        "pivot" Pair, false, |k| matches!(k, Kind::Label | Kind::Title | Kind::Image | Kind::Panel | Kind::Button),
            "What it is turned and scaled around: `[0, 0]` is its top left, `[1, 1]` its bottom right. Without, its middle.";
        "glides" Positive, false, |k| all(k) && k.holds(),
            "How many seconds its children take to a new place, instead of being there at once.";
        "clip" Flag, false, |k| all(k) && k.holds(), "Whether what sticks out of it is cut off.";
        "pointer_events" Flag, false, all, "Whether it stops the pointer. Without, what is behind it is pressed.";
        "draggable" Flag, true, drawn, "Whether the player can drag it onto something.";
        "drop_target" Flag, false, drawn, "Whether something can be dropped on it.";
        "resizable" Flag, false, |k| k == Kind::Window, "Whether the player can change its size.";
        "closable" Flag, false, |k| k == Kind::Window, "Whether it has a button that closes it.";
        "collapsible" Flag, false, |k| k == Kind::Window, "Whether it can be folded to its title.";
        "tooltip" Text, false, drawn, "What is shown when the pointer rests on it.";
        "tooltip_key" Text, false, drawn, "The same by its name in the string tables.";
        "accessible_name" Text, false, all, "What a screen reader calls it, if not by its text.";
        "accessible_name_key" Text, false, all, "The same by its name in the string tables.";
        "accessible_description" Text, false, all, "What a screen reader says after the name.";
        "live" Word(&["off", "polite", "assertive"]), false, all, "Whether a screen reader says when it changes.";
        "fine" Words(super::check::WORDS), false, all, "What a check of the screen finds here and is meant to be so.";
        "children" Children, false, Kind::holds, "What is in it.";
    }
};

/// The keys of a `layout`, in the order they are written.
pub(super) const LAYOUT_KEYS: &[Key] = {
    use Takes::*;
    keys! {
        "pin" Word(PINS), false, placed,
            "Takes it out of the row or column and puts it at this place of its parent; `fill` covers the parent.";
        "offset" Pair, false, placed, "How far from where it is pinned, right and down.";
        "width" Length, false, placed, "A number, `\"50%\"` of the parent, `fill` for what is left, `auto` for its content's.";
        "height" Length, false, placed, "The same, down.";
        "min_width" Positive, false, placed, "It is never narrower. Beside a number as `width`, it can shrink down to this when there is too little room.";
        "max_width" Positive, false, placed, "It is never wider.";
        "min_height" Positive, false, placed, "It is never lower; beside a number as `height`, it can shrink down to this.";
        "max_height" Positive, false, placed, "It is never higher.";
        "aspect" Positive, false, placed, "Its width for each unit of its height: 1.78 for 16 by 9.";
        "grow" Positive, false, placed, "Its share of the room its siblings leave.";
        "align_self" Word(ALIGNS), false, placed, "Where it is across its parent's flow, whatever `align` says there.";
        "span" Span, false, placed, "In a grid: how many columns it covers, or `[columns, rows]`.";
        "margin" Sides, false, placed, "Room outside its edge.";
        "bleed" Flag, false, placed,
            "Whether it goes to the edges of the window, under a phone's notch too: a background, a bar's colour.";
        "mirror" Flag, false, placed,
            "`false` keeps left and right as they are in a language written from right to left.";
        "flow" Word(&["column", "row", "grid"]), false, Kind::holds, "How its children follow each other.";
        "columns" Columns, false, Kind::holds,
            "In a grid: how many, or the shares of their widths, `[2, 1]`.";
        "row_height" Positive, false, Kind::holds, "In a grid: how high every row is.";
        "wrap" Flag, false, Kind::holds, "Whether a full row goes on in the next one.";
        "gap" OneOrTwo, false, Kind::holds, "Room between its children, or `[across, down]`.";
        "padding" Sides, false, placed,
            "Room between its edge and what is in it: one number, `[across, down]` or `[left, top, right, bottom]`.";
        "align" Word(ALIGNS), false, Kind::holds, "Where its children are across the flow.";
        "spread" Word(&["start", "center", "end", "between"]), false, Kind::holds,
            "Where its children are along the flow when there is room left.";
    }
};

/// The keys of a file, in the order they are written.
const FILE_KEYS: [(&str, &str); 8] = [
    ("format", "What the file is."),
    ("version", "The version of the format."),
    (
        "theme",
        "The theme file of this screen alone. Without, it has the game's.",
    ),
    (
        "focus",
        "The name of the node that has the focus when the screen opens.",
    ),
    (
        "safe_area",
        "Whether what is in it keeps clear of a phone's notch and corners. Without, it does, and a background reaches the edges.",
    ),
    (
        "examples",
        "Values to show while the file is edited. The game never shows them.",
    ),
    (
        "when",
        "What some nodes get instead in a small window, on an upright phone or with another device.",
    ),
    ("root", "The screen."),
];

/// The place of a key where a new one is written.
pub(super) fn key_order(key: &str) -> usize {
    let file = FILE_KEYS.iter().position(|(k, _)| *k == key);
    let node = || NODE_KEYS.iter().position(|k| k.name == key);
    let layout = || LAYOUT_KEYS.iter().position(|k| k.name == key);
    // The conditions of a rule stand before what it changes.
    if let Some(at) = CONDITIONS.iter().position(|(k, ..)| *k == key) {
        return at;
    }
    let other = file.or_else(node).or_else(layout);
    other.map_or(usize::MAX, |at| at + CONDITIONS.len())
}

/// What is said about a node besides its text. The game's values go into it.
pub(super) const SAID: [&str; 3] = ["tooltip", "accessible_name", "accessible_description"];

/// The name in `"{name}"`.
pub(super) fn bound_name(text: &str) -> Option<&str> {
    let name = text.strip_prefix('{')?.strip_suffix('}')?;
    (!name.is_empty() && !name.contains(['{', '}'])).then_some(name)
}

impl Takes {
    /// What is wrong with `value` for this key: what it should be.
    pub(super) fn refuses(self, value: &Value) -> Option<String> {
        let number = |v: &Value| v.as_f64().is_some_and(|n| (n as f32).is_finite());
        let positive = |v: &Value| number(v) && v.as_f64().is_some_and(|n| n >= 0.0);
        let numbers = |sizes: &[usize], ok: &dyn Fn(&Value) -> bool| match value {
            Value::Array(list) => sizes.contains(&list.len()) && list.iter().all(ok),
            one => sizes.contains(&1) && ok(one),
        };
        let (good, what) = match self {
            Takes::Flag => (value.is_boolean(), "true or false"),
            Takes::Number => (number(value), "a number"),
            Takes::Positive => (positive(value), "a number from 0 on"),
            Takes::Count => (value.as_u64().is_some_and(|n| n <= 1 << 24), "a whole number"),
            Takes::Text => (value.is_string(), "a text"),
            Takes::File(_) => (value.as_str().is_some_and(|s| !s.is_empty()), "the name of a file"),
            Takes::Color => (
                value.as_str().is_some_and(known_color),
                "a colour: \"#rrggbb\", \"#rrggbbaa\" or a name that the theme has for one, such as \"accent\"",
            ),
            Takes::Word(words) => {
                let given = value.as_str().unwrap_or_default();
                if words.contains(&given) {
                    return None;
                }
                let hint = near(given, words);
                return Some(format!("one of {}{hint}", words.join(", ")));
            }
            Takes::Words(words) => {
                let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
                let known = |v: &Value| v.as_str().is_some_and(|word| words.contains(&word));
                if value.is_array() && list.iter().all(known) {
                    return None;
                }
                return Some(format!("a list of {}", words.join(", ")));
            }
            Takes::Neighbors => (
                value.as_object().is_some_and(|o| {
                    o.iter()
                        .all(|(way, name)| WAYS.contains(&way.as_str()) && name.is_string())
                }),
                "the names of nodes, { \"up\": \"play\", \"down\": \"quit\" }, or \"left\" and \"right\"",
            ),
            Takes::Length => (
                positive(value) || value.as_str().is_some_and(|s| length(s).is_some()),
                "a number, \"50%\", \"fill\" or \"auto\"",
            ),
            Takes::Pair => (numbers(&[2], &number), "two numbers, [right, down]"),
            Takes::OneOrTwo => (numbers(&[1, 2], &positive), "a number, or [across, down]"),
            Takes::Sides => (
                numbers(&[1, 2, 4], &number),
                "a number, [across, down] or [left, top, right, bottom]",
            ),
            Takes::Region => (numbers(&[4], &positive), "four numbers, [left, top, width, height]"),
            Takes::Corners => (
                numbers(&[1, 4], &positive),
                "a number, or four, clockwise from the top left",
            ),
            Takes::Columns => (
                value.as_u64().is_some_and(|n| (1..=512).contains(&n))
                    || value
                        .as_array()
                        .is_some_and(|l| (1..=512).contains(&l.len()) && l.iter().all(positive)),
                "how many, or the shares of their widths, [2, 1]",
            ),
            Takes::Span => {
                let whole = |v: &Value| v.as_u64().is_some_and(|n| (1..=512).contains(&n));
                (numbers(&[1, 2], &whole), "how many columns, or [columns, rows]")
            }
            Takes::Texts => (
                value.as_array().is_some_and(|l| l.iter().all(Value::is_string)),
                "a list of texts",
            ),
            Takes::Value => (
                number(value) || value.is_boolean() || value.as_str().is_some_and(|s| s.parse::<Color>().is_ok()),
                "a number, true, false or a colour",
            ),
            Takes::Layout => (value.is_object(), "an object, { \"width\": 300 }"),
            Takes::Children => (value.is_array(), "a list of nodes"),
            Takes::KindName => (value.is_string(), "a word"),
            Takes::Set => (
                value
                    .as_object()
                    .is_some_and(|o| o.values().all(|v| v.is_string() || v.is_number() || v.is_boolean())),
                "an object of texts, numbers, true and false, { \"price\": 30 }",
            ),
            Takes::Changes => (
                value.as_object().is_some_and(|o| o.values().all(Value::is_object)),
                "an object of nodes, { \"icon\": { \"color\": \"accent\" } }",
            ),
            Takes::Colors => (value.is_object(), "an object, { \"danger\": \"#c0392b\" }"),
            Takes::Sounds => (value.is_object(), "an object, { \"confirm\": \"ui/click.ogg\" }"),
            Takes::Styles => (
                value.is_object(),
                "an object, { \"danger\": { \"background\": \"#c0392b\" } }",
            ),
        };
        (!good).then(|| what.to_string())
    }

    /// Its shape, for tools.
    pub(super) fn schema(self) -> ValueSchema {
        let words = |w: &[&str]| ValueSchema::enum_of(w.iter().copied());
        let numbers = || ValueSchema::array(ValueSchema::Number);
        match self {
            Takes::Flag => ValueSchema::Bool,
            Takes::Number => ValueSchema::Number,
            Takes::Positive => ValueSchema::Number.with(FieldNotes::new().limit(0.0..)),
            Takes::Count => ValueSchema::Unsigned,
            Takes::Text | Takes::KindName => ValueSchema::String,
            Takes::File(kind) => ValueSchema::String.with(FieldNotes::new().asset(kind)),
            Takes::Color => ValueSchema::String.with(FieldNotes::new().unit("color")),
            Takes::Word(list) => words(list),
            Takes::Words(list) => ValueSchema::array(words(list)),
            Takes::Neighbors => ValueSchema::map(ValueSchema::String),
            Takes::Length => ValueSchema::any_of([ValueSchema::Number, ValueSchema::String]),
            Takes::Pair => ValueSchema::Vec2,
            Takes::Region => numbers(),
            Takes::OneOrTwo | Takes::Sides | Takes::Corners => ValueSchema::any_of([ValueSchema::Number, numbers()]),
            Takes::Columns | Takes::Span => {
                ValueSchema::any_of([ValueSchema::Unsigned, ValueSchema::array(ValueSchema::Number)])
            }
            Takes::Texts => ValueSchema::array(ValueSchema::String),
            Takes::Value => ValueSchema::any_of([ValueSchema::Number, ValueSchema::Bool, ValueSchema::String]),
            Takes::Layout => ValueSchema::strict_object(fields_of(LAYOUT_KEYS, all)),
            // A node of any of the kinds: the schema of the file has them.
            Takes::Children => ValueSchema::array(ValueSchema::Opaque),
            Takes::Set | Takes::Changes => ValueSchema::map(ValueSchema::Opaque),
            Takes::Colors => ValueSchema::map(Takes::Color.schema()),
            Takes::Styles | Takes::Sounds => ValueSchema::map(ValueSchema::Opaque),
        }
    }
}

/// The words for colours of the theme.
pub(super) const THEME_COLORS: [&str; 9] = [
    "panel", "control", "hover", "pressed", "disabled", "accent", "border", "text", "title",
];

/// Whether `text` can be a colour. A theme can have any name for one: whether
/// it has is known once the screen is open.
fn known_color(text: &str) -> bool {
    match text.strip_prefix('#') {
        Some(_) => text.parse::<Color>().is_ok(),
        None => {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        }
    }
}

/// A length that isn't a plain number.
pub(super) enum Length {
    /// A share of the parent.
    Share(f32),
    Fill,
    Auto,
}

pub(super) fn length(text: &str) -> Option<Length> {
    Some(match text {
        "fill" => Length::Fill,
        "auto" => Length::Auto,
        share => {
            let share: f32 = share.strip_suffix('%')?.trim().parse().ok()?;
            Length::Share((share.is_finite() && share >= 0.0).then_some(share * 0.01)?)
        }
    })
}

/// `; did you mean "x"?`, when there is a word near `given`.
pub(super) fn near(given: &str, words: &[&str]) -> String {
    match crate::suggest::suggestions(given, words).first() {
        Some(word) if !given.is_empty() => format!("; did you mean \"{word}\"?"),
        _ => String::new(),
    }
}

fn fields_of(keys: &[Key], fits: impl Fn(Kind) -> bool) -> Vec<(String, ValueSchema)> {
    let fits = |key: &&Key| Kind::ALL.iter().any(|&k| fits(k) && (key.kinds)(k));
    let field = |key: &Key| {
        let plain = key.takes.schema();
        let shape = if key.bound {
            // A value of the game, "{name}".
            match plain.shape() {
                ValueSchema::String => plain,
                _ => ValueSchema::any_of([plain, ValueSchema::String]),
            }
        } else {
            plain
        };
        let shape = ValueSchema::optional(shape).with(FieldNotes::new().help(key.help));
        (key.name.to_string(), shape)
    };
    keys.iter().filter(fits).map(field).collect()
}

/// What a UI file looks like, for an editor and other tools: a node is an
/// object with the keys of its kind.
pub(crate) fn schema() -> ValueSchema {
    let node = |kind: &Kind| {
        let mut fields = fields_of(NODE_KEYS, |k| k == *kind);
        fields[0].1 = ValueSchema::enum_of([kind.name()]);
        ValueSchema::strict_object(fields).with(FieldNotes::new().help(kind.help()))
    };
    let nodes = ValueSchema::any_of(Kind::ALL.iter().map(node));
    let shape = |key: &str| match key {
        "format" => ValueSchema::enum_of([FORMAT]),
        "version" => ValueSchema::Unsigned,
        "focus" | "theme" => ValueSchema::optional(ValueSchema::String),
        "safe_area" => ValueSchema::optional(ValueSchema::Bool),
        "when" => ValueSchema::optional(file_when::schema()),
        "examples" => ValueSchema::optional(ValueSchema::map(ValueSchema::Opaque)),
        _ => nodes.clone(),
    };
    ValueSchema::object(FILE_KEYS.map(|(key, help)| (key, shape(key).with(FieldNotes::new().help(help)))))
}

/// A UI file, to be read, changed and written by a tool: an editor of
/// menus, a check in a script. A game opens one with
/// [`Ui::open`](super::Ui::open) and needs none of this.
///
/// It is the file's [JSON](Self::json) with its text. Keys that this version
/// doesn't know are kept, and what isn't changed is written as it was, so a
/// file that is loaded and saved is the same file, and a change is one line
/// in Git.
///
/// ```
/// use ponko::ui::UiFile;
/// let text = r##"{
///   "format": "ponko-ui", "version": 1,
///   "root": { "kind": "panel",   "children": [
///     { "kind": "button", "name": "buy", "text": "Buy" }
///   ] }
/// }"##;
/// let mut file = UiFile::parse(text)?;
/// assert!(file.problems().is_empty());
/// assert_eq!(file.to_text(), text);
///
/// file.json_mut()["root"]["children"][0]["enabled"] = "{can_buy}".into();
/// assert_eq!(
///     file.to_text(),
///     text.replace(r#""text": "Buy" }"#, r#""text": "Buy", "enabled": "{can_buy}" }"#),
/// );
/// # Ok::<(), ponko::error::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct UiFile {
    text: String,
    was: Value,
    json: Value,
}

impl UiFile {
    /// Reads the text of a UI file.
    ///
    /// # Errors
    /// [`ErrorKind::Json`] if it isn't JSON or isn't a UI file of a version
    /// this engine reads. What is wrong in it otherwise is in
    /// [`problems`](Self::problems).
    pub fn parse(text: &str) -> Result<Self, Error> {
        let json: Value = serde_json::from_str(text).map_err(|e| Error::new(ErrorKind::Json, e.to_string()))?;
        check_format(&json, FORMAT, VERSION, "a UI file").map_err(|why| Error::new(ErrorKind::Json, why))?;
        Ok(Self {
            text: text.to_string(),
            was: json.clone(),
            json,
        })
    }

    /// The file as it is now.
    #[must_use]
    pub fn json(&self) -> &Value {
        &self.json
    }

    /// The file, to change it.
    pub fn json_mut(&mut self) -> &mut Value {
        &mut self.json
    }

    /// The text to save: as it was read, but for what changed.
    #[must_use]
    pub fn to_text(&self) -> String {
        let spot = Spot::of(&self.text);
        let mut out = self.text[..spot.span.start].to_string();
        out.push_str(&file_text::patched(
            &self.text, &spot, &self.was, &self.json, &key_order,
        ));
        out.push_str(&self.text[spot.span.end..]);
        out
    }

    /// What is wrong in it, each with its line, its node and what is
    /// expected: a key that doesn't exist, a name used twice. A game shows
    /// the rest and leaves out what is wrong.
    ///
    /// ```
    /// use ponko::ui::UiFile;
    /// let file = UiFile::parse(r#"{ "format": "ponko-ui", "version": 1,
    ///   "root": { "kind": "panel", "children": [
    ///     { "kind": "buton", "text": "Play" } ] } }"#)?;
    /// assert_eq!(file.problems(), [
    ///     "line 3: root > child 1: there is no kind \"buton\"; did you mean \"button\"?",
    /// ]);
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let text = self.to_text();
        ReadFile::of(&text, &self.json).problems
    }

    /// The names that code uses: the values it sets, the actions it asks
    /// for and the nodes it finds.
    ///
    /// ```
    /// use ponko::ui::UiFile;
    /// let file = UiFile::parse(r#"{ "format": "ponko-ui", "version": 1,
    ///   "root": { "kind": "panel", "children": [
    ///     { "kind": "label", "text": "{coins} coins" },
    ///     { "kind": "button", "name": "buy", "text": "Buy", "action": "buy" } ] } }"#)?;
    /// let names = file.names();
    /// assert_eq!((&names.values[..], &names.actions[..]), (&["coins".to_string()][..], &["buy".to_string()][..]));
    /// # Ok::<(), ponko::error::Error>(())
    /// ```
    #[must_use]
    pub fn names(&self) -> UiFileNames {
        let mut names = UiFileNames::default();
        let read = ReadFile::of(&self.text, &self.json);
        for node in read.rules.iter().flat_map(Rule::nodes) {
            node.values(&mut |name| add(&mut names.values, name));
        }
        read.root.each(&mut |node| {
            node.values(&mut |name| add(&mut names.values, name));
            if let Some(action) = node.text("action") {
                add(&mut names.actions, action);
            }
            if let Some(name) = node.text("name") {
                add(&mut names.nodes, name);
            }
        });
        names
    }
}

fn add(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|n| n == name) {
        list.push(name.to_string());
    }
}

/// The names in a UI file that code uses ([`UiFile::names`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiFileNames {
    /// Values that [`Ui::set`](super::Ui::set) gives. Those of texts from
    /// the string tables are not among them.
    pub values: Vec<String>,
    /// Words that [`Ui::action`](super::Ui::action) asks for.
    pub actions: Vec<String>,
    /// Nodes that [`Ui::find_in`](super::Ui::find_in) finds.
    pub nodes: Vec<String>,
}

/// Whether `json` is a file of this format and of a version that is read here;
/// `what` it should be, "a UI file".
pub(super) fn check_format(json: &Value, format: &str, version: u64, what: &str) -> Result<(), String> {
    let Value::Object(keys) = json else {
        return Err(format!(
            "{what} is a JSON object: {{ \"format\": \"{format}\", \"version\": {version}, .. }}"
        ));
    };
    let given = keys.get("format").unwrap_or(&Value::Null);
    if given != format {
        return Err(match given {
            Value::Null => format!("{what} starts with \"format\": \"{format}\""),
            other => format!("this isn't {what}: its \"format\" is {other}, not \"{format}\""),
        });
    }
    if let Some(newer) = keys.get("version").and_then(Value::as_u64).filter(|v| *v > version) {
        return Err(format!(
            "this file has version {newer} of the format; ponko {} reads version {version}: a newer ponko is needed",
            env!("CARGO_PKG_VERSION")
        ));
    }
    Ok(())
}

/// A node as it is made: only what is right.
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub struct FileNode {
    pub kind: Kind,
    /// Its keys but `kind`, `layout` and `children`.
    pub keys: Map<String, Value>,
    pub layout: Map<String, Value>,
    pub children: Vec<FileNode>,
    /// How messages call it, and its line.
    pub place: String,
    pub line: usize,
    /// In a part, for a text of the string tables, whose values have the
    /// part's names: what the screen's names of them start with, and what
    /// the part was given instead.
    pub prefix: String,
    pub args: Vec<(String, String)>,
    /// Where it stands in the file: which child of the root, which child of
    /// that. `None` for one that comes from a part.
    pub at: Option<Vec<usize>>,
}

impl FileNode {
    pub fn new(kind: Kind, place: String) -> Self {
        Self {
            kind,
            keys: Map::new(),
            layout: Map::new(),
            children: Vec::new(),
            place,
            line: 1,
            prefix: String::new(),
            args: Vec::new(),
            at: None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.keys.get(key)?.as_str()
    }
    pub fn flag(&self, key: &str) -> Option<bool> {
        self.keys.get(key)?.as_bool()
    }
    pub fn number(&self, key: &str) -> Option<f32> {
        Some(self.keys.get(key)?.as_f64()? as f32)
    }

    /// The names of the nodes it says are beside it, and where.
    pub fn neighbors(&self) -> impl Iterator<Item = (&str, &str)> {
        let named = self.keys.get("neighbors").and_then(Value::as_object);
        let named = named.into_iter().flatten();
        named.filter_map(|(way, name)| Some((way.as_str(), name.as_str()?)))
    }

    /// Goes through it and what is in it.
    pub fn each(&self, f: &mut dyn FnMut(&FileNode)) {
        f(self);
        for child in &self.children {
            child.each(f);
        }
    }

    /// The values of the game it shows.
    pub fn values(&self, f: &mut dyn FnMut(&str)) {
        let mut names = Vec::new();
        // What a part is given can be values of this file.
        let object = |key: &str| self.keys.get(key).and_then(Value::as_object);
        let changes = object("change")
            .into_iter()
            .flat_map(|c| c.values().filter_map(Value::as_object));
        for (key, value) in object("set").into_iter().chain(changes).flatten() {
            if let (true, Value::String(text)) = (key != "name", value) {
                crate::locale::placeholders(text, &mut names);
                names.drain(..).for_each(&mut *f);
            }
        }
        for (_, source) in &self.args {
            crate::locale::placeholders(source, &mut names);
            names.drain(..).for_each(&mut *f);
        }
        for (key, value) in &self.keys {
            let Value::String(text) = value else { continue };
            if key == "text" || SAID.contains(&key.as_str()) {
                crate::locale::placeholders(text, &mut names);
                names.drain(..).for_each(&mut *f);
            } else if let Some(name) = bound_name(text)
                && NODE_KEYS.iter().any(|k| k.name == key && k.bound)
            {
                f(name);
            }
        }
    }
}

/// A file as it is made into nodes.
#[doc(hidden)]
pub struct ReadFile {
    pub root: FileNode,
    pub theme: Option<String>,
    pub focus: Option<String>,
    pub safe_area: Option<bool>,
    pub problems: Vec<String>,
    /// The line of `focus`, while the node is still looked for.
    focus_line: usize,
    /// The values that `set` gives its parts.
    pub given: Vec<(String, Value)>,
    /// The files of its parts and of theirs.
    pub uses: Vec<String>,
    /// What changes with the window and the device, the first rule first.
    pub rules: Vec<Rule>,
}

impl ReadFile {
    /// Of the JSON of `text`, whose format is right.
    pub fn of(text: &str, json: &Value) -> Self {
        let spot = Spot::of(text);
        let mut check = Check {
            text,
            problems: Vec::new(),
            names: Vec::new(),
            slots: Vec::new(),
        };
        let root = json.get("root");
        let mut focus = None;
        let mut theme = None;
        let mut safe_area = None;
        for (key, value) in json.as_object().into_iter().flatten() {
            let at = spot.member(key).map_or(0, |m| m.start);
            match (key.as_str(), value) {
                ("format" | "root" | "when", _) => {}
                ("version", v) if v == VERSION => {}
                ("version", _) => check.say(at, "", format!("\"version\" should be {VERSION}")),
                ("focus", Value::String(name)) => focus = Some((at, name.clone())),
                ("safe_area", Value::Bool(on)) => safe_area = Some(*on),
                ("examples", Value::Object(_)) => {}
                ("theme", Value::String(path)) => theme = Some(path.clone()),
                ("theme", _) => check.say(at, "", "\"theme\" takes the name of a theme file".into()),
                ("focus", _) => check.say(at, "", "\"focus\" takes the name of a node".into()),
                ("safe_area", _) => check.say(at, "", "\"safe_area\" takes true or false".into()),
                ("examples", _) => check.say(at, "", "\"examples\" takes an object of values".into()),
                _ => {
                    let known = FILE_KEYS.map(|(k, _)| k);
                    check.say(at, "", format!("a UI file has no key \"{key}\"{}", near(key, &known)));
                }
            }
        }
        if json.get("version").is_none() {
            check.say(0, "", format!("\"version\": {VERSION} is missing"));
        }
        let place = "root".to_string();
        let empty = FileNode::new(Kind::Panel, place.clone());
        let root = match (root, spot.member("root")) {
            (Some(root @ Value::Object(_)), Some(m)) => {
                let node = check.node(root, &m.value, place, &mut Vec::new()).unwrap_or(empty);
                if matches!(node.kind, Kind::Tab | Kind::Radio | Kind::Slot) {
                    let what = format!("a file can't start with a \"{}\"", node.kind.name());
                    check.say(m.start, "root", what);
                    FileNode::new(Kind::Panel, "root".into())
                } else {
                    node
                }
            }
            _ => {
                check.say(
                    0,
                    "",
                    "\"root\" is missing: { \"kind\": \"panel\", \"children\": [] }".into(),
                );
                empty
            }
        };
        if check.slots.len() > 1 {
            let at = check.slots[1];
            check.say(at, "", "a file has one \"slot\", this is another".into());
        }
        let rules = match (json.get("when"), spot.member("when")) {
            (Some(when), Some(m)) => file_when::read(text, when, &m.value, &root, &mut check.problems),
            _ => Vec::new(),
        };
        let mut read = Self {
            root,
            theme,
            focus_line: focus.as_ref().map_or(1, |f| file_text::line_of(text, f.0)),
            focus: focus.map(|f| f.1),
            safe_area,
            problems: check.problems,
            given: Vec::new(),
            uses: Vec::new(),
            rules,
        };
        // One in a part is known once the part is in its place.
        if !read.focus.as_ref().is_some_and(|name| name.contains('/')) {
            read.find_focus();
        }
        read.find_neighbors();
        read
    }

    /// Checks that the neighbours that nodes name are there. One in a part
    /// is looked for once the part is in its place.
    fn find_neighbors(&mut self) {
        let mut names = Vec::new();
        self.root.each(&mut |n| names.extend(n.text("name").map(String::from)));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let problems = &mut self.problems;
        self.root.each(&mut |node| {
            for (way, name) in node.neighbors() {
                if !name.contains('/') && !names.contains(&name) {
                    let hint = near(name, &names);
                    problems.push(format!(
                        "line {}: {}: \"neighbors\": no node is named \"{name}\", for \"{way}\"{hint}",
                        node.line, node.place
                    ));
                }
            }
        });
    }

    /// Checks that the node with the focus is there.
    pub fn find_focus(&mut self) {
        let Some(name) = &self.focus else { return };
        let mut names = Vec::new();
        self.root.each(&mut |n| names.extend(n.text("name").map(String::from)));
        if !names.contains(name) {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let hint = near(name, &names);
            self.problems.push(format!(
                "line {}: \"focus\": no node is named \"{name}\"{hint}",
                self.focus_line
            ));
            self.focus = None;
        }
    }
}

struct Check<'a> {
    text: &'a str,
    problems: Vec<String>,
    /// The names of nodes so far.
    names: Vec<String>,
    /// Where its slots are.
    slots: Vec<usize>,
}

impl Check<'_> {
    fn say(&mut self, at: usize, place: &str, what: String) {
        let line = file_text::line_of(self.text, at);
        let place = if place.is_empty() {
            String::new()
        } else {
            format!("{place}: ")
        };
        self.problems.push(format!("line {line}: {place}{what}"));
    }

    /// `stands`: where it is in the file ([`FileNode::at`]).
    fn node(&mut self, json: &Value, spot: &Spot, place: String, stands: &mut Vec<usize>) -> Option<FileNode> {
        let depth = stands.len();
        let Value::Object(map) = json else {
            self.say(
                spot.span.start,
                &place,
                "a node is an object, { \"kind\": \"label\" }".into(),
            );
            return None;
        };
        if depth > DEEPEST {
            self.say(spot.span.start, &place, "nodes are too deep in each other".into());
            return None;
        }
        // Its name tells more than its number.
        let place = match map.get("name") {
            Some(Value::String(name)) if depth > 0 => {
                let outer = place.rsplit_once(" > ").map_or("", |(outer, _)| outer);
                format!("{outer} > {name}")
            }
            _ => place,
        };
        let at = |key: &str| spot.member(key).map_or(spot.span.start, |m| m.start);
        let kind = match map.get("kind") {
            Some(Value::String(name)) => Kind::from_name(name).unwrap_or_else(|| {
                let kinds: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
                let hint = match near(name, &kinds) {
                    hint if hint.is_empty() => format!("; the kinds are {}", kinds.join(", ")),
                    hint => hint,
                };
                self.say(at("kind"), &place, format!("there is no kind \"{name}\"{hint}"));
                // What is in it is still shown.
                if map.contains_key("children") {
                    Kind::Column
                } else {
                    Kind::Label
                }
            }),
            Some(_) => {
                self.say(at("kind"), &place, "\"kind\" takes a word, such as \"button\"".into());
                Kind::Column
            }
            None => {
                self.say(
                    spot.span.start,
                    &place,
                    "\"kind\" is missing: \"panel\", \"label\", \"button\" ..".into(),
                );
                Kind::Column
            }
        };
        let unknown_kind = map.get("kind").and_then(Value::as_str) != Some(kind.name());
        let mut node = FileNode::new(kind, place);
        node.line = file_text::line_of(self.text, spot.span.start);
        node.at = Some(stands.clone());
        if kind == Kind::Slot {
            self.slots.push(spot.span.start);
        }
        for member in spot.members() {
            let (key, value) = (member.key.as_str(), &map[&member.key]);
            if key == "kind" || value.is_null() {
                continue;
            }
            // One message for a wrong kind is enough.
            if unknown_kind && !matches!(key, "name" | "children" | "layout" | "text" | "text_key") {
                continue;
            }
            if !self.right(NODE_KEYS, kind, key, value, member.start, &node.place) {
                continue;
            }
            match (key, value) {
                ("layout", Value::Object(layout)) => {
                    let place = format!("{} > layout", node.place);
                    for member in member.value.members() {
                        let value = &layout[&member.key];
                        if !value.is_null() && self.right(LAYOUT_KEYS, kind, &member.key, value, member.start, &place) {
                            node.layout.insert(member.key.clone(), value.clone());
                        }
                    }
                }
                ("children", Value::Array(list)) => {
                    for (i, child) in list.iter().enumerate() {
                        let Some(spot) = member.value.item(i) else { continue };
                        let place = format!("{} > child {}", node.place, i + 1);
                        stands.push(i);
                        let child = self.node(child, spot, place, stands);
                        stands.pop();
                        node.children.extend(child);
                    }
                }
                ("name", Value::String(name)) => {
                    if self.names.contains(name) {
                        self.say(
                            member.start,
                            &node.place.clone(),
                            format!("another node is named \"{name}\" already"),
                        );
                    } else {
                        self.names.push(name.clone());
                        node.keys.insert(member.key.clone(), value.clone());
                    }
                }
                _ => {
                    node.keys.insert(member.key.clone(), value.clone());
                }
            }
        }
        self.children(&mut node, spot);
        if kind == Kind::Part && node.text("file").is_none() && !map.contains_key("file") {
            let what = "a \"part\" says which: \"file\": \"ui/card.json\"".to_string();
            self.say(spot.span.start, &node.place.clone(), what);
        }
        Some(node)
    }

    /// Whether `key` may stand here with this value; says why not.
    fn right(&mut self, keys: &[Key], kind: Kind, key: &str, value: &Value, at: usize, place: &str) -> bool {
        let wrong = fits(keys, kind, key, value).err();
        let right = wrong.is_none();
        if let Some(what) = wrong {
            self.say(at, place, what);
        }
        right
    }

    /// What may be in what.
    fn children(&mut self, node: &mut FileNode, spot: &Spot) {
        let at = spot.span.start;
        let place = node.place.clone();
        let mut left_out = Vec::new();
        node.children.retain(|child| {
            let fits = match (node.kind, child.kind) {
                (Kind::Tabs, inner) => inner == Kind::Tab,
                (outer, Kind::Tab) => outer == Kind::Tabs,
                (outer, Kind::Radio) => outer == Kind::RadioGroup,
                _ => true,
            };
            if !fits {
                left_out.push((child.place.clone(), child.kind));
            }
            fits
        });
        for (place, kind) in left_out {
            let what = match (node.kind, kind) {
                (Kind::Tabs, _) => "only a \"tab\" can be in \"tabs\"; put it in one".to_string(),
                (_, Kind::Tab) => "a \"tab\" can only be in \"tabs\"".to_string(),
                _ => "a \"radio\" can only be in a \"radio_group\"".to_string(),
            };
            self.say(at, &place, what);
        }
        if node.kind == Kind::Split && node.children.len() != 2 {
            let what = format!("a \"split\" has two children, this has {}", node.children.len());
            self.say(at, &place, what);
            node.children.truncate(2);
        }
        if node.keys.contains_key("text") && node.keys.contains_key("text_key") {
            self.say(at, &place, "it has \"text\" and \"text_key\"; the key counts".into());
            node.keys.remove("text");
        }
    }
}

/// Whether a node of this kind can have `key` with this value, among `keys`:
/// [`NODE_KEYS`] or [`LAYOUT_KEYS`]. Says why not.
pub(super) fn fits(keys: &[Key], kind: Kind, key: &str, value: &Value) -> Result<(), String> {
    let layout = std::ptr::eq(keys, LAYOUT_KEYS);
    let names = || -> Vec<&str> { keys.iter().filter(|k| (k.kinds)(kind)).map(|k| k.name).collect() };
    let Some(known) = keys.iter().find(|k| k.name == key) else {
        let hint = match near(key, &names()) {
            hint if !hint.is_empty() => hint,
            // The most common slip: a layout word beside the layout.
            _ if !layout && LAYOUT_KEYS.iter().any(|k| k.name == key) => {
                format!("; it belongs in \"layout\": {{ \"{key}\": .. }}")
            }
            _ if layout && NODE_KEYS.iter().any(|k| k.name == key) => {
                "; it belongs beside \"layout\", not in it".to_string()
            }
            _ => String::new(),
        };
        let who = if layout {
            "a layout".to_string()
        } else {
            format!("a \"{}\"", kind.name())
        };
        return Err(format!("{who} has no key \"{key}\"{hint}"));
    };
    if !(known.kinds)(kind) {
        return Err(format!(
            "a \"{}\" has no key \"{key}\"; it has {}",
            kind.name(),
            names().join(", ")
        ));
    }
    if known.bound && value.as_str().and_then(bound_name).is_some() {
        return Ok(());
    }
    let Some(expected) = known.takes.refuses(value) else {
        return Ok(());
    };
    let or = if known.bound {
        ", or a value of the game, \"{name}\""
    } else {
        ""
    };
    let given = crop(&value.to_string());
    Err(format!("\"{key}\" is {given}, but takes {expected}{or}"))
}

fn crop(text: &str) -> String {
    match text.char_indices().nth(40) {
        Some((end, _)) => format!("{}..", &text[..end]),
        None => text.to_string(),
    }
}
