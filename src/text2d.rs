//! Text that stands in a 2D world: [`Text2D`] ([`d2::Text`](crate::d2::Text)).
//!
//! Its letters are those of [`Graphics::draw_text`](crate::gfx::Graphics::draw_text),
//! made for the size they have on the screen, so they are sharp at any zoom.
//! A text is laid out when it changes, not each frame.

use std::collections::HashMap;

use glam::Vec2;
use ponko_ecs::{Component, Entity, Without};

use crate::camera::RenderLayers;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::gfx::GlyphQuad;
use crate::hierarchy::Hidden;
use crate::render::BlendMode;
use crate::render::batch::{ALL_VIEWS, SpriteInstance, uv_region};
use crate::sprite_material::style_key;
use crate::text::{Font, TextAlign, TextOutline, TextParams, TextShadow};
use crate::tilemap::Parallax;

/// Text in a 2D world, drawn on its entity's
/// [`d2::Transform`](crate::d2::Transform): the name of a shop, "Press E" on
/// a wall, a board with "Boss" on it. Its middle is on the entity; it
/// moves, turns and scales with it, is drawn in order with the sprites, and
/// is left out by [`Hidden`] and [`Disabled`](crate::hierarchy::Disabled).
///
/// It is sharp at any zoom, and laid out only when it changes. In level
/// files it's `"Text2D": { "text": "Shop", "size": 32, "color": "#ffe9a8" }`.
/// For the HUD, use the [UI](crate::ui) or
/// [`Graphics::draw_text`](crate::gfx::Graphics::draw_text).
///
/// ```
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx) {
/// ctx.world.spawn((d2::Transform::at(vec2(320.0, 80.0)), d2::Text::new("Shop").with_size(32.0)));
/// let sign = d2::Text::new("BOSS")
///     .with_color(Color::hex(0xffe9a8))
///     .with_outline(Color::BLACK, 2.0)
///     .with_z(5.0);
/// ctx.world.spawn((d2::Transform::at(vec2(900.0, 200.0)).rotated(-0.1), sign));
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Component)]
pub struct Text2D {
    /// What it says; `\n` starts a new line. Also a key of the string tables
    /// ([`Strings`](crate::locale::Strings)): it shows the text of the
    /// current language, in that language's font if it has one.
    pub text: String,
    /// Default [`Font::DEFAULT`].
    pub font: Font,
    /// Height of a line, in world units (pixels at zoom 1). Default 24.
    pub size: f32,
    /// Default white.
    pub color: Color,
    /// Draw order among the sprites; higher is in front. Default 0.
    pub z: f32,
    /// Where each line sits across the block. Default [`TextAlign::Center`].
    pub align: TextAlign,
    /// A line around the letters, in world units. Default none.
    pub outline: TextOutline,
    /// A shadow behind the letters, in world units. Default none.
    pub shadow: TextShadow,
    /// A thin soft edge around letters without an outline or a shadow, dark
    /// around light text and light around dark text, so that they can be
    /// read over any picture. Default true.
    pub halo: bool,
}

impl Text2D {
    /// `text` in the built-in font, 24 pixels a line, white.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        let params = TextParams::default();
        Self {
            text: text.into(),
            font: params.font,
            size: 24.0,
            color: params.color,
            z: params.z,
            align: TextAlign::Center,
            outline: params.outline,
            shadow: params.shadow,
            halo: params.halo,
        }
    }

    /// The same, `size` world units a line.
    #[must_use]
    pub fn with_size(self, size: f32) -> Self {
        Self { size, ..self }
    }

    /// The same in `color`.
    #[must_use]
    pub fn with_color(self, color: Color) -> Self {
        Self { color, ..self }
    }

    /// The same in `font`.
    #[must_use]
    pub fn with_font(self, font: Font) -> Self {
        Self { font, ..self }
    }

    /// The same at draw order `z`.
    #[must_use]
    pub fn with_z(self, z: f32) -> Self {
        Self { z, ..self }
    }

    /// The same with a line in `color` around the letters, `width` world
    /// units wide.
    #[must_use]
    pub fn with_outline(self, color: Color, width: f32) -> Self {
        Self {
            outline: TextOutline::new(color, width),
            ..self
        }
    }

    /// The same with a shadow in `color`, `offset` world units to the right
    /// and down.
    #[must_use]
    pub fn with_shadow(self, offset: Vec2, color: Color) -> Self {
        Self {
            shadow: TextShadow {
                offset,
                color,
                ..self.shadow
            },
            ..self
        }
    }

    /// The settings its letters are drawn with, in `font` and `by` times as
    /// large.
    fn params(&self, font: Font, by: f32) -> TextParams {
        let mut params = TextParams::default()
            .with_font(font)
            .with_size(self.size * by)
            .with_color(self.color)
            .with_halo(self.halo);
        params.outline = TextOutline::new(self.outline.color, self.outline.width * by);
        params.shadow = TextShadow {
            offset: self.shadow.offset * by,
            blur: self.shadow.blur * by,
            ..self.shadow
        };
        params
    }

    /// Whether `other` has its letters in the same places if it says the
    /// same: all but the words, the font, the colors and the draw order.
    fn same_letters(&self, other: &Self) -> bool {
        self.size == other.size
            && self.align == other.align
            && self.outline == other.outline
            && self.shadow == other.shadow
            && self.halo == other.halo
    }
}

/// The largest letters made, in pixels a line; what is shown larger is
/// stretched.
const MOST_PIXELS: f32 = 512.0;
/// While the size on the screen changes from frame to frame (a zoom, a pop),
/// letters made for one up to this much smaller or larger are used on: made
/// anew each frame, they would fill the atlas.
const STRETCH: f32 = 1.6;

/// One text as it was last laid out.
struct Laid {
    /// Without its words, which are in `words`.
    text: Text2D,
    words: String,
    /// The one it is in: the language's or its own.
    font: Font,
    /// Physical pixels per unit of the text that it was made for, and that
    /// it had in the last frame.
    made_for: f32,
    shown_at: f32,
    /// [`crate::text::Text::revision`] and `atlas_resets` then.
    font_state: (u64, u64),
    /// In physical pixels from the block's middle.
    quads: Vec<GlyphQuad>,
    size: Vec2,
    /// The last frame that drew it.
    frame: u32,
}

/// The texts laid out so far.
#[derive(Default)]
pub(crate) struct Texts2D {
    laid: HashMap<Entity, Laid>,
    frame: u32,
    scratch: Vec<(Entity, Transform2D, f32, Vec2)>,
}

impl Ctx {
    /// Queues every [`Text2D`] for drawing, among the sprites.
    pub(crate) fn draw_world_texts(&mut self) {
        self.follow_masks();
        let mut texts = std::mem::take(&mut self.gfx.texts2d);
        texts.frame = texts.frame.wrapping_add(1);
        let before = self.gfx.draw_list.layers();
        // Letters are made for the camera that shows them largest.
        let zoom_of =
            |camera: &crate::camera2d::Camera2D| camera.viewport().x / camera.visible_rect().size().x.max(1e-6);
        let mut largest = zoom_of(&self.camera);
        for view in &self.views2d {
            largest = largest.max(zoom_of(&view.camera));
        }
        let largest = largest * self.gfx.scale_factor;
        let mut index = 0;
        while let Some((views, camera)) = self.view2d(index) {
            index += 1;
            let seen = camera.visible_rect();
            let zoom = zoom_of(&camera) * self.gfx.scale_factor;
            let mut query = self
                .world
                .query::<(Entity, &Transform2D, &Text2D, Option<&Parallax>)>()
                .filter::<Without<Hidden>>();
            if query.count() == 0 {
                break;
            }
            texts.scratch.clear();
            query.for_each(|(e, t, text, parallax)| {
                if text.text.is_empty() || text.size.is_nan() || text.size <= 0.0 || text.color.a <= 0.0 {
                    return;
                }
                let shift = parallax.map_or(Vec2::ZERO, |p| p.shift(seen.center()));
                texts.scratch.push((e, *t, text.z, shift));
            });
            let strings = self.world.get_resource::<crate::locale::Strings>();
            self.gfx.draw_list.set_views(views);
            self.gfx.draw_list.start_tags();
            for i in 0..texts.scratch.len() {
                let (entity, mut at, z, shift) = texts.scratch[i];
                at.position += shift;
                let Some(text) = self.world.get::<Text2D>(entity) else {
                    continue;
                };
                let (words, font) = match strings.filter(|s| s.contains(&text.text)) {
                    Some(strings) => (strings.get(&text.text), strings.font().unwrap_or(text.font)),
                    None => (text.text.as_str().into(), text.font),
                };
                let wanted = (largest * at.scale.abs().max_element()).min(MOST_PIXELS / text.size);
                if !wanted.is_finite() || wanted <= 0.0 {
                    continue;
                }
                let laid = texts
                    .laid
                    .entry(entity)
                    .and_modify(|laid| {
                        if !laid.serves(text, font, &words, wanted, &self.gfx) {
                            *laid = Laid::new(text, font, &words, wanted, &mut self.gfx);
                        }
                    })
                    .or_insert_with(|| Laid::new(text, font, &words, wanted, &mut self.gfx));
                laid.shown_at = wanted;
                laid.frame = texts.frame;
                // What isn't in view costs nothing on the GPU.
                let reach = laid.size.length() / laid.made_for * at.scale.abs().max_element() * 0.5
                    + text.params(font, 1.0).edge_reach();
                let middle = seen.size() * 0.5 + reach;
                if (at.position - seen.center()).abs().cmpgt(middle).any() {
                    continue;
                }
                self.gfx
                    .draw_list
                    .set_layers(self.world.get::<RenderLayers>(entity).map_or(before, |l| l.0));
                let mask = self.world.get::<crate::sprite_mask::Masked>(entity);
                self.gfx.draw_list.set_mask(mask.map_or(0, |m| m.chain));
                self.gfx.draw_list.tag(entity);
                let style = style_key(self.world.get::<BlendMode>(entity).copied().unwrap_or_default(), None);
                // On whole pixels, or every letter would be smeared over two.
                let on_pixels = at.rotation == 0.0
                    && laid.made_for == zoom * at.scale.x.abs()
                    && at.scale.x.abs() == at.scale.y.abs();
                if on_pixels {
                    let corner = laid.size * at.scale.signum() * 0.5;
                    let on_screen = (at.position - seen.min) * zoom - corner;
                    at.position = seen.min + (on_screen.round() + corner) / zoom;
                }
                // Turned or stretched, half of the empty pixel around a letter
                // is drawn too: its edge fades out there instead of being cut.
                let rim = if on_pixels { 0.0 } else { 0.5 };
                self.gfx.push_world_glyphs(laid, text, &at, (z, style), rim);
            }
            let resized = &self.gfx.resized;
            self.gfx
                .draw_list
                .end_tags(|e| Some(crate::ctx::stands_at(&self.world, resized, e)));
            self.gfx.draw_list.set_layers(before);
            self.gfx.draw_list.set_mask(0);
        }
        self.gfx.draw_list.set_views(ALL_VIEWS);
        // Texts that are gone or hidden give their letters back after a while.
        let frame = texts.frame;
        if frame.is_multiple_of(256) {
            texts.laid.retain(|_, laid| frame.wrapping_sub(laid.frame) < 256);
        }
        self.gfx.texts2d = texts;
    }
}

impl Laid {
    /// Whether it can be drawn for `text` saying `words` at `wanted` pixels
    /// per unit.
    fn serves(&self, text: &Text2D, font: Font, words: &str, wanted: f32, gfx: &crate::gfx::Graphics) -> bool {
        let state = (gfx.text.revision(), gfx.text.atlas_resets());
        if self.font_state != state || self.font != font || self.words != words || !self.text.same_letters(text) {
            return false;
        }
        if self.made_for == wanted {
            return true;
        }
        let ratio = wanted / self.made_for;
        self.shown_at != wanted && ratio < STRETCH && ratio > 1.0 / STRETCH
    }

    fn new(text: &Text2D, font: Font, words: &str, made_for: f32, gfx: &mut crate::gfx::Graphics) -> Self {
        let mut laid = Self {
            text: Text2D {
                text: String::new(),
                ..*text
            },
            words: words.to_string(),
            font,
            made_for,
            shown_at: made_for,
            font_state: (0, 0),
            quads: Vec::new(),
            size: Vec2::ZERO,
            frame: 0,
        };
        let scale = gfx.scale_factor;
        let params = text.params(font, made_for / scale);
        let mut lines = Vec::new();
        for line in words.split('\n') {
            let first = laid.quads.len();
            let size = gfx.lay_out_glyphs(if line.is_empty() { " " } else { line }, params, &mut laid.quads) * scale;
            lines.push((first, size, crate::text::Text::is_rtl(line)));
            laid.size.x = laid.size.x.max(size.x);
        }
        let mut y = 0.0;
        for (i, &(first, size, rtl)) in lines.iter().enumerate() {
            let end = lines.get(i + 1).map_or(laid.quads.len(), |l| l.0);
            let room = laid.size.x - size.x;
            let x = match (text.align, rtl) {
                (TextAlign::Start, false) | (TextAlign::End, true) => 0.0,
                (TextAlign::Center, _) => room * 0.5,
                (TextAlign::End, false) | (TextAlign::Start, true) => room,
            };
            for q in &mut laid.quads[first..end] {
                q.pos += Vec2::new(x.round(), y);
            }
            y += size.y.round();
        }
        laid.size.y = y;
        let half = laid.size * 0.5;
        for q in &mut laid.quads {
            q.pos -= half;
        }
        // Every shape under the letters before any letter, over all lines.
        laid.quads.sort_by_key(|q| (q.layer == 0, q.layer));
        laid.font_state = (gfx.text.revision(), gfx.text.atlas_resets());
        laid
    }
}

impl crate::gfx::Graphics {
    /// Draws the letters `laid` out for `text` at `at`, each with `rim`
    /// pixels of the atlas around it.
    fn push_world_glyphs(&mut self, laid: &Laid, text: &Text2D, at: &Transform2D, (z, style): (f32, u32), rim: f32) {
        let scale = self.scale_factor;
        let params = text.params(laid.font, laid.made_for / scale);
        let under = if params.has_edges() {
            let hard = self.text.pixel_font(params.font, params.size * scale);
            params.under(scale, hard)
        } else {
            [None; 2]
        };
        let layers = [
            (params.color.to_rgba8(), Vec2::ZERO),
            under[0].map_or(([0; 4], Vec2::ZERO), |u| (u.color.to_rgba8(), u.offset)),
            under[1].map_or(([0; 4], Vec2::ZERO), |u| (u.color.to_rgba8(), u.offset)),
        ]
        .map(|(color, offset)| (color, (offset * scale).round()));
        // From the letters' pixels to the world.
        let to_world = at.scale / laid.made_for;
        let turn = Vec2::from_angle(at.rotation);
        for q in &laid.quads {
            let Some(page) = self.font_pages.get(usize::from(q.page)) else {
                continue;
            };
            let (color, offset) = layers[usize::from(q.layer)];
            let (pixels, mut uv) = (Vec2::from(q.size) * scale + 2.0 * rim, q.uv);
            if rim > 0.0 {
                let side = self.text.page_side(q.page.into()) as f32;
                uv = uv_region(((Vec2::from(q.at) - rim) / side).into(), (pixels / side).into());
            }
            let instance = SpriteInstance::new(
                (at.position + turn.rotate((q.pos - rim + offset) * to_world)).into(),
                (pixels * to_world).into(),
                [0.0; 2],
                at.rotation,
                color,
            )
            .with_uv(uv);
            self.draw_list.push_styled(page.id, style, z, instance);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::vec2;

    #[test]
    fn texts_that_stay_the_same_are_laid_out_once() {
        crate::game::Game::new("Texts", 800, 600).run_headless_with(0, |ctx| {
            ctx.gfx.stand_in_textures();
            for i in 0..200 {
                let at = Transform2D::at(vec2(i as f32 * 4.0, i as f32 * 3.0));
                ctx.world.spawn((at, Text2D::new(format!("Sign {i}\nopen"))));
            }
            ctx.draw_world_texts();
            let first = ctx.gfx.text.layouts();
            assert!(first >= 400, "{first}");
            for i in 0..3 {
                // They may move, turn and change their color.
                ctx.world
                    .query::<(&mut Transform2D, &mut Text2D)>()
                    .for_each(|(t, text)| {
                        t.position.x += 1.0;
                        t.rotation += 0.1;
                        text.color.g = i as f32 * 0.2;
                    });
                ctx.draw_world_texts();
            }
            assert_eq!(ctx.gfx.text.layouts(), first);
            // A camera on its way in doesn't lay them out each frame.
            for _ in 0..4 {
                ctx.camera.zoom *= 1.05;
                ctx.draw_world_texts();
            }
            assert_eq!(ctx.gfx.text.layouts(), first);
            // Once it rests, they are sharp again.
            ctx.draw_world_texts();
            assert!(ctx.gfx.text.layouts() > first);
        });
    }
}
