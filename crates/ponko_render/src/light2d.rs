//! 2D lights, shadows and normal-mapped sprites: the components behind
//! `d2::{PointLight, SpotLight, DirectionalLight, Occluder}` (their one
//! path; the module docs of `d2` describe them) and the
//! ambient light and normal maps on `Graphics`.

#![deny(missing_docs)]

use bytemuck::{Pod, Zeroable};
use glam::Vec2;
use ponko_ecs::{Component, Without, World};

use crate::camera::Rect;
use crate::color::Color;
use crate::ecs::Transform2D;
use crate::hierarchy::Hidden;
use crate::texture::Texture;

/// Lights and occluders of hidden entities do nothing.
#[doc(hidden)]
pub type Shown = Without<Hidden>;

/// Hands over what tile maps cast: where each is and its outline.
pub(crate) type MapShadows = fn(&mut World, &mut dyn FnMut(Vec2, &Occluder2D));

/// A light shining from its entity's `d2::Transform` position in every
/// direction, out to `range` world units. Rotation and scale are ignored.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::d2::PointLight;
/// # fn f(ctx: &mut Ctx) {
/// let torch = PointLight { color: Color::rgb(1.0, 0.6, 0.3), range: 120.0, ..Default::default() };
/// ctx.world.spawn((ponko::d2::Transform::at(vec2(64.0, 64.0)), torch));
/// # }
/// ```
#[repr(C)] // shared with C/C++ (`PonkoPointLight2D`)
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct PointLight2D {
    /// sRGB color (alpha ignored). Default white.
    pub color: Color,
    /// Brightness multiplier. Default 1. The lit scene saturates at twice
    /// a pixel's own color, so lights can brighten as well as reveal.
    #[field(range = 0.0..=4.0)]
    pub intensity: f32,
    /// Reach in world units: no light beyond it. Default 200.
    #[field(range = 0.0..=1000.0, handle = "radius")]
    pub range: f32,
    /// How fast the light fades toward `range`: the light is
    /// `(1 - distance / range) ^ falloff`. 1 fades evenly, 2 (the default)
    /// keeps a bright core.
    #[field(range = 0.1..=4.0)]
    pub falloff: f32,
    /// How high above the scene the light hangs, in world units. Only
    /// normal-mapped sprites and tiles see it: low lights graze their
    /// bumps, high lights light them flat. Default 64.
    #[field(range = 0.0..=500.0)]
    pub height: f32,
    /// Whether `Occluder`s in reach cast shadows from this light.
    /// Default false.
    pub shadows: bool,
    /// Whether it goes on by itself when it gets dark and off by day, with
    /// the game's `DayClock`. Without a clock it is on. Default false.
    pub only_at_night: bool,
}

impl Default for PointLight2D {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            intensity: 1.0,
            range: 200.0,
            falloff: 2.0,
            height: 64.0,
            shadows: false,
            only_at_night: false,
        }
    }
}

/// A cone of light from its entity's `d2::Transform` position, pointing
/// along its rotation (rotation 0 points right, along +x; positive turns
/// clockwise on screen, as sprites do). Fades like a `PointLight`.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::d2::SpotLight;
/// # fn f(ctx: &mut Ctx) {
/// let lamp = SpotLight { outer_angle: 0.4, range: 300.0, shadows: true, ..Default::default() };
/// let mut at = ponko::d2::Transform::at(vec2(100.0, 50.0));
/// at.rotation = std::f32::consts::FRAC_PI_2; // shining down
/// ctx.world.spawn((at, lamp));
/// # }
/// ```
#[repr(C)] // shared with C/C++ (`PonkoSpotLight2D`)
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct SpotLight2D {
    /// sRGB color (alpha ignored). Default white.
    pub color: Color,
    /// Brightness multiplier. Default 1.
    #[field(range = 0.0..=4.0)]
    pub intensity: f32,
    /// Reach in world units. Default 300.
    #[field(range = 0.0..=1000.0, handle = "radius")]
    pub range: f32,
    /// How fast the light fades toward `range`: 1 evenly, 2 (the default)
    /// keeps a bright core.
    #[field(range = 0.1..=4.0)]
    pub falloff: f32,
    /// How high above the scene the light hangs, in world units. Only
    /// normal-mapped sprites and tiles see it. Default 64.
    #[field(range = 0.0..=500.0)]
    pub height: f32,
    /// Half the cone's width, in radians (0 to π), as the 3D spot light's.
    /// Default π/6 (a 60° cone).
    #[field(angle, range = 0.0..=std::f32::consts::PI)]
    pub outer_angle: f32,
    /// How much of the cone's edge fades out instead of ending sharply,
    /// 0 (hard) to 1 (fades from the center line). Default 0.2.
    #[field(range = 0.0..=1.0)]
    pub softness: f32,
    /// Whether `Occluder`s in reach cast shadows. Default false.
    pub shadows: bool,
    /// Whether it goes on by itself when it gets dark and off by day, with
    /// the game's `DayClock`. Without a clock it is on. Default false.
    pub only_at_night: bool,
}

impl Default for SpotLight2D {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            intensity: 1.0,
            range: 300.0,
            falloff: 2.0,
            height: 64.0,
            outer_angle: std::f32::consts::FRAC_PI_6,
            softness: 0.2,
            shadows: false,
            only_at_night: false,
        }
    }
}

/// Light from far away falling evenly on the whole scene, such as sun- or
/// moonlight, travelling along `direction`. It needs no transform. Its
/// shadows are endless strips behind each occluder.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::d2::DirectionalLight;
/// # fn f(ctx: &mut Ctx) {
/// ctx.world.spawn((DirectionalLight {
///     color: Color::rgb(0.6, 0.7, 1.0),
///     intensity: 0.5,
///     direction: vec2(1.0, 1.0), // toward the bottom right
///     ..Default::default()
/// },));
/// # }
/// ```
#[repr(C)] // shared with C/C++ (`PonkoDirectionalLight2D`)
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct DirectionalLight2D {
    /// sRGB color (alpha ignored). Default white.
    pub color: Color,
    /// Brightness multiplier. Default 1.
    #[field(range = 0.0..=4.0)]
    pub intensity: f32,
    /// Where the light travels, in world units (any length; y is down).
    /// Default `(0, 1)`: from the top of the screen downward.
    pub direction: Vec2,
    /// The light's angle above the scene in radians, for normal maps: near
    /// 0 grazes, π/2 shines straight down at the screen. Default π/4.
    #[field(angle, range = 0.0..=std::f32::consts::FRAC_PI_2)]
    pub elevation: f32,
    /// Whether `Occluder`s cast shadows. Default false.
    pub shadows: bool,
}

impl Default for DirectionalLight2D {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            intensity: 1.0,
            direction: Vec2::Y,
            elevation: std::f32::consts::FRAC_PI_4,
            shadows: false,
        }
    }
}

/// A shape that blocks 2D light: lights with `shadows` on cast a shadow
/// behind it. Put it on an entity with a `d2::Transform` (position,
/// rotation and scale apply); it can share the entity with the sprite it
/// shades.
///
/// The shape itself stays lit: only its edges facing away from a light
/// cast, so a wall is lit on the near side and throws its shadow on the
/// far side. The walls of a tile map take a
/// `TileShadows` instead.
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::d2::Occluder;
/// let crate_box = Occluder::rect(vec2(32.0, 32.0));
/// assert_eq!(crate_box.edges().len(), 4);
/// let pillar = Occluder::circle(10.0);
/// let ramp = Occluder::polygon(&[vec2(0.0, 0.0), vec2(40.0, 20.0), vec2(0.0, 20.0)]);
/// let fence = Occluder::line(vec2(-50.0, 0.0), vec2(50.0, 0.0)); // casts on both sides
/// # let _ = (pillar, ramp, fence);
/// ```
///
/// Saved and reflected as `{"edges": [[[x, y], [x, y]], ...]}`.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(from = "OccluderEdges")]
pub struct Occluder2D {
    /// Edges in the entity's local space, each `[from, to]` with the
    /// outside on its left on screen (y down): outward normal
    /// `(d.y, -d.x)` for `d = to - from`.
    #[doc(hidden)]
    pub edges: Vec<[Vec2; 2]>,
    /// The farthest any edge point is from the local origin, worked out
    /// from the edges (never saved, so an edited occluder can't keep a
    /// stale one).
    #[serde(skip)]
    reach: f32,
}

/// What an `Occluder` loads from.
#[derive(serde::Deserialize)]
struct OccluderEdges {
    #[doc(hidden)]
    pub edges: Vec<[Vec2; 2]>,
}

impl From<OccluderEdges> for Occluder2D {
    fn from(saved: OccluderEdges) -> Self {
        Self::from_edges(saved.edges)
    }
}

impl Occluder2D {
    /// Sides of [`circle`](Self::circle)s.
    const CIRCLE_SIDES: usize = 16;

    /// A rectangle `size` wide and tall, centered on the entity.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let wall = ponko::d2::Occluder::rect(vec2(64.0, 16.0));
    /// assert_eq!(wall.edges().len(), 4);
    /// ```
    #[must_use]
    pub fn rect(size: Vec2) -> Self {
        let h = size.abs() * 0.5;
        Self::polygon(&[
            Vec2::new(-h.x, -h.y),
            Vec2::new(h.x, -h.y),
            Vec2::new(h.x, h.y),
            Vec2::new(-h.x, h.y),
        ])
    }

    /// A circle of `radius`, centered on the entity (a 16-sided polygon).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let pillar = ponko::d2::Occluder::circle(12.0);
    /// assert_eq!(pillar.edges().len(), 16);
    /// ```
    #[must_use]
    pub fn circle(radius: f32) -> Self {
        let r = radius.abs();
        let points: Vec<Vec2> = (0..Self::CIRCLE_SIDES)
            .map(|i| Vec2::from_angle(i as f32 * std::f32::consts::TAU / Self::CIRCLE_SIDES as f32) * r)
            .collect();
        Self::polygon(&points)
    }

    /// A closed polygon through `points`, relative to the entity, in either
    /// winding order. It may be concave; it must not cross itself.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let corner = [vec2(0.0, 0.0), vec2(30.0, 0.0), vec2(0.0, 30.0)];
    /// let reversed = [corner[2], corner[1], corner[0]];
    /// let a = ponko::d2::Occluder::polygon(&corner);
    /// assert_eq!(a.edges().len(), 3);
    /// // Either winding order gives edges with the outside on the same side.
    /// assert_eq!(a.edges().iter().map(|e| (e[1] - e[0]).perp_dot(vec2(1.0, 1.0))).filter(|d| *d < 0.0).count(),
    ///            ponko::d2::Occluder::polygon(&reversed).edges().iter().map(|e| (e[1] - e[0]).perp_dot(vec2(1.0, 1.0))).filter(|d| *d < 0.0).count());
    /// ```
    #[must_use]
    pub fn polygon(points: &[Vec2]) -> Self {
        let n = points.len();
        if n < 2 {
            return Self::from_edges(Vec::new());
        }
        // Positive shoelace sum: clockwise on a y-down screen, so the
        // outside is on each edge's left.
        let area: f32 = (0..n).map(|i| points[i].perp_dot(points[(i + 1) % n])).sum();
        let edges = (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                if area >= 0.0 { [a, b] } else { [b, a] }
            })
            .filter(|[a, b]| a != b)
            .collect();
        Self::from_edges(edges)
    }

    /// A thin wall from `a` to `b` (relative to the entity), casting
    /// shadows toward both sides.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let fence = ponko::d2::Occluder::line(vec2(-50.0, 0.0), vec2(50.0, 0.0));
    /// assert_eq!(fence.edges().len(), 2);
    /// ```
    #[must_use]
    pub fn line(a: Vec2, b: Vec2) -> Self {
        Self::from_edges(vec![[a, b], [b, a]])
    }

    /// The same along several points.
    #[doc(hidden)]
    pub fn path(points: &[Vec2]) -> Self {
        let sides = points.windows(2).flat_map(|p| [[p[0], p[1]], [p[1], p[0]]]);
        Self::from_edges(sides.collect())
    }

    /// The shape's edges in the entity's local space, each `[from, to]` with
    /// the outside on its left on screen (the outward normal is
    /// `(d.y, -d.x)` for `d = to - from`). An edge casts a shadow from a
    /// light behind it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let wall = ponko::d2::Occluder::rect(vec2(10.0, 4.0));
    /// for [from, to] in wall.edges() {
    ///     assert!(from.abs().cmple(vec2(5.0, 2.0)).all() && to.abs().cmple(vec2(5.0, 2.0)).all());
    /// }
    /// ```
    #[must_use]
    pub fn edges(&self) -> &[[Vec2; 2]] {
        &self.edges
    }

    fn from_edges(edges: Vec<[Vec2; 2]>) -> Self {
        let reach = Self::reach_of(&edges);
        Self { edges, reach }
    }

    fn reach_of(edges: &[[Vec2; 2]]) -> f32 {
        edges.iter().flatten().map(|p| p.length()).fold(0.0, f32::max)
    }
}

impl Occluder2D {
    /// Makes it the outline of the cells of a grid `size` big that `picked`
    /// picks by their number, row by row: one edge along every side where a
    /// picked one meets another or the grid's border, merged into long runs.
    /// `at` is where the lines between cells meet, by column and row.
    #[doc(hidden)]
    pub fn outline_cells(&mut self, size: glam::UVec2, at: impl Fn(Vec2) -> Vec2, picked: impl Fn(usize) -> bool) {
        let (w, h) = (i64::from(size.x), i64::from(size.y));
        let is = |x: i64, y: i64| x >= 0 && y >= 0 && x < w && y < h && picked((y * w + x) as usize);
        let edges = &mut self.edges;
        edges.clear();
        let at = |x: i64, y: i64| at(Vec2::new(x as f32, y as f32));
        // Horizontal sides: tops run left to right, bottoms right to left
        // (outside on the left of each edge).
        for y in 0..=h {
            let mut run: Option<(i64, bool)> = None;
            for x in 0..=w {
                // At the row boundary `y`: the cell below solid and above
                // empty is a top side; the reverse a bottom side.
                let side = if x < w {
                    match (is(x, y - 1), is(x, y)) {
                        (false, true) => Some(true),
                        (true, false) => Some(false),
                        _ => None,
                    }
                } else {
                    None
                };
                if run.map(|(_, top)| Some(top)) != Some(side) {
                    if let Some((start, top)) = run.take() {
                        let (a, b) = (at(start, y), at(x, y));
                        edges.push(if top { [a, b] } else { [b, a] });
                    }
                    run = side.map(|top| (x, top));
                }
            }
        }
        // Vertical sides: left sides run upward, right sides downward.
        for x in 0..=w {
            let mut run: Option<(i64, bool)> = None;
            for y in 0..=h {
                let side = if y < h {
                    match (is(x - 1, y), is(x, y)) {
                        (false, true) => Some(true),
                        (true, false) => Some(false),
                        _ => None,
                    }
                } else {
                    None
                };
                if run.map(|(_, left)| Some(left)) != Some(side) {
                    if let Some((start, left)) = run.take() {
                        let (a, b) = (at(x, start), at(x, y));
                        edges.push(if left { [b, a] } else { [a, b] });
                    }
                    run = side.map(|left| (y, left));
                }
            }
        }
        self.reach = Self::reach_of(edges);
    }

    /// Makes it these `edges`, each with the outside on its left.
    #[doc(hidden)]
    pub fn set_edges(&mut self, edges: impl Iterator<Item = [Vec2; 2]>) {
        self.edges.clear();
        self.edges.extend(edges);
        self.reach = Self::reach_of(&self.edges);
    }
}

/// The normal map of each texture that has one, by texture id.
#[doc(hidden)]
pub type NormalMaps = std::collections::HashMap<u32, Texture>;

/// The game's 2D lighting settings (`ctx.gfx.lights2d`).
#[derive(Default)]
#[doc(hidden)]
pub struct Lighting2D {
    #[doc(hidden)]
    pub ambient: Option<Color>,
    #[doc(hidden)]
    pub normal_maps: NormalMaps,
    /// What this frame draws, filled just before it is drawn.
    #[doc(hidden)]
    pub frame: LightFrame2D,
}

/// One light as the light pass reads it (an instance): four `vec4`s.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[doc(hidden)]
pub struct LightInstance {
    /// Position (world), radius (0: directional) and height (normal maps).
    pub place: [f32; 4],
    /// Linear color × intensity × ½ (the light map holds half), and falloff.
    pub color: [f32; 4],
    /// Unit direction (spot, directional) and the cone's cosines: outer
    /// edge, inner edge (-2 and -1 for no cone).
    pub cone: [f32; 4],
    /// Directional only: the unit light vector toward the light, `xyz`.
    pub toward: [f32; 4],
}

/// What 2D lighting draws this frame, gathered from the world.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct LightFrame2D {
    /// Lighting is on: there are 2D lights or an ambient light.
    pub on: bool,
    /// The ambient light, linear and halved, as the light map is cleared.
    pub ambient: [f32; 4],
    /// The lights in view: `free` without shadows first, then those with.
    pub lights: Vec<LightInstance>,
    /// How many of `lights` come first and cast no shadows.
    pub free: u32,
    /// For each shadowed light (`lights[free + i]`), its shadow volumes'
    /// triangles in `vertices`.
    pub shadows: Vec<std::ops::Range<u32>>,
    /// Shadow volume triangles, world units.
    pub vertices: Vec<[f32; 2]>,
    /// Scratch: occluder edges in world space, and the shadowed lights
    /// before they go after the free ones.
    #[doc(hidden)]
    pub edges: Vec<[Vec2; 2]>,
    #[doc(hidden)]
    pub shadowed: Vec<LightInstance>,
    casting: Vec<LightInstance>,
    /// Scratch: the world rectangle each camera sees.
    views: Vec<Rect>,
}

/// How far point and spot light shadows reach, in radii: the volume's far
/// side is two corners out at this distance, so it stays outside the light.
const SHADOW_REACH: f32 = 2.0;
/// How far directional shadows reach, in world units: past any screen.
const ENDLESS: f32 = 1.0e6;

fn linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `color` in linear light × `scale`, as the light map adds it.
fn light_color(color: Color, scale: f32) -> [f32; 3] {
    [linear(color.r), linear(color.g), linear(color.b)].map(|c| c * scale)
}

/// Whether the circle at `center` of `radius` overlaps `view`.
fn circle_in(view: Rect, center: Vec2, radius: f32) -> bool {
    let nearest = center.clamp(view.min, view.max);
    nearest.distance_squared(center) <= radius * radius
}

/// Whether the circle at `center` of `radius` overlaps any of `views`.
fn circle_in_any(views: &[Rect], center: Vec2, radius: f32) -> bool {
    views.iter().any(|&v| circle_in(v, center, radius))
}

/// The distance from `p` to the segment `a`-`b`.
fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

impl LightFrame2D {
    /// Gathers this frame's lights in `views` (each camera's world
    /// rectangle: one for one camera, more for split screen) and their
    /// shadows from `world`, with `ambient` (sRGB). The lights and shadow
    /// volumes are in world units, so every camera draws the same ones.
    /// Reuses its buffers: steady frames don't allocate. Off, and nearly
    /// free, when the world has no 2D lights and there is no ambient light.
    /// Lights for the night shine `dark` times as bright. `maps` hands over
    /// what tile maps cast.
    #[doc(hidden)]
    pub fn collect(
        &mut self,
        world: &mut World,
        views: impl IntoIterator<Item = Rect>,
        ambient: Option<Color>,
        dark: f32,
        maps: MapShadows,
    ) {
        self.views.clear();
        self.views.extend(views);
        self.lights.clear();
        self.shadows.clear();
        self.vertices.clear();
        self.edges.clear();
        self.shadowed.clear();
        self.free = 0;
        let any = world.query::<(&Transform2D, &PointLight2D)>().filter::<Shown>().count()
            + world.query::<(&Transform2D, &SpotLight2D)>().filter::<Shown>().count()
            + world.query::<&DirectionalLight2D>().filter::<Shown>().count();
        self.on = any > 0 || ambient.is_some();
        if !self.on {
            return;
        }
        // The first light makes its place brighter and nothing darker.
        let a = light_color(ambient.unwrap_or(Color::WHITE), 0.5);
        self.ambient = [a[0], a[1], a[2], 1.0];
        let (lights, shadowed, view) = (&mut self.lights, &mut self.shadowed, &self.views[..]);
        // Those of the night go with it.
        let shining = |intensity: f32, night: bool| if night { intensity * dark } else { intensity };
        let mut push = |light: LightInstance, shadows: bool| {
            if shadows {
                shadowed.push(light)
            } else {
                lights.push(light)
            }
        };
        world
            .query::<(&Transform2D, &PointLight2D)>()
            .filter::<Shown>()
            .for_each(|(t, l)| {
                let intensity = shining(l.intensity, l.only_at_night);
                if !(intensity > 0.0 && l.range > 0.0 && circle_in_any(view, t.position, l.range)) {
                    return;
                }
                let c = light_color(l.color, intensity * 0.5);
                push(
                    LightInstance {
                        place: [t.position.x, t.position.y, l.range, l.height.max(0.0)],
                        color: [c[0], c[1], c[2], l.falloff.max(0.0)],
                        cone: [1.0, 0.0, -2.0, -1.0],
                        toward: [0.0; 4],
                    },
                    l.shadows,
                );
            });
        world
            .query::<(&Transform2D, &SpotLight2D)>()
            .filter::<Shown>()
            .for_each(|(t, l)| {
                let intensity = shining(l.intensity, l.only_at_night);
                if !(intensity > 0.0
                    && l.range > 0.0
                    && l.outer_angle > 0.0
                    && circle_in_any(view, t.position, l.range))
                {
                    return;
                }
                let c = light_color(l.color, intensity * 0.5);
                let dir = Vec2::from_angle(t.rotation);
                let outer = l.outer_angle.min(std::f32::consts::PI);
                let inner = outer * (1.0 - l.softness.clamp(0.0, 1.0));
                // A hard edge still needs the inner cosine above the outer.
                let (cos_outer, cos_inner) = (outer.cos(), inner.cos().max(outer.cos() + 1e-4));
                push(
                    LightInstance {
                        place: [t.position.x, t.position.y, l.range, l.height.max(0.0)],
                        color: [c[0], c[1], c[2], l.falloff.max(0.0)],
                        cone: [dir.x, dir.y, cos_outer, cos_inner],
                        toward: [0.0; 4],
                    },
                    l.shadows,
                );
            });
        world.query::<&DirectionalLight2D>().filter::<Shown>().for_each(|l| {
            let Some(dir) = l.direction.try_normalize() else {
                return;
            };
            if l.intensity <= 0.0 {
                return;
            }
            let c = light_color(l.color, l.intensity * 0.5);
            let (sin, cos) = l.elevation.clamp(0.0, std::f32::consts::FRAC_PI_2).sin_cos();
            let toward = (-dir * cos).extend(sin);
            push(
                LightInstance {
                    place: [0.0, 0.0, 0.0, 0.0],
                    color: [c[0], c[1], c[2], 0.0],
                    cone: [dir.x, dir.y, -2.0, -1.0],
                    toward: [toward.x, toward.y, toward.z, 0.0],
                },
                l.shadows,
            );
        });
        if !self.shadowed.is_empty() {
            self.collect_edges(world, maps);
            self.build_shadows();
        }
        self.free = self.lights.len() as u32 - self.shadows.len() as u32;
    }

    /// The world-space edges of every occluder a shadowed light can reach.
    fn collect_edges(&mut self, world: &mut World, maps: MapShadows) {
        let directional = self.shadowed.iter().any(|l| l.place[2] == 0.0);
        let (shadowed, views) = (&self.shadowed, &self.views);
        let edges = &mut self.edges;
        let mut gather = |t: &Transform2D, o: &Occluder2D| {
            let scale = t.scale;
            let reach = o.reach * scale.abs().max_element();
            let near = |l: &LightInstance| {
                let at = Vec2::new(l.place[0], l.place[1]);
                l.place[2] == 0.0 || at.distance(t.position) <= l.place[2] + reach
            };
            // Directional shadows reach the view from anywhere; others
            // only from occluders within a shadowed light's reach.
            let wanted = if directional {
                shadowed.iter().any(near) || views.iter().any(|&v| circle_in(grow(v, ENDLESS), t.position, reach))
            } else {
                shadowed.iter().any(near)
            };
            if !wanted {
                return;
            }
            let (sin, cos) = t.rotation.sin_cos();
            let place = |p: Vec2| {
                let p = p * scale;
                t.position + Vec2::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos)
            };
            // A mirror (one negative scale) turns the outside to the
            // right: swap the ends back.
            let mirrored = scale.x * scale.y < 0.0;
            edges.extend(o.edges.iter().map(|&[a, b]| {
                let (a, b) = (place(a), place(b));
                if mirrored { [b, a] } else { [a, b] }
            }));
        };
        world
            .query::<(&Transform2D, &Occluder2D)>()
            .filter::<Shown>()
            .for_each(|(t, o)| gather(t, o));
        // Maps are neither turned nor scaled.
        maps(world, &mut |at, around| gather(&Transform2D::at(at), around));
    }

    /// Each shadowed light's volumes, from the edges facing away from it.
    /// A light none of whose edges cast joins the free lights.
    fn build_shadows(&mut self) {
        let Self {
            lights,
            shadows,
            vertices,
            edges,
            shadowed,
            casting,
            ..
        } = self;
        casting.clear();
        for &light in shadowed.iter() {
            let start = vertices.len() as u32;
            let radius = light.place[2];
            if radius == 0.0 {
                let dir = Vec2::new(light.cone[0], light.cone[1]);
                let far = dir * ENDLESS;
                for &[a, b] in edges.iter() {
                    let d = b - a;
                    // Outward normal (d.y, -d.x) along the light: lit from inside.
                    if Vec2::new(d.y, -d.x).dot(dir) <= 0.0 {
                        continue;
                    }
                    vertices.extend([a, b, b + far, a, b + far, a + far].map(|p| p.to_array()));
                }
            } else {
                let at = Vec2::new(light.place[0], light.place[1]);
                let reach = radius * SHADOW_REACH;
                for &[a, b] in edges.iter() {
                    let d = b - a;
                    if Vec2::new(d.y, -d.x).dot(a - at) <= 0.0 || segment_distance(at, a, b) >= radius {
                        continue;
                    }
                    let (Some(da), Some(db)) = ((a - at).try_normalize(), (b - at).try_normalize()) else {
                        continue;
                    };
                    let mid = (da + db).try_normalize().unwrap_or(Vec2::new(da.y, -da.x));
                    let (fa, fb, fm) = (at + da * reach, at + db * reach, at + mid * reach);
                    vertices.extend([a, b, fb, a, fb, fm, a, fm, fa].map(|p| p.to_array()));
                }
            }
            let end = vertices.len() as u32;
            if end == start {
                lights.push(light);
            } else {
                casting.push(light);
                shadows.push(start..end);
            }
        }
        lights.extend_from_slice(casting);
    }
}

/// `r` grown by `by` on every side.
fn grow(r: Rect, by: f32) -> Rect {
    Rect {
        min: r.min - Vec2::splat(by),
        max: r.max + Vec2::splat(by),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_occluder_works_out_its_own_reach() {
        let wall = Occluder2D::line(Vec2::new(-30.0, 40.0), Vec2::new(30.0, 40.0));
        let json = serde_json::to_value(&wall).unwrap();
        assert!(json.get("reach").is_none(), "derived, never saved: {json}");
        assert_eq!(serde_json::from_value::<Occluder2D>(json).unwrap(), wall);
        // An edited edge list gets a fresh reach, so its shadows aren't culled.
        let edited = serde_json::json!({"edges": [[[0.0, 0.0], [300.0, 400.0]]]});
        let far = serde_json::from_value::<Occluder2D>(edited).unwrap();
        assert_eq!(far.reach, 500.0);
    }
}
