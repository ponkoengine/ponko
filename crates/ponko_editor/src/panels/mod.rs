//! The panels around the levels. Each is a file of its own that registers
//! a [`PanelDef`]; its state lives as long as its project is open.
//!
//! To add one: write `my_panel.rs` with a type that is a [`Panel`] and an
//! `inventory::submit! { PanelDef { .. } }`, and name the file below.

mod check;
pub mod files;
pub mod hierarchy;
mod inspector;
mod log;
mod uses;

use eframe::egui::Ui;

use crate::editor::Editor;

pub trait Panel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor);
}

/// Where a panel is in the first layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Left,
    Right,
    Bottom,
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

pub fn find(id: &str) -> Option<&'static PanelDef> {
    inventory::iter::<PanelDef>.into_iter().find(|p| p.id == id)
}
