//! The widgets of the inspector, one per kind of value. A field is shown
//! by the widget with the highest priority that says it fits, so a widget
//! for one field of one component can stand in for the general one.
//!
//! To add one: write `my_field.rs` with an `inventory::submit! {
//! FieldDef { .. } }`, and name the file below.

mod asset;
mod choice;
mod color;
mod entity;
mod number;
mod object;
mod text;
mod transform;
mod vector;

pub use object::parts;

use eframe::egui::{Response, RichText, Sense, Ui, Vec2};
use serde_json::Value;

use crate::document::{Document, words};
use crate::project::Project;
use crate::theme::{size, space, theme};
use crate::thumbnails::Thumbnails;

/// A value to show, and what its widget may want to know.
pub struct Field<'a> {
    /// The component it is in: `Sprite`.
    pub component: &'a str,
    /// Where in the component it is: `region.min`; empty for the whole.
    pub path: String,
    /// Its JSON Schema.
    pub schema: &'a Value,
    pub doc: &'a Document,
    pub project: Option<&'a Project>,
    pub thumbnails: &'a mut Thumbnails,
}

impl<'a> Field<'a> {
    /// The last part of its path.
    pub fn name(&self) -> &str {
        self.path.rsplit('.').next().unwrap_or(&self.path)
    }

    /// The field called `name` inside this one.
    pub fn part<'b>(&'b mut self, name: &str, schema: &'b Value) -> Field<'b> {
        let path = if self.path.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", self.path)
        };
        Field {
            component: self.component,
            path,
            schema,
            doc: self.doc,
            project: self.project,
            thumbnails: self.thumbnails,
        }
    }

    /// Whether it is exactly this one, for a widget made for it.
    #[allow(dead_code)] // The first such widget will use it.
    pub fn is(&self, component: &str, path: &str) -> bool {
        self.component == component && self.path == path
    }

    pub fn kind(&self) -> &str {
        self.schema["type"].as_str().unwrap_or("")
    }
}

/// Shows a value and changes it; whether it did.
pub type Show = fn(&mut Ui, &mut Field, &mut Value) -> bool;

pub struct FieldDef {
    /// Asked in this order, highest first; the general ones have 0.
    pub priority: i32,
    pub fits: fn(&Field, &Value) -> bool,
    /// Whether it takes the full width, under its name.
    pub tall: bool,
    pub show: Show,
}

inventory::collect!(FieldDef);

fn find(field: &Field, value: &Value) -> Option<&'static FieldDef> {
    inventory::iter::<FieldDef>
        .into_iter()
        .filter(|def| (def.fits)(field, value))
        .max_by_key(|def| def.priority)
}

/// The part of a row the names take.
const NAMES: f32 = 0.36;

/// A row with a name on the left and `show` on the right.
pub fn row<R>(ui: &mut Ui, name: &str, hint: &str, show: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme(ui);
    let width = ui.available_width();
    let names = (width * NAMES).clamp(70.0, 150.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        ui.allocate_ui_with_layout(
            Vec2::new(names, space::ROW),
            eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
            |ui| {
                ui.set_min_width(names);
                let text = RichText::new(name).color(t.text_dim).size(size::BODY);
                let label = ui.add(eframe::egui::Label::new(text).truncate().sense(Sense::hover()));
                if !hint.is_empty() {
                    label.on_hover_text(hint);
                }
            },
        );
        show(ui)
    })
    .inner
}

/// Shows `field` with its name; whether `value` changed. `mixed` marks a
/// field in which the selected entities differ.
pub fn show(ui: &mut Ui, field: &mut Field, value: &mut Value, mixed: bool) -> bool {
    let mut name = words(field.name());
    if mixed {
        name.push_str(" ≠");
    }
    let hint = match (mixed, field.schema["description"].as_str()) {
        (true, _) => "The selected entities have different values. A change sets it for all.",
        (false, Some(text)) => text,
        (false, None) => "",
    }
    .to_string();
    let Some(def) = find(field, value) else {
        return row(ui, &name, &hint, |ui| {
            let t = theme(ui);
            let text = value.to_string();
            ui.add(eframe::egui::Label::new(RichText::new(text).color(t.text_faint)).truncate());
            false
        });
    };
    let id = (field.component.to_string(), field.path.clone());
    ui.push_id(id, |ui| {
        if def.tall {
            (def.show)(ui, field, value)
        } else {
            row(ui, &name, &hint, |ui| (def.show)(ui, field, value))
        }
    })
    .inner
}

/// Shows the value of `field` alone, without its name.
pub fn show_value(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    match find(field, value) {
        Some(def) => (def.show)(ui, field, value),
        None => {
            ui.weak(value.to_string());
            false
        }
    }
}

/// Fills the rest of the row with one widget of the usual height.
pub fn fill(ui: &mut Ui, widget: impl eframe::egui::Widget) -> Response {
    let size = Vec2::new(ui.available_width(), space::ROW);
    ui.add_sized(size, widget)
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
