//! The 3D debug lines and labels of a frame, as the renderer reads them.
//! `debug/flush.rs` fills them.

use crate::color::Color;

/// One 3D line as the GPU reads it (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct LineInstance {
    pub a: [f32; 3],
    /// In pixels.
    pub width: f32,
    pub b: [f32; 3],
    /// sRGB, 8 bits a channel.
    pub color: [u8; 4],
}

/// A 3D label in the 3D frame's text (`three::text3d`): a depth-tested
/// one for every 3D camera that shows it, or one on top for the target
/// cameras (the window's cameras draw those as screen text).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(feature = "3d"), allow(dead_code))]
#[doc(hidden)]
pub struct GpuLabel {
    pub at: glam::Vec3,
    pub color: Color,
    /// In pixels.
    pub size: f32,
    /// Its text in [`GpuLines::text`].
    pub text: std::ops::Range<usize>,
    /// Drawn over everything (not depth-tested), in target cameras only.
    pub on_top: bool,
}

/// This frame's 3D lines, for the renderer, in the order they are drawn:
/// the depth-tested opaque ones, the depth-tested see-through ones, then
/// the same two on top; and the 3D labels, drawn as 3D text
/// (`three::text3d`): the depth-tested ones by every 3D camera that shows
/// them, the ones on top by the target cameras that show them, over
/// everything they draw, as the window's cameras draw them as screen text. Opaque lines
/// (alpha 1, nearly all) are drawn without blending, which costs a
/// fraction of blending with several samples a pixel; see-through ones use
/// alpha to coverage then (`render::debug_lines`). Cleared each frame,
/// capacity kept.
#[derive(Default, Debug)]
#[doc(hidden)]
pub struct GpuLines {
    pub tested: Vec<LineInstance>,
    pub tested_blended: Vec<LineInstance>,
    pub top: Vec<LineInstance>,
    pub top_blended: Vec<LineInstance>,
    pub labels: Vec<GpuLabel>,
    /// The labels' text, one after the other.
    pub text: String,
    /// The frame's own camera leaves the default layer out: it draws
    /// neither the lines nor the labels, which its target cameras may
    /// still draw.
    pub hidden: bool,
}

impl GpuLines {
    /// No line or label this frame.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    #[doc(hidden)]
    pub fn is_empty(&self) -> bool {
        self.lists().iter().all(|l| l.is_empty()) && self.labels.is_empty()
    }

    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    #[doc(hidden)]
    pub fn clear(&mut self) {
        self.tested.clear();
        self.tested_blended.clear();
        self.top.clear();
        self.top_blended.clear();
        self.labels.clear();
        self.text.clear();
        self.hidden = false;
    }

    /// The four lists of lines, in the order they are drawn.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    #[doc(hidden)]
    pub fn lists(&self) -> [&[LineInstance]; 4] {
        [&self.tested, &self.tested_blended, &self.top, &self.top_blended]
    }

    /// How many lines there are.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    #[doc(hidden)]
    pub fn line_count(&self) -> usize {
        self.lists().iter().map(|l| l.len()).sum()
    }

    /// Adds `other`'s lines (not its labels: those are the main camera's).
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    #[doc(hidden)]
    pub fn extend_lines(&mut self, other: &GpuLines) {
        self.tested.extend_from_slice(&other.tested);
        self.tested_blended.extend_from_slice(&other.tested_blended);
        self.top.extend_from_slice(&other.top);
        self.top_blended.extend_from_slice(&other.top_blended);
    }
}
