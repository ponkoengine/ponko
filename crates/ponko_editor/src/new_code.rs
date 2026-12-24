//! Writes the code of a new component: its own file, and the two lines that
//! make the game run its system. Nothing here touches a file.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use crate::manifest;
use crate::schema::guess;

/// What a field holds, in the words of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number,
    Whole,
    Switch,
    Text,
    /// A place, a direction or a size.
    Vector,
    Color,
    // Files of the project, picked from a list.
    Picture,
    Sound,
    Prefab,
    Level,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Number,
        Self::Whole,
        Self::Switch,
        Self::Text,
        Self::Vector,
        Self::Color,
        Self::Picture,
        Self::Sound,
        Self::Prefab,
        Self::Level,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Whole => "Whole number",
            Self::Switch => "Yes or no",
            Self::Text => "Text",
            Self::Vector => "Vector",
            Self::Color => "Color",
            Self::Picture => "Picture",
            Self::Sound => "Sound",
            Self::Prefab => "Prefab",
            Self::Level => "Level",
        }
    }

    /// What `#[field(asset = "..")]` calls the kind of file it names.
    const fn asset(self) -> Option<&'static str> {
        match self {
            Self::Picture => Some("image"),
            Self::Sound => Some("sound"),
            Self::Prefab => Some("prefab"),
            Self::Level => Some("level"),
            _ => None,
        }
    }

    /// What shows and sets a value of it in the form.
    pub fn schema(self, solid: bool) -> Value {
        let mut schema = guess(&self.start(solid));
        if let Some(asset) = self.asset() {
            schema["x-ponko-asset"] = json!(asset);
        }
        schema
    }

    /// What a new field of it starts as.
    pub fn start(self, solid: bool) -> Value {
        match self {
            Self::Number => json!(1.0),
            Self::Whole => json!(1),
            Self::Switch => json!(true),
            Self::Text | Self::Picture | Self::Sound | Self::Prefab | Self::Level => json!(""),
            Self::Vector if solid => json!([0.0, 0.0, 0.0]),
            Self::Vector => json!([0.0, 0.0]),
            Self::Color => json!({ "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 }),
        }
    }

    /// Its type in Rust, and `value` written in it.
    fn rust(self, value: &Value, solid: bool) -> (&'static str, String) {
        let number = |v: &Value| format!("{:?}", v.as_f64().unwrap_or(0.0) as f32);
        let numbers = |v: &Value| {
            let all: Vec<String> = v.as_array().into_iter().flatten().map(number).collect();
            all.join(", ")
        };
        match self {
            Self::Number => ("f32", number(value)),
            Self::Whole => ("i32", value.as_i64().unwrap_or(0).to_string()),
            Self::Switch => ("bool", (value == &json!(true)).to_string()),
            Self::Text | Self::Picture | Self::Sound | Self::Prefab | Self::Level => {
                ("String", format!("{:?}.into()", value.as_str().unwrap_or_default()))
            }
            Self::Vector if solid => ("Vec3", format!("vec3({})", numbers(value))),
            Self::Vector => ("Vec2", format!("vec2({})", numbers(value))),
            Self::Color => {
                let [r, g, b, a] = ["r", "g", "b", "a"].map(|part| number(&value[part]));
                if a == "1.0" {
                    ("Color", format!("Color::rgb({r}, {g}, {b})"))
                } else {
                    ("Color", format!("Color::rgba({r}, {g}, {b}, {a})"))
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    pub value: Value,
}

/// A component to be.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    /// As typed: `big crab` is written `BigCrab`.
    pub name: String,
    pub fields: Vec<Field>,
    /// With a system that runs for each one.
    pub system: bool,
    /// Of a 3D game.
    pub solid: bool,
}

/// `big crab`, `big-crab` or `BigCrab` as `BigCrab`.
pub fn type_name(typed: &str) -> String {
    let words = typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let mut name = String::new();
    for word in words {
        let mut chars = word.chars();
        name.extend(chars.next().into_iter().flat_map(char::to_uppercase));
        name.extend(chars);
    }
    name
}

/// `BigCrab` or `big crab` as `big_crab`.
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut small = false;
    for c in name.trim().chars() {
        if !c.is_alphanumeric() {
            if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
            small = false;
            continue;
        }
        if c.is_uppercase() && small {
            out.push('_');
        }
        small = !c.is_uppercase();
        out.extend(c.to_lowercase());
    }
    out.trim_end_matches('_').to_string()
}

/// The words Rust keeps for itself.
const KEYWORDS: [&str; 53] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate", "do", "dyn", "else",
    "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "macro", "match", "mod",
    "move", "mut", "override", "priv", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true",
    "try", "type", "typeof", "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield", "_",
];

/// What the written file, or most code, means something else by.
const TAKEN: [&str; 34] = [
    "Box",
    "Clone",
    "Color",
    "Commands",
    "Component",
    "Copy",
    "Ctx",
    "Debug",
    "Default",
    "Deserialize",
    "Entity",
    "Err",
    "Event",
    "Fn",
    "Game",
    "Key",
    "None",
    "Ok",
    "Option",
    "Path",
    "Query",
    "Rect",
    "Resource",
    "Result",
    "Self",
    "Serialize",
    "Some",
    "String",
    "Transform",
    "Vec",
    "Vec2",
    "Vec3",
    "World",
    "Plugin",
];

/// Crates a file mustn't be called as: `mod serde;` would hide the crate.
const CRATES: [&str; 7] = ["ponko", "serde", "std", "core", "alloc", "lib", "main"];

/// What is wrong with `name` as Rust sees it, if anything.
fn wrong_word(name: &str) -> Option<String> {
    let first = name.chars().next()?;
    if first.is_ascii_digit() {
        return Some("A name in Rust doesn't start with a digit".into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some("Only the letters a to z, digits and spaces".into());
    }
    KEYWORDS
        .contains(&name)
        .then(|| format!("Rust keeps the word `{name}` for itself"))
}

impl Draft {
    /// The file from the project's folder on.
    pub fn file(&self) -> String {
        format!("src/{}.rs", self.module())
    }

    pub fn module(&self) -> String {
        snake(&type_name(&self.name))
    }

    /// Why it can't be made like this, if so. `None` too for a name that
    /// isn't there yet.
    pub fn wrong_name(&self) -> Option<String> {
        let (name, module) = (type_name(&self.name), self.module());
        if TAKEN.contains(&name.as_str()) || CRATES.contains(&module.as_str()) {
            return Some(format!("`{name}` means something else in the code already"));
        }
        wrong_word(&name).or_else(|| wrong_word(&module))
    }

    /// What is wrong with field `i`.
    pub fn wrong_field(&self, i: usize) -> Option<String> {
        let name = snake(&self.fields[i].name);
        if name.is_empty() {
            return Some("The field has no name".into());
        }
        if self.fields[..i].iter().any(|f| snake(&f.name) == name) {
            return Some(format!("There are two fields `{name}`"));
        }
        wrong_word(&name)
    }

    pub fn is_ready(&self) -> bool {
        !type_name(&self.name).is_empty()
            && self.wrong_name().is_none()
            && (0..self.fields.len()).all(|i| self.wrong_field(i).is_none())
    }

    /// The component as JSON, with the values of the form.
    pub fn value(&self) -> Value {
        if self.fields.is_empty() {
            return Value::Null;
        }
        let fields: Map<String, Value> = self.fields.iter().map(|f| (snake(&f.name), f.value.clone())).collect();
        Value::Object(fields)
    }

    /// The whole file, and the line somebody starts to write in.
    pub fn code(&self) -> (String, u32) {
        let (name, module) = (type_name(&self.name), self.module());
        let mut out = String::from("use ponko::prelude::*;\nuse serde::{Deserialize, Serialize};\n\n");
        let fields = self.fields.iter().map(|f| {
            let (kind, value) = f.kind.rust(&f.value, self.solid);
            (snake(&f.name), kind, value, f.kind.asset())
        });
        let fields: Vec<_> = fields.collect();
        // Writing to a `String` can't fail.
        if fields.is_empty() {
            let _ = writeln!(
                out,
                "#[derive(Component, Default, Serialize, Deserialize)]\npub struct {name};"
            );
        } else {
            let _ = writeln!(
                out,
                "#[derive(Component, Serialize, Deserialize)]\n#[serde(default)]\npub struct {name} {{"
            );
            for (field, kind, _, asset) in &fields {
                if let Some(asset) = asset {
                    let _ = writeln!(out, "    #[field(asset = \"{asset}\")]");
                }
                let _ = writeln!(out, "    pub {field}: {kind},");
            }
            let _ = writeln!(
                out,
                "}}\n\nimpl Default for {name} {{\n    fn default() -> Self {{\n        Self {{"
            );
            for (field, _, value, _) in &fields {
                let _ = writeln!(out, "            {field}: {value},");
            }
            out.push_str("        }\n    }\n}\n");
        }
        if !self.system {
            let line = out.lines().position(|l| l.starts_with("pub struct")).unwrap_or(0);
            return (out, line as u32 + 1);
        }
        let place = if self.solid {
            "ponko::d3::Transform"
        } else {
            "ponko::d2::Transform"
        };
        // Something to see at once, by the speed in it if it has one.
        let speed = self
            .fields
            .iter()
            .find(|f| f.kind == Kind::Number && snake(&f.name).contains("speed"));
        let (this, speed) = match speed {
            Some(field) => (module.clone(), format!("{module}.{}", snake(&field.name))),
            None => (
                format!("_{module}"),
                (if self.solid { "1.0" } else { "50.0" }).to_string(),
            ),
        };
        let _ = write!(
            out,
            "\n/// Runs every tick for each entity with a `{name}`.\npub fn {module}(ctx: &mut Ctx) {{\n    \
             let dt = ctx.time.dt();\n    ctx.world\n        .query::<(&mut {place}, &{name})>()\n        \
             .for_each(|(place, {this})| {{\n            // What it does. For now it moves to the right.\n            \
             place.position.x += {speed} * dt;\n        }});\n}}\n"
        );
        let line = out.lines().position(|l| l.contains("// What it does")).unwrap_or(0);
        (out, line as u32 + 2)
    }

    /// The lines that make the file part of the game.
    pub fn lines(&self) -> Vec<String> {
        let module = self.module();
        let mut lines = vec![format!("pub mod {module};")];
        if self.system {
            lines.push(format!(".sim_system({module}::{module})"));
        }
        lines
    }

    /// `source`, a project's `src/lib.rs` or `src/main.rs`, with those
    /// lines. `None` if they have no clear place in it.
    pub fn added_to(&self, source: &str) -> Option<String> {
        let lines = self.lines();
        let mut new = match lines.get(1) {
            // After the others, which it may depend on.
            Some(call) => manifest::with_game_call(source, call, &["sim_system"])?.0,
            None => source.to_string(),
        };
        let at = module_place(&new)?;
        let after_module = new[..at].lines().next_back().is_some_and(is_module);
        let gap = if after_module { "" } else { "\n" };
        new.insert_str(at, &format!("{}\n{gap}", lines[0]));
        Some(new)
    }
}

fn is_module(line: &str) -> bool {
    let name = line.strip_prefix("pub ").unwrap_or(line).strip_prefix("mod ");
    name.is_some_and(|name| name.trim_end().ends_with(';'))
}

/// Where a `mod` line goes: after the last one, else before the first
/// `use`.
fn module_place(source: &str) -> Option<usize> {
    let mut at = 0;
    let (mut last, mut first_use) = (None, None);
    for line in source.split_inclusive('\n') {
        if is_module(line.trim_end_matches(['\n', '\r'])) && line.ends_with('\n') {
            last = Some(at + line.len());
        }
        if line.starts_with("use ") && first_use.is_none() {
            first_use = Some(at);
        }
        at += line.len();
    }
    last.or(first_use)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str) -> Draft {
        Draft {
            name: name.into(),
            fields: Vec::new(),
            system: true,
            solid: false,
        }
    }

    #[test]
    fn names_are_written_as_rust_has_them() {
        for typed in ["big crab", "BigCrab", "big-crab ", "Big crab"] {
            assert_eq!(type_name(typed), "BigCrab", "{typed}");
            assert_eq!(draft(typed).file(), "src/big_crab.rs");
        }
        assert_eq!(snake("turnAt"), "turn_at");
        assert_eq!(snake("HP"), "hp");
        for bad in ["loop", "Vec 2", "serde", "3 crabs", "krebsfüße", "self"] {
            assert!(draft(bad).wrong_name().is_some(), "{bad}");
            assert!(!draft(bad).is_ready());
        }
        assert!(!draft(" ").is_ready() && draft(" ").wrong_name().is_none());
    }

    #[test]
    fn fields_need_names_of_their_own() {
        let mut crab = draft("crab");
        for name in ["speed", "Speed", "", "type", "turn at"] {
            crab.fields.push(Field {
                name: name.into(),
                kind: Kind::Number,
                value: json!(1.5),
            });
        }
        let wrong: Vec<bool> = (0..5).map(|i| crab.wrong_field(i).is_some()).collect();
        assert_eq!(wrong, [false, true, true, true, false]);
    }

    #[test]
    fn the_code_has_the_values_of_the_form() {
        let mut patrol = draft("patrol");
        patrol.fields = Kind::ALL
            .iter()
            .map(|&kind| Field {
                name: format!("a {}", kind.name()),
                kind,
                value: kind.start(false),
            })
            .collect();
        patrol.fields[0] = Field {
            name: "Speed".into(),
            kind: Kind::Number,
            value: json!(80),
        };
        let (code, line) = patrol.code();
        for part in [
            "pub struct Patrol {\n    pub speed: f32,\n    pub a_whole_number: i32,",
            "speed: 80.0,\n",
            "a_text: \"\".into(),",
            "a_vector: vec2(0.0, 0.0),",
            "a_color: Color::rgb(1.0, 1.0, 1.0),",
            "    #[field(asset = \"level\")]\n    pub a_level: String,",
            "a_level: \"\".into(),",
            "pub fn patrol(ctx: &mut Ctx) {",
        ] {
            assert!(code.contains(part), "{part} in\n{code}");
        }
        assert_eq!(
            code.lines().nth(line as usize - 1).unwrap().trim(),
            "place.position.x += patrol.speed * dt;"
        );
        assert_eq!(patrol.value()["speed"], 80);
    }

    #[test]
    fn the_two_lines_go_where_the_templates_have_room_for_them() {
        let lib = "//! The game.\n\nuse ponko::prelude::*;\n\npub fn game() -> Game {\n    Game::new(TITLE, 1, 2)\n        \
                   .sim_system(walk)\n        .system(draw)\n}\n";
        let once = draft("patrol").added_to(lib).unwrap();
        assert!(
            once.starts_with("//! The game.\n\npub mod patrol;\n\nuse ponko::prelude::*;\n"),
            "{once}"
        );
        assert!(
            once.contains("(walk)\n        .sim_system(patrol::patrol)\n        .system(draw)"),
            "{once}"
        );
        let twice = draft("big crab").added_to(&once).unwrap();
        assert!(twice.contains("pub mod patrol;\npub mod big_crab;\n\nuse"), "{twice}");
        assert!(twice.contains("(patrol::patrol)\n        .sim_system(big_crab::big_crab)"));
        assert!(draft("patrol").added_to("fn main() { ours::run() }\n").is_none());
    }
}
