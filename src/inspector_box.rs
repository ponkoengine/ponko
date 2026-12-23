//! Box selection in the 2D view: a drag that starts on empty space draws
//! a box, and letting go selects what touches it. Nothing is edited.

use glam::Vec2;
use ponko_ecs::Entity;

use super::Panels;
use crate::ctx::Ctx;

/// How far (window pixels) the mouse moves before a press on empty space
/// is a box rather than a click.
const BOX_PIXELS: f32 = 3.0;

/// A box being dragged: where it started and where the mouse is (window
/// pixels), and whether it adds to the selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Boxing {
    pub start: Vec2,
    pub end: Vec2,
    pub add: bool,
}

impl Boxing {
    /// It's a box, not a click: the mouse went far enough.
    fn dragged(&self) -> bool {
        self.start.distance(self.end) > BOX_PIXELS
    }
}

impl Panels {
    /// A press on empty space at window point `at`: starts a box. Without
    /// `add`, the selection is cleared now (a click on nothing).
    pub(super) fn begin_box(&mut self, at: Vec2, add: bool) {
        if !add {
            self.select(None, false);
        }
        self.scene.gizmo2.boxing = Some(Boxing {
            start: at,
            end: at,
            add,
        });
    }

    /// Follows a box with the mouse at `at` while the button is `down`, and
    /// selects what it touches when it goes up. Returns whether a box was
    /// being dragged.
    pub(super) fn box_drag(&mut self, ctx: &mut Ctx, at: Vec2, down: bool) -> bool {
        let Some(boxing) = &mut self.scene.gizmo2.boxing else {
            return false;
        };
        boxing.end = at;
        if down {
            return true;
        }
        let boxing = *boxing;
        self.scene.gizmo2.boxing = None;
        if boxing.dragged() {
            for e in boxed(ctx, boxing.start, boxing.end) {
                if !self.selection().contains(&e) {
                    self.select(Some(e), true);
                }
            }
        }
        true
    }

    /// The box, while it's dragged.
    pub(super) fn draw_box(&self, painter: &egui::Painter) {
        let Some(b) = self.scene.gizmo2.boxing.filter(Boxing::dragged) else {
            return;
        };
        let rect = egui::Rect::from_two_pos(egui::pos2(b.start.x, b.start.y), egui::pos2(b.end.x, b.end.y));
        let color = egui::Color32::from_rgb(120, 190, 255);
        painter.rect_filled(rect, 0.0, color.gamma_multiply(0.12));
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
    }
}

/// The 2D entities whose sprite rectangle (or position) touches the box
/// between window points `a` and `b`, in id order.
fn boxed(ctx: &mut Ctx, a: Vec2, b: Vec2) -> Vec<Entity> {
    let camera = *crate::d2::View::camera_at(&ctx.camera, &ctx.views2d, a);
    let (a, b) = (camera.screen_to_world(a), camera.screen_to_world(b));
    let placed: Vec<(Entity, crate::d2::Transform)> = ctx
        .world
        .query::<(Entity, &crate::d2::Transform)>()
        .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
        .iter()
        .map(|(e, t)| (e, *t))
        .collect();
    let mut found: Vec<Entity> = placed
        .into_iter()
        .filter(|&(e, t)| super::scene::shape2d(&ctx.world, e, t).touches(a, b))
        .map(|(e, _)| e)
        .collect();
    found.sort_by_key(|e| e.to_bits());
    found
}
