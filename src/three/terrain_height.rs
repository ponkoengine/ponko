//! What `src/three/terrain_height.rs` in `crates/ponko_render` leaves to the engine.

use glam::Vec2;
#[allow(unused_imports)]
pub use ponko_render::three::terrain_height::*;

use super::Heightfield;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;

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
