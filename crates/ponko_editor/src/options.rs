//! What the views show and how dragging in them works: chosen in the bar
//! over the view, kept for each project.

use serde::{Deserialize, Serialize};

/// How a 3D level is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Shading {
    /// As in the game.
    #[default]
    Lit,
    /// Colours alone, everywhere as bright.
    Unlit,
    /// Lit, with the lines of the models over them.
    Wireframe,
}

impl Shading {
    pub const ALL: [Self; 3] = [Self::Lit, Self::Unlit, Self::Wireframe];

    pub fn name(self) -> &'static str {
        match self {
            Self::Lit => "Lit",
            Self::Unlit => "Unlit",
            Self::Wireframe => "Wireframe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a switch in a menu")]
pub struct Options {
    pub shading: Shading,
    /// A sun for levels that are too dark to work in.
    pub sun: bool,
    pub grid: bool,
    pub colliders: bool,
    /// How far lights reach.
    pub lights: bool,
    pub sounds: bool,
    /// The names of entities that are shown by an icon.
    pub names: bool,
    pub navigation: bool,
    pub snap: bool,
    /// The steps things move by, in units of the world.
    pub step_2d: f32,
    pub step_3d: f32,
    /// In degrees.
    pub angle: f32,
    pub scale: f32,
    /// Steps count from where a thing stands, not from the grid.
    pub from_here: bool,
    /// Handles point along the entity's own axes, not the world's.
    pub own_axes: bool,
    /// Several things turn and grow around their own points each.
    pub own_points: bool,
    /// What is moved in 3D stands on what is under the pointer.
    pub surface: bool,
    /// And is turned with its slope.
    pub lean: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            shading: Shading::Lit,
            sun: true,
            grid: true,
            colliders: false,
            lights: false,
            sounds: true,
            names: true,
            navigation: false,
            snap: true,
            step_2d: 8.0,
            step_3d: 0.5,
            angle: 15.0,
            scale: 0.1,
            from_here: false,
            own_axes: false,
            own_points: false,
            surface: false,
            lean: false,
        }
    }
}
