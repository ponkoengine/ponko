//! What opens assets other than levels, in a tab of its own. Each editor
//! is a file here that registers an [`EditorDef`] for the kinds of files
//! it opens.
//!
//! To add one: write `my_editor.rs` with a type that is an [`AssetEditor`]
//! and an `inventory::submit! { EditorDef { .. } }`, and name the file
//! below.

mod contents;
pub mod controls;
mod font;
mod image;
pub mod material;
mod model;
pub mod project;
pub mod said;
mod sheet;
mod sound;
mod sprite_clips;
pub mod track;
mod uses_of_clips;

pub use self::image::squares;
pub use self::model::clips;
pub use self::said::is_aseprite;

use eframe::egui::Ui;

use crate::editor::Editor;
use crate::project::AssetKind;

pub trait AssetEditor {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor);
}

pub struct EditorDef {
    /// Whether it opens files of this kind.
    pub opens: fn(AssetKind) -> bool,
    /// Makes an editor for the asset with this name.
    pub make: fn(String) -> Box<dyn AssetEditor>,
}

inventory::collect!(EditorDef);

pub fn for_kind(kind: AssetKind) -> Option<&'static EditorDef> {
    inventory::iter::<EditorDef>.into_iter().find(|def| (def.opens)(kind))
}
