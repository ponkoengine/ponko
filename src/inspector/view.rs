//! The world behind the panels: picking what is under the mouse, looking
//! around while the game is paused, and the rings around the selection.

use egui::{Color32, Stroke, Ui};
use glam::Vec2;
use ponko_ecs::Entity;

use super::Panels;
use crate::ctx::Ctx;
use crate::d2::Transform as Transform2D;
use crate::hierarchy::WorldHierarchy as _;
use crate::visibility::Why;

/// Fly camera speed, world units per second (Shift: four times that).
#[cfg(feature = "3d")]
const FLY_SPEED: f32 = 8.0;
/// How often the selected entity is asked whether it can be seen.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_millis(250);
/// How close (window pixels) a click must be to an entity to pick it.
const PICK_RADIUS: f32 = 24.0;

/// Whether any entity has a 3D transform.
pub(super) fn is_3d(ctx: &Ctx) -> bool {
    #[cfg(feature = "3d")]
    {
        let world = &ctx.world;
        let Some(id) = world
            .raw_ref()
            .component_by_name(std::any::type_name::<crate::d3::Transform>())
        else {
            return false;
        };
        world.raw_ref().archetypes().iter().any(|a| !a.is_empty() && a.has(id))
    }
    #[cfg(not(feature = "3d"))]
    {
        let _ = ctx;
        false
    }
}

/// The entity under window point `at`: the top sprite there, else the
/// entity with a `Transform2D` closest to it, within [`PICK_RADIUS`]
/// pixels.
pub(super) fn pick2d(ctx: &mut Ctx, at: Vec2) -> Option<Entity> {
    if let Some((e, _)) = ctx.top_sprite(at, true, None) {
        return Some(e);
    }
    let camera = *crate::d2::View::camera_at(&ctx.camera, &ctx.views2d, at);
    let mut best: Option<(f32, Entity)> = None;
    for (e, t) in (ctx
        .world
        .query::<(Entity, &Transform2D)>()
        .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>())
    .iter()
    {
        let d = camera.world_to_screen(t.position).distance_squared(at);
        if d <= PICK_RADIUS * PICK_RADIUS && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, e));
        }
    }
    best.map(|(_, e)| e)
}

impl Panels {
    /// The entity under window point `at`: along the mouse ray in 3D, else
    /// the 2D pick.
    pub(super) fn pick(&self, ctx: &mut Ctx, at: Vec2) -> Option<Entity> {
        #[cfg(feature = "3d")]
        if self.view3d {
            let ray = crate::edit3d::Ray::from_screen(ctx.scene3d.camera_at(at), at);
            return crate::edit3d::pick(&ctx.world, &ctx.gfx.assets3d, &ray, &[]).map(|h| h.entity);
        }
        pick2d(ctx, at)
    }

    /// The mouse in the world while the game is paused. A click selects
    /// (Shift or Ctrl adds). In 2D a right or middle drag pans and the
    /// wheel zooms; in 3D a right drag looks and WASD/QE fly, a middle drag
    /// pans and the wheel moves forward.
    pub(super) fn look_around(&mut self, ui: &Ui, ctx: &mut Ctx) {
        let over_ui = ui.ctx().is_pointer_over_egui();
        let (pos, pressed, add) = ui.input(|i| {
            (
                i.pointer.latest_pos().map(|p| Vec2::new(p.x, p.y)),
                i.pointer.primary_pressed(),
                i.modifiers.shift || i.modifiers.command,
            )
        });
        let Some(pos) = pos else { return };
        #[cfg(feature = "3d")]
        if self.view3d {
            self.fly(ui, ctx, over_ui);
        }
        if !self.view3d && !over_ui {
            let (pan, scroll) = ui.input(|i| {
                let p = &i.pointer;
                let pans = p.secondary_down() || p.middle_down();
                (if pans { p.delta() } else { egui::Vec2::ZERO }, i.smooth_scroll_delta.y)
            });
            ctx.camera.position -= Vec2::new(pan.x, pan.y) / ctx.camera.zoom;
            if scroll != 0.0 {
                ctx.camera.zoom_at(pos, 1.1f32.powf(scroll / 50.0));
            }
        }
        if pressed && !over_ui && !self.flying {
            let picked = self.pick(ctx, pos);
            if picked.is_some() || !add {
                self.select(picked, add);
            }
        }
    }

    #[cfg(feature = "3d")]
    fn fly(&mut self, ui: &Ui, ctx: &mut Ctx, over_ui: bool) {
        use crate::edit3d::{fly, pixel_size};
        use egui::Key;
        use glam::Vec3;
        let (look, pan, delta, scroll, fast, step, dt) = ui.input(|i| {
            let key = |k| if i.key_down(k) { 1.0 } else { 0.0 };
            (
                i.pointer.secondary_down(),
                i.pointer.middle_down(),
                Vec2::new(i.pointer.delta().x, i.pointer.delta().y),
                i.smooth_scroll_delta.y,
                i.modifiers.shift,
                Vec3::new(
                    key(Key::D) - key(Key::A),
                    key(Key::E) - key(Key::Q),
                    key(Key::W) - key(Key::S),
                ),
                i.stable_dt.min(0.1),
            )
        });
        let camera = &mut ctx.scene3d.camera;
        self.flying = look && (self.flying || !over_ui);
        if self.flying {
            let speed = if fast { FLY_SPEED * 4.0 } else { FLY_SPEED };
            fly(camera, delta, step * speed * dt);
        } else if pan && !over_ui {
            let px = pixel_size(camera, camera.position + camera.forward() * 10.0);
            fly(camera, Vec2::ZERO, Vec3::new(-delta.x * px, delta.y * px, 0.0));
        }
        if scroll != 0.0 && !over_ui {
            fly(camera, Vec2::ZERO, Vec3::new(0.0, 0.0, scroll * 0.02));
        }
    }

    /// Moves the camera to `e`.
    pub(super) fn look_at(&self, ctx: &mut Ctx, e: Entity) {
        #[cfg(feature = "3d")]
        if let Some((center, radius)) = crate::edit3d::world_sphere(&ctx.world, &ctx.gfx.assets3d, e) {
            crate::edit3d::focus(&mut ctx.scene3d.camera, center, radius);
            return;
        }
        if let Some(at) = ctx.world.get::<Transform2D>(e).map(|t| t.position) {
            ctx.camera.look_at(at);
        }
    }

    /// Whether `e` can be seen, and if not why, with what helps at once.
    /// Looked up four times a second.
    pub(super) fn why_not_visible(&mut self, ui: &mut Ui, ctx: &mut Ctx, e: Entity) {
        let old = |at: &std::time::Instant| at.elapsed() > LOOK_EVERY;
        if self.seen.as_ref().is_none_or(|(of, at, _)| *of != e || old(at)) {
            self.seen = Some((e, std::time::Instant::now(), ctx.why_not_visible(e)));
        }
        let Some((_, _, seen)) = &self.seen else { return };
        if seen.is_visible() {
            if let Some(note) = &seen.note {
                ui.label(egui::RichText::new(format!("On the screen, but {note}")).weak());
            }
            return;
        }
        ui.colored_label(Color32::from_rgb(255, 200, 40), "Not visible");
        let mut switch_on = Vec::new();
        for reason in &seen.reasons {
            ui.label(&reason.text);
            match reason.why {
                Why::Hidden => switch_on.push((reason.entity, "Hidden", "Show it")),
                Why::Disabled => switch_on.push((reason.entity, "Disabled", "Enable it")),
                _ => {}
            }
        }
        let away = seen.reasons.iter().any(|r| r.why == Why::OutOfView);
        // What hangs off another goes where that one is.
        let free = ctx.world.parent(e).is_none();
        ui.horizontal(|ui| {
            for (whose, component, word) in switch_on {
                if ui.button(word).clicked() {
                    let done = ctx.edit(|ed, ctx| ed.switch(ctx, &[whose], component, false));
                    self.report(done);
                    self.seen = None;
                }
            }
            if away && ui.button("Go there").on_hover_text("Move the camera to it").clicked() {
                self.look_at(ctx, e);
                self.seen = None;
            }
            let hint = "Move it to the middle of what the camera shows";
            if away && free && ui.button("Bring it here").on_hover_text(hint).clicked() {
                let done = self.bring(ctx, e);
                self.report(done);
                self.seen = None;
            }
        });
    }

    /// Moves `e` to the middle of the view.
    fn bring(&self, ctx: &mut Ctx, e: Entity) -> Result<(), crate::error::Error> {
        #[cfg(feature = "3d")]
        if ctx.world.has::<crate::d3::Transform>(e) {
            let camera = ctx.scene3d.camera;
            let size = crate::edit3d::world_sphere(&ctx.world, &ctx.gfx.assets3d, e).map_or(1.0, |(_, r)| r);
            let to = camera.position + camera.forward() * (size * 3.0).max(3.0);
            let to = serde_json::json!({ "position": to });
            return ctx.edit(|ed, ctx| ed.set(ctx, e, "Transform3D", to));
        }
        let to = serde_json::json!({ "position": ctx.camera.visible_rect().center() });
        ctx.edit(|ed, ctx| ed.set(ctx, e, "Transform2D", to))
    }

    /// A ring around each selected entity, in the world (the primary one
    /// stronger).
    pub(super) fn highlight(&self, ui: &Ui, ctx: &Ctx) {
        let painter = ui
            .ctx()
            .layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::unique("inspector-highlight"),
            ))
            // Only over the world: never over the panels around it.
            .with_clip_rect(ui.available_rect_before_wrap());
        for (i, e) in self.selection().into_iter().enumerate() {
            let Some((at, radius)) = self.ring(ctx, e) else {
                continue;
            };
            let center = egui::pos2(at.x, at.y);
            let width = if i == 0 { 2.0 } else { 1.0 };
            painter.circle_stroke(center, radius, Stroke::new(width, Color32::from_rgb(255, 200, 40)));
            painter.circle_stroke(center, radius + 2.0, Stroke::new(1.0, Color32::from_black_alpha(160)));
        }
    }

    /// Where `e`'s ring is on the screen, and its radius in pixels.
    fn ring(&self, ctx: &Ctx, e: Entity) -> Option<(Vec2, f32)> {
        #[cfg(feature = "3d")]
        if self.view3d {
            use crate::edit3d::{pixel_size, world_sphere, world_to_screen};
            let camera = &ctx.scene3d.camera;
            let (center, radius) = world_sphere(&ctx.world, &ctx.gfx.assets3d, e)?;
            let at = world_to_screen(camera, center)?;
            return Some((at, (radius / pixel_size(camera, center)).clamp(6.0, 2000.0)));
        }
        let t = ctx.world.get::<Transform2D>(e)?;
        Some((ctx.camera.world_to_screen(t.position), 14.0))
    }
}
