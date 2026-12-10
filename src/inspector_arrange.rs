//! The editor's Arrange menu: align and distribute the 2D selection (see
//! `edit2d_arrange.rs`), each one undo step.

use egui::{Button, Ui};
use glam::Vec2;
use ponko_ecs::Entity;

use super::Panels;
use crate::ctx::Ctx;
use crate::edit2d::arrange::{Arrange, arrange};

impl Panels {
    /// The Arrange menu of the menu bar.
    pub(super) fn arrange_menu(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        ui.menu_button("Arrange", |ui| {
            let n = self.gizmo_targets2(ctx).len();
            for how in Arrange::ALL {
                if matches!(how, Arrange::Top | Arrange::SpreadX) {
                    ui.separator();
                }
                let entry = ui
                    .add_enabled(n >= how.needs(), Button::new(how.label()))
                    .on_disabled_hover_text(format!("Select {} or more 2D entities", how.needs()));
                if entry.clicked() {
                    self.arrange_selection(ctx, how);
                    ui.close();
                }
            }
        });
    }

    /// Arranges the selected 2D entities as `how` says, as one undo step.
    /// An entity whose parent is selected too moves with it.
    pub(crate) fn arrange_selection(&mut self, ctx: &mut Ctx, how: Arrange) {
        let targets = self.gizmo_targets2(ctx);
        let shapes: Vec<_> = targets
            .iter()
            .map(|&(e, t)| super::scene::shape2d(&ctx.world, e, t))
            .collect();
        let to: Vec<(Entity, crate::d2::Transform)> = targets
            .iter()
            .zip(arrange(&shapes, how))
            .filter(|(_, shift)| *shift != Vec2::ZERO)
            .map(|(&(e, t), shift)| {
                (
                    e,
                    crate::d2::Transform {
                        position: t.position + shift,
                        ..t
                    },
                )
            })
            .collect();
        if to.is_empty() {
            self.status = Some(format!("{}: nothing to move", how.label()));
            return;
        }
        ctx.edit(|ed, ctx| ed.set_transforms2d(ctx, &to));
        self.status = Some(format!("{}: moved {}", how.label(), to.len()));
    }
}
