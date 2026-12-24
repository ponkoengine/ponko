//! Laying a 2D game with a fixed play area out for any window: a desktop
//! window, a phone held upright or turned, a notch or a home bar. Shared by
//! Coin Dash and Ember Hop (each includes it next to its `game.rs`).
//!
//! The camera part is the engine's `ctx.camera.fit`; this is the text's:
//! [`stack_lines`] makes a centred block of text lines, each made smaller only
//! if it would not fit the safe area's width, and all of them if the block
//! would not fit its height. In a window where everything fits, the text is
//! where and as large as it always was.
//!
//! It is pure, so a test checks it at a phone's size without a window, and
//! worked out every frame from the window's current size and safe area:
//! turning the phone needs no restart.

use ponko::prelude::*;

/// One line of text where it is drawn: its top left corner (window
/// pixels), its size and its width at that size.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub text: String,
    pub at: Vec2,
    pub size: f32,
    pub width: f32,
    pub color: Color,
}

impl Placed {
    /// The window pixels it covers (its height is its size).
    pub fn rect(&self) -> Rect {
        Rect::new(self.at.x, self.at.y, self.width, self.size)
    }
}

/// The size a line `width` wide at `size` is drawn at to fit `room`
/// pixels: `size`, or smaller when it is too wide.
pub fn fit_size(size: f32, width: f32, room: f32) -> f32 {
    if width > room && width > 0.0 {
        size * (room.max(0.0) / width)
    } else {
        size
    }
}

/// Lines of text, each `(text, size, width at that size, color)`, stacked
/// and centred in `room`, `spacing` times their size apart, `margin`
/// pixels clear of its sides. A line too wide is made smaller; a block too
/// tall, all of its lines alike. `top` places the block's top edge (it is
/// kept inside `room`); `None` centres it.
pub fn stack_lines(
    lines: impl IntoIterator<Item = (String, f32, f32, Color)>,
    spacing: f32,
    room: Rect,
    margin: f32,
    top: Option<f32>,
) -> Vec<Placed> {
    let inner = (room.size().x - 2.0 * margin).max(0.0);
    let mut placed: Vec<Placed> = lines
        .into_iter()
        .map(|(text, size, width, color)| {
            let fitted = fit_size(size, width, inner);
            Placed {
                text,
                at: Vec2::ZERO,
                size: fitted,
                width: width * fitted / size.max(f32::MIN_POSITIVE),
                color,
            }
        })
        .collect();
    let height: f32 = placed.iter().map(|p| p.size * spacing).sum();
    let tall = (room.size().y - 2.0 * margin).max(0.0);
    let shrink = if height > tall && height > 0.0 {
        tall / height
    } else {
        1.0
    };
    let height = height * shrink;
    let lowest = room.min.y + margin;
    let highest = (room.max.y - margin - height).max(lowest);
    let mut y = top
        .unwrap_or(room.min.y + (room.size().y - height) / 2.0)
        .clamp(lowest, highest);
    for p in &mut placed {
        p.size *= shrink;
        p.width *= shrink;
        p.at = vec2(room.center().x - p.width / 2.0, y);
        y += p.size * spacing;
    }
    placed
}
