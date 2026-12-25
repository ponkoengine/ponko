//! What of the window's edges the platform covers: [`SafeInsets`].

use crate::rect::Rect;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// How far in from each edge of the window the platform covers it (a
/// phone's notch or camera cutout, its home bar, rounded corners), in
/// logical pixels: what `WindowService::safe_area` leaves out. All zero where nothing covers the window (desktops).
///
/// ```
/// use ponko_base::insets::SafeInsets;
/// // A phone held sideways: the notch on the left, the home bar below.
/// let insets = SafeInsets::new(0.0, 0.0, 21.0, 47.0);
/// assert_eq!(insets.left, 47.0);
/// assert_eq!(SafeInsets::default(), SafeInsets::NONE);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeInsets {
    /// From the top edge.
    pub top: f32,
    /// From the right edge.
    pub right: f32,
    /// From the bottom edge.
    pub bottom: f32,
    /// From the left edge.
    pub left: f32,
}

impl SafeInsets {
    /// Nothing covered.
    pub const NONE: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    /// Insets in CSS order: top, right, bottom, left.
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Each inset made usable: a negative or not finite one is 0.
    #[doc(hidden)]
    pub fn sanitized(self) -> Self {
        let f = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self::new(f(self.top), f(self.right), f(self.bottom), f(self.left))
    }

    /// The part of a window `size` large these insets leave, at least a
    /// point (insets wider than the window meet in it).
    #[doc(hidden)]
    pub fn area(self, size: Vec2) -> Rect {
        let s = self.sanitized();
        let size = size.max(Vec2::ZERO);
        let min = Vec2::new(s.left, s.top).min(size);
        let max = (size - Vec2::new(s.right, s.bottom)).max(min);
        Rect { min, max }
    }
}
