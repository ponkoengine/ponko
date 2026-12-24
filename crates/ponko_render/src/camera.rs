//! What a camera covers and shows.

pub use crate::render::viewport::{RenderLayers, Viewport};
pub use ponko_base::rect::Rect;

#[cfg(feature = "3d")]
#[doc(hidden)]
pub mod views3d;

#[cfg(feature = "3d")]
mod screen3d;
