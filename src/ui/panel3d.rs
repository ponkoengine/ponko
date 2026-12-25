//! Retained UI on surfaces in the 3D world: screens, terminals, signs and
//! menus on things. Each panel has its own [`Ui`], drawn every frame into a
//! render target that a material shows on a quad; the mouse uses it where
//! the camera ray hits that quad.

use glam::{Mat4, Vec2, Vec3};

use super::panel_ui::PanelUi;
use super::retained::Ui;
use crate::d3::Transform as Transform3D;
use crate::gfx::Graphics;
use crate::render::RenderTarget;
use crate::render::batch::PanelDraw;
use crate::{ctx::Ctx, input::MouseButton};
use ponko_ecs::{Component, Entity};

/// Retained UI shown on a quad in the world (Rust's [`Ui`] on a surface):
/// a computer screen, a shop terminal, a sign with buttons. Build `ui` like
/// [`Ctx::ui`]; its widgets are laid out in its `target`'s pixels.
///
/// The panel is the quad `size` meters wide and high in its entity's XY
/// plane, centered on it, facing +Z (what [`mesh`](Self::mesh) makes). The
/// mouse uses the nearest panel the camera ray through it hits, unless the
/// screen's own UI has it; the panel clicked last also gets the keyboard.
/// It answers from the side it is drawn on, within its [`reach`](Self::reach),
/// and with 3D physics only while nothing solid is in the way (sensors and
/// the player's own body aren't).
///
/// [`Graphics::create_ui_panel`](crate::gfx::Graphics::create_ui_panel) makes the render target, material and mesh at once.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     // A 1.2 x 0.8 m terminal, 600 x 400 pixels.
///     let (mut panel, model) = ctx.gfx.create_ui_panel(600, 400, vec2(1.2, 0.8));
///     let buy = panel.ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
///     panel.ui.set_text(buy, "Buy");
///     ctx.world.spawn((ponko::d3::Transform::at(vec3(0.0, 1.5, -2.0)), model, panel));
/// });
/// ```
#[derive(Component, Clone)]
pub struct UiPanel3D {
    /// Its widgets, events, focus and screens. It stays as it is when the
    /// game [goes back in time](crate::rewind::Rewind), like [`Ctx::ui`].
    pub ui: PanelUi,
    /// What it's drawn into each frame: a render target
    /// ([`Graphics::create_render_target`](crate::gfx::Graphics::create_render_target)) whose size is the panel's in pixels.
    /// A material shows it through [`RenderTarget::texture`].
    pub target: RenderTarget,
    /// Its size in the world, in meters.
    pub size: Vec2,
    /// Whether the mouse and keyboard can use it. Default true.
    pub interactive: bool,
    /// How far away the player can use it, in meters: from the entity with
    /// [`CameraTarget`](crate::camera::CameraTarget), or from where the ray
    /// starts (the camera, or [`Ui::set_pointer_ray`]'s origin) when there
    /// is none. Default [`UiPanel3D::REACH`]. Set it higher for a big sign,
    /// a camera high above the level or a laser pointer in VR;
    /// `f32::INFINITY` is any distance.
    pub reach: f32,
    /// Where the mouse is on it this frame, in its pixels.
    pointer: Option<Vec2>,
}

impl std::fmt::Debug for UiPanel3D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiPanel3D")
            .field("target", &self.target)
            .field("size", &self.size)
            .field("interactive", &self.interactive)
            .field("reach", &self.reach)
            .field("pointer", &self.pointer)
            .finish_non_exhaustive()
    }
}

impl UiPanel3D {
    /// The usual [`reach`](Self::reach): a terminal used by hand.
    pub const REACH: f32 = 4.0;

    /// A panel drawn into `target`, `size` meters in the world. Show
    /// `target.texture()` on [`mesh`](Self::mesh) with a material.
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let screen = ctx.gfx.create_render_target(512, 256);
    ///     let panel = ponko::d3::UiPanel::new(screen, vec2(1.0, 0.5));
    ///     assert!(panel.interactive && panel.pointer().is_none());
    /// });
    /// ```
    #[must_use]
    pub fn new(target: RenderTarget, size: Vec2) -> Self {
        Self {
            ui: PanelUi::default(),
            target,
            size,
            interactive: true,
            reach: Self::REACH,
            pointer: None,
        }
    }

    /// The quad it's shown on: `size` in the XY plane, centered, facing +Z,
    /// with the texture's top-left corner at the top left.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(screen: ponko::render::RenderTarget) {
    /// let panel = ponko::d3::UiPanel::new(screen, vec2(2.0, 1.0));
    /// let quad = panel.mesh();
    /// assert_eq!(quad.positions[0], vec3(-1.0, 0.5, 0.0));
    /// assert_eq!(quad.uvs[0], Vec2::ZERO);
    /// # }
    /// ```
    #[must_use]
    pub fn mesh(&self) -> crate::render::MeshData {
        let (x, y) = (self.size.x * 0.5, self.size.y * 0.5);
        crate::render::MeshData {
            positions: vec![
                Vec3::new(-x, y, 0.0),
                Vec3::new(x, y, 0.0),
                Vec3::new(x, -y, 0.0),
                Vec3::new(-x, -y, 0.0),
            ],
            normals: vec![Vec3::Z; 4],
            uvs: vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
            indices: vec![0, 2, 1, 0, 3, 2],
            ..Default::default()
        }
    }

    /// Where the mouse is on it this frame, in its pixels; `None` when it
    /// isn't over it.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(panel: &ponko::d3::UiPanel) {
    /// if let Some(at) = panel.pointer() {
    ///     println!("hovering at {at}");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn pointer(&self) -> Option<Vec2> {
        self.pointer
    }

    /// Where the ray from `origin` along `direction` hits the front of the
    /// panel placed by `matrix`: its place in the world and the pixel.
    fn hit(&self, matrix: Mat4, origin: Vec3, direction: Vec3) -> Option<(Vec3, Vec2)> {
        let to_local = matrix.inverse();
        if !to_local.is_finite() {
            return None;
        }
        let (o, d) = (to_local.transform_point3(origin), to_local.transform_vector3(direction));
        // Only from in front, going towards it: its back isn't drawn.
        if o.z <= 0.0 || d.z > -1e-9 {
            return None;
        }
        let k = -o.z / d.z;
        let at = o + d * k;
        let half = self.size * 0.5;
        if at.x.abs() > half.x || at.y.abs() > half.y {
            return None;
        }
        let pixels = self.target.size();
        let uv = Vec2::new(at.x / self.size.x + 0.5, 0.5 - at.y / self.size.y);
        Some((matrix.transform_point3(at), uv * pixels))
    }
}

/// Panels' state that lives in the context.
#[derive(Default)]
pub(crate) struct Panels {
    /// The panel clicked last: it gets the keyboard.
    active: Option<Entity>,
    /// Scratch: this frame's panels.
    entities: Vec<Entity>,
    /// This frame's drawing, one per panel (lists reused).
    pub draws: Vec<PanelDraw>,
    used: usize,
    /// The `Ui` left in a panel while its own is out being updated or
    /// drawn, made once and kept (`mem::take` would build a new one, with
    /// its text, layout tree and locale state, per panel per frame).
    spare: Option<Ui>,
    /// Scratch: what is between the eye and the panel.
    #[cfg(feature = "physics3d")]
    hits: Vec<crate::d3::Hit>,
}

impl Panels {
    /// Forgets which panel has the keyboard (after a scene load: its entity
    /// id may name another panel now).
    pub fn forget_focus(&mut self) {
        self.active = None;
    }

    /// This frame's drawing.
    pub fn frame_draws(&mut self) -> &mut [PanelDraw] {
        &mut self.draws[..self.used]
    }
}

/// # UI panels in the 3D world
impl Graphics {
    /// A [`UiPanel3D`] `width` x `height` pixels, `size` meters in the
    /// world, and the [`Model`](crate::render::Model) that shows it: a quad with a
    /// glowing, alpha-blended material, so it reads in the dark and its
    /// clear parts let the world through. Spawn both on one entity.
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let (panel, model) = ctx.gfx.create_ui_panel(256, 256, vec2(0.5, 0.5));
    ///     assert_eq!(panel.target.width(), 256);
    ///     ctx.world.spawn((ponko::d3::Transform::default(), model, panel));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If a pixel dimension is zero, the world size is not positive and finite,
    /// or the GPU can't make a texture that large.
    pub fn create_ui_panel(&mut self, width: u32, height: u32, size: Vec2) -> (UiPanel3D, crate::render::Model) {
        self.try_create_ui_panel(width, height, size)
            .unwrap_or_else(|message| panic!("{message}"))
    }

    /// [`create_ui_panel`](Self::create_ui_panel) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a size that
    /// isn't positive and finite, and the errors of
    /// [`try_create_render_target`](Self::try_create_render_target).
    pub fn try_create_ui_panel(
        &mut self,
        width: u32,
        height: u32,
        size: Vec2,
    ) -> Result<(UiPanel3D, crate::render::Model), crate::error::Error> {
        if !size.is_finite() || size.x <= 0.0 || size.y <= 0.0 {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                "panel size must be positive and finite",
            ));
        }
        let target = self.try_create_render_target(width, height)?;
        let texture = target.texture();
        let mut panel = UiPanel3D::new(target, size);
        self.ui_files.lend(&mut panel.ui);
        let material = self.create_material(literal!(crate::render::MaterialDesc {
            color: crate::color::Color::BLACK,
            texture: Some(texture),
            emissive: crate::color::Color::WHITE,
            emissive_map: Some(texture),
            blend: crate::render::Blend::Transparent,
            ..Default::default()
        }));
        let mesh = self.create_mesh(&panel.mesh(), material);
        Ok((panel, crate::render::Model::new(mesh)))
    }
}

impl Ctx {
    /// Takes `e`'s panel's `Ui` out, leaving the spare in its place: made
    /// the first time, then reused, so this allocates nothing after that.
    /// `None` when `e` has no panel. Give it back with
    /// [`put_panel_ui`](Self::put_panel_ui).
    fn take_panel_ui(&mut self, e: Entity) -> Option<Ui> {
        let panel = self.world.get_mut::<UiPanel3D>(e)?;
        let spare = self.ui_state.panels.spare.take().unwrap_or_default();
        Some(std::mem::replace(&mut panel.ui, spare))
    }

    /// Puts back the `Ui` [`take_panel_ui`](Self::take_panel_ui) took from
    /// `e`'s panel, and keeps the spare for the next one.
    fn put_panel_ui(&mut self, e: Entity, ui: Ui) {
        if let Some(panel) = self.world.get_mut::<UiPanel3D>(e) {
            self.ui_state.panels.spare = Some(std::mem::replace(&mut panel.ui, ui));
        }
    }

    /// Whether something solid keeps the pointer at `eye` from the spot `at`
    /// on `panel`. The player's body doesn't, nor does the thing the panel
    /// is built into.
    #[cfg(feature = "physics3d")]
    fn panel_is_covered(&mut self, panel: Entity, player: Option<Entity>, eye: Vec3, at: Vec3) -> bool {
        use crate::hierarchy::{WorldHierarchy, hangs_off};
        /// A screen lies on a surface or a little inside it.
        const SKIN: f32 = 0.02;
        /// How deep a screen may sit in its own case, whose collider is
        /// often one box around everything.
        const CASE: f32 = 0.5;
        let (line, world) = (at - eye, &self.world);
        let distance = line.length();
        let hits = &mut self.ui_state.panels.hits;
        self.physics3d
            .cast_ray_all(eye, line, distance - SKIN, crate::d3::QueryFilter::default(), hits);
        // The eye is inside the player's body in first person, or in a car.
        let around = hits.iter().take_while(|h| h.normal == Vec3::ZERO).count();
        let (around, hits) = hits.split_at(around);
        let case = WorldHierarchy::parent(world, panel).unwrap_or(panel);
        hits.iter().any(|h| {
            let players = player.is_some_and(|p| hangs_off(world, h.entity, p))
                || around.iter().any(|a| hangs_off(world, h.entity, a.entity));
            let own =
                distance - h.distance < CASE && (hangs_off(world, h.entity, case) || hangs_off(world, panel, h.entity));
            !players && !own
        })
    }

    /// Gives every [`UiPanel3D`] this frame's input: the mouse to the
    /// nearest one it's over, the keyboard to the one clicked last.
    pub(crate) fn update_ui_panels(&mut self) {
        let mut entities = std::mem::take(&mut self.ui_state.panels.entities);
        entities.clear();
        self.world
            .query::<(Entity, &UiPanel3D, &Transform3D)>()
            .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
            .for_each(|(e, _, _)| entities.push(e));
        // Which panel has the pointer or the keyboard is worked out anew.
        self.ui.panel_has_pointer = false;
        self.ui.panel_wants_keyboard = false;
        if entities.is_empty() {
            self.ui_state.panels.entities = entities;
            return;
        }
        let (origin, direction) = self
            .ui
            .pointer_ray
            .unwrap_or_else(|| self.scene3d.camera.screen_ray(self.input.mouse_pos()));
        // The screen's UI comes first.
        let screen_has_it = self.ui.screen_wants_pointer();
        let player = self
            .world
            .query::<(Entity, &Transform3D)>()
            .filter::<ponko_ecs::With<crate::camera::CameraTarget>>()
            .iter()
            .next()
            .map(|(e, t)| (e, t.position));
        let stands = player.map_or(origin, |(_, at)| at);
        let mut nearest: Option<(Entity, Vec3, Vec2)> = None;
        for &e in &entities {
            let (Some(panel), Some(at)) = (self.world.get::<UiPanel3D>(e), self.world.get::<Transform3D>(e)) else {
                continue;
            };
            if !panel.interactive || screen_has_it {
                continue;
            }
            if let Some((spot, pixel)) = panel.hit(at.matrix(), origin, direction)
                && nearest.is_none_or(|n| spot.distance_squared(origin) < n.1.distance_squared(origin))
            {
                nearest = Some((e, spot, pixel));
            }
        }
        // A panel too far away still hides those behind it.
        nearest = nearest.filter(|&(e, spot, _)| {
            self.world
                .get::<UiPanel3D>(e)
                .is_some_and(|p| stands.distance(spot) <= p.reach)
        });
        #[cfg(feature = "physics3d")]
        if let Some((e, spot, _)) = nearest
            && self.panel_is_covered(e, player.map(|p| p.0), origin, spot)
        {
            nearest = None;
        }
        if self.input.mouse_pressed(MouseButton::Left) {
            self.ui_state.panels.active = nearest.map(|n| n.0);
            if nearest.is_some() {
                // Pressed on a panel: the UI's, not the game's.
                self.ui.panel_took_press();
            }
        }
        let mut over_panel = false;
        let mut typing = false;
        let active = self.ui_state.panels.active;
        for &e in &entities {
            let Some(mut ui) = self.take_panel_ui(e) else {
                continue;
            };
            super::load_ui_files(&mut self.gfx, &mut self.audio, &mut ui);
            let pointer = nearest.filter(|n| n.0 == e).map(|n| n.2);
            let full = self.retained_input(&ui, String::new());
            let mut input = if active == Some(e) {
                full
            } else {
                // Only the pointer: no keys, no typing.
                crate::ui::UiInput {
                    held: full.held,
                    released: full.released,
                    ..Default::default()
                }
            };
            // Off the panel: far away, so nothing is hovered or pressed.
            input.pointer = pointer.unwrap_or(Vec2::splat(-1e9));
            if pointer.is_none() {
                input.pressed = false;
                input.wheel = Vec2::ZERO;
            }
            let Some(panel) = self.world.get_mut::<UiPanel3D>(e) else {
                continue;
            };
            let viewport = panel.target.size();
            panel.pointer = pointer;
            ui.navigation = self.ui.navigation;
            ui.set_binding_names(&self.ui_state.names);
            ui.show_actions(&self.input, &mut self.gfx);
            ui.events.clock = Some(self.events.clock());
            ui.sounds.lent = self.ui.sounds();
            ui.frame_with_text(viewport, &input, &mut self.gfx.text);
            self.input.take_used(ui.used(), false);
            if let Some(sound) = ui.sounds.now.take() {
                super::play_sound(sound, &mut self.audio);
            }
            // On one of its widgets, or a press or drag on it held. (A
            // panel's modal screen doesn't take a pointer that is elsewhere.)
            over_panel |= if pointer.is_some() {
                ui.wants_pointer()
            } else {
                ui.holds_pointer()
            };
            typing |= active == Some(e)
                && ui
                    .focus()
                    .is_some_and(|f| ui.node(f).is_some_and(|n| n.widget == crate::ui::UiWidget::TextInput));
            self.put_panel_ui(e, ui);
        }
        self.ui.panel_has_pointer = over_panel;
        self.ui.panel_wants_keyboard = typing;
        self.ui_state.panels.entities = entities;
    }

    /// Draws every [`UiPanel3D`] into its own list for the renderer.
    pub(crate) fn draw_ui_panels(&mut self) {
        self.ui_state.panels.used = 0;
        if !self.draws_frames() {
            return;
        }
        let mut entities = std::mem::take(&mut self.ui_state.panels.entities);
        entities.clear();
        self.world
            .query::<(Entity, &UiPanel3D)>()
            .filter::<ponko_ecs::Without<crate::hierarchy::Hidden>>()
            .for_each(|(e, _)| entities.push(e));
        // Their fading groups' layers come after the screen's.
        self.ui_state.fade.next_slot = self.ui_state.fade.screen_slots;
        // Panels' pixels are the texture's: no window scaling.
        let window_scale = std::mem::replace(&mut self.gfx.scale_factor, 1.0);
        for &e in &entities {
            let Some(texture) = self.world.get::<UiPanel3D>(e).map(|p| p.target.texture()) else {
                continue;
            };
            // A freed render target is drawn into no more.
            if !self.gfx.is_render_target(texture) {
                continue;
            }
            let Some(mut ui) = self.take_panel_ui(e) else {
                continue;
            };
            let used = self.ui_state.panels.used;
            if used == self.ui_state.panels.draws.len() {
                self.ui_state.panels.draws.push(PanelDraw::default());
            }
            let mut draw = std::mem::take(&mut self.ui_state.panels.draws[used]);
            draw.texture = texture.id;
            draw.size = [texture.width(), texture.height()];
            draw.list.clear();
            std::mem::swap(&mut self.gfx.ui_list, &mut draw.list);
            super::load_ui_files(&mut self.gfx, &mut self.audio, &mut ui);
            self.draw_ui_tree(&mut ui, Vec2::new(texture.width() as f32, texture.height() as f32));
            std::mem::swap(&mut self.gfx.ui_list, &mut draw.list);
            self.ui_state.panels.draws[used] = draw;
            self.ui_state.panels.used += 1;
            self.put_panel_ui(e, ui);
        }
        self.gfx.scale_factor = window_scale;
        self.ui_state.panels.entities = entities;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::Texture;
    use crate::ui::UiEvent;
    use crate::ui::UiWidget;
    use glam::{Vec2 as V2, vec3};

    fn panel() -> UiPanel3D {
        UiPanel3D::new(RenderTarget::from_texture(Texture::new(1, 200, 100)), V2::new(2.0, 1.0))
    }

    #[test]
    fn rays_hit_panels_at_their_pixels() {
        let p = panel();
        let at = Transform3D::at(vec3(0.0, 0.0, -5.0));
        // Straight at the center.
        let (spot, pixel) = p.hit(at.matrix(), Vec3::ZERO, -Vec3::Z).unwrap();
        assert!(spot.abs_diff_eq(vec3(0.0, 0.0, -5.0), 1e-5));
        assert!(pixel.abs_diff_eq(V2::new(100.0, 50.0), 1e-3));
        // The top-left quarter.
        let (_, pixel) = p.hit(at.matrix(), vec3(-0.5, 0.25, 0.0), -Vec3::Z).unwrap();
        assert!(pixel.abs_diff_eq(V2::new(50.0, 25.0), 1e-3), "{pixel}");
        // Missing it, going away from it, along it.
        assert!(p.hit(at.matrix(), vec3(3.0, 0.0, 0.0), -Vec3::Z).is_none());
        assert!(p.hit(at.matrix(), Vec3::ZERO, Vec3::Z).is_none());
        assert!(p.hit(at.matrix(), Vec3::ZERO, Vec3::X).is_none());
        // From behind, where it isn't drawn.
        assert!(p.hit(at.matrix(), vec3(0.0, 0.0, -9.0), Vec3::Z).is_none());
    }

    #[test]
    fn turned_panels_are_hit_on_their_own_plane() {
        let p = panel();
        // Turned to face +X, 3 m along X.
        let mut at = Transform3D::at(vec3(3.0, 0.0, 0.0));
        at.rotation = glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let (spot, pixel) = p.hit(at.matrix(), vec3(6.0, 0.0, 0.0), -Vec3::X).unwrap();
        assert!(spot.abs_diff_eq(vec3(3.0, 0.0, 0.0), 1e-5));
        assert!(pixel.abs_diff_eq(V2::new(100.0, 50.0), 1e-3));
    }

    #[test]
    fn the_mouse_clicks_buttons_on_the_nearest_panel() {
        let mut ctx = Ctx::new(1.0 / 60.0, V2::new(800.0, 600.0));
        ctx.scene3d.camera = crate::d3::Camera::new(V2::new(800.0, 600.0));
        ctx.scene3d.camera.position = Vec3::ZERO;
        ctx.scene3d.camera.look_at(-Vec3::Z);
        let mut spawn = |z: f32| {
            let mut p = UiPanel3D::new(RenderTarget::from_texture(Texture::new(1, 200, 100)), V2::new(2.0, 1.0));
            let style = crate::ui::unstable_taffy::Style {
                size: crate::ui::unstable_taffy::Size::from_percent(1.0, 1.0),
                ..Default::default()
            };
            let button = p.ui.add(UiWidget::Button, crate::ui::UiLayout::unstable_custom(style));
            p.ui.push_modeless(button);
            (ctx.world.spawn((Transform3D::at(vec3(0.0, 0.0, z)), p)), button)
        };
        let (near, near_button) = spawn(-3.0);
        let (far, _) = spawn(-3.5);
        let mut ctx = ctx;
        // Lay out once, then click in the middle of the screen.
        ctx.update_ui_panels();
        ctx.input.set_mouse_pos(V2::new(400.0, 300.0));
        ctx.input.set_mouse_button(MouseButton::Left, true);
        ctx.update_ui_panels();
        ctx.input.end_frame();
        ctx.input.set_mouse_button(MouseButton::Left, false);
        ctx.update_ui_panels();
        let events: Vec<UiEvent> = ctx.world.get_mut::<UiPanel3D>(near).unwrap().ui.events().collect();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, UiEvent::Clicked(id) if *id == near_button)),
            "{events:?}"
        );
        let far_events = ctx.world.get_mut::<UiPanel3D>(far).unwrap().ui.events().count();
        assert_eq!(far_events, 0, "the far panel is behind the near one");
        assert!(ctx.world.get::<UiPanel3D>(near).unwrap().pointer().is_some());
        assert!(ctx.world.get::<UiPanel3D>(far).unwrap().pointer().is_none());
        assert_eq!(
            ctx.ui_state.panels.active,
            Some(near),
            "clicked last: it gets the keyboard"
        );
        // A set ray goes elsewhere: nothing is under it.
        ctx.ui.set_pointer_ray(Some((Vec3::ZERO, Vec3::X)));
        ctx.update_ui_panels();
        assert!(ctx.world.get::<UiPanel3D>(near).unwrap().pointer().is_none());
    }

    #[test]
    fn a_panel_out_of_reach_leaves_the_press_to_the_game() {
        let mut ctx = Ctx::new(1.0 / 60.0, V2::new(800.0, 600.0));
        ctx.ui.set_pointer_ray(Some((Vec3::ZERO, -Vec3::Z)));
        let mut p = panel();
        let button = p.ui.root().id();
        p.ui.push_modal(button); // modal: takes every press on the panel
        let e = ctx.world.spawn((Transform3D::at(vec3(0.0, 0.0, -10.0)), p));
        let over = |ctx: &mut Ctx| {
            ctx.update_ui_panels();
            let on = ctx.world.get::<UiPanel3D>(e).unwrap().pointer().is_some();
            assert_eq!(ctx.ui.wants_pointer(), on);
            on
        };
        assert!(!over(&mut ctx), "10 m away");
        ctx.world.get_mut::<UiPanel3D>(e).unwrap().reach = f32::INFINITY;
        assert!(over(&mut ctx));
        // Counted from the player where there is one.
        ctx.world.get_mut::<UiPanel3D>(e).unwrap().reach = 4.0;
        ctx.world
            .spawn((Transform3D::at(vec3(0.0, -1.0, -8.0)), crate::camera::CameraTarget));
        assert!(over(&mut ctx));
    }

    #[cfg(feature = "physics3d")]
    #[test]
    fn walls_cover_panels_but_the_player_and_the_panels_case_do_not() {
        use crate::d3::{Collider, RigidBody};
        let mut ctx = Ctx::new(1.0 / 60.0, V2::new(800.0, 600.0));
        ctx.ui.set_pointer_ray(Some((Vec3::ZERO, -Vec3::Z)));
        let mut solid = |at: Vec3, size: Vec3| {
            ctx.world
                .spawn((Transform3D::at(at), RigidBody::fixed(), Collider::cuboid(size)))
        };
        // The player around the eye, and the case with the screen sunk in it.
        solid(Vec3::ZERO, vec3(0.6, 1.8, 0.6));
        let case = solid(vec3(0.0, 0.0, -3.0), vec3(2.0, 2.0, 0.4));
        let e = ctx.world.spawn((Transform3D::at(vec3(0.0, 0.0, -3.0)), panel()));
        crate::hierarchy::WorldHierarchy::set_parent(&mut ctx.world, e, case).unwrap();
        let over = |ctx: &mut Ctx| {
            crate::physics3d_impl::step_physics3d(ctx);
            ctx.update_ui_panels();
            ctx.world.get::<UiPanel3D>(e).unwrap().pointer().is_some()
        };
        assert!(over(&mut ctx));
        let wall = ctx.world.spawn((
            Transform3D::at(vec3(0.0, 0.0, -1.5)),
            RigidBody::fixed(),
            Collider::cuboid(vec3(4.0, 4.0, 0.2)),
        ));
        assert!(!over(&mut ctx), "a wall is in between");
        ctx.world.despawn(wall);
        assert!(over(&mut ctx));
    }

    #[test]
    fn a_scene_load_forgets_which_panel_has_the_keyboard() {
        let mut ctx = Ctx::new(1.0 / 60.0, V2::new(800.0, 600.0));
        let e = ctx.world.spawn((Transform3D::default(), panel()));
        ctx.ui_state.panels.active = Some(e); // clicked last
        // A scene with the same ids (transforms only: panels aren't saved).
        let save = crate::reflect::WorldReflect::save(&ctx.world).unwrap();
        ctx.replace_world(&save).unwrap();
        assert!(ctx.world.is_alive(e), "the scene has the same id");
        assert_eq!(ctx.ui_state.panels.active, None, "the old panel's focus is gone");
        // The game puts a new panel on it: no keyboard until it's clicked.
        ctx.world.insert(e, panel());
        ctx.update_ui_panels();
        assert_eq!(ctx.ui_state.panels.active, None);
        assert!(
            ctx.gfx.frame3d.motion.reset,
            "same-id models have no motion from the old scene"
        );
    }
}
