//! A skeleton's bones as lines over the scene.

use super::{Skeleton, Transform3D};
use glam::Vec3;

/// # Showing a 3D skeleton
impl crate::ctx::Ctx {
    /// Draws parent-to-child bones as projected 2D lines over the 3D scene.
    /// Uses the existing line primitive: no depth testing; segments crossing
    /// the near/far plane are clipped. Missing components are ignored.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// fn debug(ctx: &mut Ctx, entity: Entity) { ctx.draw_skeleton(entity, Color::RED); }
    /// ```
    pub fn draw_skeleton(&mut self, entity: ponko_ecs::Entity, color: crate::color::Color) {
        let (Some(s), Some(t)) = (
            self.world.get::<Skeleton>(entity),
            self.world.get::<Transform3D>(entity),
        ) else {
            return;
        };
        let count = s.joints().len();
        let model = t.matrix();
        for j in 0..count {
            let Some(s) = self.world.get::<Skeleton>(entity) else {
                return;
            };
            let Some(p) = s.joints()[j].parent else {
                continue;
            };
            let position = |joint| s.joint_matrix(joint).transform_point3(Vec3::ZERO).extend(1.0);
            let m = self.scene3d.camera.view_proj() * model;
            let mut a = m * position(p);
            let mut b = m * position(j);
            let mut visible = true;
            for plane in [0, 1] {
                let distance = |v: glam::Vec4| if plane == 0 { v.z } else { v.w - v.z };
                let da = distance(a);
                let db = distance(b);
                if da < 0.0 && db < 0.0 {
                    visible = false;
                    break;
                }
                if da < 0.0 {
                    a = a.lerp(b, da / (da - db));
                } else if db < 0.0 {
                    b = b.lerp(a, db / (db - da));
                }
            }
            if !visible || a.w <= 0.0 || b.w <= 0.0 {
                continue;
            }
            let area = self.scene3d.camera.screen_rect();
            let screen = |v: glam::Vec4| {
                area.min + (glam::Vec2::new(v.x / v.w, -v.y / v.w) + glam::Vec2::ONE) * 0.5 * area.size()
            };
            let a = self.camera.screen_to_world(screen(a));
            let b = self.camera.screen_to_world(screen(b));
            self.gfx.draw_line(a, b, 1.0, color);
        }
    }
}
