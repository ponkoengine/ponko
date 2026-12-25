//! Draws what a table's column header has besides its text.

use super::{Ui, UiId};
use crate::color::Color;
use crate::text::TextAlign;

impl crate::ctx::Ctx {
    /// A column header's sort arrow and the line at its trailing edge, in
    /// `content`; `text` is narrowed to leave room for the arrow.
    pub(super) fn draw_column_header(
        &mut self,
        ui: &Ui,
        id: UiId,
        content: crate::camera::Rect,
        text: &mut crate::camera::Rect,
        z: f32,
    ) {
        if ui.header_of(id).is_none() {
            return;
        }
        let Some(n) = ui.node(id) else { return };
        let scale = ui.scale();
        let rtl = ui.locale.numbers.rtl;
        let ink = n.paint.color;
        // The line between this column and the next.
        let r = n.rect;
        let x = if rtl { r.min.x } else { r.max.x - scale };
        let line = Color::rgba(ink.r, ink.g, ink.b, ink.a * 0.25);
        self.gfx.ui_fill(
            crate::camera::Rect::new(x, r.min.y + 4.0 * scale, scale, (r.size().y - 8.0 * scale).max(0.0)),
            line,
            z + 0.4,
        );
        let up = match n.value {
            1.0 => true,
            2.0 => false,
            _ => return,
        };
        // An arrow at the end the text leaves free: up for ascending.
        let (w, h) = (8.0 * scale, 6.0 * scale);
        let at_left = matches!(n.paint.align, TextAlign::End);
        let cx = if at_left {
            content.min.x + w * 0.5
        } else {
            content.max.x - w * 0.5
        };
        let top = content.center().y - h * 0.5;
        for step in 0..3 {
            let row = if up { step } else { 2 - step };
            let width = w * (row + 1) as f32 / 3.0;
            self.gfx.ui_fill(
                crate::camera::Rect::new(cx - width * 0.5, top + step as f32 * h / 3.0, width, h / 3.0),
                ink,
                z + 0.4,
            );
        }
        if at_left {
            text.min.x += w + 4.0 * scale;
        } else {
            text.max.x -= w + 4.0 * scale;
        }
    }
}
