//! The widgets for values: one per kind, chosen by a value's JSON Schema
//! and the notes in it. The inspector is made of them, and so can be any
//! panel that has a JSON value and its schema: [`rows`] shows an object's
//! fields, [`show`] one of them.
//!
//! A field is shown by the widget with the highest priority that says it
//! fits, so a widget for one field of one component can stand in for the
//! general one. To add one: write `my_field.rs` with an
//! `inventory::submit! { FieldDef { .. } }`, and name the file below.
//!
//! A widget only shows and changes its value. The name, the help, the mark
//! of what was changed, reset, copy, paste and the search are the same for
//! all of them, and are here.

pub mod asset;
mod blocks;
pub mod choice;
pub mod color;
mod entity;
mod groups;
pub mod keyed;
mod keys;
mod layers;
mod list;
pub mod number;
mod object;
mod path;
pub mod pick;
mod plain;
mod spread;
pub mod sums;
pub mod text;
mod transform;
pub mod vector;
mod water;

pub use asset::title as asset_title;
pub use choice::{fit, one_of};
pub use color::by_keys;
pub use entity::{picked, picking};
pub use object::rows;
pub use text::{KEYS, escaped, tick};
pub use transform::{turn_path, turned, turns_apart};

use std::collections::BTreeMap;
use std::ops::Bound;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Key, Layout, Modifiers, Popup, Rect, Response, RichText, Sense,
    TextWrapMode, Ui, Vec2, WidgetText, pos2,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::document::{Document, words};
use crate::many::{self, How, Mixed};
use crate::project::Project;
use crate::schema::accepts;
use crate::texts::Texts;
use crate::theme::{self, size, space, theme};
use crate::thumbnails::Thumbnails;
use crate::{icons, widgets};

/// What is remembered of how somebody works with fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Which sections and groups are open, by component and path.
    pub open: BTreeMap<String, bool>,
    /// Fields kept at the top: component and path.
    pub pinned: Vec<(String, String)>,
    /// Kinds of components in the order somebody gave them.
    pub order: Vec<String>,
    /// The last colours picked, newest first.
    pub colors: Vec<[f32; 4]>,
    /// Whether a change to one part of a scale changes the others.
    pub proportions: bool,
    /// Whether what hangs off something shows its place in the world.
    pub world_place: bool,
}

/// What a field asks for that isn't a change of its value.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Select an entity and show it.
    Go(u64),
    /// Show an asset in the browser.
    Show(String),
    /// Play a sound, or stop it if it plays.
    Hear(String),
    /// Open the code of a component.
    Code(String),
    /// Say something in the corner.
    Say(String),
    /// Make the text at the path of a component one that can be translated.
    Translate(String, String, String),
    /// Show a text in all its languages, by its key.
    Text(String),
    /// Copy the picked fields.
    Copy,
    /// Draw what the entity is in the view, with the tool that made it.
    Draw,
    /// Draw the field at a path of a component over time.
    Watch(String, String),
    /// Give what is other in a component at a path to one of the prefabs in
    /// [`Env::gives`].
    Give(String, String, usize),
    /// Put a key on the field at a path of a component, or take it away.
    Key(String, String),
}

/// How a field is in the animation that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyed {
    /// It has a key at the cursor.
    Here,
    /// It has keys at other times.
    Elsewhere,
    /// It was changed and has no key for that yet.
    Loose,
}

/// What a field shows for values that aren't the same.
pub const DIFFER: &str = "—";

/// What all fields of a panel share.
pub struct Env<'e> {
    /// The level whose entities can be named; without one, none.
    pub doc: Option<&'e Document>,
    pub project: Option<&'e Project>,
    pub thumbnails: &'e mut Thumbnails,
    /// The languages, where a text may be a key of them.
    pub texts: Option<&'e Texts>,
    pub kept: &'e mut Kept,
    /// Only fields with all of these words are shown, in small letters.
    pub search: Vec<String>,
    /// How large what the entity shows is, and its model: shapes start as
    /// these.
    pub size: [f32; 3],
    pub model: Option<String>,
    /// How many entities a change goes to.
    pub many: usize,
    /// Where they differ.
    pub mixed: Mixed,
    /// What a change means for the others, by path, where it is more than a
    /// new value. Filled by the fields.
    pub how: BTreeMap<String, How>,
    /// Set by a field that says itself for which parts of it a change is.
    pub fine: bool,
    /// Whether what a value is by itself is said by a prefab.
    pub prefab: bool,
    /// The prefabs a change can be given to, by name.
    pub gives: Vec<String>,
    /// The path at which a change was refused, and why.
    pub refused: Option<(String, String)>,
    /// The same component of what another inspector shows, and where that
    /// is different.
    pub other: Option<Value>,
    pub apart: Mixed,
    /// The fields picked to be copied together: component and path.
    pub picked: Vec<(String, String)>,
    /// The sound that is playing.
    pub heard: Option<String>,
    /// Whether the code of the component can be opened.
    pub code: bool,
    /// Whether these are values of the running game: what they are by
    /// themselves is then what they were before somebody changed them.
    pub running: bool,
    /// Whether a colour can't be brighter than the screen's white, as where
    /// it is a code.
    pub dull: bool,
    /// What the numbers of a list are called: "X", "Y".
    pub letters: [&'static str; 4],
    /// Set by a field for the change that is going on to be taken back.
    pub cancel: bool,
    pub asks: Vec<Ask>,
    /// While an animation is open: what of the entity it moves, by component
    /// and path.
    pub keys: Option<BTreeMap<(String, String), Keyed>>,
    /// The left edge of the rows, and where the values begin.
    left: f32,
    column: f32,
}

impl<'e> Env<'e> {
    pub fn new(
        doc: Option<&'e Document>,
        project: Option<&'e Project>,
        thumbnails: &'e mut Thumbnails,
        kept: &'e mut Kept,
    ) -> Self {
        Self {
            doc,
            project,
            thumbnails,
            texts: None,
            kept,
            search: Vec::new(),
            size: [1.0; 3],
            model: None,
            many: 1,
            mixed: Mixed::default(),
            how: BTreeMap::new(),
            fine: false,
            prefab: false,
            gives: Vec::new(),
            refused: None,
            other: None,
            apart: Mixed::default(),
            picked: Vec::new(),
            heard: None,
            code: false,
            running: false,
            dull: false,
            letters: vector::LETTERS,
            cancel: false,
            asks: Vec::new(),
            keys: None,
            left: 0.0,
            column: 0.0,
        }
    }

    /// Has the rows in `ui` line up from here on.
    pub fn line_up(&mut self, ui: &Ui) {
        let rect = ui.available_rect_before_wrap();
        self.left = rect.left();
        self.column = rect.left() + GUTTER + (rect.width() * 0.36).clamp(70.0, 170.0);
    }
}

/// A value to show, and what its widget may want to know.
pub struct Field<'a, 'e> {
    /// The component it is in: `Sprite`.
    pub component: &'a str,
    /// Where in the component it is: `region.min`; empty for the whole.
    pub path: String,
    /// What to call it, if not by its path.
    pub label: Option<String>,
    /// Its JSON Schema.
    pub schema: &'a Value,
    /// What it is unless somebody changes it.
    pub base: Option<&'a Value>,
    /// Shown, but not to be changed.
    pub fixed: bool,
    /// The editor works it out: the component has no such field.
    pub made: bool,
    pub env: &'a mut Env<'e>,
}

impl<'a, 'e> Field<'a, 'e> {
    pub fn new(component: &'a str, schema: &'a Value, base: Option<&'a Value>, env: &'a mut Env<'e>) -> Self {
        Self {
            component,
            path: String::new(),
            label: None,
            schema,
            base,
            fixed: false,
            made: false,
            env,
        }
    }

    /// The last part of its path.
    pub fn name(&self) -> &str {
        self.path.rsplit('.').next().unwrap_or(&self.path)
    }

    /// Its name as it is shown.
    fn title(&self) -> String {
        self.label.clone().unwrap_or_else(|| words(self.name()))
    }

    /// Whether the selected entities differ here or somewhere inside.
    pub fn mixed(&self) -> bool {
        self.env.many > 1 && self.env.mixed.within(&self.path)
    }

    /// Whether their values here are of different kinds: a circle and a
    /// box, something and nothing.
    pub fn kinds(&self) -> bool {
        self.env.many > 1 && self.env.mixed.kinds(&self.path)
    }

    /// Says what a change here means for each of the selected.
    pub fn each(&mut self, how: How) {
        if self.env.many > 1 {
            self.env.how.insert(self.path.clone(), how);
        }
    }

    /// The field called `name` inside this one.
    pub fn part<'b>(&'b mut self, name: &str, schema: &'b Value) -> Field<'b, 'e> {
        let path = many::join(&self.path, name);
        let base = self.base.and_then(|base| match base {
            Value::Object(map) => map.get(name),
            // Rows of a list can be moved: none has a value of its own.
            _ => None,
        });
        Field {
            component: self.component,
            path,
            label: None,
            schema,
            base,
            fixed: self.fixed,
            made: self.made,
            env: self.env,
        }
    }

    /// The same field as something more exact.
    pub fn with<'b>(&'b mut self, schema: &'b Value) -> Field<'b, 'e> {
        Field {
            component: self.component,
            path: self.path.clone(),
            label: self.label.clone(),
            schema,
            base: self.base.filter(|base| !base.is_null()),
            fixed: self.fixed,
            made: self.made,
            env: self.env,
        }
    }

    pub fn kind(&self) -> &str {
        self.schema["type"].as_str().unwrap_or("")
    }

    /// Whether `value` isn't what it would be by itself.
    pub fn changed(&self, value: &Value) -> bool {
        self.base.is_some_and(|base| differs(base, value))
    }

    fn is_picked(&self) -> bool {
        let picked = &self.env.picked;
        !picked.is_empty()
            && picked
                .iter()
                .any(|(of, path)| of == self.component && *path == self.path)
    }

    /// Picks it to be copied with others, or not any more.
    fn pick(&mut self) {
        let this = (self.component.to_string(), self.path.clone());
        match self.env.picked.iter().position(|p| *p == this) {
            Some(at) => drop(self.env.picked.remove(at)),
            None => self.env.picked.push(this),
        }
    }

    /// Where the memory of its being open is.
    /// Whether a prefab can get what is changed here.
    fn can_give(&self) -> bool {
        self.is_override() && self.env.many == 1 && !self.fixed && !self.env.gives.is_empty()
    }

    /// Whether a change here is one of an instance to its prefab. Where it
    /// stands isn't: that is what an instance is for.
    fn is_override(&self) -> bool {
        let stands = || self.path.starts_with("position") || self.path.starts_with("rotation");
        self.env.prefab && !(self.component.starts_with("Transform") && stands())
    }

    fn give(&mut self, to: usize) {
        let ask = Ask::Give(self.component.to_string(), self.path.clone(), to);
        self.env.asks.push(ask);
    }

    fn key(&self) -> String {
        format!("{}/{}", self.component, self.path)
    }

    pub fn is_open(&self, usually: bool) -> bool {
        // What is searched for is never behind a closed door.
        !self.env.search.is_empty() || *self.env.kept.open.get(&self.key()).unwrap_or(&usually)
    }

    pub fn set_open(&mut self, open: bool) {
        self.env.kept.open.insert(self.key(), open);
    }
}

/// Whether two values aren't the same; numbers as the engine keeps them.
pub fn differs(base: &Value, value: &Value) -> bool {
    match (base, value) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-6 * a.abs().max(b.abs()).max(1e-3),
            _ => a != b,
        },
        (Value::Array(a), Value::Array(b)) => a.len() != b.len() || a.iter().zip(b).any(|(a, b)| differs(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            let missing = Value::Null;
            // One of them may leave out what is empty.
            let other = |map: &serde_json::Map<String, Value>, key: &String| !map.contains_key(key);
            a.iter().any(|(key, a)| differs(a, b.get(key).unwrap_or(&missing)))
                || b.iter().any(|(key, b)| other(a, key) && !b.is_null())
        }
        _ => base != value,
    }
}

/// Shows a value and changes it; whether it did.
pub type Show = fn(&mut Ui, &mut Field, &mut Value) -> bool;

pub struct FieldDef {
    /// Asked in this order, highest first; the general ones have 0.
    pub priority: i32,
    pub fits: fn(&Field, &Value) -> bool,
    /// Whether it draws its rows itself, with [`line()`]. Others get what is
    /// right of the name.
    pub own: bool,
    pub show: Show,
}

inventory::collect!(FieldDef);

/// The widget for `field`. There is one for everything: `plain` takes what
/// no other does.
fn find(field: &Field, value: &Value) -> Option<&'static FieldDef> {
    inventory::iter::<FieldDef>
        .into_iter()
        .filter(|def| (def.fits)(field, value))
        .max_by_key(|def| def.priority)
}

/// The place left of the names for the mark of a changed value.
const GUTTER: f32 = 14.0;

/// Shows `field` with its name; whether `value` changed.
pub fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let told = field.schema["readOnly"] == true;
    if told && !field.env.running {
        // Only the running game knows it: a level has nothing to say of it.
        return false;
    }
    let search = field.env.search.clone();
    if !search.is_empty() {
        let own = named(field.name(), field.schema, &search);
        if !own && !inside(field.schema, value, &search, 0) {
            return false;
        }
        if own {
            // Everything in what was found, not only what is called so too.
            field.env.search.clear();
        }
    }
    let Some(def) = find(field, value) else { return false };
    let was = field.fixed;
    field.fixed |= told;
    let id = field.path.clone();
    let changed = ui
        .push_id(id, |ui| {
            if def.own {
                (def.show)(ui, field, value)
            } else {
                line(ui, field, value, None, def.show).changed
            }
        })
        .inner;
    field.fixed = was;
    field.env.search = search;
    changed
}

/// Shows the value of `field` alone, without its name.
pub fn show_value(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    field.env.fine = false;
    let changed = find(field, value).is_some_and(|def| (def.show)(ui, field, value));
    if changed && !field.env.fine && field.mixed() && !said(field) {
        field.each(How::Set);
    }
    changed
}

/// Shows a whole component, whose fields may be several, one or none;
/// whether it changed.
pub fn component(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let schema = field.schema;
    let fields = schema["properties"].as_object();
    let nothing = schema["type"] == "null"
        || fields.is_some_and(Map::is_empty)
        || (value.is_null() && fields.is_none() && schema["type"].is_null() && schema["anyOf"].is_null());
    // One with names of its own making.
    let empty = fields.is_none() && value.as_object().is_some_and(Map::is_empty) && schema["anyOf"].is_null();
    if nothing || empty {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let text = if empty {
                "Nothing in it. The game's code fills it."
            } else {
                "Nothing to set: having it is enough."
            };
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
        });
        return false;
    }
    if (fields.is_some() && !crate::schema::is_color(schema)) || value.is_object() && schema["anyOf"].is_null() {
        return rows(ui, field, value);
    }
    // A component that is a single value: a number, a choice.
    field.label = Some("Value".into());
    show(ui, field, value)
}

/// Whether `field` takes more than the line behind its name.
pub fn is_own(field: &Field, value: &Value) -> bool {
    find(field, value).is_some_and(|def| def.own)
}

/// Whether what is searched for is in a field's name or help.
fn named(name: &str, schema: &Value, search: &[String]) -> bool {
    let help = schema["description"].as_str().unwrap_or("").to_lowercase();
    let shown = words(name).to_lowercase();
    let name = name.to_lowercase();
    search
        .iter()
        .all(|word| shown.contains(word) || name.contains(word) || help.contains(word))
}

/// Whether a field somewhere inside `schema` is searched for.
pub fn inside(schema: &Value, value: &Value, search: &[String], depth: usize) -> bool {
    if depth > 6 {
        return false;
    }
    let deeper = |schema: &Value, value: &Value| inside(schema, value, search, depth + 1);
    if let Some(options) = schema["anyOf"].as_array() {
        // Only what is chosen now can be shown.
        let mut fits = options.iter().filter(|o| accepts(o, value));
        return fits.any(|option| deeper(option, value));
    }
    if let Some(fields) = schema["properties"].as_object() {
        let mut fields = fields.iter();
        return fields.any(|(name, schema)| named(name, schema, search) || deeper(schema, &value[name.as_str()]));
    }
    match value {
        Value::Array(items) => items.iter().take(200).any(|item| deeper(&schema["items"], item)),
        Value::Object(fields) if schema["type"].is_null() => fields
            .iter()
            .any(|(name, value)| named(name, &Value::Null, search) || deeper(&Value::Null, value)),
        _ => false,
    }
}

/// What came of a [`line()`].
#[derive(Default)]
pub struct Line {
    pub changed: bool,
    /// The name was clicked, of a line that can be opened.
    pub toggled: bool,
}

/// The copied value of a field, for others of its kind.
#[derive(Clone)]
struct Copied(Value);

/// One row: the name with its help and its menu, the mark of a change, and
/// `show` for the value. With `open`, the name has the arrow of something
/// that opens.
pub fn line(ui: &mut Ui, field: &mut Field, value: &mut Value, open: Option<bool>, show: Show) -> Line {
    let id = ui.scope_id().with("line");
    let mut out = Line::default();
    // Of several that differ, one at least isn't as it would be.
    let changed_before = field.changed(value) || (field.mixed() && field.base.is_some());
    let behind = ui.painter().add(egui::Shape::Noop);
    // The menu by keyboard, while something in this row has the focus.
    let focused = Id::unique("focused line");
    let mut by_key = false;
    if ui.data(|d| d.get_temp::<Id>(focused)) == Some(id) {
        by_key = ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowDown));
    }
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let start = ui.cursor().left().max(field.env.left + GUTTER);
        ui.add_space(start - ui.cursor().left());
        let names = (field.env.column - start - space::S).max(36.0);
        let sense = if open.is_some() { Sense::click() } else { Sense::CLICK };
        let (rect, name) = ui.allocate_exact_size(Vec2::new(names, space::ROW), sense);
        let across = Rect::from_x_y_ranges(field.env.left..=ui.max_rect().right(), rect.y_range());
        let gives = changed_before && field.can_give() && ui.rect_contains_pointer(across);
        let (rect, up) = rect.split_left_right_at_x(rect.right() - if gives { 16.0 } else { 0.0 });
        out.toggled = title(ui, field, rect, &name, open, changed_before);
        if gives {
            give_mark(ui, field, up, id);
        }
        if name.clicked() && !field.made && ui.input(|i| i.modifiers.command) {
            out.toggled = false;
            field.pick();
        }
        help(ui, field, &name);
        ui.add_space(space::S);
        let keyed = field.env.keys.is_some() && open.is_none() && keyed::can(field, value);
        let rest = (ui.available_width() - if keyed { keyed::ROOM } else { 0.0 }).max(40.0);
        let layout = Layout::left_to_right(Align::Min);
        ui.allocate_ui_with_layout(Vec2::new(rest, space::ROW), layout, |ui| {
            if field.fixed {
                ui.disable();
            }
            field.env.fine = false;
            out.changed = show(ui, field, value);
        });
        if keyed {
            keyed::mark(ui, field, across);
        }
    });
    let fine = std::mem::take(&mut field.env.fine);
    let rect = row.response.rect;
    let full = Rect::from_min_max(pos2(field.env.left, rect.top()), rect.max);
    if changed_before && !field.fixed {
        let mark = Rect::from_min_size(full.min, Vec2::new(GUTTER, space::ROW));
        let hot = ui.rect_contains_pointer(full);
        if field.is_override() {
            // What a prefab's instance changes is plain to see.
            let line = Rect::from_min_size(full.min - Vec2::new(4.0, 0.0), Vec2::new(2.0, full.height()));
            ui.painter().rect_filled(line, CornerRadius::same(1), theme(ui).accent);
        }
        if (hot || !field.env.prefab) && reset_mark(ui, mark, id, hot, field.env) {
            reset(field, value);
            field.each(How::Reset);
            out.changed = true;
        }
    }
    let t = theme(ui);
    let picked = field.is_picked();
    if picked || field.env.apart.within(&field.path) {
        let fill = if picked {
            t.selected
        } else {
            t.accent.gamma_multiply(0.14)
        };
        let around = full.expand2(Vec2::new(2.0, 1.0));
        let shape = egui::Shape::rect_filled(around, CornerRadius::same(space::ROUND), fill);
        ui.painter().set(behind, shape);
    }
    let focus = ui.memory(|m| m.focused());
    // Its place alone: `read_response` takes the keys from what has just got
    // them, in the frame of a click somewhere else.
    let place = |focus| {
        ui.ctx().viewport(|v| {
            let now = v.this_pass.widgets.get(focus);
            now.or_else(|| v.prev_pass.widgets.get(focus)).copied()
        })
    };
    if focus
        .and_then(place)
        .is_some_and(|r| full.contains(r.rect.center()) && r.layer_id == ui.layer_id())
    {
        ui.data_mut(|d| d.insert_temp(focused, id));
    } else if ui.data(|d| d.get_temp::<Id>(focused)) == Some(id) && !Popup::is_any_open(ui.ctx()) {
        ui.data_mut(|d| d.remove::<Id>(focused));
    }
    let clicked = row.response.container_secondary_clicked();
    let popup = Popup::menu(&row.response).id(id.with("menu")).width(220.0);
    let popup = if by_key || clicked {
        popup.open_memory(Some(egui::SetOpenCommand::Bool(true)))
    } else {
        popup.open_memory(None)
    };
    let popup = if clicked { popup.at_pointer_fixed() } else { popup };
    popup.show(|ui| {
        if menu(ui, field, value) {
            out.changed = true;
            // Unless it said something else, it is for all of them.
            if !said(field) {
                field.each(How::Set);
            }
        }
    });
    if out.changed && !fine && field.mixed() && !said(field) {
        field.each(How::Set);
    }
    if out.toggled {
        field.set_open(open != Some(true));
    }
    out
}

/// Whether what a change at `field` or inside it means was said.
fn said(field: &Field) -> bool {
    let path = field.path.as_str();
    let from = field.env.how.range::<str, _>((Bound::Included(path), Bound::Unbounded));
    from.map_while(|(at, _)| at.strip_prefix(path))
        .any(|rest| path.is_empty() || rest.is_empty() || rest.starts_with('.'))
}

/// The name in a row; whether it was clicked.
fn title(ui: &Ui, field: &Field, rect: Rect, name: &Response, open: Option<bool>, changed: bool) -> bool {
    let t = theme(ui);
    let mut left = rect.left();
    if let Some(open) = open {
        let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let color = if name.hovered() || name.has_focus() {
            t.text
        } else {
            t.text_faint
        };
        let at = pos2(left + 5.0, rect.center().y);
        let font = theme::regular(size::SMALL - 1.0);
        ui.painter().text(at, egui::Align2::CENTER_CENTER, caret, font, color);
        left += 14.0;
    }
    let shown = field.title();
    let changed = changed && (!field.env.prefab || field.is_override());
    let color = match (changed, name.has_focus() || (open.is_some() && name.hovered())) {
        (true, _) | (_, true) => t.text,
        _ => t.text_dim,
    };
    let font = if changed && field.is_override() {
        theme::medium(size::BODY)
    } else {
        theme::regular(size::BODY)
    };
    let text = WidgetText::from(RichText::new(&shown).font(font).color(color));
    let galley = text.into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        rect.right() - left,
        egui::TextStyle::Body,
    );
    let at = pos2(left, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, color);
    if let Some(open) = open {
        let info = egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, &shown);
        name.widget_info(|| info.clone());
    }
    name.clicked()
}

/// What hovering a name says.
fn help(ui: &Ui, field: &Field, name: &Response) {
    let t = theme(ui);
    name.clone().on_hover_ui(|ui| {
        ui.spacing_mut().item_spacing.y = space::S;
        ui.label(RichText::new(field.title()).font(theme::medium(size::BODY)));
        if let Some(help) = field.schema["description"].as_str() {
            ui.label(help);
        }
        let faint = |text: String| RichText::new(text).size(size::SMALL).color(t.text_dim);
        let number = number::Number::of(field.schema, &Value::Null);
        let mut facts = Vec::new();
        let degrees = number.angle;
        let say = |x: f64| number::short(if degrees { x.to_degrees() } else { x });
        if let Some((from, to)) = number.range {
            facts.push(format!("{} to {}", say(from), say(to)));
        }
        if !number.unit.is_empty() {
            facts.push(format!("in {}", number.unit));
        }
        let plain = |b: &&Value| b.is_number() || b.is_string() || b.is_boolean();
        let mut base = field.base.filter(plain).map(|base| match base {
            Value::Bool(on) => if *on { "on" } else { "off" }.to_string(),
            Value::Number(n) => say(n.as_f64().unwrap_or(0.0)),
            other => other.as_str().map_or_else(|| other.to_string(), str::to_string),
        });
        if let Some(whole) = field.base.filter(|b| field.env.prefab && !plain(b)) {
            base = Some(if crate::schema::is_color(field.schema) {
                color::hex(color::read(whole))
            } else {
                list::summary(field.env, field.schema, whole)
            });
        }
        if let Some(base) = base.filter(|base| !base.is_empty()) {
            let whose = if field.env.running {
                "before"
            } else if field.env.prefab {
                "in the prefab"
            } else {
                "by default"
            };
            facts.push(format!("{base} {whose}"));
        }
        if let Some(many::Ends { least, most }) = field.env.mixed.ends(&field.path).filter(|_| field.env.many > 1) {
            facts.push(format!("{} to {} among the selected", say(least), say(most)));
        }
        if !facts.is_empty() {
            ui.label(faint(facts.join("  ·  ")));
        }
        if field.env.apart.within(&field.path)
            && let Some(other) = field.env.other.as_ref().and_then(|o| many::get(o, &field.path))
        {
            let text = match other {
                Value::Number(n) => say(n.as_f64().unwrap_or(0.0)),
                other => list::summary(field.env, field.schema, other),
            };
            ui.label(faint(format!("In the other inspector: {text}")));
        }
        if field.fixed {
            ui.label(faint("The game works this out; it can't be set.".into()));
        }
        if !field.made {
            let path = RichText::new(code_path(field)).font(theme::mono(11.0));
            ui.label(path.color(t.text_faint));
        }
    });
}

/// How code names a field: `collider.shape`, `vehicle.wheels[2].radius`.
fn code_path(field: &Field) -> String {
    let mut out = String::new();
    for (i, c) in field.component.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    // `Transform2D` is `transform` to most people.
    let mut out = out
        .trim_end_matches("_2_d")
        .trim_end_matches("_3_d")
        .trim_end_matches("2_d")
        .trim_end_matches("3_d")
        .to_string();
    for part in field.path.split('.').filter(|p| !p.is_empty()) {
        match part.parse::<usize>() {
            Ok(n) => out.push_str(&format!("[{}]", n.saturating_sub(1))),
            Err(_) => {
                out.push('.');
                out.push_str(part);
            }
        }
    }
    out
}

/// The mark beside a changed value; an arrow back under the pointer.
fn reset_mark(ui: &Ui, rect: Rect, id: Id, hot: bool, env: &Env) -> bool {
    let t = theme(ui);
    if !hot {
        ui.painter().circle_filled(rect.center(), 2.5, t.accent);
        return false;
    }
    let response = ui.interact(rect, id.with("reset"), Sense::CLICK);
    let color = if response.hovered() { t.accent } else { t.text_dim };
    ui.painter().text(
        rect.center() - Vec2::new(1.0, 0.0),
        egui::Align2::CENTER_CENTER,
        icons::ARROW_COUNTER_CLOCKWISE,
        theme::regular(size::SMALL),
        color,
    );
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let hint = if env.running {
        "As it was"
    } else if env.prefab {
        "As in the prefab"
    } else {
        "Back to the default"
    };
    response.on_hover_text(hint).clicked()
}

/// The arrow that gives a changed value to the prefab.
fn give_mark(ui: &Ui, field: &mut Field, rect: Rect, id: Id) {
    let t = theme(ui);
    let response = ui.interact(rect, id.with("give"), Sense::CLICK);
    let color = if response.hovered() { t.accent } else { t.text_dim };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icons::ARROW_UP,
        theme::regular(size::SMALL),
        color,
    );
    let hint = format!("Give it to {}: all its instances have it then", field.env.gives[0]);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if response.on_hover_text(hint).clicked() {
        field.give(0);
    }
}

fn reset(field: &Field, value: &mut Value) {
    if let Some(base) = field.base {
        *value = base.clone();
    }
}

/// What can be done with any field; whether its value changed.
fn menu(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let copied = Id::unique("copied value");
    let mut changed = false;
    let picked = field.env.picked.len();
    ui.spacing_mut().item_spacing.y = 0.0;
    if item(ui, icons::COPY, "Copy Value", true) {
        let text = value.as_str().map_or_else(|| crate::json::write(value), str::to_string);
        ui.ctx().copy_text(text.trim_end().to_string());
        ui.data_mut(|d| d.insert_temp(copied, Copied(value.clone())));
    }
    if picked > 0 && item(ui, icons::COPY_SIMPLE, &format!("Copy {picked} Picked Fields"), true) {
        field.env.asks.push(Ask::Copy);
    }
    let clip = ui.data(|d| d.get_temp::<Copied>(copied));
    let clip = clip.filter(|clip| !field.fixed && accepts(field.schema, &clip.0));
    if item(ui, icons::CLIPBOARD, "Paste Value", clip.is_some())
        && let Some(clip) = clip
    {
        changed = *value != clip.0 || field.mixed();
        *value = clip.0;
    }
    if field.made {
        return changed;
    }
    let back = if field.env.running {
        "As It Was"
    } else if field.env.prefab {
        "Reset to the Prefab"
    } else {
        "Reset to Default"
    };
    let differs = (field.changed(value) || (field.mixed() && field.base.is_some())) && !field.fixed;
    if item(ui, icons::ARROW_COUNTER_CLOCKWISE, back, differs) {
        reset(field, value);
        field.each(How::Reset);
        changed = true;
    }
    if field.can_give() && differs {
        for (i, to) in field.env.gives.clone().iter().enumerate() {
            if item(ui, icons::ARROW_UP, &format!("Give to {to}"), true) {
                field.give(i);
            }
        }
    }
    if field.env.many > 1 && !field.fixed {
        changed |= spread::menu(ui, field, value);
    }
    if field.env.running && item(ui, icons::ACTIVITY, "Watch", crate::running::has_number(value)) {
        let ask = Ask::Watch(field.component.to_string(), field.path.clone());
        field.env.asks.push(ask);
    }
    if !field.env.running {
        pin(ui, field);
    }
    ui.separator();
    if item(ui, icons::CODE, "Copy Path for Code", true) {
        ui.ctx().copy_text(code_path(field));
    }
    if item(ui, icons::FILE_CODE, "Open the Code", field.env.code) {
        field.env.asks.push(Ask::Code(field.component.to_string()));
    }
    changed
}

/// An item of the menu; whether it was clicked.
fn item(ui: &mut Ui, icon: &str, name: &str, on: bool) -> bool {
    let clicked = widgets::menu_item(ui, icon, name, None, on).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// The item that keeps a field in sight at the top of the inspector.
fn pin(ui: &mut Ui, field: &mut Field) {
    ui.separator();
    // Rows of a list have no name to be found by later.
    let lasting = !field.path.is_empty() && field.path.split('.').all(|part| part.parse::<usize>().is_err());
    let pin = (field.component.to_string(), field.path.clone());
    let pinned = field.env.kept.pinned.contains(&pin);
    let name = if pinned {
        "Don't Keep at the Top"
    } else {
        "Keep at the Top"
    };
    if item(ui, icons::PUSH_PIN, name, lasting) {
        if pinned {
            field.env.kept.pinned.retain(|p| *p != pin);
        } else {
            field.env.kept.pinned.push(pin);
        }
    }
}

/// Rows that belong to the one above, a step to the right.
pub fn inset<R>(ui: &mut Ui, field: &mut Field, add: impl FnOnce(&mut Ui, &mut Field) -> R) -> R {
    let t = theme(ui);
    let mut rect = ui.available_rect_before_wrap();
    let line = rect.left().max(field.env.left + GUTTER) + 5.0;
    rect.min.x = line + 9.0;
    let top = rect.top();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let out = add(&mut child, field);
    let used = child.min_rect();
    ui.painter()
        .vline(line, top..=used.bottom(), egui::Stroke::new(1.0, t.line));
    ui.allocate_rect(used, Sense::hover());
    out
}

/// A button as wide as `width` that looks like a field.
pub fn field_button(ui: &mut Ui, width: f32, lit: bool) -> (Rect, Response) {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, space::ROW), Sense::click());
    let line = if lit || response.has_focus() {
        egui::Stroke::new(if lit { 1.5 } else { 1.0 }, t.accent)
    } else {
        egui::Stroke::new(1.0, if response.hovered() { t.active } else { t.line })
    };
    let round = CornerRadius::same(space::ROUND);
    ui.painter().rect(rect, round, t.field, line, egui::StrokeKind::Inside);
    (rect, response)
}

/// Text in a field, cut off where `rect` ends.
pub fn field_text(ui: &Ui, rect: Rect, text: &str, color: Color32) {
    let text = WidgetText::from(RichText::new(text).size(size::BODY).color(color));
    let galley = text.into_galley(ui, Some(TextWrapMode::Truncate), rect.width(), egui::TextStyle::Body);
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, color);
}

/// The schema of an optional value: the one that isn't null.
pub fn optional(schema: &Value) -> Option<&Value> {
    let options = schema["anyOf"].as_array()?;
    let [a, b] = options.as_slice() else { return None };
    match (a["type"] == "null", b["type"] == "null") {
        (false, true) => Some(a),
        (true, false) => Some(b),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Runs `check` with a field of `schema`.
    fn field(schema: &Value, mut check: impl FnMut(&Field)) {
        let (mut thumbnails, mut kept) = (Thumbnails::default(), Kept::default());
        let mut env = Env::new(None, None, &mut thumbnails, &mut kept);
        check(&Field::new("Thing", schema, None, &mut env));
    }

    #[test]
    fn only_real_changes_are_marked() {
        assert!(!differs(&json!(0.1), &json!(0.100_000_001)));
        assert!(!differs(&json!({ "a": 1 }), &json!({ "a": 1.0, "b": null })));
        assert!(differs(&json!({ "a": 1 }), &json!({ "a": 1, "b": 0 })));
        assert!(differs(&json!([1, 2]), &json!([1, 2, 3])));
    }

    #[test]
    fn everything_the_engine_has_gets_a_widget_of_its_own() {
        fn go(component: &str, path: &str, schema: &Value, value: &Value, out: &mut Vec<String>) {
            field(schema, |f| {
                let plain = find(f, value).is_none_or(|def| def.priority < 0);
                if plain && schema["type"] != "null" {
                    out.push(format!("{component}.{path}: {schema}"));
                }
            });
            for (name, schema) in schema["properties"].as_object().into_iter().flatten() {
                go(component, &format!("{path}.{name}"), schema, &value[name.as_str()], out);
            }
            for option in schema["anyOf"].as_array().into_iter().flatten() {
                go(component, path, option, &crate::schema::blank(option), out);
            }
            if schema["items"].is_object() {
                go(
                    component,
                    &format!("{path}[]"),
                    &schema["items"],
                    &crate::schema::blank(&schema["items"]),
                    out,
                );
            }
        }
        let list = crate::stage::components();
        let mut catalog = crate::schema::Catalog::default();
        catalog.add(&list, false);
        let mut missing = Vec::new();
        for component in list["components"].as_array().unwrap() {
            let name = component["name"].as_str().unwrap();
            let mut schema = component["schema"].clone();
            if schema.is_null() {
                // Not described: read from its value. One without any is
                // there or not, and has nothing to show.
                let value = catalog.new_value(name);
                if value.is_null() || value == json!({}) {
                    continue;
                }
                schema = crate::schema::guess(&value);
            }
            go(name, "", &schema, &component["default"], &mut missing);
        }
        assert!(missing.is_empty(), "shown as raw data:\n{}", missing.join("\n"));
    }

    #[test]
    fn code_paths_are_those_of_the_code() {
        let schema = json!({});
        let (mut thumbnails, mut kept) = (Thumbnails::default(), Kept::default());
        let mut env = Env::new(None, None, &mut thumbnails, &mut kept);
        let mut field = Field::new("RigidBody3D", &schema, None, &mut env);
        field.path = "wheels.3.radius".into();
        assert_eq!(code_path(&field), "rigid_body.wheels[2].radius");
    }
}
