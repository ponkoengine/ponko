//! The rules of a UI file: `"when": [{ "narrower_than": 600, "change": .. }]`
//! gives nodes other values in a small window, on an upright phone, or for a
//! player who touches the screen or holds a controller. A rule never adds or
//! removes a node, so code finds the same names at every size. They are worked
//! out when the size of the window or the device changes, not each frame.

use std::sync::Arc;

use glam::Vec2;
use serde_json::{Map, Value};

use super::file::{FileNode, Kind, LAYOUT_KEYS, NODE_KEYS, fits, near};
use super::file_text::{self, Spot};
use super::file_tree::Opened;
use super::{Ui, UiId};
use crate::reflect::ValueSchema;
use crate::schema::FieldNotes;

/// How long another device is used before the rules follow it: a hand that
/// brushes the mouse doesn't make a menu jump.
const DEVICE_WAIT: f32 = 0.4;

/// What the player uses, for the rules of UI files
/// ([`Ui::set_device`]).
/// ```
/// use ponko::ui::{Ui, UiDevice};
/// let mut ui = Ui::default();
/// ui.set_device(UiDevice::Touch);
/// assert_eq!(ui.device(), UiDevice::Touch);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiDevice {
    /// A mouse and a keyboard.
    #[default]
    Pointer,
    /// Fingers on the screen.
    Touch,
    /// A gamepad.
    Controller,
}

/// The device that the rules go by, and the one used now.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Devices {
    /// Said by the game or a tool.
    pub said: Option<UiDevice>,
    shown: UiDevice,
    next: UiDevice,
    /// How long `next` has been used.
    used: f32,
    /// One was seen.
    known: bool,
}

/// What the rules depend on.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Situation {
    /// The window, in UI units.
    size: Vec2,
    device: UiDevice,
}

/// The conditions of a rule: a key, what it takes and what it says.
pub(super) const CONDITIONS: [(&str, bool, &str); 6] = [
    ("narrower_than", true, "The window is narrower than this, in UI units."),
    ("wider_than", true, "The window is this wide, in UI units, or wider."),
    ("shorter_than", true, "The window is lower than this, in UI units."),
    ("upright", false, "The window is higher than it is wide."),
    ("touch", false, "The player touches the screen."),
    ("controller", false, "The player holds a gamepad."),
];

/// What a rule gives one node.
#[derive(Debug, Clone, PartialEq)]
enum Change {
    /// Its new values: a node with only these, and its name.
    Right(FileNode),
    /// Of a node in a part, which isn't in its place yet.
    Later { name: String, keys: Value, line: usize },
}

/// A rule of a file.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Rule {
    /// All of them are true when it applies.
    conditions: Vec<(&'static str, Value)>,
    changes: Vec<Change>,
    /// How messages call it.
    place: String,
}

impl Rule {
    fn applies(&self, to: Situation) -> bool {
        self.conditions.iter().all(|(key, value)| {
            let size = value.as_f64().unwrap_or(0.0) as f32;
            let is = |now: bool| value.as_bool() == Some(now);
            match *key {
                "narrower_than" => to.size.x < size,
                "wider_than" => to.size.x >= size,
                "shorter_than" => to.size.y < size,
                "upright" => is(to.size.y > to.size.x),
                "touch" => is(to.device == UiDevice::Touch),
                _ => is(to.device == UiDevice::Controller),
            }
        })
    }

    /// The nodes it changes, each with only what it gets.
    pub fn nodes(&self) -> impl Iterator<Item = &FileNode> {
        self.changes.iter().filter_map(|change| match change {
            Change::Right(node) => Some(node),
            Change::Later { .. } => None,
        })
    }

    pub fn nodes_mut(&mut self) -> impl Iterator<Item = &mut FileNode> {
        self.changes.iter_mut().filter_map(|change| match change {
            Change::Right(node) => Some(node),
            Change::Later { .. } => None,
        })
    }
}

/// The rules of file `text`, whose `"when"` is `json` at `spot`; `say` hears
/// of what is wrong, with its line.
pub(super) fn read(text: &str, json: &Value, spot: &Spot, root: &FileNode, problems: &mut Vec<String>) -> Vec<Rule> {
    let line = |at: usize| file_text::line_of(text, at);
    let Value::Array(list) = json else {
        let what = "\"when\" takes a list of rules, [{ \"narrower_than\": 600, \"change\": { .. } }]";
        problems.push(format!("line {}: {what}", line(spot.span.start)));
        return Vec::new();
    };
    let mut rules = Vec::new();
    for (i, json) in list.iter().enumerate() {
        let place = format!("when > rule {}", i + 1);
        let Some(spot) = spot.item(i) else { continue };
        let mut say = |at: usize, what: String| problems.push(format!("line {}: {place}: {what}", line(at)));
        let Value::Object(keys) = json else {
            say(
                spot.span.start,
                "a rule is an object, { \"narrower_than\": 600, \"change\": { .. } }".into(),
            );
            continue;
        };
        let mut rule = Rule {
            conditions: Vec::new(),
            changes: Vec::new(),
            place: place.clone(),
        };
        let mut wrong = false;
        for (key, value) in keys {
            let at = spot.member(key);
            let start = at.map_or(spot.span.start, |m| m.start);
            if key == "change" {
                let Value::Object(nodes) = value else {
                    say(
                        start,
                        "\"change\" takes nodes by their name, { \"buy\": { \"text\": \"Buy\" } }".into(),
                    );
                    continue;
                };
                for (name, keys) in nodes {
                    let line = line(at.and_then(|m| m.value.member(name)).map_or(start, |m| m.start));
                    rule.changes.push(Change::Later {
                        name: name.clone(),
                        keys: keys.clone(),
                        line,
                    });
                }
                continue;
            }
            let Some(&(known, size, _)) = CONDITIONS.iter().find(|c| c.0 == key) else {
                let words: Vec<&str> = CONDITIONS.iter().map(|c| c.0).chain(["change"]).collect();
                let hint = match near(key, &words) {
                    hint if hint.is_empty() => format!("; it has {}", words.join(", ")),
                    hint => hint,
                };
                say(start, format!("a rule has no key \"{key}\"{hint}"));
                wrong = true;
                continue;
            };
            let fits = if size {
                value.as_f64().is_some_and(|n| n >= 0.0)
            } else {
                value.is_boolean()
            };
            if fits {
                rule.conditions.push((known, value.clone()));
            } else {
                let what = if size { "a number from 0 on" } else { "true or false" };
                say(start, format!("\"{key}\" is {value}, but takes {what}"));
                wrong = true;
            }
        }
        if rule.conditions.is_empty() && !wrong {
            let words: Vec<&str> = CONDITIONS.iter().map(|c| c.0).collect();
            say(
                spot.span.start,
                format!("it doesn't say when: one of {}", words.join(", ")),
            );
            wrong = true;
        }
        // Half a condition would apply at the wrong time.
        if !wrong {
            rules.push(rule);
        }
    }
    settle(&mut rules, root, false, problems);
    rules
}

/// Looks for the nodes that rules change in `root` and checks what they get.
/// Those in a part are left for when all parts are in their place, `joined`.
pub(super) fn settle(rules: &mut [Rule], root: &FileNode, joined: bool, problems: &mut Vec<String>) {
    let mut kinds: Vec<(String, Kind)> = Vec::new();
    root.each(&mut |n| kinds.extend(n.text("name").map(|name| (name.to_string(), n.kind))));
    for rule in rules {
        let Rule { changes, place, .. } = rule;
        changes.retain_mut(|change| {
            let Change::Later { name, keys, line } = change else {
                return true;
            };
            let kind = kinds.iter().find(|k| k.0 == *name).map(|k| k.1);
            if !joined && (name.contains('/') || kind == Some(Kind::Part)) {
                return true;
            }
            let mut say = |what: String| problems.push(format!("line {line}: {place}: {what}"));
            let Some(kind) = kind else {
                let names: Vec<&str> = kinds.iter().map(|k| k.0.as_str()).collect();
                say(format!("no node is named \"{name}\"{}", near(name, &names)));
                return false;
            };
            let Value::Object(keys) = keys else {
                say(format!("{name}: it takes what changes, {{ \"shown\": false }}"));
                return false;
            };
            let (node, wrong) = of_change(kind, name, keys);
            for what in wrong {
                say(format!("{name}{what}"));
            }
            *change = Change::Right(node);
            true
        });
    }
}

/// What `keys` give node `name` of this kind, as a node with only that. And
/// what is wrong in them, to be said after the node's name.
pub(super) fn of_change(kind: Kind, name: &str, keys: &Map<String, Value>) -> (FileNode, Vec<String>) {
    let mut node = FileNode::new(kind, name.to_string());
    let mut wrong = Vec::new();
    for (key, value) in keys {
        if matches!(key.as_str(), "kind" | "name" | "children" | "file" | "row") {
            wrong.push(format!(": \"{key}\" can't be changed from outside"));
            continue;
        }
        // `null`: as if the file didn't say it.
        if !value.is_null()
            && let Err(what) = fits(NODE_KEYS, kind, key, value)
        {
            wrong.push(format!(": {what}"));
            continue;
        }
        if let ("layout", Value::Object(layout)) = (key.as_str(), value) {
            for (key, value) in layout {
                match fits(LAYOUT_KEYS, kind, key, value) {
                    Err(what) if !value.is_null() => wrong.push(format!(" > layout: {what}")),
                    _ => drop(node.layout.insert(key.clone(), value.clone())),
                }
            }
            continue;
        }
        node.keys.insert(key.clone(), value.clone());
    }
    node.keys.insert("name".into(), name.into());
    (node, wrong)
}

impl FileNode {
    /// Puts what `change` says over it ([`of_change`]).
    pub(super) fn lay_over(&mut self, change: &FileNode) {
        for (key, value) in &change.layout {
            if value.is_null() {
                self.layout.remove(key);
            } else {
                self.layout.insert(key.clone(), value.clone());
            }
        }
        for (key, value) in &change.keys {
            match key.as_str() {
                "name" => continue,
                _ if value.is_null() => {
                    self.keys.remove(key);
                    continue;
                }
                "text" => drop(self.keys.remove("text_key")),
                "text_key" => {
                    // Its values are those of the file that says it.
                    self.keys.remove("text");
                    self.prefix.clone_from(&change.prefix);
                    self.args.clone_from(&change.args);
                }
                _ => {}
            }
            self.keys.insert(key.clone(), value.clone());
        }
    }
}

/// `root` as it is where only rules `on` apply, from the first to the last.
pub(super) fn applied(root: &FileNode, rules: &[Rule], on: &[bool]) -> FileNode {
    let mut root = root.clone();
    for (rule, _) in rules.iter().zip(on).filter(|(_, on)| **on) {
        for change in rule.nodes() {
            let name = change.text("name").unwrap_or_default();
            if let Some(node) = super::file_parts::find(&mut root, name) {
                node.lay_over(change);
            }
        }
    }
    root
}

/// What a file's `"when"` looks like, for tools.
pub(super) fn schema() -> ValueSchema {
    let condition = |(key, size, help): (&str, bool, &str)| {
        let shape = if size { ValueSchema::Number } else { ValueSchema::Bool };
        (
            key.to_string(),
            ValueSchema::optional(shape).with(FieldNotes::new().help(help)),
        )
    };
    let change = ValueSchema::map(ValueSchema::Opaque)
        .with(FieldNotes::new().help("Which nodes get other values then, by their name; `null` takes one back."));
    let fields = CONDITIONS
        .into_iter()
        .map(condition)
        .chain([("change".to_string(), change)]);
    ValueSchema::array(ValueSchema::strict_object(fields))
}

impl Ui {
    /// Has the rules of UI files (`"touch"` and `"controller"` in `"when"`) go
    /// by this device, whatever the player uses: a setting for a game that is
    /// played on a television. `None` goes by the player again, as
    /// [`ctx.ui`](crate::context::Ctx::ui) does by itself, a moment after the
    /// other device is taken.
    /// ```
    /// use ponko::ui::{Ui, UiDevice};
    /// let mut ui = Ui::default();
    /// assert_eq!(ui.device(), UiDevice::Pointer);
    /// ui.set_device(UiDevice::Controller);
    /// assert_eq!(ui.device(), UiDevice::Controller);
    /// ```
    pub fn set_device(&mut self, device: impl Into<Option<UiDevice>>) {
        self.devices.said = device.into();
    }

    /// The device that the rules of UI files go by; see
    /// [`set_device`](Self::set_device).
    #[must_use]
    pub fn device(&self) -> UiDevice {
        self.devices.said.unwrap_or(self.devices.shown)
    }

    /// The device used this frame, `dt` seconds after the last.
    pub(super) fn device_used(&mut self, device: UiDevice, dt: f32) {
        let d = &mut self.devices;
        if !d.known || device == d.shown {
            (d.shown, d.next, d.used, d.known) = (device, device, 0.0, true);
            return;
        }
        d.used = if d.next == device { d.used + dt } else { 0.0 };
        d.next = device;
        if d.used >= DEVICE_WAIT {
            (d.shown, d.used) = (device, 0.0);
        }
    }

    fn situation(&self) -> Situation {
        Situation {
            size: self.window_area() / self.scale,
            device: self.device(),
        }
    }

    /// Which rules of `rules` apply now.
    pub(super) fn rules_on(&self, rules: &[Rule]) -> Vec<bool> {
        let now = self.situation();
        rules.iter().map(|rule| rule.applies(now)).collect()
    }

    /// Has the open files look as their rules say for the window and the
    /// device there are now. Free while neither changes.
    pub(super) fn apply_rules(&mut self) {
        let now = self.situation();
        if self.files.situation == now {
            return;
        }
        self.files.situation = now;
        let mut at = 0;
        while at < self.files.open.len() {
            if let Some(read) = self.files.open[at].ruled()
                && self.rules_on(&read.rules) != self.files.open[at].on
            {
                self.focus_was();
                self.show_file(at, &Ok(read));
            }
            at += 1;
        }
    }

    /// Notes where the focus is, for when its node gets hidden.
    fn focus_was(&mut self) {
        if let Some(rect) = self.focus().and_then(|id| self.rect(id)) {
            self.files.focus_at = Some((rect.min + rect.max) * 0.5);
        }
    }

    /// The control nearest to where the focus was, once a rule hid its node.
    pub(super) fn focus_after_rules(&mut self, lost: bool) -> Option<UiId> {
        let was = self.files.focus_at.take().filter(|_| lost)?;
        let far = |&id: &UiId| {
            self.rect(id)
                .map_or(f32::MAX, |r| r.min.max(was.min(r.max)).distance_squared(was))
        };
        self.focus_order(self.top_screen()?)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }
}

impl Opened {
    /// The file with its rules, if it has any.
    fn ruled(&self) -> Option<Arc<super::file::ReadFile>> {
        self.read.clone().filter(|read| !read.rules.is_empty())
    }
}
