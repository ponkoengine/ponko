//! Rain and snow round the camera ([`Precipitation`]), and what they leave
//! behind ([`Weather`]).
//!
//! The CPU half: the settings, the weather they make over time (advanced
//! once a frame with the particles, `Ctx::update_particles`) and what the
//! renderer reads each frame ([`PrecipitationDraw`]). The GPU half is
//! `render/precipitation.rs` and `precipitation.wgsl`: one instanced draw
//! whose particles are placed by the vertex shader, so nothing is simulated
//! or uploaded per particle.
//!
//! Each particle has a fixed place in a field of falling particles that
//! fills all of space: a box of `2 * radius` repeated without end, moving
//! with the fall and the wind. The particles drawn are the ones in the box
//! of that size centred on the camera, so a particle that leaves the box on
//! one side is the same field's particle coming in on the other. The field
//! is fixed to the world, not to the camera: turning or moving the camera,
//! however fast, shows the same particles from somewhere else, and a cut to
//! anywhere shows a full volume at once. The camera's place in the field
//! and the field's travel are worked out in `f64` and wrapped to the box on
//! the CPU, so the GPU only sees numbers smaller than the box, however far
//! from the origin the camera is.

use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};

use crate::color::Color;

/// What falls: rain, drawn as thin streaks along its motion, which makes the
/// ground wet ([`Weather::wetness`]), or snow, drawn as soft round flakes,
/// which settles ([`Weather::snow_cover`]).
///
/// ```
/// use ponko::render::{Precipitation, PrecipitationKind};
/// assert_eq!(Precipitation::snow().kind, PrecipitationKind::Snow);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PrecipitationKind {
    /// Streaks stretched along their motion; builds up [`Weather::wetness`].
    #[default]
    Rain,
    /// Round flakes that sway as they fall; builds up [`Weather::snow_cover`].
    Snow,
}

/// Rain or snow falling round the camera, set as
/// [`SceneSettings::precipitation`](crate::render::SceneSettings::precipitation)
/// (`ctx.scene3d.precipitation`).
///
/// The particles fill a box of `2 * radius` centred on the camera, fixed to
/// the world rather than to the camera (it is the camera's view into a field
/// of particles that fills all of space), so they stay continuous while the
/// camera moves, turns or jumps, and the cost depends only on
/// [`count`](Self::count) and [`intensity`](Self::intensity), never on the
/// size of the world. They are lit by the sun (with its shadows and the sky
/// kit's cloud shadows) and the sky, at day and at night, and fogged like the
/// scene. An optional [`cover`](Self::cover) keeps them out from under roofs
/// and below water.
///
/// [`intensity`](Self::intensity) is the one to drive at run time: the
/// drawn intensity ([`Weather::intensity`]) follows it over
/// [`fade`](Self::fade) seconds, particles fading in and out one by one.
/// To end a shower gradually, set `intensity` to 0 and keep the descriptor;
/// `None` stops drawing at once and leaves [`Weather`] as it is.
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::render::Precipitation;
/// # fn f(ctx: &mut Ctx) {
/// ctx.scene3d.precipitation = Some(Precipitation::rain().with_intensity(0.6).with_wind(vec2(4.0, 1.0)));
/// // Later: the rain eases off over its fade time, and the ground dries.
/// if let Some(rain) = &mut ctx.scene3d.precipitation {
///     rain.intensity = 0.0;
/// }
/// let wet = ctx.scene3d.weather.wetness; // 0 to 1, for a game's own effects
/// # let _ = wet;
/// # }
/// ```
///
/// # Defaults and cost
///
/// [`Default`] is [`Precipitation::rain`]. Nothing is made or drawn while
/// [`SceneSettings::precipitation`](crate::render::SceneSettings::precipitation)
/// is `None` or the drawn intensity is 0. Otherwise it is one instanced draw
/// per view of `ceil(intensity * count)` quads (fewer from high up, see
/// [`height_fade`](Self::height_fade)) in the see-through pass, placed, lit
/// and fogged in the vertex shader: no per-particle CPU work, upload or sort,
/// and no allocation per frame. A cover map is uploaded once when it changes
/// (4 bytes a cell).
///
/// # Views
///
/// Every view draws its own, round its own camera: the main view, each
/// window view ([`SceneSettings::views`](crate::render::SceneSettings::views))
/// and each target camera, so a picture-in-picture view or a screenshot
/// camera somewhere else sees the weather where it is. A target camera
/// without particles ([`TargetCamera::with_particles`](crate::render::TargetCamera::with_particles)),
/// a reflection probe's capture and an item icon draw none. The weather's
/// state ([`Weather`]) is one for the scene.
///
/// New fields may be added in any release: start from a preset or
/// [`Default`] and use the `with_*` methods, or set the public fields of a
/// `mut` value. Non-finite numbers count as the default's, and negative
/// sizes, speeds and times as 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Precipitation {
    /// Rain or snow: how particles are drawn, and which of
    /// [`Weather::wetness`] and [`Weather::snow_cover`] builds up.
    pub kind: PrecipitationKind,
    /// How hard it falls, 0 (nothing) to 1 (all of [`count`](Self::count)).
    /// The drawn intensity follows a change over [`fade`](Self::fade).
    pub intensity: f32,
    /// Seconds the drawn intensity takes to go from 0 to 1 (or back) after
    /// [`intensity`](Self::intensity) changes; 0 follows at once.
    pub fade: f32,
    /// The wind across the ground, in metres per second along x and z: the
    /// particles drift with it, and rain streaks slant.
    pub wind: Vec2,
    /// How fast the particles fall, in metres per second.
    pub fall_speed: f32,
    /// A particle's width and length (along its motion), in metres. A
    /// particle narrower than a pixel is drawn a pixel wide and fainter, so
    /// distant rain doesn't shimmer.
    pub size: Vec2,
    /// The particles' colour and opacity (sRGB), lit by the sun and the sky.
    pub color: Color,
    /// How far each particle sways from side to side as it falls, in
    /// metres (snow drifting down); 0 falls straight.
    pub sway: f32,
    /// How many particles fill the box at intensity 1.
    pub count: u32,
    /// Half the box's side, in metres: particles are drawn this far round
    /// the camera, thinning out towards the edge.
    pub radius: f32,
    /// The height (world y, in the game's coordinates) nothing falls from
    /// above: a cloud base, or the top of a valley's fog. Infinite (the
    /// default) falls from everywhere above. It moves with the origin
    /// (`origin::shift`).
    pub top: f32,
    /// Seconds of falling at intensity 1 that take [`Weather::wetness`]
    /// (rain) or [`Weather::snow_cover`] (snow) from 0 to 1.
    pub build_up: f32,
    /// Seconds without it that take that value from 1 back to 0 (drying,
    /// melting).
    pub dry_up: f32,
    /// Where something overhead keeps the particles off: under a roof or a
    /// bridge, or below the water's surface. `None` (the default) falls
    /// everywhere.
    pub cover: Option<PrecipitationCover>,
    /// How hard it falls from place to place: a grid of amounts over the
    /// ground, each scaling [`intensity`](Self::intensity) there, so one
    /// valley is in a downpour while the next is dry and a front moves in
    /// as the game changes the amounts. Particles thin out smoothly between
    /// the grid's points, and the same amounts scale the surfaces'
    /// [`weathering`](crate::render::MaterialDesc::weathering) and
    /// `ponko_weather_at` in material shaders. `None` (the default): the
    /// same everywhere.
    pub map: Option<PrecipitationMap>,
    /// The height of the ground under the camera (world y, in the game's
    /// coordinates), which [`height_fade`](Self::height_fade) is measured
    /// from. 0 by default; a game over hills sets it from its terrain each
    /// frame. It moves with the origin
    /// (`origin::shift`).
    pub ground: f32,
    /// The camera's heights above [`ground`](Self::ground), in metres, over
    /// which the drops round the camera thin out to none (from `x` to `y`)
    /// and the distant layer comes in: a camera kilometres up sees the rain
    /// below it as faint long streaks and the snow as a haze, not drops
    /// round itself. Default 30 to 150.
    pub height_fade: Vec2,
    /// Half the side of the distant layer's box, in metres: a quarter of
    /// [`count`](Self::count) particles, as many times larger as this is
    /// [`radius`](Self::radius), drawn round a camera above
    /// [`height_fade`](Self::height_fade)`.x`, from the ground up. 1,500 by
    /// default; at most `radius` (0, say) draws no distant layer.
    pub distant_radius: f32,
}

impl Default for Precipitation {
    fn default() -> Self {
        Self::rain()
    }
}

impl Precipitation {
    /// Steady rain at full intensity: 16,000 thin streaks falling at 9 m/s
    /// in a box 36 m across; the ground is wet after two minutes of it and
    /// dry ten minutes after it stops.
    ///
    /// ```
    /// let rain = ponko::render::Precipitation::rain().with_intensity(0.3);
    /// assert_eq!(rain.intensity, 0.3);
    /// ```
    #[must_use]
    pub fn rain() -> Self {
        Self {
            kind: PrecipitationKind::Rain,
            intensity: 1.0,
            fade: 4.0,
            wind: Vec2::ZERO,
            fall_speed: 9.0,
            size: Vec2::new(0.01, 0.4),
            color: Color::rgba(0.72, 0.76, 0.84, 0.32),
            sway: 0.0,
            count: 16_000,
            radius: 18.0,
            top: f32::INFINITY,
            build_up: 120.0,
            dry_up: 600.0,
            cover: None,
            map: None,
            ground: 0.0,
            height_fade: Vec2::new(30.0, 150.0),
            distant_radius: 1500.0,
        }
    }

    /// Snowfall at full intensity: 12,000 flakes 3.5 cm across drifting
    /// down at 1.2 m/s and swaying, in a box 32 m across; it covers the
    /// ground in ten minutes and melts over half an hour.
    ///
    /// ```
    /// let snow = ponko::render::Precipitation::snow();
    /// assert!(snow.fall_speed < ponko::render::Precipitation::rain().fall_speed);
    /// ```
    #[must_use]
    pub fn snow() -> Self {
        Self {
            kind: PrecipitationKind::Snow,
            intensity: 1.0,
            fade: 6.0,
            wind: Vec2::ZERO,
            fall_speed: 1.2,
            size: Vec2::splat(0.035),
            color: Color::rgba(1.0, 1.0, 1.0, 0.9),
            sway: 0.35,
            count: 12_000,
            radius: 16.0,
            top: f32::INFINITY,
            build_up: 600.0,
            dry_up: 1800.0,
            cover: None,
            map: None,
            ground: 0.0,
            height_fade: Vec2::new(30.0, 150.0),
            distant_radius: 1500.0,
        }
    }

    with_fields! {
        /// Sets [`kind`](Self::kind).
        kind: PrecipitationKind => with_kind;
        /// Sets [`intensity`](Self::intensity), 0 to 1.
        intensity: f32 => with_intensity;
        /// Sets [`fade`](Self::fade), in seconds.
        fade: f32 => with_fade;
        /// Sets [`wind`](Self::wind), in metres per second along x and z.
        wind: Vec2 => with_wind;
        /// Sets [`fall_speed`](Self::fall_speed), in metres per second.
        fall_speed: f32 => with_fall_speed;
        /// Sets [`size`](Self::size): width and length in metres.
        size: Vec2 => with_size;
        /// Sets [`color`](Self::color).
        color: Color => with_color;
        /// Sets [`sway`](Self::sway), in metres.
        sway: f32 => with_sway;
        /// Sets [`count`](Self::count), the particles at intensity 1.
        count: u32 => with_count;
        /// Sets [`radius`](Self::radius), half the box's side in metres.
        radius: f32 => with_radius;
        /// Sets [`top`](Self::top), the height nothing falls from above.
        top: f32 => with_top;
        /// Sets [`build_up`](Self::build_up), in seconds.
        build_up: f32 => with_build_up;
        /// Sets [`dry_up`](Self::dry_up), in seconds.
        dry_up: f32 => with_dry_up;
        /// Sets [`cover`](Self::cover).
        cover: Option<PrecipitationCover> => with_cover;
        /// Sets [`map`](Self::map).
        map: Option<PrecipitationMap> => with_map;
        /// Sets [`ground`](Self::ground), the height the camera's is measured from.
        ground: f32 => with_ground;
        /// Sets [`height_fade`](Self::height_fade), in metres above the ground.
        height_fade: Vec2 => with_height_fade;
        /// Sets [`distant_radius`](Self::distant_radius), in metres (0: no distant layer).
        distant_radius: f32 => with_distant_radius;
    }

    /// Moves [`top`](Self::top) and the [`cover`](Self::cover) with an
    /// origin shift of `delta`.
    #[doc(hidden)]
    pub fn shift_origin(&mut self, delta: Vec3) {
        self.top -= delta.y;
        self.ground -= delta.y;
        if let Some(c) = &mut self.cover {
            c.corner -= Vec2::new(delta.x, delta.z);
            c.base -= delta.y;
        }
        if let Some(m) = &mut self.map {
            m.corner -= Vec2::new(delta.x, delta.z);
        }
    }

    /// The same, with every number made usable (see the type's docs).
    fn sanitized(&self) -> Self {
        let base = match self.kind {
            PrecipitationKind::Snow => Self::snow(),
            _ => Self::rain(),
        };
        let pick = |v: f32, d: f32| if v.is_finite() { v.max(0.0) } else { d };
        let size = |v: f32, d: f32| if v.is_finite() { v.max(0.0) } else { d };
        Self {
            kind: self.kind,
            intensity: if self.intensity.is_finite() {
                self.intensity.clamp(0.0, 1.0)
            } else {
                0.0
            },
            fade: pick(self.fade, base.fade),
            wind: if self.wind.is_finite() { self.wind } else { Vec2::ZERO },
            fall_speed: pick(self.fall_speed, base.fall_speed),
            size: Vec2::new(size(self.size.x, base.size.x), size(self.size.y, base.size.y)),
            color: self.color,
            sway: pick(self.sway, base.sway),
            count: self.count.min(MAX_COUNT),
            radius: if self.radius.is_finite() && self.radius > 0.0 {
                self.radius.max(MIN_RADIUS)
            } else {
                base.radius
            },
            top: if self.top.is_nan() { f32::INFINITY } else { self.top },
            build_up: pick(self.build_up, base.build_up),
            dry_up: pick(self.dry_up, base.dry_up),
            cover: None,
            map: None,
            ground: if self.ground.is_finite() { self.ground } else { 0.0 },
            height_fade: if self.height_fade.is_finite() {
                let low = self.height_fade.min_element().max(0.0);
                Vec2::new(low, self.height_fade.max_element().max(low + 1e-3))
            } else {
                base.height_fade
            },
            distant_radius: pick(self.distant_radius, base.distant_radius),
        }
    }
}

/// The most particles drawn: a million, past which a box this side of the
/// camera is better filled with fog.
pub const MAX_PRECIPITATION_COUNT: u32 = 1 << 20;
const MAX_COUNT: u32 = MAX_PRECIPITATION_COUNT;
/// The smallest box: half a metre each way.
const MIN_RADIUS: f32 = 0.5;

/// Where something overhead keeps rain and snow off: a grid of heights
/// over the ground, seen from above, and a particle below the height of the
/// cell it is in isn't drawn. Put a roof's or a bridge's underside height
/// in the cells under it (particles fall on the roof and stop there), and
/// the water's surface in the cells of a lake (none fall below it). A cell
/// with nothing overhead holds `f32::NEG_INFINITY` (or anything below the
/// ground). Outside the grid nothing is covered.
///
/// The heights are shared (an `Arc`): a game that builds its grid once and
/// moves it with the camera by changing [`corner`](Self::corner) copies no
/// heights, and the renderer uploads them again only when they are another
/// grid. Like everything else in the game's coordinates the grid moves
/// with the origin (`origin::shift` moves `corner`
/// and `base`).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::render::{Precipitation, PrecipitationCover};
/// // A 2 x 2 m roof 3 m up at the centre of a 4 x 4 m grid of 1 m cells.
/// let none = f32::NEG_INFINITY;
/// let heights = vec![
///     none, none, none, none,
///     none, 3.0, 3.0, none,
///     none, 3.0, 3.0, none,
///     none, none, none, none,
/// ];
/// let cover = PrecipitationCover::new(vec2(-2.0, -2.0), 1.0, 4, heights);
/// assert_eq!(cover.height_at(vec2(0.5, 0.5)), Some(3.0));
/// assert_eq!(cover.height_at(vec2(1.5, 1.5)), Some(f32::NEG_INFINITY));
/// assert_eq!(cover.height_at(vec2(9.0, 0.0)), None);
/// let rain = Precipitation::rain().with_cover(cover);
/// # let _ = rain;
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PrecipitationCover {
    /// The grid's corner with the smallest x and z, in the game's coordinates.
    pub corner: Vec2,
    /// The side of one cell, in metres.
    pub cell: f32,
    /// Cells along x; the rows (along z) are `heights.len() / columns`.
    pub columns: u32,
    /// Added to every height: moving the grid up or down (the origin's
    /// shifts do) without touching the heights. 0 by default.
    pub base: f32,
    /// One height per cell, row by row from the corner: x first, then z.
    pub heights: Arc<[f32]>,
}

impl PrecipitationCover {
    /// A grid from `corner` of square cells `cell` metres wide, `columns`
    /// along x, with `heights` row by row (x first).
    ///
    /// # Panics
    ///
    /// When `columns` is 0, the heights don't fill whole rows, or `cell`
    /// isn't a positive number: they would cover nothing anyone meant.
    ///
    /// ```should_panic
    /// let _ = ponko::render::PrecipitationCover::new(ponko::prelude::Vec2::ZERO, 1.0, 3, vec![0.0; 4]);
    /// ```
    #[must_use]
    #[track_caller]
    pub fn new(corner: Vec2, cell: f32, columns: u32, heights: impl Into<Arc<[f32]>>) -> Self {
        let heights = heights.into();
        assert!(
            columns > 0 && !heights.is_empty() && heights.len() % columns as usize == 0,
            "PrecipitationCover::new: {} heights don't make whole rows of {columns} columns; give columns * rows heights, row by row",
            heights.len()
        );
        assert!(
            cell.is_finite() && cell > 0.0,
            "PrecipitationCover::new: cell must be a positive number of metres, not {cell}"
        );
        Self {
            corner,
            cell,
            columns,
            base: 0.0,
            heights,
        }
    }

    /// Sets [`base`](Self::base).
    #[must_use]
    pub fn with_base(mut self, base: f32) -> Self {
        self.base = base;
        self
    }

    /// Rows along z.
    #[must_use]
    pub fn rows(&self) -> u32 {
        (self.heights.len() / self.columns.max(1) as usize) as u32
    }

    /// The covering height over `xz` (with [`base`](Self::base) added), or
    /// `None` outside the grid: what the shader compares a particle's
    /// height with.
    #[must_use]
    pub fn height_at(&self, xz: Vec2) -> Option<f32> {
        let cell = ((xz - self.corner) / self.cell).floor();
        let (columns, rows) = (self.columns as f32, self.rows() as f32);
        if !(cell.x >= 0.0 && cell.y >= 0.0 && cell.x < columns && cell.y < rows) {
            return None;
        }
        let i = cell.y as usize * self.columns as usize + cell.x as usize;
        self.heights.get(i).map(|h| h + self.base)
    }

    /// Whether the grid can be drawn with: a positive cell, whole rows.
    fn usable(&self) -> bool {
        self.columns > 0
            && !self.heights.is_empty()
            && self.heights.len().is_multiple_of(self.columns as usize)
            && self.cell.is_finite()
            && self.cell > 0.0
            && self.corner.is_finite()
            && self.base.is_finite()
    }
}

/// The grid one view's surfaces are dry and free of snow under.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
#[doc(hidden)]
pub struct Shelter {
    pub cover: PrecipitationCover,
    /// Whether the game made it. The engine's own goes along with the
    /// camera, so it ends softly.
    pub by_hand: bool,
}

#[cfg_attr(not(feature = "window"), allow(dead_code))]
impl Shelter {
    /// The game's own cover, or the one of `found` nearest to `camera`;
    /// `None` while nothing falls or lies.
    #[doc(hidden)]
    pub fn around(
        p: Option<&Precipitation>,
        found: &[PrecipitationCover],
        weather: &Weather,
        camera: Vec3,
    ) -> Option<Self> {
        if weather.shader_values() == [0.0; 4] {
            return None;
        }
        let own = p.and_then(|p| p.cover.as_ref());
        let cover = own.or_else(|| nearest(found, Vec2::new(camera.x, camera.z)))?;
        cover.usable().then(|| Self {
            cover: cover.clone(),
            by_hand: own.is_some(),
        })
    }
}

/// Of the grids the engine found, the one found around `camera`.
fn nearest(found: &[PrecipitationCover], camera: Vec2) -> Option<&PrecipitationCover> {
    let off = |c: &PrecipitationCover| {
        let size = Vec2::new(c.columns as f32, c.rows() as f32) * c.cell;
        (c.corner + size * 0.5).distance_squared(camera)
    };
    found.iter().min_by(|a, b| off(a).total_cmp(&off(b)))
}

/// How hard rain or snow falls from place to place
/// ([`Precipitation::map`]): amounts from 0 (none) to 1 (the full
/// [`intensity`](Precipitation::intensity)) at points `spacing` metres apart
/// across the ground, blended smoothly between them. Where the amount is
/// lower, fewer particles fall (each fades out at its own amount, so a
/// camera moving across a front sees the rain thin out, not dim), and
/// surfaces with [`weathering`](crate::render::MaterialDesc::weathering)
/// get as much less of [`Weather::wetness`] and [`Weather::snow_cover`].
///
/// Each view draws with the 16 x 16 points nearest its camera (it reads
/// them from its frame uniform, so they cost no texture); past those the
/// nearest of them carries on, as past the grid's edge. A spacing of a few
/// hundred metres covers what a camera sees of weather; a game with a
/// larger map moves nothing: the window follows each camera. The amounts
/// are shared (an `Arc`), and `origin::shift`
/// moves [`corner`](Self::corner).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::render::{Precipitation, PrecipitationMap};
/// // Rain to the west, dry to the east, points 500 m apart.
/// let map = PrecipitationMap::new(vec2(-1000.0, -1000.0), 500.0, 5, vec![
///     1.0, 1.0, 0.5, 0.0, 0.0,
///     1.0, 1.0, 0.5, 0.0, 0.0,
///     1.0, 1.0, 0.5, 0.0, 0.0,
///     1.0, 1.0, 0.5, 0.0, 0.0,
///     1.0, 1.0, 0.5, 0.0, 0.0,
/// ]);
/// assert_eq!(map.amount_at(vec2(-1000.0, 0.0)), 1.0);
/// assert_eq!(map.amount_at(vec2(250.0, 0.0)), 0.25);
/// assert_eq!(map.amount_at(vec2(9000.0, 0.0)), 0.0); // past the edge: the edge's
/// let rain = Precipitation::rain().with_map(map);
/// # let _ = rain;
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PrecipitationMap {
    /// The first point (smallest x and z), in the game's coordinates.
    pub corner: Vec2,
    /// The distance between neighbouring points, in metres.
    pub spacing: f32,
    /// Points along x; the rows (along z) are `amounts.len() / columns`.
    pub columns: u32,
    /// One amount per point, 0 to 1, row by row from the corner: x first,
    /// then z. A number outside 0 to 1 is clamped, and one that isn't a
    /// number counts as 0.
    pub amounts: Arc<[f32]>,
}

impl PrecipitationMap {
    /// A map from `corner` of points `spacing` metres apart, `columns`
    /// along x, with `amounts` row by row (x first).
    ///
    /// # Panics
    ///
    /// When `columns` is 0, the amounts don't fill whole rows, or `spacing`
    /// isn't a positive number.
    ///
    /// ```should_panic
    /// let _ = ponko::render::PrecipitationMap::new(ponko::prelude::Vec2::ZERO, 100.0, 3, vec![1.0; 4]);
    /// ```
    #[must_use]
    #[track_caller]
    pub fn new(corner: Vec2, spacing: f32, columns: u32, amounts: impl Into<Arc<[f32]>>) -> Self {
        let amounts = amounts.into();
        assert!(
            columns > 0 && !amounts.is_empty() && amounts.len() % columns as usize == 0,
            "PrecipitationMap::new: {} amounts don't make whole rows of {columns} columns; give columns * rows amounts, row by row",
            amounts.len()
        );
        assert!(
            spacing.is_finite() && spacing > 0.0,
            "PrecipitationMap::new: spacing must be a positive number of metres, not {spacing}"
        );
        Self {
            corner,
            spacing,
            columns,
            amounts,
        }
    }

    /// Rows along z.
    #[must_use]
    pub fn rows(&self) -> u32 {
        (self.amounts.len() / self.columns.max(1) as usize) as u32
    }

    /// The amount at `xz`, blended between the four points round it, as
    /// the shaders blend it (past the edge, the edge's). 1 for a map that
    /// can't be used.
    #[must_use]
    pub fn amount_at(&self, xz: Vec2) -> f32 {
        if !self.usable() {
            return 1.0;
        }
        let size = Vec2::new(self.columns as f32, self.rows() as f32);
        let p = ((xz - self.corner) / self.spacing).clamp(Vec2::ZERO, size - 1.0);
        let i = p.floor().min((size - 2.0).max(Vec2::ZERO));
        let f = p - i;
        let at = |x: f32, y: f32| {
            let x = (i.x + x).min(size.x - 1.0) as usize;
            let y = (i.y + y).min(size.y - 1.0) as usize;
            amount(self.amounts[y * self.columns as usize + x])
        };
        let (a, b, c, d) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0));
        let top = a + (b - a) * f.x;
        let bottom = c + (d - c) * f.x;
        top + (bottom - top) * f.y
    }

    /// Whether the map can be drawn with: a positive spacing, whole rows.
    fn usable(&self) -> bool {
        self.columns > 0
            && !self.amounts.is_empty()
            && self.amounts.len().is_multiple_of(self.columns as usize)
            && self.spacing.is_finite()
            && self.spacing > 0.0
            && self.corner.is_finite()
    }
}

/// An amount as drawn: 0 to 1, 0 for what isn't a number.
fn amount(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// Points along each side of the part of a [`PrecipitationMap`] a view
/// draws with.
pub(crate) const MAP_WINDOW: usize = 16;

/// The part of a [`PrecipitationMap`] round one view's camera, as the frame
/// uniform holds it (`weather_map` and `weather_amounts` in `mesh.wgsl`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
#[doc(hidden)]
pub struct MapWindow {
    /// [0]: the window's first point (x, z), 1 / spacing, 1 with a map (0:
    /// the same everywhere); [1]: its points along x and z, 0, 0.
    pub area: [[f32; 4]; 2],
    /// The amounts, `MAP_WINDOW` to a row, four to a vector.
    pub amounts: [[f32; 4]; MAP_WINDOW * MAP_WINDOW / 4],
}

impl Default for MapWindow {
    fn default() -> Self {
        Self {
            area: [[0.0; 4]; 2],
            amounts: [[0.0; 4]; MAP_WINDOW * MAP_WINDOW / 4],
        }
    }
}

#[cfg_attr(not(feature = "window"), allow(dead_code))]
impl MapWindow {
    /// The points of `p`'s map nearest `camera` (game coordinates), or none
    /// without a map (or without precipitation).
    #[doc(hidden)]
    pub fn around(p: Option<&Precipitation>, camera: Vec3) -> Self {
        let mut w = Self::default();
        let Some(map) = p.and_then(|p| p.map.as_ref()).filter(|m| m.usable()) else {
            return w;
        };
        let (columns, rows) = (map.columns as usize, map.rows() as usize);
        let (width, height) = (columns.min(MAP_WINDOW), rows.min(MAP_WINDOW));
        let at = (Vec2::new(camera.x, camera.z) - map.corner) / map.spacing;
        let first = |at: f32, n: usize, size: usize| {
            let start = if at.is_finite() {
                (at.round() as i64 - (size / 2) as i64).max(0)
            } else {
                0
            };
            (start as usize).min(n - size)
        };
        let (x0, y0) = (first(at.x, columns, width), first(at.y, rows, height));
        for y in 0..height {
            for x in 0..width {
                let k = y * MAP_WINDOW + x;
                w.amounts[k / 4][k % 4] = amount(map.amounts[(y0 + y) * columns + x0 + x]);
            }
        }
        let corner = map.corner + Vec2::new(x0 as f32, y0 as f32) * map.spacing;
        w.area = [
            [corner.x, corner.y, 1.0 / map.spacing, 1.0],
            [width as f32, height as f32, 0.0, 0.0],
        ];
        w
    }
}

/// What the rain and snow have done so far: how hard it falls now, and how
/// wet and how snowy the ground is. The engine advances it once a frame
/// (with the particles, at the end of
/// `Phase::Animate`) from
/// [`SceneSettings::precipitation`](crate::render::SceneSettings::precipitation),
/// and material shaders read it as `ponko_weather()` (intensity, wetness,
/// snow cover, 0). It is [`SceneSettings::weather`](crate::render::SceneSettings::weather)
/// (`ctx.scene3d.weather`): a game reads it to darken roads or slow
/// vehicles, and may set the values (a saved game restored, a scene that
/// starts after the rain).
///
/// - [`intensity`](Self::intensity) follows [`Precipitation::intensity`]
///   over [`Precipitation::fade`] seconds.
/// - While rain falls, [`wetness`](Self::wetness) rises by the intensity
///   over [`Precipitation::build_up`] seconds; snow raises
///   [`snow_cover`](Self::snow_cover) the same way. The other value, and
///   both while nothing falls, go back down over [`Precipitation::dry_up`]
///   seconds.
/// - With no precipitation set (`None`) nothing changes and nothing is
///   drawn.
///
/// ```
/// use ponko::render::{Precipitation, Weather};
/// let mut weather = Weather::default();
/// let rain = Precipitation::rain().with_fade(0.0).with_build_up(10.0);
/// weather.advance(Some(&rain), 5.0);
/// assert_eq!(weather.intensity, 1.0);
/// assert!((weather.wetness - 0.5).abs() < 1e-6);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct Weather {
    /// How hard it falls now, 0 to 1: what is drawn.
    pub intensity: f32,
    /// How wet things are, 0 (dry) to 1 (soaked).
    pub wetness: f32,
    /// How much snow lies, 0 (none) to 1 (covered).
    pub snow_cover: f32,
    /// How far the field of particles has fallen and drifted, in metres
    /// (`f64`, unwrapped: the shader's offsets are this times each speed
    /// class, wrapped to the box on the CPU).
    travel: DVec3,
    /// Seconds of falling, for the snow's sway.
    clock: f64,
    /// What is falling now (for `ponko_weather()`).
    kind: PrecipitationKind,
}

impl Weather {
    /// Moves the weather on by `seconds` under `precipitation` (see the
    /// type's docs). The engine calls it once a frame; call it yourself only
    /// for a weather of your own (a forecast, a test). Bad numbers and
    /// negative times change nothing.
    pub fn advance(&mut self, precipitation: Option<&Precipitation>, seconds: f32) {
        let Some(p) = precipitation else { return };
        if !(seconds.is_finite() && seconds > 0.0) {
            return;
        }
        let p = p.sanitized();
        let dt = seconds;
        self.intensity = if self.intensity.is_finite() {
            self.intensity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.intensity = if p.fade <= 0.0 {
            p.intensity
        } else {
            let step = dt / p.fade;
            self.intensity + (p.intensity - self.intensity).clamp(-step, step)
        };
        let rise = |v: f32, by: f32| (v + by).clamp(0.0, 1.0);
        let up = if p.build_up <= 0.0 {
            if self.intensity > 0.0 { 1.0 } else { 0.0 }
        } else {
            self.intensity * dt / p.build_up
        };
        let down = if p.dry_up <= 0.0 { 1.0 } else { dt / p.dry_up };
        let (falling, other) = match p.kind {
            PrecipitationKind::Snow => (&mut self.snow_cover, &mut self.wetness),
            _ => (&mut self.wetness, &mut self.snow_cover),
        };
        *falling = if self.intensity > 0.0 {
            rise(*falling, up)
        } else {
            rise(*falling, -down)
        };
        *other = rise(*other, -down);
        let velocity = DVec3::new(f64::from(p.wind.x), -f64::from(p.fall_speed), f64::from(p.wind.y));
        self.travel += velocity * f64::from(dt);
        if !self.travel.is_finite() {
            self.travel = DVec3::ZERO;
        }
        self.clock = (self.clock + f64::from(dt)) % SWAY_PERIOD;
        self.kind = p.kind;
    }

    /// What material shaders read as `ponko_weather()`: intensity, wetness,
    /// snow cover, and 0.
    #[doc(hidden)]
    pub fn shader_values(&self) -> [f32; 4] {
        let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        [unit(self.intensity), unit(self.wetness), unit(self.snow_cover), 0.0]
    }
}

/// The snow's sway repeats every this many seconds: its frequencies are
/// whole numbers of turns in it, so the clock wraps without a jump.
pub(crate) const SWAY_PERIOD: f64 = 64.0;

/// The speed classes: each particle falls at one of these times the
/// field's speed, so they don't move as one sheet.
pub(crate) const SPEEDS: [f32; 4] = [0.82, 0.94, 1.06, 1.18];

/// One frame's precipitation as one view draws it, in its camera's frame
/// of reference: every position is relative to the camera, and every
/// number is smaller than a box.
#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
#[doc(hidden)]
pub struct PrecipitationDraw {
    /// Rain (0) or snow (1).
    pub snow: bool,
    /// The drops round the camera ([0]) and the distant layer ([1]).
    pub layers: [PrecipitationLayer; 2],
    /// The field's velocity at speed 1, metres per second.
    pub velocity: Vec3,
    /// Linear colour and opacity.
    pub color: [f32; 4],
    /// `top` less the camera's height (infinite: no ceiling).
    pub top: f32,
    /// The sway's clock, 0 to `SWAY_PERIOD`.
    pub clock: f32,
    /// `2 * tan(fov_y / 2)`: a pixel's size at a distance of 1, times the
    /// frame's height in pixels.
    pub pixel_span: f32,
    /// The camera's right and up (flakes face it).
    pub right: Vec3,
    pub up: Vec3,
    /// The cover grid, if any, and its corner and base less the camera's.
    pub cover: Option<(PrecipitationCover, Vec2, f32)>,
}

/// One layer of a [`PrecipitationDraw`]: a field of particles repeating
/// every `side` metres, drawn in the box of that side round `center`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
#[doc(hidden)]
pub struct PrecipitationLayer {
    /// Particles to draw (the last fades by the fraction; 0: none).
    pub drawn: f32,
    /// The box's side, in metres.
    pub side: f32,
    /// The box's centre less the camera (the distant layer's rests on the
    /// ground under a high camera).
    pub center: Vec3,
    /// The centre's place in the field's repeating box, 0 to `side`.
    pub center_in_box: Vec3,
    /// Each speed class's travel, wrapped to 0 to `side`.
    pub offsets: [Vec3; 4],
    /// Width, length, sway, in metres.
    pub size: Vec3,
    /// Particles nearer the camera than `x` don't show, and they come in
    /// by `y` metres.
    pub near: Vec2,
    /// Opacity, times the colour's.
    pub opacity: f32,
    /// Particles thin out towards the box's sides only (the distant layer:
    /// the ground and the top end it above and below), else towards its
    /// edge every way.
    pub edge_horizontal: bool,
}

/// Particles in the distant layer, for each in the near one.
const DISTANT_SHARE: f32 = 0.25;

#[cfg_attr(not(feature = "window"), allow(dead_code))]
impl PrecipitationDraw {
    /// What to draw of `p` with `weather` for `camera` (the game's
    /// coordinates) with the world's origin at `origin`; `None` when
    /// nothing shows.
    #[doc(hidden)]
    pub fn new(
        p: &Precipitation,
        roofs: &[PrecipitationCover],
        weather: &Weather,
        camera: &super::Camera3D,
        origin: DVec3,
    ) -> Option<Self> {
        let (fov_y, rotation, camera) = (camera.fov_y, camera.rotation, camera.position);
        let s = p.sanitized();
        let drawn = weather.intensity * s.count as f32;
        let color = super::linear(s.color);
        if drawn.is_nan() || drawn <= 0.0 || !camera.is_finite() || color[3] <= 0.0 || s.size.x <= 0.0 {
            return None;
        }
        // How far up the camera is: the near drops thin out, the distant
        // layer comes in.
        let [low, high] = s.height_fade.to_array();
        let up = ((camera.y - s.ground - low) / (high - low)).clamp(0.0, 1.0);
        let up = up * up * (3.0 - 2.0 * up);
        let absolute = origin + camera.as_dvec3();
        let layer = |radius: f32, center: Vec3, drawn: f32, scale: f32, near: Vec2, opacity: f32| {
            let side = 2.0 * radius;
            let wrap = |v: DVec3| {
                let side = f64::from(side);
                (v.rem_euclid(DVec3::splat(side)))
                    .as_vec3()
                    .min(Vec3::splat(side.next_down_f32()))
            };
            PrecipitationLayer {
                drawn: drawn.min(MAX_COUNT as f32),
                side,
                center,
                center_in_box: wrap(absolute + center.as_dvec3()),
                offsets: SPEEDS.map(|k| wrap(weather.travel * f64::from(k))),
                size: Vec3::new(s.size.x, s.size.y.max(s.size.x), s.sway) * scale,
                near,
                opacity,
                edge_horizontal: scale > 1.0,
            }
        };
        let near = layer(s.radius, Vec3::ZERO, drawn * (1.0 - up), 1.0, Vec2::new(0.15, 0.6), 1.0);
        let distant = if s.distant_radius > s.radius && up > 0.0 {
            let r = s.distant_radius;
            // Its box is round the column the rain falls through under the
            // camera, from the ground to the lower of the camera and the
            // top, and reaches the ground however high the camera is.
            let column = (s.ground + s.top.min(camera.y).max(s.ground)) * 0.5;
            let center = Vec3::new(0.0, column.min(s.ground + r) - camera.y, 0.0);
            let reach = Vec2::new(2.0, 6.0) * s.radius;
            layer(r, center, drawn * DISTANT_SHARE * up, r / s.radius, reach, 0.6)
        } else {
            PrecipitationLayer::default()
        };
        let xz = Vec2::new(camera.x, camera.z);
        let cover = p
            .cover
            .as_ref()
            .or_else(|| nearest(roofs, xz))
            .filter(|c| c.usable())
            .map(|c| (c.clone(), c.corner - xz, c.base - camera.y));
        Some(Self {
            snow: s.kind == PrecipitationKind::Snow,
            layers: [near, distant],
            velocity: Vec3::new(s.wind.x, -s.fall_speed, s.wind.y),
            color,
            top: s.top - camera.y,
            clock: weather.clock as f32,
            pixel_span: 2.0 * (fov_y.clamp(1e-3, 3.1) * 0.5).tan(),
            right: rotation * Vec3::X,
            up: rotation * Vec3::Y,
            cover,
        })
    }

    /// Instances of the drops round the camera: the distant layer's come
    /// after them.
    pub(crate) fn near_instances(&self) -> u32 {
        self.layers[0].drawn.ceil() as u32
    }

    /// Instances the draw has: every particle with any part shown.
    #[doc(hidden)]
    pub fn instances(&self) -> u32 {
        self.near_instances() + self.layers[1].drawn.ceil() as u32
    }
}

/// `f32` just below `self`, so a wrapped value stays inside the box.
trait NextDown {
    fn next_down_f32(self) -> f32;
}

impl NextDown for f64 {
    fn next_down_f32(self) -> f32 {
        let v = self as f32;
        f32::from_bits(v.to_bits() - 1)
    }
}

/// Where a particle is, relative to the camera: what the vertex shader
/// works out for particle `i` (the hash and wrapping of
/// `precipitation.wgsl`), for tests on the CPU.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn particle_at(draw: &PrecipitationDraw, i: u32) -> Vec3 {
    layer_particle_at(&draw.layers[0], i, 0)
}

/// [`particle_at`] for particle `i` of layer `layer` (0 near, 1 distant):
/// relative to the camera.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn layer_particle_at(l: &PrecipitationLayer, i: u32, layer: u32) -> Vec3 {
    let h = hash3(if layer == 0 { i } else { i ^ DISTANT_SALT });
    let class = (i % 4) as usize;
    let side = l.side;
    let p = h * side + l.offsets[class];
    let t = (p - l.center_in_box) / side + 0.5;
    (t - t.floor()) * side - 0.5 * side + l.center
}

/// The distant layer's particles hash `i ^ DISTANT_SALT`, so they aren't
/// the near ones scaled up (as `precipitation.wgsl` has it).
#[cfg(any(test, feature = "test-support"))]
const DISTANT_SALT: u32 = 0x2545_f491;

/// The shader's per-particle hash: three numbers in 0..1 from `i`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn hash3(i: u32) -> Vec3 {
    let mut h = Vec3::ZERO;
    for (k, salt) in [0x9e37_79b9u32, 0x85eb_ca6b, 0xc2b2_ae35].into_iter().enumerate() {
        h[k] = (pcg(i ^ salt) >> 8) as f32 / (1u32 << 24) as f32;
    }
    h
}

/// The PCG hash (as `precipitation.wgsl`'s `precip_pcg`).
#[cfg(any(test, feature = "test-support"))]
fn pcg(v: u32) -> u32 {
    let state = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera_at(position: Vec3) -> crate::three::Camera3D {
        let mut c = crate::three::Camera3D::new(Vec2::new(800.0, 600.0));
        c.position = position;
        c
    }

    fn camera_draw(p: &Precipitation, weather: &Weather, camera: Vec3, origin: DVec3) -> PrecipitationDraw {
        PrecipitationDraw::new(p, &[], weather, &camera_at(camera), origin).expect("something falls")
    }

    fn full() -> Weather {
        Weather {
            intensity: 1.0,
            ..Weather::default()
        }
    }

    #[test]
    fn intensity_follows_the_setting_over_the_fade_and_never_jumps() {
        let mut w = Weather::default();
        let rain = Precipitation::rain().with_intensity(1.0).with_fade(4.0);
        w.advance(Some(&rain), 1.0);
        assert!((w.intensity - 0.25).abs() < 1e-6, "{}", w.intensity);
        for _ in 0..10 {
            let before = w.intensity;
            w.advance(Some(&rain), 0.5);
            assert!(w.intensity - before <= 0.125 + 1e-6);
        }
        assert_eq!(w.intensity, 1.0);
        let off = rain.clone().with_intensity(0.0);
        w.advance(Some(&off), 2.0);
        assert!((w.intensity - 0.5).abs() < 1e-6);
        // No fade: at once.
        w.advance(Some(&off.clone().with_fade(0.0)), 0.01);
        assert_eq!(w.intensity, 0.0);
    }

    #[test]
    fn rain_wets_and_snow_covers_then_they_dry_and_melt() {
        let mut w = Weather::default();
        let rain = Precipitation::rain()
            .with_fade(0.0)
            .with_build_up(100.0)
            .with_dry_up(200.0);
        for _ in 0..50 {
            w.advance(Some(&rain), 1.0);
        }
        assert!((w.wetness - 0.5).abs() < 1e-4, "{}", w.wetness);
        assert_eq!(w.snow_cover, 0.0);
        // Half intensity wets half as fast.
        let light = rain.clone().with_intensity(0.5);
        w.advance(Some(&light), 10.0);
        assert!((w.wetness - 0.55).abs() < 1e-4, "{}", w.wetness);
        // It stops: the ground dries over `dry_up`.
        let stopped = rain.clone().with_intensity(0.0);
        w.advance(Some(&stopped), 20.0);
        assert!((w.wetness - 0.45).abs() < 1e-4, "{}", w.wetness);
        // Snow: covers, while the wetness dries.
        let snow = Precipitation::snow()
            .with_fade(0.0)
            .with_build_up(10.0)
            .with_dry_up(90.0);
        w.advance(Some(&snow), 5.0);
        assert!((w.snow_cover - 0.5).abs() < 1e-5);
        assert!((w.wetness - (0.45 - 5.0 / 90.0)).abs() < 1e-4, "{}", w.wetness);
        for _ in 0..100 {
            w.advance(Some(&snow), 1.0);
        }
        assert_eq!((w.snow_cover, w.wetness), (1.0, 0.0), "both stay in 0..=1");
        assert_eq!(w.shader_values(), [1.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn no_precipitation_or_bad_numbers_change_nothing() {
        let mut w = Weather {
            intensity: 0.4,
            wetness: 0.7,
            ..Weather::default()
        };
        let before = w;
        w.advance(None, 10.0);
        assert_eq!(w, before, "None leaves the weather as it is");
        let rain = Precipitation::rain();
        for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            w.advance(Some(&rain), dt);
            assert_eq!(w, before, "a time of {dt} is no time");
        }
        // Bad settings count as the preset's (or none for the intensity).
        let bad = Precipitation::rain()
            .with_intensity(f32::NAN)
            .with_fade(f32::NAN)
            .with_fall_speed(f32::INFINITY)
            .with_radius(-3.0)
            .with_size(Vec2::new(f32::NAN, -1.0));
        let s = bad.sanitized();
        assert_eq!((s.intensity, s.fade, s.fall_speed, s.radius), (0.0, 4.0, 9.0, 18.0));
        assert_eq!(s.size, Vec2::new(0.01, 0.0));
        w.advance(Some(&bad), 1.0);
        assert!(w.intensity.is_finite() && w.wetness.is_finite() && w.travel.is_finite());
    }

    #[test]
    fn every_particle_is_in_the_box_round_the_camera() {
        let rain = Precipitation::rain().with_count(4000);
        let draw = camera_draw(&rain, &full(), Vec3::new(3.0, 40.0, -7.0), DVec3::ZERO);
        let half = rain.radius;
        let mut sum = Vec3::ZERO;
        for i in 0..4000 {
            let p = particle_at(&draw, i);
            assert!(p.abs().max_element() <= half + 1e-3, "{p}");
            sum += p;
        }
        // Spread evenly: the mean is near the camera.
        let mean = sum / 4000.0;
        assert!(mean.length() < 1.0, "{mean}");
    }

    /// A particle's place in the world over two cameras: the field is fixed
    /// to the world, so a camera that moves (less than the box's radius)
    /// sees the same particle at the same place.
    #[test]
    fn particles_stay_put_in_the_world_while_the_camera_moves_and_turns() {
        let rain = Precipitation::rain().with_count(2000);
        let w = full();
        let a = Vec3::new(0.0, 2.0, 0.0);
        let b = a + Vec3::new(5.3, -1.1, 7.9);
        let (da, db) = (
            camera_draw(&rain, &w, a, DVec3::ZERO),
            camera_draw(&rain, &w, b, DVec3::ZERO),
        );
        let mut same = 0;
        for i in 0..2000 {
            let (pa, pb) = (particle_at(&da, i) + a, particle_at(&db, i) + b);
            // A particle in both boxes is the same particle.
            if (pa - b).abs().max_element() < rain.radius - 0.01 && (pa - a).abs().max_element() < rain.radius - 0.01 {
                assert!((pa - pb).length() < 1e-3, "{i}: {pa} vs {pb}");
                same += 1;
            }
        }
        assert!(same > 500, "{same} particles were in both boxes");
        // The negative control: a box glued to the camera would move them.
        let glued = (0..2000).filter(|&i| (particle_at(&da, i) + b - (particle_at(&db, i) + b)).length() > 0.1);
        assert!(
            glued.count() > 1000,
            "moving the camera changes where each particle sits in its box"
        );
    }

    #[test]
    fn the_field_falls_with_the_wind_and_each_speed_class_moves_alike() {
        let rain = Precipitation::rain()
            .with_fade(0.0)
            .with_wind(Vec2::new(2.0, 0.0))
            .with_count(64);
        let mut w = full();
        let before = camera_draw(&rain, &w, Vec3::ZERO, DVec3::ZERO);
        w.advance(Some(&rain), 0.1);
        let after = camera_draw(&rain, &w, Vec3::ZERO, DVec3::ZERO);
        for i in 0..64 {
            let k = SPEEDS[(i % 4) as usize];
            let moved = particle_at(&after, i) - particle_at(&before, i);
            // Away from the box's edge (where it wraps): moved by the velocity.
            if moved.length() < 2.0 {
                let expected = Vec3::new(2.0, -9.0, 0.0) * 0.1 * k;
                assert!((moved - expected).length() < 1e-3, "{i}: {moved} vs {expected}");
            }
        }
    }

    /// Far from the origin the CPU wraps in `f64`: a camera 300 km out, or
    /// at zero after the origin moved there, sees particles placed as
    /// precisely as at zero.
    #[test]
    fn far_from_the_origin_particles_are_as_precise_as_at_zero() {
        let rain = Precipitation::rain().with_count(512);
        let w = full();
        let far = DVec3::new(300_000.25, 0.0, -150_000.5);
        let near = camera_draw(&rain, &w, Vec3::new(0.25, 0.0, 0.5), DVec3::ZERO);
        // The same absolute camera through a shifted origin, and through
        // local coordinates far out (f32: 3 cm steps there).
        let shifted = camera_draw(&rain, &w, Vec3::ZERO, far);
        let side = f64::from(rain.radius * 2.0);
        let expected = far.rem_euclid(DVec3::splat(side)).as_vec3();
        assert!((shifted.layers[0].center_in_box - expected).length() < 1e-3);
        for i in 0..512 {
            let p = particle_at(&shifted, i);
            assert!(p.is_finite() && p.abs().max_element() <= rain.radius + 1e-3);
        }
        // The camera's place in the box moves smoothly with the camera,
        // also out there: a millimetre step is a millimetre.
        let step = camera_draw(&rain, &w, Vec3::new(0.001, 0.0, 0.0), far);
        let d = step.layers[0].center_in_box - shifted.layers[0].center_in_box;
        assert!((d.x - 0.001).abs() < 1e-4, "{d}");
        let _ = near;
    }

    #[test]
    fn nothing_is_drawn_without_intensity_or_colour() {
        let rain = Precipitation::rain();
        let none = Weather::default();
        assert!(PrecipitationDraw::new(&rain, &[], &none, &camera_at(Vec3::ZERO), DVec3::ZERO).is_none());
        let clear = rain.clone().with_color(Color::rgba(1.0, 1.0, 1.0, 0.0));
        assert!(PrecipitationDraw::new(&clear, &[], &full(), &camera_at(Vec3::ZERO), DVec3::ZERO).is_none());
        let half = Weather {
            intensity: 0.5,
            ..Weather::default()
        };
        let d = PrecipitationDraw::new(
            &rain.clone().with_count(1001),
            &[],
            &half,
            &camera_at(Vec3::ZERO),
            DVec3::ZERO,
        )
        .unwrap();
        assert_eq!(d.instances(), 501, "half the particles, the last one fading in");
    }

    #[test]
    fn a_cover_grid_is_measured_from_the_camera_and_follows_the_origin() {
        let cover = PrecipitationCover::new(Vec2::new(10.0, 20.0), 2.0, 2, vec![1.0, 2.0, 3.0, 4.0]).with_base(5.0);
        assert_eq!(cover.rows(), 2);
        assert_eq!(cover.height_at(Vec2::new(13.0, 23.0)), Some(9.0));
        assert_eq!(cover.height_at(Vec2::new(9.0, 23.0)), None);
        let rain = Precipitation::rain().with_cover(cover.clone());
        let d = camera_draw(&rain, &full(), Vec3::new(11.0, 2.0, 21.0), DVec3::ZERO);
        let (_, corner, base) = d.cover.expect("a cover");
        assert_eq!((corner, base), (Vec2::new(-1.0, -1.0), 3.0));
        // An unusable grid draws as no grid.
        let mut broken = cover;
        broken.cell = 0.0;
        let d = camera_draw(&rain.with_cover(broken), &full(), Vec3::ZERO, DVec3::ZERO);
        assert!(d.cover.is_none());
    }

    #[test]
    #[should_panic(expected = "don't make whole rows")]
    fn a_cover_needs_whole_rows() {
        let _ = PrecipitationCover::new(Vec2::ZERO, 1.0, 3, vec![0.0; 4]);
    }

    #[test]
    #[should_panic(expected = "cell must be a positive number of metres")]
    fn a_cover_needs_a_positive_cell() {
        let _ = PrecipitationCover::new(Vec2::ZERO, 0.0, 2, vec![0.0; 4]);
    }

    #[test]
    fn advancing_the_weather_allocates_nothing() {
        let rain = Precipitation::rain()
            .with_cover(PrecipitationCover::new(Vec2::ZERO, 1.0, 1, vec![0.0]))
            .with_map(PrecipitationMap::new(Vec2::ZERO, 10.0, 40, vec![0.5; 1600]));
        let mut w = full();
        let (home, there) = (camera_at(Vec3::ZERO), camera_at(Vec3::new(1.0, 200.0, 3.0)));
        let _ = PrecipitationDraw::new(&rain, &[], &w, &home, DVec3::ZERO);
        let ((), allocations) = crate::three::test_alloc::count_allocations(|| {
            for i in 0..100 {
                w.advance(Some(&rain), 0.016);
                let d = PrecipitationDraw::new(&rain, &[], &w, &there, DVec3::ZERO);
                std::hint::black_box(d);
                let window = MapWindow::around(Some(&rain), Vec3::new(i as f32 * 3.0, 0.0, 0.0));
                std::hint::black_box(window);
            }
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn a_map_blends_between_its_points_and_holds_its_edge() {
        let map = PrecipitationMap::new(
            Vec2::new(100.0, 200.0),
            10.0,
            3,
            vec![0.0, 1.0, 1.0, 0.0, 1.0, f32::NAN],
        );
        assert_eq!(map.rows(), 2);
        assert_eq!(map.amount_at(Vec2::new(100.0, 200.0)), 0.0);
        assert_eq!(map.amount_at(Vec2::new(105.0, 200.0)), 0.5);
        assert_eq!(map.amount_at(Vec2::new(110.0, 205.0)), 1.0);
        // Not a number counts as 0, and past the edge is the edge's.
        assert_eq!(map.amount_at(Vec2::new(120.0, 210.0)), 0.0);
        assert_eq!(map.amount_at(Vec2::new(-5000.0, 200.0)), 0.0);
        assert_eq!(map.amount_at(Vec2::new(5000.0, 200.0)), 1.0);
        // Smooth: no step anywhere along a line across it.
        let mut last = map.amount_at(Vec2::new(90.0, 203.0));
        for k in 1..400 {
            let a = map.amount_at(Vec2::new(90.0 + k as f32 * 0.1, 203.0));
            assert!((a - last).abs() <= 0.011, "{k}: {last} to {a}");
            last = a;
        }
    }

    #[test]
    #[should_panic(expected = "don't make whole rows")]
    fn a_map_needs_whole_rows() {
        let _ = PrecipitationMap::new(Vec2::ZERO, 1.0, 3, vec![0.0; 4]);
    }

    #[test]
    #[should_panic(expected = "spacing must be a positive number of metres")]
    fn a_map_needs_a_positive_spacing() {
        let _ = PrecipitationMap::new(Vec2::ZERO, -1.0, 2, vec![0.0; 4]);
    }

    /// What the shaders' `ponko_weather_amount` works out from a window, on
    /// the CPU.
    fn window_amount(w: &MapWindow, xz: Vec2) -> f32 {
        if w.area[0][3] == 0.0 {
            return 1.0;
        }
        let corner = Vec2::new(w.area[0][0], w.area[0][1]);
        let size = Vec2::new(w.area[1][0], w.area[1][1]);
        let p = ((xz - corner) * w.area[0][2]).clamp(Vec2::ZERO, size - 1.0);
        let i = p.floor().min((size - 2.0).max(Vec2::ZERO));
        let f = p - i;
        let at = |x: f32, y: f32| {
            let k = ((i.y + y).min(size.y - 1.0) as usize) * MAP_WINDOW + (i.x + x).min(size.x - 1.0) as usize;
            w.amounts[k / 4][k % 4]
        };
        let top = at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * f.x;
        let bottom = at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * f.x;
        top + (bottom - top) * f.y
    }

    #[test]
    fn each_view_draws_with_the_map_round_its_own_camera() {
        // 100 x 60 points 50 m apart: more than a window.
        let amounts: Vec<f32> = (0..60)
            .flat_map(|z| (0..100).map(move |x| ((x * 7 + z * 13) % 10) as f32 / 9.0))
            .collect();
        let map = PrecipitationMap::new(Vec2::new(-2000.0, -1000.0), 50.0, 100, amounts);
        let rain = Precipitation::rain().with_map(map.clone());
        for camera in [
            Vec3::ZERO,
            Vec3::new(2400.0, 0.0, 1800.0),
            Vec3::new(-1990.0, 0.0, -990.0),
        ] {
            let w = MapWindow::around(Some(&rain), camera);
            assert_eq!(w.area[1], [16.0, 16.0, 0.0, 0.0]);
            // Within a few points of the camera the window is the map.
            for dx in [-300.0, -120.5, 0.0, 77.0, 300.0] {
                for dz in [-250.0, 0.0, 33.3, 250.0] {
                    let xz = Vec2::new(camera.x + dx, camera.z + dz);
                    let (window, whole) = (window_amount(&w, xz), map.amount_at(xz));
                    assert!((window - whole).abs() < 1e-5, "{camera} {xz}: {window} vs {whole}");
                }
            }
        }
        // A small map is the whole window; no map (or no precipitation)
        // falls the same everywhere.
        let small = Precipitation::rain().with_map(PrecipitationMap::new(Vec2::ZERO, 1.0, 2, vec![0.25; 6]));
        assert_eq!(
            MapWindow::around(Some(&small), Vec3::ZERO).area[1],
            [2.0, 3.0, 0.0, 0.0]
        );
        let none = MapWindow::around(Some(&Precipitation::rain()), Vec3::ZERO);
        assert_eq!(window_amount(&none, Vec2::new(5.0, 5.0)), 1.0);
        assert_eq!(MapWindow::around(None, Vec3::ZERO), MapWindow::default());
    }

    #[test]
    fn a_high_camera_sees_the_distant_layer_instead_of_drops_round_it() {
        let rain = Precipitation::rain().with_count(4000).with_ground(10.0);
        let w = full();
        let low = camera_draw(&rain, &w, Vec3::new(0.0, 12.0, 0.0), DVec3::ZERO);
        assert_eq!(low.near_instances(), 4000);
        assert_eq!(low.instances(), 4000, "near the ground: no distant layer");
        let middle = camera_draw(&rain, &w, Vec3::new(0.0, 10.0 + 90.0, 0.0), DVec3::ZERO);
        assert!(middle.near_instances() > 0 && middle.near_instances() < 4000);
        assert!(middle.instances() > middle.near_instances());
        let high = camera_draw(&rain, &w, Vec3::new(0.0, 3010.0, 0.0), DVec3::ZERO);
        assert_eq!(high.near_instances(), 0, "far up: no drops round the camera");
        assert_eq!(high.instances(), 1000, "a quarter of the count in the distant layer");
        // The distant box reaches the ground under the camera.
        let d = high.layers[1];
        assert_eq!(d.side, 3000.0);
        assert!((d.center.y - (10.0 + 1500.0 - 3010.0)).abs() < 1e-3, "{}", d.center);
        // Under a cloud base, round the column below it.
        let under = camera_draw(
            &rain.clone().with_top(410.0),
            &w,
            Vec3::new(0.0, 3010.0, 0.0),
            DVec3::ZERO,
        );
        assert!((under.layers[1].center.y - (210.0 - 3010.0)).abs() < 1e-3);
        for i in 0..1000 {
            let p = layer_particle_at(&d, i, 1) + Vec3::new(0.0, 3010.0, 0.0);
            assert!(p.y >= 10.0 - 1e-2 && p.y <= 3010.0 + 1e-2, "{i}: {p}");
        }
        assert!(d.edge_horizontal, "the distant box fades at its sides only");
        assert!(!low.layers[0].edge_horizontal);
        // Bigger, by the boxes' ratio.
        assert!((d.size.x / low.layers[0].size.x - 1500.0 / 18.0).abs() < 1e-2);
        // The control: without a distant layer nothing is drawn up there.
        let none = PrecipitationDraw::new(
            &rain.clone().with_distant_radius(0.0),
            &[],
            &w,
            &camera_at(Vec3::new(0.0, 3010.0, 0.0)),
            DVec3::ZERO,
        );
        assert_eq!(none.map_or(0, |d| d.instances()), 0);
    }

    /// 1,000 km out, the distant layer's particles are placed as precisely
    /// as at zero: the CPU wraps both layers in `f64`.
    #[test]
    fn a_thousand_kilometres_out_both_layers_are_as_precise_as_at_zero() {
        let rain = Precipitation::rain().with_count(512);
        let w = full();
        let far = DVec3::new(1_000_000.25, 0.0, -1_000_000.5);
        for height in [2.0, 400.0] {
            let at_zero = camera_draw(&rain, &w, Vec3::new(0.0, height, 0.0), DVec3::ZERO);
            let out = camera_draw(&rain, &w, Vec3::new(0.0, height, 0.0), far);
            let step = camera_draw(&rain, &w, Vec3::new(0.001, height, 0.0), far);
            for layer in 0..2 {
                let (a, b, c) = (out.layers[layer], at_zero.layers[layer], step.layers[layer]);
                if a.drawn == 0.0 {
                    continue;
                }
                let d = c.center_in_box - a.center_in_box;
                assert!((d.x - 0.001).abs() < 1e-4, "{height} {layer}: {d}");
                for i in 0..512 {
                    let p = layer_particle_at(&a, i, layer as u32);
                    assert!(p.is_finite() && (p - a.center).abs().max_element() <= a.side * 0.5 + 1e-2);
                }
                assert_eq!(a.side, b.side);
            }
        }
    }
}
