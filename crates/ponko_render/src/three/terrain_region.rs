//! The square of points a large terrain asks a game's function for.

use glam::Vec2;

/// A square of heights a `LargeTerrain` asks the game for:
/// [`count`](Self::count) × [`count`](Self::count) of them,
/// [`spacing`](Self::spacing) apart, row after row along +Z, the first at
/// [`corner`](Self::corner). NaN leaves a hole.
///
/// It reaches one height beyond its tile on every side (for the normals
/// along the tile's edges) and, below the finest level, has twice the
/// tile's density (to measure the tile's error). Take each point from
/// [`point`](Self::point): it's worked out in double precision, so
/// neighbouring tiles ask for exactly the same points along the edge they
/// share.
///
/// ```
/// # use ponko::prelude::*;
/// fn fill(region: &ponko::terrain::TerrainRegion, out: &mut [f32]) {
///     let n = region.count();
///     for j in 0..n {
///         for i in 0..n {
///             let p = region.point(i, j);
///             out[j * n + i] = (p.x * 0.01).sin() * 20.0 + (p.y * 0.013).cos() * 15.0;
///         }
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainRegion {
    level: u32,
    corner: [f64; 2],
    spacing: f64,
    count: usize,
}

impl TerrainRegion {
    /// What the terrain asks for: `count` heights a side, `spacing` apart,
    /// from `corner` on.
    #[doc(hidden)]
    #[must_use]
    pub fn new(level: u32, corner: [f64; 2], spacing: f64, count: usize) -> Self {
        Self {
            level,
            corner,
            spacing,
            count,
        }
    }

    /// The quadtree level of the tile it's for (0 is the coarsest).
    #[must_use]
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Where the first height lies (x, z).
    #[must_use]
    pub fn corner(&self) -> Vec2 {
        Vec2::new(self.corner[0] as f32, self.corner[1] as f32)
    }

    /// How far apart the heights are.
    #[must_use]
    pub fn spacing(&self) -> f32 {
        self.spacing as f32
    }

    /// Heights along each side.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Where height `(i, j)` lies (x, z): `i` along X, `j` along Z.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(region: ponko::terrain::TerrainRegion) {
    /// let last = region.point(region.count() - 1, 0);
    /// assert_eq!(last.y, region.corner().y);
    /// # }
    /// ```
    #[must_use]
    pub fn point(&self, i: usize, j: usize) -> Vec2 {
        Vec2::new(
            (self.corner[0] + i as f64 * self.spacing) as f32,
            (self.corner[1] + j as f64 * self.spacing) as f32,
        )
    }

    /// The same as `corner` and `spacing` in double precision (for the C API).
    #[doc(hidden)]
    #[must_use]
    pub fn exact(&self) -> ([f64; 2], f64) {
        (self.corner, self.spacing)
    }

    /// Whether any of its points lies in the rectangle from `lo` to `hi`
    /// (world x, z), or within rounding of it: the fill function gets each
    /// point in `f32`.
    #[doc(hidden)]
    #[must_use]
    pub fn reads_inside(&self, lo: [f64; 2], hi: [f64; 2]) -> bool {
        (0..2).all(|k| {
            let slack = 1e-6 * (lo[k].abs().max(hi[k].abs()) + self.spacing);
            let first = ((lo[k] - slack - self.corner[k]) / self.spacing).ceil().max(0.0);
            let last = ((hi[k] + slack - self.corner[k]) / self.spacing)
                .floor()
                .min((self.count - 1) as f64);
            first <= last
        })
    }
}
