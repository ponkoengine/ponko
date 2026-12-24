//! Where the game's code asks for actions, found in its text: a guess, and
//! the page says so. A name that is put together, or comes from a constant,
//! counts where its text stands.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::literals::{Lang, literals};
use crate::manifest;
use crate::moving::Line;

/// What the code says about actions.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Uses {
    /// Names that a call asks for, as `action_pressed("jump")`.
    pub asked: BTreeMap<String, Vec<Line>>,
    /// Every short text, for names that are given on.
    texts: BTreeMap<String, Vec<Line>>,
    /// Names that the code binds itself.
    pub bound: BTreeSet<String>,
    /// Whether the code reads `input.json` or the like by itself.
    pub loads: bool,
    /// Where the code puts bindings of its own in the place of all others.
    pub replaces: Vec<Line>,
}

/// Methods of `ctx.input` that take the name of an action.
fn asks(call: &str) -> bool {
    call.starts_with("action_")
        || matches!(
            call,
            "action" | "try_action_id" | "actions" | "add_touch_button" | "add_touch_stick"
        )
}

/// Whether the text before a literal ends in `Uses::on(`, which has the
/// engine ask for the action.
fn is_for_use(before: &str) -> bool {
    let call = before.trim_end().strip_suffix('(');
    call.is_some_and(|call| call.trim_end().ends_with("Uses::on"))
}

/// Methods that bind one.
fn binds(call: &str) -> bool {
    matches!(
        call,
        "set_action" | "button" | "axis" | "axis2" | "move2d" | "set_player_action"
    )
}

/// The name of the call whose bracket the text before a literal ends in:
/// `action_pressed` of `ctx.input.action_pressed(`.
fn call_before(before: &str) -> Option<&str> {
    let before = before.trim_end().strip_suffix('(')?.trim_end();
    let start = before
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map_or(0, |i| i + 1);
    Some(&before[start..])
}

/// Whether the text before a literal is inside `actions! { .. }`.
fn in_list(before: &str) -> bool {
    before.rfind("actions! {").is_some_and(|at| {
        let depth = before[at..].chars().fold(0, |depth, c| match c {
            '{' => depth + 1,
            '}' => depth - 1,
            _ => depth,
        });
        depth > 0
    })
}

impl Uses {
    pub fn of(root: &Path) -> Self {
        let mut uses = Self::default();
        for path in manifest::sources(root) {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let file = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            uses.read(&file, &text);
        }
        uses
    }

    fn read(&mut self, file: &str, text: &str) {
        self.loads |= text.contains(".load_actions(") || text.contains("ActionMap::from_json(");
        for (i, line) in text.lines().map(str::trim).enumerate() {
            if line.starts_with("//") {
                continue;
            }
            let here = || Line {
                file: file.to_string(),
                line: i as u32 + 1,
                text: line.to_string(),
            };
            if line.contains(".set_actions(") {
                self.replaces.push(here());
            }
            // A camera rig turns by this action, if there is one.
            if line.contains(".look_input(") {
                self.texts.entry("look".into()).or_default().push(here());
            }
        }
        for literal in literals(text.as_bytes(), Lang::Code) {
            let name = literal.text;
            if name.is_empty() || name.len() > 60 || name.contains(['\n', '{', '/']) {
                continue;
            }
            let start = text[..literal.at.start].rfind('\n').map_or(0, |at| at + 1);
            let line = text[start..].lines().next().unwrap_or("").trim();
            if line.starts_with("//") {
                continue;
            }
            let line = Line {
                file: file.to_string(),
                line: literal.line,
                text: line.to_string(),
            };
            let before = &text[..literal.at.start.saturating_sub(1)];
            let call = call_before(before);
            if call.is_some_and(asks) || is_for_use(before) || in_list(before) {
                self.asked.entry(name.clone()).or_default().push(line.clone());
            } else if call.is_some_and(binds) {
                self.bound.insert(name.clone());
            }
            self.texts.entry(name).or_default().push(line);
        }
    }

    /// The lines that name action `name`.
    pub fn lines(&self, name: &str) -> &[Line] {
        self.texts.get(name).map_or(&[], Vec::as_slice)
    }

    /// Names that are asked for, and neither in the file nor bound by code.
    pub fn missing<'u>(&'u self, there: impl Fn(&str) -> bool + 'u) -> impl Iterator<Item = (&'u str, &'u [Line])> {
        let asked = self.asked.iter();
        asked
            .filter(move |(name, _)| !there(name) && !self.bound.contains(*name))
            .map(|(name, lines)| (name.as_str(), lines.as_slice()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_where_they_are_asked_for() {
        let mut uses = Uses::default();
        let code = r#"
            const FIRE: &str = "fire";
            // ctx.input.action_down("old")
            if ctx.input.action_pressed("jump") && ctx.input.action_axis( "move") > 0.0 {}
            map.button("wave", Key::V);
            ctx.input.action_down("wave");
            println!("hello {}", 1);
            actions! { struct Act { dash = "dash" } }
            ctx.world.insert(hero, Uses::on("open"));
            rig.look_input(&ctx.input);
        "#;
        uses.read("src/main.rs", code);
        let there = |name: &str| name == "move";
        let missing: Vec<&str> = uses.missing(there).map(|(name, _)| name).collect();
        assert_eq!(missing, ["dash", "jump", "open"]);
        assert_eq!(uses.lines("look").len(), 1, "a rig takes it by itself");
        assert_eq!(uses.lines("fire")[0].line, 2);
        assert!(uses.lines("old").is_empty(), "comments don't count");
    }
}
