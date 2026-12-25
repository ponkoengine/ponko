//! Looks a game picks instead of a realistic one: light in steps as in a
//! drawn film ([`Toon`]), lines round things ([`Outline`]) and large pixels
//! with few colors as on old consoles ([`Retro`]).

use crate::color::Color;

/// Light in a few even steps, as in a drawn film, instead of a smooth
/// gradient. All of the 3D world with
/// [`Lighting::toon`](super::Lighting::toon), one material with
/// [`MaterialDesc::toon`](super::MaterialDesc::toon):
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::render::{MaterialDesc, Toon};
/// # fn f(ctx: &mut Ctx) {
/// ctx.scene3d.lighting.toon = Some(Toon::steps(3));
/// // This one stays smooth.
/// let pearl = MaterialDesc::color(Color::WHITE).with_toon(Some(Toon::OFF));
/// # }
/// ```
///
/// The sun, lamps, their shadows and highlights are stepped; the light
/// comes from the same places as before. It works on characters, instances,
/// see-through things and custom shaders' `surface`, and costs nothing
/// extra: it is less work than the smooth light.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Toon {
    /// How many steps there are from dark to lit, 2 to 8. 2 is light and
    /// shade as in most drawn films. 0 is smooth light.
    pub steps: u32,
    /// How soft the edge between two steps is: 0 is sharp, 1 all gradient.
    pub softness: f32,
    /// How bright the rim is that lights a thing from behind, 0 to 1. It
    /// sets characters off from what is behind them.
    pub rim: f32,
}

impl Default for Toon {
    fn default() -> Self {
        Self {
            steps: 3,
            softness: 0.1,
            rim: 0.25,
        }
    }
}

impl Toon {
    /// Smooth light, for one material in a world of steps.
    pub const OFF: Self = Self {
        steps: 0,
        softness: 0.0,
        rim: 0.0,
    };

    /// Light in `steps` steps.
    ///
    /// ```
    /// use ponko::render::Toon;
    /// let toon = Toon::steps(2).with_rim(0.5);
    /// assert_eq!((toon.steps, toon.rim), (2, 0.5));
    /// ```
    #[must_use]
    pub fn steps(steps: u32) -> Self {
        Self {
            steps,
            ..Self::default()
        }
    }

    /// The same with edges `softness` soft.
    #[must_use]
    pub fn with_softness(self, softness: f32) -> Self {
        Self { softness, ..self }
    }

    /// The same with a rim `rim` bright.
    #[must_use]
    pub fn with_rim(self, rim: f32) -> Self {
        Self { rim, ..self }
    }

    /// (steps, softness, rim) as the shaders take them; one step or none is
    /// smooth light.
    fn values(&self) -> [f32; 3] {
        let part = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        match self.steps {
            0 | 1 => [0.0; 3],
            steps => [steps.min(8) as f32, part(self.softness), part(self.rim)],
        }
    }

    /// The whole world's, in the frame's uniform.
    #[doc(hidden)]
    pub fn of_world(toon: Option<Self>) -> [f32; 4] {
        let [steps, softness, rim] = toon.map_or([0.0; 3], |t| t.values());
        [steps, softness, rim, 0.0]
    }

    /// A material's own, in bits 16 to 30 of its `layer_info.z` (see
    /// `ponko_toon` in `mesh.wgsl`): 0 as the world, 15 steps for smooth.
    pub(super) fn of_material(toon: Option<Self>) -> u32 {
        let Some(toon) = toon else { return 0 };
        let [steps, softness, rim] = toon.values();
        if steps == 0.0 {
            return 15 << 16;
        }
        let part = |v: f32, most: f32| (v * most).round() as u32;
        (steps as u32) << 16 | part(softness, 15.0) << 20 | part(rim, 127.0) << 24
    }
}

/// Lines round everything solid and along its edges, over the whole 3D
/// picture ([`Post::outline`](super::Post::outline)):
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::render::Outline;
/// # fn f(ctx: &mut Ctx) {
/// ctx.scene3d.post.outline = Some(Outline::new(Color::BLACK, 2.0));
/// # }
/// ```
///
/// They follow the shapes the camera sees, so characters, instances and
/// terrain have them without any work, and glass, water and smoke in front
/// cover them. A material without lines sets
/// [`MaterialDesc::outlined`](super::MaterialDesc::outlined) to false.
/// Grass has none.
///
/// **Cost:** one pass over the picture and a copy of it: 0.6 ms at
/// 1920 x 1080 with 4x multisampling on an Apple M4 Max.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Outline {
    /// Their color. Fog tints them as it does everything.
    pub color: Color,
    /// How wide they are, in pixels of a picture 1080 lines high: a larger
    /// window gets wider ones. 0 draws none.
    pub width: f32,
    /// How sharp a fold has to be for a line, in degrees: at 40 a cube's
    /// edges have one and a round thing's facets don't. At 180 only what
    /// stands in front of something else gets one.
    pub edges: f32,
    /// How far away they end, fading out from half of it on, so that what
    /// is far isn't all lines. 0: never.
    pub distance: f32,
}

impl Default for Outline {
    fn default() -> Self {
        Self {
            color: Color::hex(0x14_10_1C),
            width: 2.0,
            edges: 40.0,
            distance: 120.0,
        }
    }
}

impl Outline {
    /// Lines of `color`, `width` pixels wide in a picture of 1080 lines.
    #[must_use]
    pub fn new(color: Color, width: f32) -> Self {
        Self {
            color,
            width,
            ..Self::default()
        }
    }

    /// The same with [`edges`](Self::edges) set.
    #[must_use]
    pub fn with_edges(self, edges: f32) -> Self {
        Self { edges, ..self }
    }

    /// The same with [`distance`](Self::distance) set.
    #[must_use]
    pub fn with_distance(self, distance: f32) -> Self {
        Self { distance, ..self }
    }

    /// Whether it draws anything.
    pub(crate) fn is_on(&self) -> bool {
        self.width > 0.0
    }

    /// As `outline.wgsl` reads it, for a picture `lines` high: color and
    /// width in its pixels; the fold in radians, the distance, whether
    /// pixels are `large`.
    #[doc(hidden)]
    pub fn uniform(outline: Option<Self>, lines: u32, large: bool) -> [[f32; 4]; 2] {
        let Some(o) = outline.filter(Self::is_on) else {
            return [[0.0; 4]; 2];
        };
        let [r, g, b, _] = super::linear(o.color);
        let width = (o.width * lines as f32 / 1080.0).clamp(1.0, 24.0);
        let fold = if o.edges.is_nan() {
            40.0
        } else {
            o.edges.clamp(1.0, 180.0)
        };
        [
            [r, g, b, width],
            [
                // Full strength is at 1.35 times this, and there is nothing above 180.
                fold.to_radians().min(2.3),
                o.distance.max(0.0),
                if large { 1.0 } else { 0.0 },
                0.0,
            ],
        ]
    }

    /// From `a` (0) to `b` (1): one that comes or goes grows or shrinks.
    #[doc(hidden)]
    pub fn between(a: Option<Self>, b: Option<Self>, t: f32) -> Option<Self> {
        let none = |o: Self| Self { width: 0.0, ..o };
        let (a, b) = match (a, b) {
            (None, None) => return None,
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, none(a)),
            (None, Some(b)) => (none(b), b),
        };
        let f = |a: f32, b: f32| a + (b - a) * t;
        let mixed = Self {
            color: a.color.lerp(b.color, t),
            width: f(a.width, b.width),
            edges: f(a.edges, b.edges),
            distance: f(a.distance, b.distance),
        };
        mixed.is_on().then_some(mixed)
    }
}

/// The 3D picture in few, large pixels, as on a console of the nineties
/// ([`Post::retro`](super::Post::retro)):
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::render::Retro;
/// # fn f(ctx: &mut Ctx) {
/// ctx.scene3d.post.retro = Some(Retro::lines(240));
/// # }
/// ```
///
/// 2D drawing and the UI stay as sharp as the window. While it is on,
/// [`render_scale`](super::Post::render_scale) and the upscaler don't count,
/// and antialiasing in post (temporal, FXAA, SMAA) is off, as it would smear
/// the pixels. Textures look best with
/// [`Filter::Nearest`](crate::texture::Filter::Nearest).
///
/// It is much faster than the full picture: 240 lines are a twentieth of
/// the pixels of 1080.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Retro {
    /// About how many lines of pixels the picture has. Every pixel is a
    /// whole number of the window's, so all are the same size: 240 lines are
    /// 216 or 270 in a window 1080 high.
    pub lines: u32,
    /// How many shades of red, green and blue there are each: 32 as on
    /// that time's consoles, 256 for all.
    pub colors: u32,
    /// Whether a pattern of dots stands for the shades between them.
    pub dither: bool,
    /// Whether corners jump from pixel to pixel as things move, as they did.
    pub wobble: bool,
}

impl Default for Retro {
    fn default() -> Self {
        Self {
            lines: 240,
            colors: 32,
            dither: true,
            wobble: true,
        }
    }
}

impl Retro {
    /// A picture of about `lines` lines.
    #[must_use]
    pub fn lines(lines: u32) -> Self {
        Self {
            lines,
            ..Self::default()
        }
    }

    /// The same with [`colors`](Self::colors) set.
    #[must_use]
    pub fn with_colors(self, colors: u32) -> Self {
        Self { colors, ..self }
    }

    /// The same with [`dither`](Self::dither) set.
    #[must_use]
    pub fn with_dither(self, dither: bool) -> Self {
        Self { dither, ..self }
    }

    /// The same with [`wobble`](Self::wobble) set.
    #[must_use]
    pub fn with_wobble(self, wobble: bool) -> Self {
        Self { wobble, ..self }
    }

    /// How many of the window's pixels one is wide and high, in a window
    /// `height` high.
    ///
    /// ```
    /// use ponko::render::Retro;
    /// assert_eq!(Retro::lines(240).pixel(1080), 5);
    /// assert_eq!(Retro::lines(240).pixel(720), 3);
    /// assert_eq!(Retro::lines(240).pixel(200), 1);
    /// ```
    #[must_use]
    pub fn pixel(&self, height: u32) -> u32 {
        ((height as f32 / self.lines.max(1) as f32).round() as u32).max(1)
    }

    /// The picture's size in a `window`: the last pixels may reach past it.
    #[doc(hidden)]
    pub fn size(&self, window: (u32, u32)) -> (u32, u32) {
        let pixel = self.pixel(window.1);
        (window.0.div_ceil(pixel).max(1), window.1.div_ceil(pixel).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_materials_steps_fit_its_bits() {
        assert_eq!(Toon::of_material(None), 0, "as the world");
        assert_eq!(Toon::of_material(Some(Toon::OFF)), 15 << 16);
        let all = Toon::of_material(Some(Toon::steps(99).with_softness(9.0).with_rim(9.0)));
        assert_eq!(all, 8 << 16 | 15 << 20 | 127 << 24);
        assert_eq!(all >> 31, 0, "the last bit is `MaterialDesc::outlined`");
    }

    #[test]
    fn large_pixels_are_whole_and_cover_the_window() {
        for window in [(1920, 1080), (1366, 768), (333, 77), (1, 1)] {
            let retro = Retro::lines(200);
            let (pixel, size) = (retro.pixel(window.1), retro.size(window));
            assert!(size.0 * pixel >= window.0 && size.1 * pixel >= window.1, "{window:?}");
            assert!(
                (size.0 - 1) * pixel < window.0 && (size.1 - 1) * pixel < window.1,
                "{window:?}"
            );
        }
        assert_eq!(Retro::lines(0).size((640, 480)), (2, 1), "no lines is one");
    }

    #[test]
    fn a_line_that_comes_grows() {
        let line = Outline::new(Color::RED, 4.0);
        assert_eq!(Outline::between(None, Some(line), 0.0), None);
        assert_eq!(Outline::between(None, Some(line), 0.5).map(|o| o.width), Some(2.0));
        assert_eq!(Outline::between(None, Some(line), 1.0), Some(line));
        assert_eq!(Outline::between(Some(line), None, 1.0), None);
    }
}
