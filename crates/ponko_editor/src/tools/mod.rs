//! The tools of the level views: what the left mouse button does there,
//! and what is drawn over the level for it. Each tool is a file of its own
//! that registers a [`ToolDef`]; it works in 2D and 3D through [`View`].
//!
//! While a tool is in the middle of something the keys are its own, and
//! Escape has it put everything back.
//!
//! To add one: write `my_tool.rs` with a type that is a [`Tool`] and an
//! `inventory::submit! { ToolDef { .. } }`, and name the file below.

pub mod arrange;
pub mod dots;
mod drag;
pub mod gizmo;
mod guides;
mod handles;
pub mod motion;
pub mod nudge;
pub mod path;
pub mod pick;
mod ruler;
mod select;
mod sun;
pub mod transform;
mod typed;

use eframe::egui::{Key, Painter, Pos2, Rect, Response, Ui};
use ponko::d3;
use ponko::prelude::*;

use crate::document::{Document, Id};
use crate::editor::Editor;
use crate::ids::Ids;
use crate::level::Selection;
use crate::marks::Mark;
use crate::options::Options;
use crate::stage::{Place, Stage};
use crate::theme::Theme;
use crate::view::{self, Camera, Kind};
use gizmo::Ray;
pub use handles::readout;
use motion::{Motion, Steps};

/// A level view, as a tool sees it. Points of the view are in points from
/// its top left corner.
pub struct View<'a> {
    pub ui: &'a mut Ui,
    /// The left button and the pointer over the view.
    pub response: &'a Response,
    /// One that nothing ever happens to, for a tool that has to wait.
    pub idle: &'a Response,
    pub rect: Rect,
    pub doc: &'a mut Document,
    pub selection: &'a mut Selection,
    pub stage: &'a mut Stage,
    /// Entities a click goes through.
    pub locked: &'a Ids,
    /// What the pointer is over: it gets a faint outline.
    pub hover: &'a mut Option<Id>,
    /// Where a click only met something locked, and when.
    pub caught: &'a mut Option<(Vec2, f64)>,
    /// What was selected before the copies a tool asked for were made.
    pub copied: &'a mut Option<Vec<Id>>,
    /// How far the last copies were dragged, to repeat it.
    pub again: &'a mut Option<Motion>,
    pub camera: Camera,
    /// The engine's camera for 3D, for rays.
    pub lens: d3::Camera,
    pub options: Options,
    pub theme: Theme,
    /// Whether the tool in use has handles on the sides of things.
    pub scales: bool,
    /// The icons of entities without a picture.
    pub marks: &'a [Mark],
    /// The lines of its paths.
    pub paths: &'a [path::Shown],
    /// Whether this is the level in front, and whether the keys are for the
    /// tool in it.
    pub active: bool,
    pub keys: bool,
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

    /// The point of the view of a point in a level of either kind; one of
    /// a 2D level has no Z.
    pub fn project_point(&self, at: Vec3) -> Option<Vec2> {
        self.project(if self.is_solid() {
            Place::Solid(at)
        } else {
            Place::Flat(at.truncate())
        })
    }

    pub fn ray(&self, at: Vec2) -> Ray {
        if self.is_solid() {
            Ray::from_screen(&self.lens, at)
        } else {
            Ray::flat(self.world_2d(at))
        }
    }

    pub fn world_2d(&self, at: Vec2) -> Vec2 {
        self.camera.to_world(at, self.size())
    }

    /// The steps things move by. The command key turns them on or off for
    /// as long as it is held.
    pub fn steps(&self) -> Option<Steps> {
        self.steps_when(self.ui.input(|i| i.modifiers.command))
    }

    /// The same in the middle of a drag, where the command key counts once the
    /// pointer went on with it: to save meanwhile is no wish to leave the steps.
    pub fn steps_of_drag(&self, switch: &mut Switch) -> Option<Steps> {
        let command = self.ui.input(|i| i.modifiers.command);
        if command == switch.command {
            switch.since = None;
        } else if let Some(at) = self.pointer() {
            let since = *switch.since.get_or_insert(at);
            if since.distance(at) >= Switch::FAR {
                *switch = Switch { command, since: None };
            }
        }
        self.steps_when(switch.command)
    }

    fn steps_when(&self, command: bool) -> Option<Steps> {
        let options = &self.options;
        let on = options.snap != command;
        on.then(|| Steps {
            length: if self.is_solid() {
                options.step_3d
            } else {
                options.step_2d
            },
            angle: options.angle.to_radians(),
            factor: options.scale,
            on_grid: !options.from_here,
        })
    }

    pub fn painter(&self) -> Painter {
        self.ui.painter().with_clip_rect(self.rect)
    }
}

/// Whether the command key switches the steps in this drag.
#[derive(Clone, Debug, Default)]
pub struct Switch {
    pub command: bool,
    /// Where the pointer was when the key changed.
    since: Option<Vec2>,
}

impl Switch {
    /// How many points the pointer goes before the key counts: more than a
    /// hand shakes that presses a shortcut.
    const FAR: f32 = 4.0;
}

pub trait Tool {
    /// Draws the tool over the view and uses the pointer.
    fn ui(&mut self, view: &mut View);

    /// Whether it is in the middle of something.
    fn is_busy(&self) -> bool {
        false
    }

    /// Whether it waits for a copy of the selection, to drag that.
    fn wants_copy(&self) -> bool {
        false
    }

    /// Whether the pointer is on a handle: then dragging is for the tool,
    /// not for the camera.
    fn has_handle(&self) -> bool {
        false
    }

    /// Whether Escape first lets go of something, before it ends the tool.
    fn keeps_escape(&self) -> bool {
        false
    }

    /// Whether the letters, digits and what copies and pastes are its own
    /// while it is in use.
    fn has_keys(&self) -> bool {
        false
    }

    /// Whether the right button is its own in 2D, and the wheel with Alt.
    fn takes_right(&self) -> bool {
        false
    }

    /// Whether the wheel is its own now, also in 3D.
    fn takes_wheel(&self) -> bool {
        false
    }

    /// Whether it is done, and the tool before it goes on.
    fn ends(&mut self) -> bool {
        false
    }

    /// Puts back what it is in the middle of.
    fn cancel(&mut self, _view: &mut View) {}

    /// Its options, in the bar beside the tools.
    ///
    /// Drawn only if [`has_bar`](Self::has_bar) says there is something.
    fn bar(&mut self, _ui: &mut Ui, _editor: &mut Editor) {}

    fn has_bar(&self) -> bool {
        false
    }
}

pub struct ToolDef {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub key: Key,
    pub order: i32,
    /// Always at hand. Another one ends with Escape.
    pub basic: bool,
    pub make: fn() -> Box<dyn Tool>,
}

inventory::collect!(ToolDef);

impl ToolDef {
    /// Whether there is something for it to do in views of this kind.
    pub fn fits(&self, kind: Kind) -> bool {
        match self.id {
            "sun" | crate::blocks::BLOCKS | crate::land::TERRAIN | crate::scatter::SCATTER => {
                kind == Kind::Solid
            },
            crate::painter::TILES => kind == Kind::Flat,
            _ => true,
        }
    }
}

/// The tool that Tab and a double click take for entity `id`: the one that
/// made it.
pub fn made_with(doc: &Document, id: Id) -> Option<&'static str> {
    if crate::painter::file_of(doc, id).is_some() {
        Some(crate::painter::TILES)
    } else if crate::blocks::is_map(doc, id) {
        Some(crate::blocks::BLOCKS)
    } else if crate::land::is_land(doc, id) {
        Some(crate::land::TERRAIN)
    } else if crate::scatter::is_scatter(doc, id) {
        Some(crate::scatter::SCATTER)
    } else {
        path::is_path(doc, id).then_some(path::PATH)
    }
}

pub fn all() -> Vec<&'static ToolDef> {
    let mut list: Vec<_> = inventory::iter::<ToolDef>.into_iter().collect();
    list.sort_by_key(|t| (t.order, t.name));
    list
}
