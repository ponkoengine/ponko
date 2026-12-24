//! Widgets of a style, drawn by the engine beside each other on one picture:
//! a menu of their own that is in no file, with the theme as it is now.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{Color32, Rect, Vec2};
use ponko::ui::UiPose;
use serde_json::{Value, json};

use super::look;
use crate::editor::Editor;
use crate::live;
use crate::menus::preview::{Look, Preview, Seen};

/// One widget on a board.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// Where it is on the board; the widget is in the middle.
    pub rect: Rect,
    pub node: Value,
    pub pose: Option<UiPose>,
    /// Something behind it alone, by its colour: nobody sees a box on one
    /// that is the same.
    pub on: Option<Color32>,
}

/// How a widget looks as if it were in one of the [`look::STATES`]: the node
/// and the pose.
pub fn posed(node: &Value, state: usize) -> (Value, Option<UiPose>) {
    let mut node = node.clone();
    if node["kind"] == "toggle" {
        node["value"] = json!(look::STATES[state].0 == "checked");
    }
    let pose = match look::STATES[state].0 {
        "hover" => Some(UiPose::Hovered),
        "pressed" => Some(UiPose::Pressed),
        "focused" => Some(UiPose::Focused),
        "disabled" => Some(UiPose::Disabled),
        _ => None,
    };
    (node, pose)
}

pub struct Board {
    /// What sets it apart from the others of a page.
    title: &'static str,
    preview: Option<Result<Preview, String>>,
    /// The name of its menu, and the file that the menu would be.
    file: Option<(String, std::path::PathBuf)>,
}

impl Drop for Board {
    fn drop(&mut self) {
        self.forget();
    }
}

impl Board {
    pub fn new(title: &'static str) -> Self {
        Self {
            title,
            preview: None,
            file: None,
        }
    }

    fn forget(&mut self) {
        if let Some((_, path)) = self.file.take() {
            live::set(&path, None);
        }
    }

    pub fn ready(&self) -> Option<&Preview> {
        self.preview.as_ref().and_then(|p| p.as_ref().ok())
    }

    /// Why nothing can be drawn.
    pub fn wrong(&self) -> Option<&str> {
        self.preview.as_ref().and_then(|p| p.as_ref().err()).map(String::as_str)
    }

    /// What the widget of cell `i` is drawn with.
    pub fn seen(&self, i: usize) -> Option<&Seen> {
        self.ready()?.seen.get(&vec![i, 0])
    }

    /// Brings the picture of `cells` up to date; with `parts`, those of the
    /// first widget are each in another state.
    pub fn show(&mut self, editor: &Editor, theme: &str, cells: &[Cell], size: Vec2, behind: Color32, parts: bool) {
        let Some(project) = &editor.project else { return };
        let children: Vec<Value> = cells.iter().map(node_of).collect();
        let json = json!({ "format": crate::menus::FORMAT, "version": 1, "root": {
            "kind": "column", "layout": { "width": "100%", "height": "100%", "padding": 0 }, "children": children } });
        let text = json.to_string();
        let mut hasher = DefaultHasher::new();
        (theme, &text).hash(&mut hasher);
        let name = format!("~{}-{:016x}.json", self.title, hasher.finish());
        if self.file.as_ref().is_none_or(|(known, _)| *known != name) {
            self.forget();
            let path = project.file(&name);
            live::set(&path, Some(text));
            self.file = Some((name.clone(), path));
        }
        let mut look = Look::new(&name, size.into());
        look.scale = editor.ctx.pixels_per_point();
        look.theme = Some(theme.to_string());
        look.seen = true;
        look.behind = behind;
        look.parts = parts;
        let poses = cells.iter().enumerate();
        look.poses = poses.filter_map(|(i, cell)| Some((vec![i, 0], cell.pose?))).collect();
        if self.ready().is_none_or(|preview| preview.is_old(editor)) && self.wrong().is_none() {
            self.preview = Some(Preview::new(editor, look.clone()));
        }
        if let Some(Ok(preview)) = &mut self.preview {
            preview.show(editor, look);
        }
    }
}

fn node_of(cell: &Cell) -> Value {
    let Rect { min, .. } = cell.rect;
    let size = cell.rect.size();
    let mut node = json!({ "kind": "column", "children": [cell.node], "layout": {
        "pin": "top_left", "offset": [min.x, min.y], "width": size.x, "height": size.y,
        "align": "center", "spread": "center" } });
    if let Some(on) = cell.on {
        node["background"] = json!(crate::fields::color::hex(
            on.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0)
        ));
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_box_is_ticked_in_that_state_only() {
        let node = json!({ "kind": "toggle", "value": true });
        for (i, (state, _)) in look::STATES.iter().enumerate() {
            let (node, pose) = posed(&node, i);
            assert_eq!(node["value"], *state == "checked");
            assert_eq!(pose.is_none(), ["", "checked"].contains(state), "{state}");
        }
    }
}
