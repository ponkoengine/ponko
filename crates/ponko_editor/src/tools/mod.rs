//! The tools of the level views: what the left mouse button does there,
//! and what is drawn over the level for it. Each tool is a file of its own
//! that registers a [`ToolDef`]; it works in 2D and 3D through [`View`].
//!
//! To add one: write `my_tool.rs` with a type that is a [`Tool`] and an
//! `inventory::submit! { ToolDef { .. } }`, and name the file below.

pub mod gizmo2d;
pub mod gizmo3d;
pub mod pick;
mod select;
mod transform;

use eframe::egui::{Key, Painter, Pos2, Rect, Response, Ui};
use ponko::d3;
use ponko::prelude::*;

use crate::document::Document;
use crate::level::Selection;
use crate::stage::{Place, Stage};
use crate::theme::Theme;
use crate::view::{self, Camera, Kind};
use gizmo2d::{Snap, Space};
use gizmo3d::Ray;

/// A level view, as a tool sees it. Points of the view are in points from
/// its top left corner.
pub struct View<'a> {
    pub ui: &'a mut Ui,
    /// The left button and the pointer over the view.
    pub response: &'a Response,
    pub rect: Rect,
    pub doc: &'a mut Document,
    pub selection: &'a mut Selection,
    pub stage: &'a mut Stage,
    pub hidden: &'a std::collections::HashSet<u64>,
    pub camera: Camera,
    /// The engine's camera for 3D, for rays.
    pub lens: d3::Camera,
    pub snap: Snap,
    pub space: Space,
    pub theme: Theme,
    /// What the icons of entities without a picture stand for.
    pub marks: &'a [Mark],
}

/// An entity shown by an icon, as it has nothing else to see.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub id: u64,
    pub at: Place,
}

impl View<'_> {
    pub fn is_solid(&self) -> bool {
        self.camera.kind == Kind::Solid
    }

    pub fn size(&self) -> Vec2 {
        vec2(self.rect.width(), self.rect.height())
    }

    /// The pointer in the view, also while it is dragged out of it.
    pub fn pointer(&self) -> Option<Vec2> {
        let at = self
            .response
            .interact_pointer_pos()
            .or_else(|| self.response.hover_pos())?;
        Some(self.local(at))
    }

    /// Where the left button went down.
    pub fn pressed_at(&self) -> Option<Vec2> {
        let at = self.ui.input(|i| i.pointer.press_origin())?;
        Some(self.local(at))
    }

    pub fn local(&self, at: Pos2) -> Vec2 {
        vec2(at.x - self.rect.left(), at.y - self.rect.top())
    }

    pub fn on_screen(&self, at: Vec2) -> Pos2 {
        self.rect.min + eframe::egui::vec2(at.x, at.y)
    }

    /// The point of the view of a place in the world.
    pub fn project(&self, at: Place) -> Option<Vec2> {
        match at {
            Place::Flat(at) => Some(self.camera.to_view(at, self.size())),
            Place::Solid(at) => view::project(&self.lens, at),
        }
    }

    pub fn ray(&self, at: Vec2) -> Ray {
        Ray::from_screen(&self.lens, at)
    }

    pub fn world_2d(&self, at: Vec2) -> Vec2 {
        self.camera.to_world(at, self.size())
    }

    pub fn painter(&self) -> Painter {
        self.ui.painter().with_clip_rect(self.rect)
    }
}

pub trait Tool {
    /// Draws the tool over the view and uses the pointer.
    fn ui(&mut self, view: &mut View);
}

pub struct ToolDef {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub key: Key,
    pub order: i32,
    pub make: fn() -> Box<dyn Tool>,
}

inventory::collect!(ToolDef);

pub fn all() -> Vec<&'static ToolDef> {
    let mut list: Vec<_> = inventory::iter::<ToolDef>.into_iter().collect();
    list.sort_by_key(|t| (t.order, t.name));
    list
}
