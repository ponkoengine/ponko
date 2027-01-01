//! What a theme file says and what can be done with it: which styles there
//! are, where a value comes from, a style made of a node. Plain JSON in,
//! plain JSON out.

use eframe::egui::Color32;
use serde_json::{Map, Value, json};

use crate::menus::{file_from, kinds, tree};

/// What a theme file says its format is.
pub const FORMAT: &str = "ponko-ui-theme";

/// The states of a widget by their keys, and what the editor calls them.
pub const STATES: [(&str, &str); 6] = [
    ("", "Usual"),
    ("hover", "Hover"),
    ("pressed", "Pressed"),
    ("focused", "Focus"),
    ("disabled", "Off"),
    ("checked", "Ticked"),
];

/// Styles that every theme has without saying so.
pub const ALWAYS: [&str; 3] = ["primary", "title", "prompt"];

/// Widgets that no node is alone: they are in others.
const INNER: [(&str, &str); 9] = [
    ("list_item", "Row of a List"),
    ("menu", "Open Choice"),
    ("menu_item", "Row of a Choice"),
    ("splitter", "Line of a Split"),
    ("window_bar", "Bar of a Window"),
    ("color_area", "Square of a Color Picker"),
    ("color_slider", "Strip of a Color Picker"),
    ("tab", "Name of a Page"),
    ("radio_group", "Radio Buttons"),
];

/// A box as menus have them, to see a theme on.
pub fn some_panel() -> Value {
    json!({ "kind": "panel", "layout": { "width": 420, "gap": 16 }, "children": [
        { "kind": "title", "text": "Options" },
        { "kind": "grid", "layout": { "columns": [1, 2], "align": "center", "gap": [16, 12] }, "children": [
            { "kind": "label", "text": "Music" },
            { "kind": "slider", "value": 0.7 },
            { "kind": "label", "text": "Language" },
            { "kind": "dropdown", "items": ["English", "Deutsch", "Español"], "selected": 0 },
            { "kind": "label", "text": "Full screen" },
            { "kind": "toggle", "value": true }
        ] },
        { "kind": "row", "layout": { "spread": "end" }, "children": [
            { "kind": "button", "text": "Back" },
            { "kind": "button", "text": "Done", "style": "primary" }
        ] }
    ] })
}

/// Widgets without a box around them, to see a theme on.
pub fn some_widgets() -> Value {
    json!({ "kind": "column", "layout": { "width": 300, "gap": 14 }, "children": [
        { "kind": "title", "text": "Heading" },
        { "kind": "label", "text": "A line of text" },
        { "kind": "button", "text": "Play", "style": "primary" },
        { "kind": "button", "text": "Quit" },
        { "kind": "progress", "value": 0.6, "layout": { "height": 14 } },
        { "kind": "text_input", "placeholder": "Your name" },
        { "kind": "list", "items": ["First", "Second", "Third"], "selected": 1, "layout": { "height": 130 } }
    ] })
}

/// A theme with nothing said in it.
pub fn blank() -> Value {
    json!({ "format": FORMAT, "version": 1, "base": "dark" })
}

/// Whether `name` is the look of all widgets of a kind.
pub fn is_widget(name: &str) -> bool {
    let kind = kinds::find(name).is_some_and(|k| !matches!(k.kind, "title" | "row" | "column" | "grid" | "slot"));
    kind || INNER.iter().any(|(inner, _)| *inner == name)
}

/// The styles that are the look of all widgets of a kind.
pub fn widgets() -> Vec<&'static str> {
    let own = kinds::ALL.iter().map(|k| k.kind).filter(|kind| is_widget(kind));
    let mut all: Vec<&str> = own.chain(INNER.iter().map(|(inner, _)| *inner)).collect();
    all.sort_by_key(|name| title(name));
    all.dedup();
    all
}

/// What a style is called here.
pub fn title(name: &str) -> String {
    if let Some((_, title)) = INNER.iter().find(|(inner, _)| *inner == name) {
        return (*title).to_string();
    }
    match kinds::find(name).filter(|_| is_widget(name)) {
        Some(kind) => kind.name.to_string(),
        None => crate::document::words(name),
    }
}

/// The styles that the file has, in its order.
pub fn names(json: &Value) -> Vec<String> {
    json["styles"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name.clone())
        .collect()
}

/// All styles below the one they are based on: the name, and how deep.
pub fn tree(json: &Value) -> Vec<(String, usize)> {
    let mut all = names(json);
    for always in ALWAYS {
        if !all.iter().any(|name| name == always) {
            all.push(always.to_string());
        }
    }
    all.sort_by_key(|name| (!is_widget(name), !ALWAYS.contains(&name.as_str()), title(name)));
    let base = |name: &str| json["styles"][name]["based_on"].as_str().map(str::to_string);
    let mut rows: Vec<(String, usize)> = Vec::new();
    fn below(all: &[String], base: &dyn Fn(&str) -> Option<String>, of: Option<&str>, rows: &mut Vec<(String, usize)>) {
        let deep = of
            .and_then(|of| rows.iter().find(|(name, _)| name == of))
            .map_or(0, |(_, deep)| deep + 1);
        for name in all {
            let up = base(name).filter(|up| all.contains(up) && up != name);
            if up.as_deref() == of && !rows.iter().any(|(row, _)| row == name) {
                rows.push((name.clone(), deep));
                below(all, base, Some(name), rows);
            }
        }
    }
    below(&all, &base, None, &mut rows);
    // Those that are based on each other in a circle.
    for name in &all {
        if !rows.iter().any(|(row, _)| row == name) {
            rows.push((name.clone(), 0));
        }
    }
    rows
}

/// `name` and what it is based on, itself first.
pub fn chain(json: &Value, name: &str) -> Vec<String> {
    let mut chain = vec![name.to_string()];
    while let Some(base) = json["styles"][&chain[chain.len() - 1]]["based_on"].as_str() {
        if chain.iter().any(|one| one == base) {
            break;
        }
        chain.push(base.to_string());
    }
    chain
}

/// Whether style `name` can be based on `base` without a circle.
pub fn can_follow(json: &Value, name: &str, base: &str) -> bool {
    !chain(json, base).iter().any(|one| one == name)
}

/// What style `name` itself says of `key` in `state`, which is empty for
/// what it is as usual.
pub fn own<'v>(json: &'v Value, name: &str, state: &str, key: &str) -> Option<&'v Value> {
    let style = json["styles"].get(name)?;
    if state.is_empty() {
        return style.get(key);
    }
    match style.get(state)? {
        Value::Object(change) => change.get(key),
        // A colour alone is that of the box.
        short if key == "background" => Some(short),
        _ => None,
    }
}

/// Who says a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Style(String),
    /// It follows from the colour of the box.
    Made,
    /// The state changes nothing: it is as usual.
    Usual,
    /// The theme, with one of its words.
    Theme(Option<&'static str>),
}

impl Origin {
    pub fn title(&self) -> String {
        match self {
            Self::Style(name) => title(name),
            Self::Made => "By Itself".into(),
            Self::Usual => "As Usual".into(),
            Self::Theme(Some(word)) => crate::document::words(word),
            Self::Theme(None) => "The Theme".into(),
        }
    }

    pub fn help(&self) -> String {
        match self {
            Self::Style(name) => format!("The style \u{201c}{}\u{201d} says it", title(name)),
            Self::Made => "It follows from the colour of the box".into(),
            Self::Usual => "Nothing says another for this state".into(),
            Self::Theme(Some(word)) => {
                format!(
                    "The colour \u{201c}{}\u{201d} of the theme",
                    crate::document::words(word)
                )
            }
            Self::Theme(None) => "The theme says it".into(),
        }
    }
}

/// Who says `key` in `state`, if the first of the styles in `order` has a
/// value for it: they are asked one after the other.
pub fn origin(json: &Value, order: &[String], state: &str, key: &str) -> Origin {
    let made = matches!(state, "hover" | "pressed") && key == "background";
    for name in order {
        if own(json, name, state, key).is_some() {
            return Origin::Style(name.clone());
        }
        if made && own(json, name, "", key).is_some() {
            return Origin::Made;
        }
        let always = match name.as_str() {
            "primary" => match state {
                "" => matches!(key, "background" | "color" | "accent" | "border_width"),
                _ => made,
            },
            "title" => state.is_empty() && matches!(key, "color" | "text_size"),
            _ => false,
        };
        if always {
            return Origin::Style(name.clone());
        }
    }
    Origin::Theme(match (state, key) {
        ("focused", "border") => Some("accent"),
        ("hover" | "focused", "background") => Some("hover"),
        ("pressed", "background") => Some("pressed"),
        ("disabled", "background") => Some("disabled"),
        ("checked", _) => return Origin::Usual,
        ("", "background") if order.iter().any(|name| name == "panel") => Some("panel"),
        ("", "background") => Some("control"),
        ("", "color") => Some("text"),
        ("", "accent") => Some("accent"),
        ("", "border") => Some("border"),
        ("", _) => None,
        _ => return Origin::Usual,
    })
}

/// The same, knowing what is `seen`: the engine makes some colours itself,
/// such as that of a text that could not be read otherwise.
pub fn origin_seen(
    json: &Value,
    order: &[String],
    state: &str,
    key: &str,
    colors: &[(String, Color32)],
    seen: Option<Color32>,
) -> Origin {
    let origin = origin(json, order, state, key);
    let (Origin::Theme(Some(word)), Some(seen)) = (&origin, seen) else {
        return origin;
    };
    if !state.is_empty() || crate::menus::ink::color_of(colors, word).is_none_or(|color| color == seen) {
        return origin;
    }
    if key == "color" {
        Origin::Made
    } else {
        Origin::Theme(None)
    }
}

/// Has style `name` say `value` of `key` in `state`, or nothing of it.
pub fn set(json: &mut Value, name: &str, state: &str, key: &str, value: Option<Value>) {
    if !json["styles"].is_object() {
        json["styles"] = json!({});
    }
    let style = &mut json["styles"][name];
    if !style.is_object() {
        *style = json!({});
    }
    if !state.is_empty() {
        let mut change = match style.get(state) {
            Some(Value::Object(change)) => change.clone(),
            Some(short) => Map::from_iter([("background".to_string(), short.clone())]),
            None => Map::new(),
        };
        put(&mut change, key, value);
        let only = change.len() == 1;
        let change = match change.get("background") {
            Some(fill) if only => Some(fill.clone()),
            _ if change.is_empty() => None,
            _ => Some(Value::Object(change)),
        };
        if let Some(style) = style.as_object_mut() {
            put(style, state, change);
        }
        return;
    }
    if let Some(style) = style.as_object_mut() {
        put(style, key, value);
    }
}

fn put(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(value) => drop(map.insert(key.to_string(), value)),
        None => drop(map.remove(key)),
    }
}

/// Gives style `from` the name `to`, also where others are based on it.
pub fn rename(json: &mut Value, from: &str, to: &str) {
    // At its place in the file.
    let styles = json["styles"].as_object().cloned().unwrap_or_default();
    let mut new = Map::new();
    for (name, mut style) in styles {
        if style["based_on"] == from {
            style["based_on"] = to.into();
        }
        new.insert(if name == from { to.to_string() } else { name }, style);
    }
    json["styles"] = Value::Object(new);
}

/// Takes style `name` away. What was based on it is based on what it was.
pub fn remove(json: &mut Value, name: &str) {
    let base = json["styles"][name].get("based_on").cloned();
    let Some(styles) = json["styles"].as_object_mut() else {
        return;
    };
    styles.remove(name);
    for (_, style) in styles.iter_mut() {
        if let Some(style) = style.as_object_mut()
            && style.get("based_on").is_some_and(|on| on == name)
        {
            put(style, "based_on", base.clone());
        }
    }
}

/// The keys of a node that a style can have.
const TAKEN: [&str; 17] = [
    "background",
    "hover",
    "pressed",
    "disabled",
    "color",
    "accent",
    "border",
    "border_width",
    "radius",
    "text_size",
    "font",
    "text_align",
    "texture",
    "slice",
    "tiled",
    "sound",
    "silent",
];

/// The look of a node by the keys of a style. What the game says while it
/// runs stays with the node, and so does what a picture shows.
pub fn of_node(node: &Value, file: &str) -> Map<String, Value> {
    let shows = matches!(tree::kind(node), "image");
    let mut style = Map::new();
    for key in TAKEN {
        let Some(value) = node.get(key).filter(|value| !value.is_null()) else {
            continue;
        };
        let bound = value.as_str().is_some_and(|text| text.starts_with('{'));
        if bound || (shows && matches!(key, "texture" | "slice" | "tiled")) {
            continue;
        }
        let value = match (key, value.as_str()) {
            ("texture" | "font" | "sound", Some(name)) => file_from(file, name).into(),
            _ => value.clone(),
        };
        style.insert(key.to_string(), value);
    }
    if let Some(room) = node["layout"].get("padding") {
        style.insert("padding".into(), room.clone());
    }
    style
}

/// Takes from the node at `path` what [`of_node`] found, and gives it style
/// `name`.
pub fn give(json: &mut Value, path: &[usize], name: &str, taken: &Map<String, Value>) {
    for key in taken.keys() {
        let key = if key == "padding" { "layout.padding" } else { key };
        tree::set(json, path, key, None);
    }
    tree::set(json, path, "style", Some(name.into()));
}

/// Goes through every colour in a menu or theme that is said by its name.
pub fn each_color(json: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    const KEYS: [&str; 9] = [
        "background",
        "color",
        "accent",
        "border",
        "hover",
        "pressed",
        "disabled",
        "text_outline",
        "text_shadow",
    ];
    fn go(value: &mut Value, inside: &str, f: &mut dyn FnMut(&mut Value)) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    // The names themselves, and texts that are examples.
                    if (inside.is_empty() && key == "colors") || key == "examples" {
                        continue;
                    }
                    let state = matches!(key.as_str(), "focused" | "checked") && inside == "style";
                    if value.is_string() && (KEYS.contains(&key.as_str()) || state) {
                        f(value);
                    } else {
                        let within = match (inside, key.as_str()) {
                            ("", "styles") => "styles",
                            ("styles", _) => "style",
                            _ => "node",
                        };
                        go(value, within, f);
                    }
                }
            }
            Value::Array(all) => all.iter_mut().for_each(|value| go(value, "node", f)),
            _ => {}
        }
    }
    go(json, "", f);
}

/// `from` with the name `to` in a text with marks: `[color=danger]`.
pub fn renamed_marks(text: &str, from: &str, to: &str) -> Option<String> {
    let mark = format!("[color={from}]");
    text.contains(&mark)
        .then(|| text.replace(&mark, &format!("[color={to}]")))
}

/// How much `ink` stands out from `fill`: 1 is not at all, 21 black on white.
pub fn contrast(ink: Color32, fill: Color32) -> f32 {
    let light = |c: Color32| {
        let [r, g, b, _] = c.to_srgba_unmultiplied().map(|n| {
            let n = f32::from(n) / 255.0;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(ink), light(fill));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Value {
        json!({ "format": FORMAT, "version": 1, "colors": { "danger": "#c0392b" }, "styles": {
            "button": { "radius": 10, "background": "control" },
            "danger": { "based_on": "button", "background": "danger", "hover": "#ff0000" },
            "quiet": { "based_on": "danger", "focused": { "border": "accent" } } } })
    }

    #[test]
    fn a_value_is_looked_for_in_the_same_order_as_in_the_game() {
        let json = theme();
        let order = chain(&json, "quiet");
        assert_eq!(order, ["quiet", "danger", "button"]);
        let of = |state, key| origin(&json, &order, state, key);
        assert_eq!(of("", "radius"), Origin::Style("button".into()));
        assert_eq!(of("", "background"), Origin::Style("danger".into()));
        assert_eq!(of("hover", "background"), Origin::Style("danger".into()));
        assert_eq!(of("pressed", "background"), Origin::Made);
        assert_eq!(of("focused", "border"), Origin::Style("quiet".into()));
        assert_eq!(of("", "color"), Origin::Theme(Some("text")));
        assert_eq!(of("hover", "color"), Origin::Usual);
    }

    #[test]
    fn a_state_with_one_colour_is_written_as_one() {
        let mut json = theme();
        set(&mut json, "danger", "hover", "scale", Some(json!(1.1)));
        assert_eq!(
            json["styles"]["danger"]["hover"],
            json!({ "background": "#ff0000", "scale": 1.1 })
        );
        set(&mut json, "danger", "hover", "scale", None);
        assert_eq!(json["styles"]["danger"]["hover"], "#ff0000");
        set(&mut json, "danger", "hover", "background", None);
        assert!(json["styles"]["danger"].get("hover").is_none());
    }

    #[test]
    fn styles_stand_below_what_they_are_based_on() {
        let rows = tree(&theme());
        let rows: Vec<(&str, usize)> = rows.iter().map(|(name, deep)| (name.as_str(), *deep)).collect();
        assert_eq!(
            rows,
            [
                ("button", 0),
                ("danger", 1),
                ("quiet", 2),
                ("primary", 0),
                ("prompt", 0),
                ("title", 0)
            ]
        );
        let mut json = theme();
        remove(&mut json, "danger");
        assert_eq!(json["styles"]["quiet"]["based_on"], "button");
        assert!(!can_follow(&theme(), "button", "quiet"));
        json = theme();
        rename(&mut json, "danger", "alarm");
        assert_eq!(json["styles"]["quiet"]["based_on"], "alarm");
        assert_eq!(names(&json), ["alarm", "button", "quiet"]);
    }

    #[test]
    fn a_colour_is_renamed_where_it_is_one_and_not_where_it_is_a_word() {
        let mut json = json!({ "root": { "kind": "button", "text": "danger", "background": "danger",
            "children": [{ "kind": "label", "color": "danger" }] } });
        each_color(&mut json, &mut |color| {
            if color == "danger" {
                *color = "alarm".into();
            }
        });
        assert_eq!(json["root"]["text"], "danger");
        assert_eq!(json["root"]["background"], "alarm");
        assert_eq!(json["root"]["children"][0]["color"], "alarm");
        let mut theme = theme();
        let mut found = 0;
        each_color(&mut theme, &mut |_| found += 1);
        assert_eq!(found, 4);
        assert_eq!(
            renamed_marks("a [color=danger]b", "danger", "alarm").unwrap(),
            "a [color=alarm]b"
        );
    }

    #[test]
    fn contrast_is_what_the_guidelines_say_it_is() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::from_rgb(0x77, 0x77, 0x77), Color32::WHITE) - 4.48).abs() < 0.01);
    }

    #[test]
    fn a_node_looks_the_same_with_the_style_that_is_made_of_it() {
        use ponko::ui::{Ui, UiPaint};
        let folder = std::env::temp_dir().join(format!("ponko-style-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, json: &Value| {
            let path = folder.join(name);
            std::fs::write(&path, json.to_string()).unwrap();
            path.to_str().unwrap().to_string()
        };
        let node = json!({ "kind": "button", "text": "Quit", "style": "danger", "background": "#334455",
            "border": "accent", "border_width": 3, "radius": 14, "text_size": 24, "layout": { "padding": [20, 6] } });
        let mut menu = json!({ "format": "ponko-ui", "version": 1, "root": { "kind": "column", "children": [node] } });
        let mut theme = theme();
        let look = |theme: &Value, menu: &Value, name: &str| -> (UiPaint, ponko::camera::Rect) {
            let mut ui = Ui::default();
            ui.load_theme(&file(&format!("{name}.theme.json"), theme));
            let screen = ui.open_hud(&file(&format!("{name}.json"), menu));
            ui.frame(ponko::prelude::vec2(800.0, 600.0), &ponko::ui::UiInput::default());
            let id = ui.file_nodes(screen).last().unwrap().id;
            (ui.paint(id).unwrap(), ui.rect(id).unwrap())
        };
        let (before, place) = look(&theme, &menu, "before");
        let node = tree::node(&menu, &[0]).unwrap().clone();
        let mut style = of_node(&node, "menu.json");
        style.insert("based_on".into(), node["style"].clone());
        assert_eq!(style.len(), 7);
        style.remove("based_on");
        let taken = style.clone();
        style.insert("based_on".into(), "danger".into());
        theme["styles"]["quit"] = Value::Object(style);
        give(&mut menu, &[0], "quit", &taken);
        let now = tree::node(&menu, &[0]).unwrap();
        assert_eq!(*now, json!({ "kind": "button", "text": "Quit", "style": "quit" }));
        let (after, there) = look(&theme, &menu, "after");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            (before.background, before.color, before.border),
            (after.background, after.color, after.border)
        );
        assert_eq!((before.border_width, before.radius), (after.border_width, after.radius));
        assert_eq!((before.font_size, place), (after.font_size, there));
    }
}
