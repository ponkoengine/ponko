//! On-screen controls for touch screens: a stick and buttons drawn over the
//! game, each bound to an action of the action map, as the keys and the
//! gamepad are. Shown only on touch devices by default.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::ui::touch::TouchControls;
//!
//! Game::new("touch", 960, 540).run_headless_with(1, |ctx| {
//!     let mut map = ActionMap::default();
//!     map.set("move", Action::Axis2(vec![Axis2Binding::Keys { left: Key::A, right: Key::D, up: Key::W, down: Key::S }]));
//!     map.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
//!     ctx.input.set_actions(map);
//!     // The stick drives "move", the button "jump", alongside their keys.
//!     ctx.input.set_touch_controls(TouchControls::new().stick("move").button("jump", "Jump"));
//!     assert!(!ctx.input.touch_controls_shown(), "not a touch device");
//! });
//! ```
//!
//! The controls are retained UI nodes in a HUD of their own ([`Ui::show_hud`](crate::ui::Ui::show_hud)),
//! laid out from the window's size and the UI scale every frame: the
//! sticks at the bottom corners, the buttons at the bottom right, the corner
//! buttons (pause, menu) at the top right. The buttons have the button role
//! and the stick is a named group, for assistive technology. A finger that
//! goes down on one belongs to it until it lifts, makes no gestures, and is
//! read with every other finger at once: run with the stick while pressing
//! jump. The mouse never presses them; on a desktop they stay hidden unless
//! a touch arrives or they are [`TouchShow::Always`] shown.
//!
//! A game restyles them ([`TouchStyle`]: colors, images, size) and places
//! them ([`TouchPlace`]); the player moves and resizes them
//! ([`Input::edit_touch_controls`](crate::input::Input::edit_touch_controls),
//! [`TouchLayout`]), and the arrangement is saved with the settings.
//! [`Input::arrange_touch_controls`](crate::input::Input::arrange_touch_controls) opens a ready-made screen for that.
#![deny(missing_docs)]

mod arrange;

use glam::{Vec2, vec2};

use crate::color::Color;
use crate::ctx::Ctx;
use crate::text::TextAlign;
use crate::texture::Texture;
use crate::ui::{UiId, UiLayout, UiPaint, UiWidget};
use ponko_input::ui::touch::{Spec, place_zones};
pub use ponko_input::ui::touch::{TouchAdjust, TouchControls, TouchLayout, TouchPlace, TouchShow, TouchStyle};

/// Side of the texture the controls are drawn with, in pixels.
pub(crate) const DISC: u32 = 64;

/// The share of a button's width its label may take, across its middle.
const LABEL_WIDTH: f32 = 0.72;
/// The smallest a button's label shrinks to, in UI units.
const LABEL_MIN_SIZE: f32 = 6.0;

/// One placed control: its nodes.
#[derive(Debug, Clone)]
struct Placed {
    spec: Spec,
    /// Shown (see [`Input::set_touch_control_shown`](crate::input::Input::set_touch_control_shown)).
    shown: bool,
    /// The disc (the stick's base, the button).
    node: UiId,
    /// The stick's knob, the button's label.
    inner: UiId,
    /// Its look, with the player's opacity.
    style: TouchStyle,
}

/// The on-screen controls' nodes and the layout they were last given.
#[derive(Debug, Default)]
pub(crate) struct TouchControlsUi {
    root: Option<UiId>,
    placed: Vec<Placed>,
    /// The nodes are laid out where the zones are.
    laid_out: Option<()>,
    /// Which set of the input side's controls the nodes are for.
    generation: u64,
    /// What each control showed last: a knob's offset, a button held.
    shown: Vec<(Vec2, bool)>,
    /// Which placement of the zones the nodes are laid out for.
    moved: u64,
    /// The disc the controls are drawn with (made once).
    pub(crate) texture: Option<Texture>,
    /// The arrange screen, while it is open ([`Input::arrange_touch_controls`](crate::input::Input::arrange_touch_controls)).
    pub(crate) arrange: Option<Box<arrange::Arrange>>,
}

/// `color`, `opacity` times as opaque.
fn faded(color: Color, opacity: f32) -> Color {
    Color {
        a: color.a * opacity,
        ..color
    }
}

/// The disc the controls are drawn with: a see-through fill with an opaque
/// rim, white (the paint tints it), antialiased.
pub(crate) fn disc_pixels() -> Vec<u8> {
    let r = DISC as f32 / 2.0;
    let rim = DISC as f32 * 0.06;
    let mut rgba = Vec::with_capacity((DISC * DISC * 4) as usize);
    for y in 0..DISC {
        for x in 0..DISC {
            let d = vec2(x as f32 + 0.5 - r, y as f32 + 0.5 - r).length();
            let coverage = (r - d).clamp(0.0, 1.0);
            let in_rim = ((d - (r - rim)) + 0.5).clamp(0.0, 1.0);
            let alpha = coverage * (0.45 + 0.55 * in_rim);
            rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.0).round() as u8]);
        }
    }
    rgba
}

/// A disc of `radius` around `centre`, in UI units of its parent.
fn disc_layout(centre: Vec2, radius: f32) -> UiLayout {
    UiLayout::anchored(0.0, 0.0, 0.0, 0.0)
        .left(centre.x - radius)
        .top(centre.y - radius)
        .width(2.0 * radius)
        .height(2.0 * radius)
        .padding(0.0)
}

/// The knob's share of a stick's radius.
const KNOB_SHARE: f32 = 0.45;

impl Ctx {
    /// Engine side, every frame: builds the nodes of controls set since the
    /// last frame, places them for the window, shows or hides them, moves
    /// the knobs and lights the held buttons.
    pub(crate) fn update_touch_controls(&mut self) {
        self.update_touch_arrange();
        self.update_onscreen_keyboard();
        if self.ui_state.touch.generation != self.input.touch.generation {
            self.build_touch_controls();
        }
        let Some(root) = self.ui_state.touch.root else {
            return;
        };
        // The window, its safe area or the UI scale changed: place the
        // zones again.
        let view = (self.window.safe_area(), self.ui.scale());
        let touch = &mut self.input.touch;
        if touch.view != view {
            touch.view = view;
            place_zones(&touch.controls, &touch.layout, &mut touch.zones, view.0, view.1);
            self.ui_state.touch.laid_out = None;
        }
        self.input.touch.suspended = !self.input.touch.controls.over_screens && self.ui.top_screen().is_some();
        // Being moved by the player, they show even under a screen.
        let active = self.input.touch.controls_drawn();
        match (active, self.ui.is_hud(root)) {
            (true, false) => self.ui.show_hud(root),
            (false, true) => self.ui.hide_hud(root),
            _ => {}
        }
        // Controls shown or hidden on the input side since the last frame,
        // or moved by the player.
        let state = &mut self.ui_state.touch;
        if state.moved != self.input.touch.moved {
            state.moved = self.input.touch.moved;
            state.laid_out = None;
        }
        for (p, zone) in state.placed.iter_mut().zip(&self.input.touch.zones) {
            if p.shown != zone.shown {
                p.shown = zone.shown;
                state.laid_out = None;
            }
        }
        if state.laid_out.is_none() {
            self.lay_out_touch_controls();
        }
        let scale = self.ui.scale().max(1e-3);
        let state = &mut self.ui_state.touch;
        // The one the player is moving or picked to resize.
        let dragged = self.input.touch.edited_zone().or(self.input.touch.picked_zone());
        for (i, p) in state.placed.iter().enumerate() {
            let Some(zone) = self.input.touch.zones.get(i) else {
                continue;
            };
            // The one the player is moving shows as held.
            let now = (zone.value, zone.held() || dragged == Some(i));
            if state.shown[i] == now {
                continue;
            }
            state.shown[i] = now;
            match p.spec {
                Spec::Stick { .. } => {
                    let radius = zone.radius / scale;
                    let centre = Vec2::splat(radius) + zone.value * radius;
                    self.ui.set_layout(p.inner, disc_layout(centre, radius * KNOB_SHARE));
                }
                _ => {
                    if let Some(mut paint) = self.ui.paint(p.node) {
                        paint.color = if now.1 { p.style.held } else { p.style.button };
                        self.ui.set_paint(p.node, paint);
                    }
                }
            }
            if matches!(p.spec, Spec::Stick { .. })
                && let Some(mut paint) = self.ui.paint(p.node)
            {
                let color = if dragged == Some(i) { p.style.held } else { p.style.base };
                if paint.color != color {
                    paint.color = color;
                    self.ui.set_paint(p.node, paint);
                }
            }
        }
    }

    /// Replaces the controls' nodes with those of the set on the input side.
    fn build_touch_controls(&mut self) {
        let state = &mut self.ui_state.touch;
        state.generation = self.input.touch.generation;
        if let Some(root) = state.root.take() {
            self.ui.hide_hud(root);
            self.ui.remove(root);
        }
        state.placed.clear();
        state.shown.clear();
        state.laid_out = None;
        if self.input.touch.controls.is_empty() {
            return;
        }
        let texture = match self.ui_state.touch.texture {
            Some(t) => t,
            None => {
                let t = self.gfx.make_texture(DISC, DISC, &disc_pixels());
                self.ui_state.touch.texture = Some(t);
                t
            }
        };
        let ui = &mut self.ui;
        let root = ui.root().layout(UiLayout::fill()).name("touch.controls").id();
        let disc = |color: Color, image: Option<Texture>| UiPaint {
            background: Color::TRANSPARENT,
            hover: Color::TRANSPARENT,
            pressed: Color::TRANSPARENT,
            disabled: Color::TRANSPARENT,
            color,
            texture: Some(image.unwrap_or(texture).into()),
            ..Default::default()
        };
        let controls = &self.input.touch.controls;
        let opacity = self.input.touch.layout.opacity;
        let mut placed = Vec::with_capacity(controls.specs.len());
        for spec in &controls.specs {
            let mut style = controls.style_of(spec.action());
            for color in [
                &mut style.base,
                &mut style.knob,
                &mut style.button,
                &mut style.held,
                &mut style.label,
            ] {
                *color = faded(*color, opacity);
            }
            let (node, inner) = match spec {
                Spec::Stick { action, .. } => {
                    let base = ui
                        .panel(root)
                        .paint(disc(style.base, style.image))
                        .name(format!("touch.{action}"))
                        .accessible_name(format!("{action} stick"))
                        .accessible_description("on-screen stick: drag to move")
                        .id();
                    let knob = ui
                        .panel(base)
                        .paint(disc(style.knob, style.knob_image.or(style.image)))
                        .id();
                    (base, knob)
                }
                Spec::Button { action, label } | Spec::Corner { action, label } => {
                    let button = ui.add_child(root, UiWidget::Button, UiLayout::auto());
                    ui.set_paint(button, disc(style.button, style.image));
                    ui.set_name(button, format!("touch.{action}"));
                    ui.set_accessible_name(button, if label.is_empty() { action } else { label });
                    let text = ui
                        .label(button, label)
                        .background(Color::TRANSPARENT)
                        .color(style.label)
                        .align(TextAlign::Center)
                        // A long label ("Jump", "Flare") shrinks to stay on its disc.
                        .label_fit(LABEL_MIN_SIZE)
                        .id();
                    (button, text)
                }
            };
            placed.push(Placed {
                spec: spec.clone(),
                shown: true,
                node,
                inner,
                style,
            });
        }
        let state = &mut self.ui_state.touch;
        state.root = Some(root);
        state.shown = vec![(Vec2::ZERO, false); placed.len()];
        state.placed = placed;
    }

    /// Lays the controls' nodes out where their zones are.
    fn lay_out_touch_controls(&mut self) {
        let scale = self.ui.scale().max(1e-3);
        let state = &mut self.ui_state.touch;
        state.laid_out = Some(());
        for (i, p) in state.placed.iter().enumerate() {
            let Some(zone) = self.input.touch.zones.get(i) else {
                continue;
            };
            let (centre, radius) = (zone.center / scale, zone.radius / scale);
            let layout = disc_layout(centre, radius);
            self.ui
                .set_layout(p.node, if p.shown { layout } else { layout.hidden() });
            match p.spec {
                Spec::Stick { .. } => {
                    let knob = radius * KNOB_SHARE;
                    self.ui.set_layout(p.inner, disc_layout(Vec2::splat(radius), knob));
                    state.shown[i].0 = Vec2::ZERO;
                }
                _ => {
                    let size = radius * p.style.label_size.clamp(0.0, 2.0);
                    let mut paint = self.ui.paint(p.inner).unwrap_or_default();
                    paint.font_size = size;
                    self.ui.set_paint(p.inner, paint);
                    // As wide as the disc is, less a rim, across its middle.
                    let inset = radius * (1.0 - LABEL_WIDTH);
                    self.ui.set_layout(
                        p.inner,
                        UiLayout::anchored(0.0, 0.0, 0.0, 0.0)
                            .left(inset)
                            .width(2.0 * radius - 2.0 * inset)
                            .top(radius - size * 0.62)
                            .height(size * 1.3),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glyphs of a lone button labelled `label`, drawn on a phone-sized
    /// window, as `(left, right)` in window pixels, the button's rect and
    /// how wide the label would be at its full size.
    fn button_label(label: &str) -> ((f32, f32), crate::camera::Rect, f32) {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(402.0, 874.0));
        ctx.gfx.stand_in_textures();
        // The disc, made already (a test has no GPU to make it on).
        ctx.ui_state.touch.texture = Some(Texture::new(9, DISC, DISC));
        ctx.input.set_touch_controls(
            TouchControls::new()
                .button("jump", label)
                .show(crate::ui::touch::TouchShow::Always),
        );
        // The letters alone, without the soft edge that reaches past them.
        let theme = crate::ui::UiTheme {
            text_halo: false,
            ..*ctx.ui.theme()
        };
        ctx.ui.set_theme(theme);
        ctx.update_touch_controls();
        ctx.ui.layout(vec2(402.0, 874.0));
        ctx.draw_retained_ui();
        let (sprites, batches) = ctx.gfx.ui_list.finish();
        // The glyph atlas of `stand_in_textures`.
        let glyphs: Vec<_> = batches
            .iter()
            .filter(|b| b.texture == 1)
            .flat_map(|b| &sprites[b.start as usize..b.end as usize])
            .map(|s| (s.pos[0], s.pos[0] + s.size[0]))
            .collect();
        assert!(!glyphs.is_empty(), "the label is drawn");
        let left = glyphs.iter().map(|g| g.0).fold(f32::INFINITY, f32::min);
        let right = glyphs.iter().map(|g| g.1).fold(f32::NEG_INFINITY, f32::max);
        let button = ctx.ui.rect(ctx.ui.find("touch.jump").unwrap()).unwrap();
        let full = button.size().x / 2.0 * TouchStyle::default().label_size;
        let natural = ctx.gfx.measure_text_ex(label, crate::text::Font::DEFAULT, full).x;
        ((left, right), button, natural)
    }

    #[test]
    fn a_long_button_label_shrinks_to_stay_on_its_disc() {
        for label in ["Jump", "Flare", "Interact"] {
            let ((left, right), disc, natural) = button_label(label);
            // At its full size it would run over the disc's rim.
            assert!(natural > disc.size().x * LABEL_WIDTH, "{label:?}: {natural}");
            assert!(
                left >= disc.min.x && right <= disc.max.x,
                "{label:?}: glyphs {left}..{right}, disc {}..{}",
                disc.min.x,
                disc.max.x
            );
        }
        // A short one keeps its full size.
        let ((left, right), _, natural) = button_label("A");
        assert!((right - left - natural).abs() < 2.0, "{} of {natural}", right - left);
    }

    #[test]
    fn the_disc_has_a_solid_rim_a_see_through_middle_and_clear_corners() {
        let px = disc_pixels();
        let alpha = |x: u32, y: u32| px[((y * DISC + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(DISC / 2, 1), 255, "the rim");
        let middle = alpha(DISC / 2, DISC / 2);
        assert!((100..140).contains(&middle), "{middle}");
    }
}
