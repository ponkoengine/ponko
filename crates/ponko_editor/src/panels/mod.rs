//! The panels around the levels. Each is a file of its own that registers
//! a [`PanelDef`]; its state lives as long as its project is open.
//!
//! To add one: write `my_panel.rs` with a type that is a [`Panel`] and an
//! `inventory::submit! { PanelDef { .. } }`, and name the file below.

mod check;
pub mod files;
pub mod game;
pub mod hierarchy;
mod history;
mod inspector;
mod layers;
mod level_look;
pub mod live;
mod log;
pub mod sections;
mod settings;
mod size_row;
pub mod texts;
mod unseen;
mod uses;

use eframe::egui::Ui;

use crate::editor::Editor;

/// The number of panel `id` among those of its kind, if it isn't the first.
pub fn number(id: &str) -> Option<&str> {
    id.split_once('#').map(|(_, number)| number)
}

pub trait Panel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor);
}

/// Where a panel is in the first layout. One in the middle is opened by a
/// command, among the levels, and can be closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Left,
    Right,
    Bottom,
    Middle,
}

pub struct PanelDef {
    /// How code and saved layouts name it.
    pub id: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub place: Place,
    /// Its place among the tabs there.
    pub order: i32,
    pub open_by_default: bool,
    pub make: fn() -> Box<dyn Panel>,
}

inventory::collect!(PanelDef);

/// All panels in their order.
pub fn all() -> Vec<&'static PanelDef> {
    let mut list: Vec<_> = inventory::iter::<PanelDef>.into_iter().collect();
    list.sort_by_key(|p| (p.order, p.title));
    list
}

/// The panel `id` is one of: `inspector` and `inspector#2` are the same.
pub fn find(id: &str) -> Option<&'static PanelDef> {
    let id = id.split('#').next().unwrap_or(id);
    inventory::iter::<PanelDef>.into_iter().find(|p| p.id == id)
}
