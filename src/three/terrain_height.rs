//! [`TerrainHeightMapDesc`]: the ground's height as an image a custom
//! material's shader reads, for a layer that has to stand on the terrain.

use glam::{Vec2, Vec3};

use super::Heightfield;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;

/// A rectangle of the world whose ground height a material shader can read:
/// `ponko_terrain_height(xz)`, `ponko_terrain_normal(xz)` and `ponko_terrain_height_covers(xz)`
/// in the vertex and the fragment stage, fed by what the game writes with
/// [`Graphics::write_terrain_heights`]. Made with
/// [`Graphics::create_terrain_height_map`]. For a fine snow layer that follows the
/// camera, decals that hug the ground, grass placed in the vertex stage.
///
/// The map is a grid of `texels` heights laid over `size` world units from
/// `corner`: the first texel is at `corner`, the last at `corner + size`,
/// so the spacing is `size / (texels - 1)`. Pick a spacing that matches the
/// tiles' (a 128 m tile of 65 heights is 2 m apart; a map of 129 texels per
/// 256 m has the same grid, and the shader then reads exactly the tile's
/// heights at its grid points). Between the texels the shader blends the
/// four around the point (bilinear), which differs from a tile's triangles
/// by at most the twist of one cell (see the tolerance in the guide).
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, ground: &ponko::terrain::Heightfield) -> Result<(), ponko::error::Error> {
/// use ponko::terrain::TerrainHeightMapDesc;
/// // 513 x 513 heights, 1 m apart, from (-256, -256): 1 MiB on the GPU.
/// let desc = TerrainHeightMapDesc::new(vec2(-256.0, -256.0), vec2(512.0, 512.0), [513, 513]);
/// ctx.gfx.create_terrain_height_map(&desc)?;
/// // A tile 128 m wide with its corner at (0, 0): write its heights.
/// ctx.gfx.write_terrain_heights(ground, vec2(0.0, 0.0))?;
/// # Ok(()) }
/// ```
///
/// New fields may be added in any release: build one with
/// [`TerrainHeightMapDesc::new`] and the `with_*` methods.
///
/// # Format and cost
///
/// One 32-bit float per texel (`R32Float`, read unfiltered, so every
/// backend has it), which keeps the height to better than a millimetre
/// within 8 km of [`outside`](Self::outside). `texels[0] × texels[1] × 4`
/// bytes of GPU memory, nothing before the game makes one: a game that
/// never calls [`Graphics::create_terrain_height_map`] has no image and
/// uploads nothing. Writing uploads only the texels of the block written.
///
/// # Where it works
///
/// Everywhere: desktop, WebGPU and WebGL2. Where the device has a sampled
/// texture slot to spare (desktop adapters that offer 20 or more per stage:
/// Metal, and Vulkan and DirectX 12 on a desktop GPU, except one with
/// exactly 22, which the extra images of a `// ponko: material inputs +
/// textures` shader need), every shader with the helpers reads it. Where it
/// hasn't (any with 16 per stage: WebGL2 and a browser's WebGPU), a material
/// shader that calls the helpers reads the map in place of its first texture
/// array, `custom_array0`, which it then can't use: a material shader that
/// reads `custom_array0` itself, screen effects, sky shaders and compute
/// passes read no map there (the height [`outside`](Self::outside) is 0,
/// nothing covered). `texels` can't exceed `max_texture_dimension_2d`
/// ([`ErrorKind::Limit`]).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct TerrainHeightMapDesc {
    /// The world position (x, z) of the first texel.
    pub corner: Vec2,
    /// How far the map reaches along x and z, in world units: its last texel
    /// is at `corner + size`.
    pub size: Vec2,
    /// How many heights along x and z, at least 2 each.
    pub texels: [u32; 2],
    /// The height outside the map, and wherever nothing has been written
    /// (or the ground has a hole, or was cleared). Default 0.
    pub outside: f32,
}

impl TerrainHeightMapDesc {
    /// The same map with the world moved by `-delta` (see `origin::shift`).
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        self.corner -= Vec2::new(delta.x, delta.z);
        self.outside -= delta.y;
    }

    /// A map of `texels` heights over `size` world units from `corner`;
    /// everything outside and unwritten reads 0.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let desc = ponko::terrain::TerrainHeightMapDesc::new(vec2(0.0, 0.0), vec2(64.0, 64.0), [65, 65]);
    /// assert_eq!(desc.outside, 0.0);
    /// assert_eq!(desc.spacing(), vec2(1.0, 1.0));
    /// ```
    #[must_use]
    pub fn new(corner: Vec2, size: Vec2, texels: [u32; 2]) -> Self {
        Self {
            corner,
            size,
            texels,
            outside: 0.0,
        }
    }

    with_fields! {
        /// Sets [`outside`](Self::outside), the height read beyond the map and where nothing is written.
        outside: f32 => with_outside;
    }

    /// The distance between neighbouring texels, along x and z. An axis
    /// with fewer than two texels uses the whole axis size.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let desc = ponko::terrain::TerrainHeightMapDesc::new(Vec2::ZERO, vec2(256.0, 128.0), [129, 65]);
    /// assert_eq!(desc.spacing(), vec2(2.0, 2.0));
    /// ```
    #[must_use]
    pub fn spacing(&self) -> Vec2 {
        let intervals = self.texels.map(|n| n.saturating_sub(1).max(1) as f32);
        self.size / Vec2::from_array(intervals)
    }

    /// What the GPU image costs, in bytes, saturating at `u64::MAX`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let desc = ponko::terrain::TerrainHeightMapDesc::new(Vec2::ZERO, vec2(512.0, 512.0), [513, 513]);
    /// assert_eq!(desc.bytes(), 513 * 513 * 4);
    /// ```
    #[must_use]
    pub fn bytes(&self) -> u64 {
        let texels = u64::from(self.texels[0]) * u64::from(self.texels[1]);
        texels.saturating_mul(4)
    }

    /// Says what's wrong, if anything.
    pub(crate) fn check(&self) -> Result<(), Error> {
        let invalid = |message: String| Err(Error::new(ErrorKind::Invalid, message));
        if self.texels.iter().any(|&n| n < 2) {
            return invalid(format!(
                "a terrain height map needs at least 2 x 2 texels (got {} x {})",
                self.texels[0], self.texels[1]
            ));
        }
        let positive = |v: f32| v > 0.0 && v.is_finite();
        if !positive(self.size.x) || !positive(self.size.y) || !self.corner.is_finite() {
            return invalid(format!(
                "a terrain height map's size must be above 0 and its corner finite (got size {} at {})",
                self.size, self.corner
            ));
        }
        if !self.outside.is_finite() {
            return invalid(format!(
                "the height outside a terrain height map must be finite (got {})",
                self.outside
            ));
        }
        Ok(())
    }

    /// The texels along one axis a world span `lo..hi` holds: the first and
    /// how many. `inclusive` takes the texel at `hi` too (when `hi` is on one),
    /// else the span ends before it. Texels within a thousandth of a spacing
    /// of an end count as on it, so a span's float error loses none.
    fn span(origin: f32, step: f32, count: u32, lo: f32, hi: f32, inclusive: bool) -> Option<(u32, u32)> {
        const EPS: f32 = 1e-3;
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
        let first = ((lo - origin) / step - EPS).ceil().max(0.0);
        let last = if inclusive {
            ((hi - origin) / step + EPS).floor()
        } else {
            ((hi - origin) / step - EPS).ceil() - 1.0
        }
        .min((count - 1) as f32);
        (first <= last).then(|| (first as u32, (last - first) as u32 + 1))
    }

    /// The block of texels (corner, then size) whose world positions lie in
    /// the rectangle `min..max`; `None` when none do.
    pub(crate) fn block(&self, min: Vec2, max: Vec2, inclusive: bool) -> Option<([u32; 2], [u32; 2])> {
        let step = self.spacing();
        let (x, w) = Self::span(self.corner.x, step.x, self.texels[0], min.x, max.x, inclusive)?;
        let (y, h) = Self::span(self.corner.y, step.y, self.texels[1], min.y, max.y, inclusive)?;
        Some(([x, y], [w, h]))
    }

    /// The map's texels for a `block` (as from [`block`](Self::block)): what
    /// `ground`, a tile with its corner at `corner`, has under each,
    /// minus [`outside`](Self::outside) (which is how they are stored). A hole,
    /// and a height that isn't a number, read as outside.
    pub(crate) fn sample(&self, ground: &Heightfield, corner: Vec2, at: [u32; 2], size: [u32; 2]) -> Vec<f32> {
        let step = self.spacing();
        let reach = ground.size();
        let mut out = Vec::with_capacity(size[0] as usize * size[1] as usize);
        for j in 0..size[1] {
            let z = (self.corner.y + (at[1] + j) as f32 * step.y - corner.y).clamp(0.0, reach);
            for i in 0..size[0] {
                let x = (self.corner.x + (at[0] + i) as f32 * step.x - corner.x).clamp(0.0, reach);
                let height = ground.height_at(x, z).filter(|h| h.is_finite());
                out.push(height.map_or(0.0, |h| h - self.outside));
            }
        }
        out
    }
}

/// # Terrain: height map for shaders
impl Graphics {
    /// Makes the terrain height map `desc` describes, which material shaders
    /// read as `ponko_terrain_height(xz)` (see [`TerrainHeightMapDesc`]); one
    /// map at a time, so this replaces the last (its texels start over at
    /// [`outside`](TerrainHeightMapDesc::outside): write the tiles again).
    /// Nothing is made or uploaded until a game calls this.
    ///
    /// Write the tiles' heights with [`write_terrain_heights`](Self::write_terrain_heights)
    /// as they stream in, again for the part of one an edit changed, and clear
    /// what streams out with [`clear_terrain_heights`](Self::clear_terrain_heights).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{Heightfield, TerrainHeightMapDesc};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let desc = TerrainHeightMapDesc::new(vec2(0.0, 0.0), vec2(64.0, 64.0), [65, 65]);
    ///     ctx.gfx.create_terrain_height_map(&desc).unwrap();
    ///     let ground = Heightfield::new(&[2.0; 33 * 33], 64.0);
    ///     let texels = ctx.gfx.write_terrain_heights(&ground, vec2(0.0, 0.0)).unwrap();
    ///     assert_eq!(texels, 65 * 65, "the whole map, as one tile covers it");
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] for a description that doesn't fit together
    /// (fewer than 2 texels along an axis, a size not above 0);
    /// [`ErrorKind::Unsupported`] before the game runs (no renderer yet);
    /// [`ErrorKind::Limit`] for more texels than the device's textures are
    /// wide (`max_texture_dimension_2d`). See [`TerrainHeightMapDesc`] for
    /// where shaders read it.
    /// The map as it was stays.
    pub fn create_terrain_height_map(&mut self, desc: &TerrainHeightMapDesc) -> Result<(), Error> {
        desc.check()?;
        if !self.headless {
            self.renderer
                .as_mut()
                .ok_or_else(|| {
                    Error::new(
                        ErrorKind::Unsupported,
                        "a terrain height map can only be made once the game is running (in setup or update)",
                    )
                })?
                .create_terrain_height_map(*desc)?;
        }
        self.assets3d.terrain_height = Some(*desc);
        Ok(())
    }

    /// The terrain height map the game made, if it has one.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.gfx.terrain_height_map().is_none(), "nothing until a game asks");
    /// });
    /// ```
    #[must_use]
    pub fn terrain_height_map(&self) -> Option<TerrainHeightMapDesc> {
        self.assets3d.terrain_height
    }

    /// Frees the terrain height map: shaders read the height 0 again and
    /// cover nothing. Does nothing without one.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::TerrainHeightMapDesc;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.gfx.create_terrain_height_map(&TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::ONE, [2, 2])).unwrap();
    ///     ctx.gfx.free_terrain_height_map();
    ///     assert!(ctx.gfx.terrain_height_map().is_none());
    /// });
    /// ```
    pub fn free_terrain_height_map(&mut self) {
        if self.assets3d.terrain_height.take().is_none() {
            return;
        }
        if !self.headless
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.free_terrain_height_map();
        }
    }

    /// Writes the heights of `ground`, a tile with its corner at `corner`
    /// (x, z in the world), into the terrain height map, over the part of
    /// the map the tile covers: a streamed-in tile's, or an edited one's.
    /// Returns how many texels it wrote (4 bytes each, all it uploads).
    ///
    /// Each texel takes what the tile's triangles give at its position (what
    /// [`Heightfield::height_at`] finds), a hole or anywhere off the tile
    /// reads [`outside`](TerrainHeightMapDesc::outside) where the tile is. The tile's
    /// edge texels are the neighbouring tile's too: they get the same height
    /// from either.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{Heightfield, TerrainHeightMapDesc};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     // Two tiles of 33 heights, 32 m wide, side by side: one map, 1 m apart.
    ///     let map = TerrainHeightMapDesc::new(vec2(0.0, 0.0), vec2(64.0, 32.0), [65, 33]);
    ///     ctx.gfx.create_terrain_height_map(&map).unwrap();
    ///     let hill = Heightfield::new(&[3.0; 33 * 33], 32.0);
    ///     // The second tile only: its 33 columns of the map, edge included.
    ///     let written = ctx.gfx.write_terrain_heights(&hill, vec2(32.0, 0.0)).unwrap();
    ///     assert_eq!(written, 33 * 33);
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] if the game has no terrain height map
    /// ([`create_terrain_height_map`](Self::create_terrain_height_map)) or
    /// `corner` isn't finite. A tile off the map writes nothing (`Ok(0)`).
    pub fn write_terrain_heights(&mut self, ground: &Heightfield, corner: Vec2) -> Result<usize, Error> {
        let reach = Vec2::splat(ground.size());
        self.write_terrain_heights_in(ground, corner, corner, corner + reach)
    }

    /// [`write_terrain_heights`](Self::write_terrain_heights) for part of the
    /// tile: only the texels inside the world rectangle `min..=max` (x, z), where an edit
    /// changed the ground. Uploads those texels and no others, however big the tile.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{Heightfield, TerrainHeightMapDesc};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let map = TerrainHeightMapDesc::new(vec2(0.0, 0.0), vec2(256.0, 256.0), [257, 257]);
    ///     ctx.gfx.create_terrain_height_map(&map).unwrap();
    ///     let mut heights = vec![0.0; 129 * 129];
    ///     let ground = Heightfield::new(&heights, 256.0);
    ///     ctx.gfx.write_terrain_heights(&ground, Vec2::ZERO).unwrap();
    ///     // A brush raised the ground around (100, 50), 8 m across.
    ///     heights[25 * 129 + 50] = 2.0;
    ///     let ground = Heightfield::new(&heights, 256.0);
    ///     let (min, max) = (vec2(92.0, 42.0), vec2(108.0, 58.0));
    ///     let texels = ctx.gfx.write_terrain_heights_in(&ground, Vec2::ZERO, min, max).unwrap();
    ///     assert_eq!(texels, 17 * 17, "a 16 m square at 1 m a texel, not the 66049 of the map");
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// As [`write_terrain_heights`](Self::write_terrain_heights), and
    /// [`ErrorKind::Invalid`] for a rectangle that isn't finite or whose `min` is past its `max`.
    pub fn write_terrain_heights_in(
        &mut self,
        ground: &Heightfield,
        corner: Vec2,
        min: Vec2,
        max: Vec2,
    ) -> Result<usize, Error> {
        let desc = self.height_map_for_write(&[corner, min, max], min, max)?;
        // The part of the rectangle on the tile.
        let (lo, hi) = (min.max(corner), max.min(corner + Vec2::splat(ground.size())));
        let Some((at, size)) = desc.block(lo, hi, true) else {
            return Ok(0);
        };
        let texels = desc.sample(ground, corner, at, size);
        self.put_terrain_heights(at, size, &texels);
        Ok(texels.len())
    }

    /// Takes the ground out of the terrain height map where the world
    /// rectangle `min..max` (x, z) lies, as when the tile there streams out:
    /// shaders read [`outside`](TerrainHeightMapDesc::outside) again. The far edge's
    /// texels (at `max`, where a neighbouring tile's begin) stay, so a tile
    /// beside it keeps its own edge. Returns how many texels it cleared.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{Heightfield, TerrainHeightMapDesc};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let map = TerrainHeightMapDesc::new(vec2(0.0, 0.0), vec2(64.0, 32.0), [65, 33]);
    ///     ctx.gfx.create_terrain_height_map(&map).unwrap();
    ///     // The first tile (0..32 m) streams out: its 32 columns go, not the 33rd.
    ///     let cleared = ctx.gfx.clear_terrain_heights(vec2(0.0, 0.0), vec2(32.0, 32.0)).unwrap();
    ///     assert_eq!(cleared, 32 * 32);
    /// });
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] if the game has no terrain height map, or the
    /// rectangle isn't finite or has its `min` past its `max`.
    pub fn clear_terrain_heights(&mut self, min: Vec2, max: Vec2) -> Result<usize, Error> {
        let desc = self.height_map_for_write(&[min, max], min, max)?;
        let Some((at, size)) = desc.block(min, max, false) else {
            return Ok(0);
        };
        let zeros = vec![0.0; size[0] as usize * size[1] as usize];
        self.put_terrain_heights(at, size, &zeros);
        Ok(zeros.len())
    }

    /// The map, if there is one and the points are finite and in order.
    fn height_map_for_write(&self, points: &[Vec2], min: Vec2, max: Vec2) -> Result<TerrainHeightMapDesc, Error> {
        let invalid = |message: &str| Err(Error::new(ErrorKind::Invalid, message));
        let Some(desc) = self.assets3d.terrain_height else {
            return invalid("there is no terrain height map to write: make one with create_terrain_height_map first");
        };
        if points.iter().any(|p| !p.is_finite()) || min.x > max.x || min.y > max.y {
            return invalid("the corner and the rectangle of a terrain height write must be finite, min before max");
        }
        Ok(desc)
    }

    fn put_terrain_heights(&mut self, at: [u32; 2], size: [u32; 2], texels: &[f32]) {
        if !self.headless
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.write_terrain_heights(at, size, texels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> TerrainHeightMapDesc {
        TerrainHeightMapDesc::new(Vec2::new(-8.0, 4.0), Vec2::new(16.0, 8.0), [17, 9])
    }

    #[test]
    fn the_first_texel_is_at_the_corner_and_the_last_at_its_far_edge() {
        let d = desc();
        assert_eq!(d.spacing(), Vec2::ONE);
        let (at, size) = d.block(d.corner, d.corner + d.size, true).unwrap();
        assert_eq!((at, size), ([0, 0], [17, 9]));
    }

    #[test]
    fn spacing_of_a_descriptor_with_zero_texels_does_not_underflow() {
        let desc = TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::ONE, [0, 0]);
        assert_eq!(desc.spacing(), Vec2::ONE);
    }

    #[test]
    fn the_byte_estimate_saturates_for_an_unrepresentably_large_map() {
        let desc = TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::ONE, [u32::MAX; 2]);
        assert_eq!(desc.bytes(), u64::MAX);
    }

    #[test]
    fn a_far_edge_that_belongs_to_the_next_tile_is_left_out_of_a_clear() {
        let d = desc();
        let (_, kept) = d.block(d.corner, d.corner + d.size, false).unwrap();
        assert_eq!(kept, [16, 8], "the last column and row stay");
        // The first tile's 8 m of the map: columns 0..8, rows all but the last.
        let (at, size) = d.block(d.corner, Vec2::new(0.0, 12.0), false).unwrap();
        assert_eq!((at, size), ([0, 0], [8, 8]));
    }

    #[test]
    fn a_block_is_clipped_to_the_map_and_empty_beside_it() {
        let d = desc();
        let (at, size) = d.block(Vec2::new(-100.0, 10.0), Vec2::new(-4.0, 100.0), true).unwrap();
        assert_eq!((at, size), ([0, 6], [5, 3]));
        assert!(d.block(Vec2::new(20.0, 4.0), Vec2::new(30.0, 12.0), true).is_none());
        assert!(d.block(Vec2::new(-8.0, 20.0), Vec2::new(8.0, 30.0), true).is_none());
        assert!(d.block(Vec2::NAN, Vec2::ONE, true).is_none(), "NaN covers nothing");
    }

    #[test]
    fn texels_hold_the_height_minus_the_height_outside() {
        let d = desc().with_outside(100.0);
        let ground = Heightfield::new(&[104.0; 9], 4.0);
        // The tile's corner at the map's corner: 5 x 5 texels of it.
        let (at, size) = d.block(d.corner, d.corner + Vec2::splat(4.0), true).unwrap();
        let texels = d.sample(&ground, d.corner, at, size);
        assert_eq!(texels.len(), 25);
        assert!(texels.iter().all(|&t| (t - 4.0).abs() < 1e-5), "104 - 100");
    }

    #[test]
    fn holes_read_as_outside() {
        let d = desc().with_outside(7.0);
        let mut heights = vec![9.0; 9];
        heights[4] = f32::NAN;
        let ground = Heightfield::new(&heights, 2.0);
        let texels = d.sample(&ground, d.corner, [0, 0], [3, 3]);
        assert!(
            texels.iter().all(|&t| t == 0.0),
            "every cell touches the middle hole: {texels:?}"
        );
    }

    #[test]
    fn a_description_that_does_not_fit_together_says_so() {
        for (bad, what) in [
            (TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::ONE, [1, 8]), "2 x 2"),
            (
                TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::new(0.0, 1.0), [8, 8]),
                "above 0",
            ),
            (TerrainHeightMapDesc::new(Vec2::NAN, Vec2::ONE, [8, 8]), "finite"),
            (
                TerrainHeightMapDesc::new(Vec2::ZERO, Vec2::ONE, [8, 8]).with_outside(f32::NAN),
                "outside",
            ),
        ] {
            let err = bad.check().unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Invalid);
            assert!(err.to_string().contains(what), "{err}");
        }
        assert!(desc().check().is_ok());
    }
}
