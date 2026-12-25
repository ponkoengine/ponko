//! Draws the grip a window is resized at.

use super::window::EDGE;
use super::{Ui, UiId};
use crate::camera::Rect;
use glam::vec2;

impl crate::ctx::Ctx {
    /// What a window draws over its box: the resize grip in the lower
    /// corner of its content.
    pub(super) fn draw_window_parts(&mut self, ui: &Ui, id: UiId, z: f32) {
        let Some(n) = ui.node(id) else { return };
        let Some(rtl) = ui.window_grip(id) else { return };
        let scale = ui.scale();
        let ink = n.paint.color.with_alpha(n.paint.color.a * 0.45);
        let r = n.rect;
        let dot = 2.0 * scale;
        let corner = if rtl {
            vec2(r.min.x + EDGE * scale, r.max.y - EDGE * scale)
        } else {
            vec2(r.max.x - EDGE * scale, r.max.y - EDGE * scale)
        };
        // Three dots along the diagonal, then two, then one.
        for row in 0..3 {
            for i in 0..(3 - row) {
                let along = (i + row) as f32 * 4.0 * scale + dot;
                let up = row as f32 * 4.0 * scale + dot;
                let x = if rtl { corner.x + along - dot } else { corner.x - along };
                self.gfx.ui_fill(Rect::new(x, corner.y - up, dot, dot), ink, z + 0.4);
            }
        }
    }
}
