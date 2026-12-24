//! [`LargeTerrain`]: ground for worlds hundreds of kilometres across, a
//! quadtree of tiles streamed in and out around the camera.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use ponko_ecs::Entity;

use super::{Heightfield, Material, Mesh, MeshData, Model, ground_entity};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::streaming::Job;
use crate::texture::Texture;

#[path = "large_terrain_query.rs"]
mod query;
pub use query::{TerrainHit, TerrainSample};
#[cfg(feature = "physics3d")]
#[path = "large_terrain_colliders.rs"]
mod colliders;
#[path = "large_terrain_file.rs"]
mod of_file;
#[cfg(feature = "physics3d")]
pub use colliders::LargeTerrainColliders;

/// The most levels a [`LargeTerrain`] can have.
pub const LARGE_TERRAIN_MAX_LEVELS: u32 = 24;

/// What a [`LargeTerrain`] covers and how finely: a square of the world
/// split into a quadtree of tiles, each level twice as many tiles along
/// each side as the last, every tile with the same number of heights.
///
/// Level 0 is one tile over the whole square; level `L` has tiles
/// `size / 2^L` wide, `resolution` heights along each side, so the
/// heights at the finest level (`levels - 1`) are
/// [`finest_spacing`](Self::finest_spacing) apart. That finest level is the
/// terrain's full resolution.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::terrain::LargeTerrainDesc;
/// // 256 km from (-128 km, -128 km), down to heights 3.9 m apart.
/// let desc = LargeTerrainDesc::new(vec2(-128_000.0, -128_000.0), 256_000.0, 11);
/// assert_eq!(desc.finest_spacing(), 256_000.0 / 1024.0 / 64.0);
/// ```
///
/// New fields may be added in any release: build one with
/// [`LargeTerrainDesc::new`] and the `with_*` methods.
///
/// # Defaults and cost
///
/// 65 heights per tile side, at most 2 pixels of screen error, 8 tiles
/// building at once and 4 uploaded a frame, with shadows. A loaded tile
/// keeps its heights on the CPU (`resolution²` floats, 17 KB at 65) and a
/// mesh of `resolution²` corners plus its skirt on the GPU (about 300 KB at
/// 65). How many tiles are loaded depends on the screen error and the
/// camera's height, not on the world's size: see
/// [`LargeTerrain::stats`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct LargeTerrainDesc {
    /// The world corner (x, z) of the square: tiles run along +X and +Z
    /// from it.
    pub corner: Vec2,
    /// How wide the square is, in world units.
    pub size: f32,
    /// How many levels the quadtree has, 1 to [`LARGE_TERRAIN_MAX_LEVELS`].
    pub levels: u32,
    /// Heights along each side of a tile: one more than a power of two, 3
    /// to 257. Default 65.
    pub resolution: u32,
    /// How far, in pixels on the screen, the drawn ground may stray from
    /// the full-resolution heights: a tile splits into its four children
    /// once its error, seen from the camera, is larger. Default 2.
    pub max_screen_error: f32,
    /// How many tiles may be building on worker threads at once. Default 8.
    pub max_loading: u32,
    /// How many built tiles go on the GPU per update. Default 4.
    pub max_uploads: u32,
    /// Whether the tiles cast shadows. Default true.
    pub shadows: bool,
}

impl LargeTerrainDesc {
    /// A square `size` wide from `corner` (x, z), with `levels` levels;
    /// everything else as by default.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let desc = ponko::terrain::LargeTerrainDesc::new(Vec2::ZERO, 4096.0, 4).with_max_screen_error(1.0);
    /// assert_eq!(desc.resolution, 65);
    /// ```
    #[must_use]
    pub fn new(corner: Vec2, size: f32, levels: u32) -> Self {
        Self {
            corner,
            size,
            levels,
            resolution: 65,
            max_screen_error: 2.0,
            max_loading: 8,
            max_uploads: 4,
            shadows: true,
        }
    }

    with_fields! {
        /// Sets [`resolution`](Self::resolution), the heights along each side of a tile.
        resolution: u32 => with_resolution;
        /// Sets [`max_screen_error`](Self::max_screen_error), in pixels.
        max_screen_error: f32 => with_max_screen_error;
        /// Sets [`max_loading`](Self::max_loading), the tiles building at once.
        max_loading: u32 => with_max_loading;
        /// Sets [`max_uploads`](Self::max_uploads), the tiles uploaded per update.
        max_uploads: u32 => with_max_uploads;
        /// Sets [`shadows`](Self::shadows).
        shadows: bool => with_shadows;
    }

    /// How far apart the heights of the finest level are: the terrain's
    /// full resolution.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let desc = ponko::terrain::LargeTerrainDesc::new(Vec2::ZERO, 1024.0, 3).with_resolution(33);
    /// assert_eq!(desc.finest_spacing(), 8.0);
    /// ```
    #[must_use]
    pub fn finest_spacing(&self) -> f32 {
        self.tile_size(self.levels.saturating_sub(1)) / (self.resolution.max(2) - 1) as f32
    }

    /// The fewest levels for heights at most `spacing` apart over a square
    /// `size` wide with `resolution` heights per tile side.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::LargeTerrainDesc;
    /// // 256 km down to 2 m: 2048 tiles of 64 cells along a side, 12 levels.
    /// assert_eq!(LargeTerrainDesc::levels_for(256_000.0, 65, 2.0), 12);
    /// ```
    #[must_use]
    pub fn levels_for(size: f32, resolution: u32, spacing: f32) -> u32 {
        let cells = f64::from(size) / f64::from(resolution.max(2) - 1) / f64::from(spacing.max(f32::MIN_POSITIVE));
        let doublings = cells.max(1.0).log2().ceil() as u32;
        (doublings + 1).min(LARGE_TERRAIN_MAX_LEVELS)
    }

    /// How wide a tile of `level` is.
    fn tile_size(&self, level: u32) -> f32 {
        (f64::from(self.size) / f64::from(1u32 << level.min(31))) as f32
    }

    /// Says what's wrong, if anything.
    pub(crate) fn check(&self) -> Result<(), String> {
        let positive = |v: f32| v > 0.0 && v.is_finite();
        if !positive(self.size) {
            return Err(format!("the size must be above 0 (got {})", self.size));
        }
        if !self.corner.is_finite() {
            return Err(format!("the corner must be finite (got {})", self.corner));
        }
        if !(1..=LARGE_TERRAIN_MAX_LEVELS).contains(&self.levels) {
            return Err(format!(
                "a large terrain has 1 to {LARGE_TERRAIN_MAX_LEVELS} levels (got {})",
                self.levels
            ));
        }
        let cells = self.resolution.wrapping_sub(1);
        if !(2..=256).contains(&cells) || !cells.is_power_of_two() {
            return Err(format!(
                "a tile's resolution is one more than a power of two, 3 to 257 (got {})",
                self.resolution
            ));
        }
        if !positive(self.max_screen_error) {
            return Err(format!(
                "the screen error must be above 0 pixels (got {})",
                self.max_screen_error
            ));
        }
        if self.max_loading == 0 || self.max_uploads == 0 {
            return Err(format!(
                "at least one tile must load and upload at a time (got {} and {})",
                self.max_loading, self.max_uploads
            ));
        }
        Ok(())
    }
}

/// A square of heights a [`LargeTerrain`] asks the game for:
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
}

/// What a [`LargeTerrain`] holds and did, from [`LargeTerrain::stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct LargeTerrainStats {
    /// Tiles on the GPU (drawn, or kept for a while).
    pub loaded: usize,
    /// Tiles drawn now.
    pub drawn: usize,
    /// Tiles building on worker threads, or built and waiting to upload.
    pub loading: usize,
    /// The finest level drawn now.
    pub finest_level: u32,
    /// Bytes of heights and built meshes kept on the CPU.
    pub cpu_bytes: u64,
    /// Bytes of the loaded tiles' vertex and index buffers on the GPU.
    pub gpu_bytes: u64,
    /// Tiles uploaded by the last update.
    pub uploads: u32,
    /// Tiles freed by the last update.
    pub frees: u32,
    /// Time the last update took on the game's thread, uploads included, in
    /// milliseconds.
    pub update_ms: f32,
    /// Loaded tiles waiting for new data after
    /// [`LargeTerrain::refresh_region`]: still to build, building, or built
    /// and waiting for the other tiles of the same refresh. They draw their
    /// old data meanwhile.
    pub refreshing: usize,
    /// Tiles the last update swapped their refreshed data in for.
    pub swaps: u32,
    /// Tile builds started since the terrain was made, first loads and
    /// refreshes together: a tile no refresh touched is built once while it
    /// stays loaded.
    pub builds: u64,
    /// Heightfield colliders it has now (`with_colliders`, with the
    /// `physics3d` feature).
    pub colliders: usize,
}

/// The finest loaded tile under a point, from
/// [`LargeTerrain::finest_tile_at`]: what a
#[cfg_attr(
    feature = "physics3d",
    doc = " [`TerrainCollider`](crate::d3::TerrainCollider) for the ground there is made"
)]
#[cfg_attr(not(feature = "physics3d"), doc = " `TerrainCollider` for the ground there is made")]
/// from.
///
/// Only the terrain makes one, and it can gain fields in a minor release (it
/// is `#[non_exhaustive]`).
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct LargeTerrainTile<'a> {
    /// The tile's quadtree level.
    pub level: u32,
    /// Where its corner is drawn (its world position less the engine's
    /// world origin and the terrain's own [`offset`](LargeTerrain::offset)).
    pub corner: Vec3,
    /// How wide it is.
    pub size: f32,
    /// Its heights, from its corner.
    pub heightfield: &'a Heightfield,
}

/// Fills a region's heights; shared by the worker threads.
type Fill = Arc<dyn Fn(&TerrainRegion, &mut [f32]) + Send + Sync>;

/// Fills a tile's colours (RGBA); shared by the worker threads.
type ColorFill = Arc<dyn Fn(&TerrainRegion, &mut [u8]) + Send + Sync>;

/// The most pixels along a side of a tile's colour image.
const MAX_COLOR_SIZE: u32 = 2048;

/// A tile: level, then column and row within the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    level: u32,
    x: u32,
    z: u32,
}

impl Key {
    const ROOT: Key = Key { level: 0, x: 0, z: 0 };

    fn parent(self) -> Key {
        Key {
            level: self.level.saturating_sub(1),
            x: self.x / 2,
            z: self.z / 2,
        }
    }

    fn children(self) -> [Key; 4] {
        let (level, x, z) = (self.level + 1, self.x * 2, self.z * 2);
        [
            Key { level, x, z },
            Key { level, x: x + 1, z },
            Key { level, x, z: z + 1 },
            Key {
                level,
                x: x + 1,
                z: z + 1,
            },
        ]
    }
}

/// A tile built on a worker: its mesh, heights and error.
struct Built {
    mesh: MeshData,
    heights: Vec<f32>,
    /// How far its mesh strays from the next finer level (0 at the finest).
    error: f32,
    /// Its lowest and highest heights.
    min_y: f32,
    max_y: f32,
    /// Its colours (RGBA, the terrain's colour size squared), when the
    /// terrain has colours.
    colors: Option<Vec<u8>>,
}

impl Built {
    fn cpu_bytes(&self) -> u64 {
        self.heights.len() as u64 * 4
            + super::mesh_gpu_bytes(&self.mesh)
            + self.colors.as_ref().map_or(0, |c| c.len() as u64)
    }
}

/// What a tile has on the GPU: its mesh and, with colours, its colour
/// image and the material that shows it.
struct GpuTile {
    mesh: Mesh,
    paint: Option<(Texture, Material)>,
    bytes: u64,
}

/// A tile's data as drawn: its GPU things (none for a tile that's all
/// holes), its heights and what the quadtree reads of them.
struct TileData {
    gpu: Option<GpuTile>,
    /// Which upload this is (each upload gets the next number), so what
    /// was made from the tile's heights can tell they changed.
    #[cfg_attr(not(feature = "physics3d"), allow(dead_code))]
    stamp: u64,
    ground: Heightfield,
    error: f32,
    min_y: f32,
    max_y: f32,
}

struct Loaded {
    data: TileData,
    /// Its entity, while it has a mesh.
    entity: Option<Entity>,
    /// Drawn now.
    shown: bool,
    /// Draw this update.
    draw: bool,
    /// Its children are drawn instead (kept for the hysteresis).
    split: bool,
    /// New data on the way after a refresh.
    refresh: Option<Box<Refresh>>,
    /// The lowest and highest heights of its own and its loaded
    /// descendants' (for skipping it along a ray).
    tree_min: f32,
    tree_max: f32,
}

/// A loaded tile's refresh: newer data being built and uploaded while the
/// old data draws. Refreshes are numbered in the order they were asked for.
#[derive(Default)]
struct Refresh {
    /// The newest refresh over the tile.
    want: u64,
    /// The newest refresh before the tile's last build started.
    have: u64,
    /// The refreshes over the tile its uploaded data doesn't reflect yet.
    calls: Vec<u64>,
    /// The refreshes its uploaded data reflects whose other tiles aren't
    /// all uploaded yet: it swaps in when the first of them is done.
    done: Vec<u64>,
    building: Option<(Job<Built>, u64)>,
    built: Option<(Box<Built>, u64)>,
    /// Uploaded, waiting to swap in.
    next: Option<(Box<TileData>, u64)>,
}

impl Refresh {
    fn finished(&self) -> bool {
        self.have >= self.want
            && self.calls.is_empty()
            && self.building.is_none()
            && self.built.is_none()
            && self.next.is_none()
    }
}

enum State {
    Loading(Job<Built>),
    Ready(Box<Built>),
    Loaded(Box<Loaded>),
}

/// Where a terrain is seen from, in its own coordinates.
#[derive(Clone, Copy, Debug)]
struct Eye {
    at: Vec3,
    /// How many pixels a world unit takes on the screen, one unit away.
    pixels: f32,
}

impl Eye {
    /// An eye that sees `fov` (radians) over `height` pixels.
    fn new(at: Vec3, fov: f32, height: f32) -> Self {
        let fov = fov.clamp(1e-3, 3.1);
        Self {
            at,
            pixels: height.max(1.0) / (2.0 * (fov * 0.5).tan()),
        }
    }
}

struct Node {
    state: State,
    /// The last update that needed it.
    used: u64,
}

/// Once split, a tile stays split until its error falls below this share
/// of the limit, so it doesn't flicker between levels at the boundary.
const MERGE_BELOW: f32 = 0.7;
/// A tile keeps its loaded children while its error is above this share
/// of the limit (they'll likely be needed again soon).
const KEEP_CHILDREN_ABOVE: f32 = 0.5;

/// Ground for a world hundreds of kilometres across: a quadtree of
/// terrain tiles, finer near the camera and coarser far away, built from
/// heights the game provides on worker threads, uploaded a few a frame,
/// and freed when no longer needed.
///
/// Make it with a [`LargeTerrainDesc`], a material and a function that
/// fills a [`TerrainRegion`] with heights; then call
/// [`update`](Self::update) every frame. Each update picks the tiles to
/// draw so that the ground strays at most
/// [`max_screen_error`](LargeTerrainDesc::max_screen_error) pixels from the
/// full-resolution heights, asks for the tiles it lacks (coarser and nearer
/// first) and frees those it no longer needs. A tile's four children are
/// drawn only once all four are loaded, so the ground never has a hole or
/// an overlap. Skirts hang down from every tile's edges, as deep as the
/// gap to a coarser neighbour can be there, so there are no cracks between
/// levels.
///
/// [`with_colors`](Self::with_colors) gives every tile, at every level, a
/// colour image of its own from a second function, and
/// [`refresh_region`](Self::refresh_region) rebuilds the loaded tiles over
/// an area whose heights or colours changed, swapping each in when ready.
///
/// For a world of a few kilometres, [`TerrainTile`](crate::terrain::TerrainTile)s and a
/// [`FarTerrain`](crate::terrain::FarTerrain) give the game more control (the guide's
/// "Large terrain" compares them).
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
/// Game::new("t", 640, 360).run_headless_with(0, |ctx| {
///     let ground = ctx.gfx.default_material();
///     // 64 km with heights down to 8 m apart.
///     let desc = LargeTerrainDesc::new(vec2(-32_000.0, -32_000.0), 64_000.0, 8).with_resolution(17);
///     let mut terrain = LargeTerrain::new(desc, ground, |region: &TerrainRegion, out: &mut [f32]| {
///         let n = region.count();
///         for (k, h) in out.iter_mut().enumerate() {
///             let p = region.point(k % n, k / n);
///             *h = (p.x * 0.002).sin() * 80.0 + (p.y * 0.0017).cos() * 60.0;
///         }
///     });
///     ctx.scene3d.camera.position = vec3(0.0, 150.0, 0.0);
///     // Each frame (here: until everything it wants is in).
///     while !terrain.is_settled() {
///         terrain.update(ctx);
///     }
///     assert!(terrain.stats().drawn > 0);
///     assert!(terrain.height_at(0.0, 0.0).is_some());
/// });
/// ```
pub struct LargeTerrain {
    desc: LargeTerrainDesc,
    material: Material,
    fill: Fill,
    /// Pixels along a tile's colour image and the function that fills it.
    colors: Option<(u32, ColorFill)>,
    nodes: HashMap<Key, Node>,
    frame: u64,
    /// The terrain's own offset, on top of the engine's origin ([`LargeTerrain::set_offset`]).
    offset: Vec3,
    /// The engine's world origin at the last update.
    engine_origin: DVec3,
    layers: crate::camera::RenderLayers,
    /// Where its corner is placed instead, for the ground of an entity: the
    /// engine's origin and the terrain's own offset count for nothing then.
    place: Option<Transform3D>,
    /// How far the ground goes from the corner, for one that ends within a
    /// tile.
    limit: f32,
    /// Skirts on the tiles (off only for the render test's negative control).
    pub(crate) skirts: bool,
    stats: LargeTerrainStats,
    /// Tile builds started so far.
    builds: u64,
    /// The last refresh's number (0: none yet).
    last_refresh: u64,
    /// Refreshes whose loaded tiles aren't all uploaded yet: their number
    /// and how many tiles they still wait for.
    refreshes: Vec<(u64, u32)>,
    /// A refresh may have left tiles to rebuild.
    stale: bool,
    /// Its entities in the world, see [`Self::forget_replaced`].
    owned: ground_entity::Owned,
    /// Loaded tiles may be without their entity.
    respawn: bool,
    /// Tile uploads so far: the last [`TileData::stamp`].
    stamps: u64,
    /// The physics ground round the collider foci, when on.
    #[cfg(feature = "physics3d")]
    colliders: Option<Box<colliders::Colliders>>,
    // Kept between updates, so steady flying allocates nothing.
    stack: Vec<Key>,
    wanted: Vec<(u32, f32, Key)>,
    ready: Vec<(u32, f32, Key)>,
    gone: Vec<Key>,
    /// Refreshes all of whose tiles were uploaded this update.
    completed: Vec<u64>,
    /// Tiles loaded, freed or swapped this update, whose ancestors'
    /// bounds may have changed.
    touched: Vec<Key>,
    /// Rectangles (world x, z: min then max) to keep the finest tiles
    /// loaded over at the next update.
    requests: Vec<[f64; 4]>,
    /// Every texture, material and mesh made, in order (for render tests).
    #[cfg(test)]
    pub(crate) uploaded: Vec<TestUpload>,
}

/// What a terrain made, for the render tests to make the same on their GPU.
#[cfg(test)]
pub(crate) enum TestUpload {
    Texture(Texture, u32, Vec<u8>),
    Material(Material, Box<super::MaterialDesc>),
    Mesh(Mesh, Box<MeshData>, Material),
}

impl std::fmt::Debug for LargeTerrain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LargeTerrain")
            .field("desc", &self.desc)
            .field("offset", &self.offset)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl LargeTerrain {
    /// A terrain over `desc`'s square, drawn with `material` (the terrain
    /// material, or any other), with heights from `fill`. `fill` runs on
    /// worker threads, several at once: it fills `out` (`count²` heights)
    /// for the region it's given, and must give the same height for the
    /// same point every time, until a [`refresh_region`](Self::refresh_region)
    /// over that point. Nothing is loaded until the first
    /// [`update`](Self::update).
    ///
    /// # Panics
    ///
    /// If the description doesn't fit together (see
    /// [`try_new`](Self::try_new)).
    #[must_use]
    pub fn new(
        desc: LargeTerrainDesc,
        material: Material,
        fill: impl Fn(&TerrainRegion, &mut [f32]) + Send + Sync + 'static,
    ) -> Self {
        Self::try_new(desc, material, fill).unwrap_or_else(|e| panic!("ponko: LargeTerrain::new: {e}"))
    }

    /// [`new`](Self::new) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a size
    /// not above 0, a corner not finite, levels outside 1 to
    /// [`LARGE_TERRAIN_MAX_LEVELS`], a resolution that isn't one more than
    /// a power of two from 3 to 257, a screen error not above 0, or no
    /// tiles loading or uploading at a time.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{LargeTerrain, LargeTerrainDesc};
    /// # fn f(ground: ponko::render::Material) {
    /// let bad = LargeTerrainDesc::new(Vec2::ZERO, 1000.0, 4).with_resolution(50);
    /// let err = LargeTerrain::try_new(bad, ground, |_, _| {}).unwrap_err();
    /// assert_eq!(err.kind(), ErrorKind::Invalid);
    /// # }
    /// ```
    pub fn try_new(
        desc: LargeTerrainDesc,
        material: Material,
        fill: impl Fn(&TerrainRegion, &mut [f32]) + Send + Sync + 'static,
    ) -> Result<Self, crate::error::Error> {
        desc.check()
            .map_err(|e| crate::error::Error::new(crate::error::ErrorKind::Invalid, e))?;
        Ok(Self {
            desc,
            material,
            fill: Arc::new(fill),
            colors: None,
            nodes: HashMap::new(),
            frame: 0,
            offset: Vec3::ZERO,
            engine_origin: DVec3::ZERO,
            layers: crate::camera::RenderLayers::DEFAULT,
            place: None,
            limit: f32::INFINITY,
            skirts: true,
            stats: LargeTerrainStats::default(),
            builds: 0,
            last_refresh: 0,
            refreshes: Vec::new(),
            stale: false,
            owned: ground_entity::Owned::new(),
            respawn: false,
            stamps: 0,
            #[cfg(feature = "physics3d")]
            colliders: None,
            stack: Vec::new(),
            wanted: Vec::new(),
            ready: Vec::new(),
            gone: Vec::new(),
            completed: Vec::new(),
            touched: Vec::new(),
            requests: Vec::new(),
            #[cfg(test)]
            uploaded: Vec::new(),
        })
    }

    /// Gives every tile a colour image of its own, `size` × `size` pixels
    /// whatever the tile's level, filled by `colors` on the worker threads
    /// with the tile's heights. Near the camera, fine tiles show fine
    /// colours; far away, coarse tiles show the same ground in fewer
    /// pixels, so the far view is coloured too.
    ///
    /// `colors` fills `out` (`count² × 4` bytes, RGBA, sRGB, row after row
    /// along +Z) for the region it's given: pixel `(i, j)` is the colour
    /// at `region.point(i, j)`. The first and last pixels lie on the
    /// tile's edges, so neighbours of the same level show the same colour
    /// where they meet. It must give the same colour for the same point
    /// every time, until a [`refresh_region`](Self::refresh_region) over it.
    ///
    /// Each tile is drawn with a material of its own: the terrain's
    /// material with the tile's image as its
    /// [`texture`](crate::render::MaterialDesc::texture), read with the
    /// tile's texture coordinates. The built-in material multiplies its
    /// colour by it; the [terrain material](crate::gfx::Graphics::create_terrain_material)
    /// and custom shaders get it in `s.albedo`. A tile's material copies the
    /// terrain's when the tile is uploaded, so a later change to the
    /// terrain's material reaches the tiles uploaded after it (refresh the
    /// region to see it sooner). The image and the material
    /// are made with the tile's mesh (one upload of
    /// [`max_uploads`](LargeTerrainDesc::max_uploads)) and freed with it.
    /// Each costs about `size² × 5.3` bytes on the GPU (mipmaps included):
    /// 22 KB at 64.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
    /// # fn f(ground: ponko::render::Material) {
    /// let desc = LargeTerrainDesc::new(Vec2::ZERO, 8192.0, 6);
    /// let terrain = LargeTerrain::new(desc, ground, |_: &TerrainRegion, out: &mut [f32]| out.fill(0.0))
    ///     // West of x = 4 km meadow, east of it sand.
    ///     .with_colors(32, |region: &TerrainRegion, out: &mut [u8]| {
    ///         let n = region.count();
    ///         for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
    ///             let p = region.point(k % n, k / n);
    ///             let rgba = if p.x < 4096.0 { [70, 120, 40, 255] } else { [200, 180, 120, 255] };
    ///             *pixel = rgba;
    ///         }
    ///     });
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If `size` isn't 2 to 2048, or the terrain has been updated already
    /// (call it where you make the terrain).
    #[must_use]
    pub fn with_colors(
        mut self,
        size: u32,
        colors: impl Fn(&TerrainRegion, &mut [u8]) + Send + Sync + 'static,
    ) -> Self {
        assert!(
            (2..=MAX_COLOR_SIZE).contains(&size),
            "ponko: LargeTerrain::with_colors: a tile's colour image is 2 to {MAX_COLOR_SIZE} pixels along a side (got {size})"
        );
        assert!(
            self.frame == 0,
            "ponko: LargeTerrain::with_colors: call it where you make the terrain, before its first update"
        );
        self.colors = Some((size, Arc::new(colors)));
        self
    }

    /// Its description.
    #[must_use]
    pub fn desc(&self) -> &LargeTerrainDesc {
        &self.desc
    }

    /// Picks the tiles to draw for the 3D camera
    /// (`ctx.scene3d.camera`: its position, `fov_y` and the window's
    /// height), uploads tiles that finished building, asks for those it
    /// lacks and frees those it no longer needs. Call it once a frame.
    ///
    /// # Panics
    ///
    /// If the material comes from another game.
    pub fn update(&mut self, ctx: &mut Ctx) {
        let eye = ctx.scene3d.camera.position;
        self.update_from(ctx, eye);
    }

    /// [`update`](Self::update) for an eye at `eye` (where it's drawn,
    /// like the camera's position) instead of the camera's position, with
    /// the camera's `fov_y` and the window's height.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &mut ponko::terrain::LargeTerrain, player: Vec3) {
    /// terrain.update_from(ctx, player + vec3(0.0, 2.0, 0.0));
    /// # }
    /// ```
    pub fn update_from(&mut self, ctx: &mut Ctx, eye: Vec3) {
        let height = ctx.window_size().y;
        let fov = ctx.scene3d.camera.fov_y;
        self.update_seen(ctx, eye, fov, height);
    }

    /// [`update`](Self::update) for `camera` instead of the 3D camera: its
    /// position, its `fov_y` and the height of its part of the window choose
    /// the detail. For a terrain another camera draws, such as a
    /// [`TargetCamera`](crate::render::TargetCamera)'s, a camera fading in
    /// over the main one (the flat side of a
    /// [`Handover`](crate::planet::Handover), whose main camera still
    /// shows the globe) or a split screen's: the tiles are those that
    /// camera needs, so when it takes over as the main camera nothing
    /// changes. A copy of the main camera keeps its window; give a camera
    /// that fills a render target of another size the same field of view
    /// it is drawn with.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &mut ponko::terrain::LargeTerrain, views: &ponko::planet::HandoverViews) {
    /// // The flat map's camera, drawn into a target while the globe fades out.
    /// let mut flat = ctx.scene3d.camera;
    /// views.flat.apply(&mut flat, ctx.gfx.world_origin());
    /// terrain.update_for(ctx, &flat);
    /// # }
    /// ```
    pub fn update_for(&mut self, ctx: &mut Ctx, camera: &crate::three::Camera3D) {
        let height = camera.viewport().y;
        let height = if height > 0.0 { height } else { ctx.window_size().y };
        self.update_seen(ctx, camera.position, camera.fov_y, height);
    }

    /// The update for an eye at `eye` seeing `fov` (radians) over `height`
    /// pixels.
    fn update_seen(&mut self, ctx: &mut Ctx, eye: Vec3, fov: f32, height: f32) {
        let start = crate::perf::Instant::now();
        self.frame += 1;
        // The engine's origin moved every tile's transform with it already.
        self.engine_origin = ctx.gfx.world_origin().position();
        self.forget_replaced(ctx);
        self.respawn_tiles(ctx);
        let world_eye = (self.total_origin() + eye.as_dvec3()).as_vec3();
        self.update_eyes(ctx, &[Eye::new(world_eye, fov, height)], start);
    }

    /// The update for eyes in the terrain's own coordinates.
    fn update_eyes(&mut self, ctx: &mut Ctx, eyes: &[Eye], start: crate::perf::Instant) {
        let frame = self.frame;
        self.collect_built();
        #[cfg(feature = "physics3d")]
        self.want_collider_tiles(ctx);
        let uploads = self.upload_ready(ctx, eyes);
        self.choose(eyes, frame);
        self.want_requests(eyes, frame);
        let frees = self.apply(ctx, frame);
        let swaps = self.swap_completed(ctx);
        self.start_loading(frame, eyes);
        self.update_bounds();
        #[cfg(feature = "physics3d")]
        self.update_colliders(ctx);
        let elapsed = start.elapsed().as_secs_f32() * 1000.0;
        self.refresh_stats(uploads, frees, swaps, elapsed);
    }

    /// Moves the built tiles that finished building out of their jobs.
    fn collect_built(&mut self) {
        for node in self.nodes.values_mut() {
            match &mut node.state {
                State::Loading(job) => {
                    if let Some(built) = job.take() {
                        node.state = State::Ready(Box::new(built));
                    }
                }
                State::Loaded(tile) => {
                    if let Some(refresh) = tile.refresh.as_deref_mut()
                        && let Some((job, after)) = &mut refresh.building
                        && let Some(built) = job.take()
                    {
                        // A newer build replaces an older one not yet uploaded.
                        refresh.built = Some((Box::new(built), *after));
                        refresh.building = None;
                    }
                }
                State::Ready(_) => {}
            }
        }
    }

    /// Puts up to `max_uploads` built tiles on the GPU, coarser and nearer
    /// first (new tiles and refreshed ones alike); returns how many.
    fn upload_ready(&mut self, ctx: &mut Ctx, eyes: &[Eye]) -> u32 {
        self.ready.clear();
        for (&key, node) in &self.nodes {
            let bounds = match &node.state {
                State::Ready(built) => Some((built.min_y, built.max_y)),
                State::Loaded(tile) => match tile.refresh.as_deref() {
                    Some(Refresh {
                        built: Some((built, _)),
                        next: None,
                        ..
                    }) => Some((built.min_y, built.max_y)),
                    _ => None,
                },
                State::Loading(_) => None,
            };
            if let Some((min_y, max_y)) = bounds {
                let distance = self.distance(key, min_y, max_y, eyes);
                self.ready.push((key.level, distance, key));
            }
        }
        self.ready
            .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut uploads = 0;
        for k in 0..self.ready.len().min(self.desc.max_uploads as usize) {
            let key = self.ready[k].2;
            match self.nodes.get_mut(&key).map(|n| &mut n.state) {
                Some(State::Ready(_)) => {
                    let Some(Node {
                        state: State::Ready(built),
                        used,
                    }) = self.nodes.remove(&key)
                    else {
                        continue;
                    };
                    let data = self.upload_tile(ctx, key, *built);
                    let entity = data.gpu.as_ref().map(|gpu| self.spawn_tile(ctx, key, gpu.mesh, false));
                    let (tree_min, tree_max) = (data.min_y, data.max_y);
                    let state = State::Loaded(Box::new(Loaded {
                        data,
                        entity,
                        shown: false,
                        draw: false,
                        split: false,
                        refresh: None,
                        tree_min,
                        tree_max,
                    }));
                    self.nodes.insert(key, Node { state, used });
                    self.touched.push(key);
                }
                Some(State::Loaded(tile)) => {
                    let Some((built, after)) = tile.refresh.as_deref_mut().and_then(|r| r.built.take()) else {
                        continue;
                    };
                    let data = self.upload_tile(ctx, key, *built);
                    let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) else {
                        free_gpu(ctx, data.gpu);
                        continue;
                    };
                    let Some(refresh) = tile.refresh.as_deref_mut() else {
                        free_gpu(ctx, data.gpu);
                        continue;
                    };
                    refresh.next = Some((Box::new(data), after));
                    // The refreshes up to the one its build started after
                    // have this tile's new data now.
                    let refreshes = &mut self.refreshes;
                    let completed = &mut self.completed;
                    let done = &mut refresh.done;
                    refresh.calls.retain(|&call| {
                        if call > after {
                            return true;
                        }
                        done.push(call);
                        tile_arrived(refreshes, completed, call);
                        false
                    });
                }
                _ => continue,
            }
            uploads += 1;
        }
        uploads
    }

    /// Puts `built`'s mesh (and colour image and material, with colours) on
    /// the GPU.
    fn upload_tile(&mut self, ctx: &mut Ctx, key: Key, built: Built) -> TileData {
        let Built {
            mesh,
            heights,
            error,
            min_y,
            max_y,
            colors,
        } = built;
        let gpu = (!mesh.indices.is_empty()).then(|| {
            let mut bytes = super::mesh_gpu_bytes(&mesh);
            let paint = match (&self.colors, colors) {
                (Some((size, _)), Some(chain)) => {
                    let texture = ctx.gfx.create_texture_with_mips(*size, *size, &chain);
                    let mut desc = ctx
                        .gfx
                        .assets3d
                        .material_descs
                        .get(&self.material.id)
                        .cloned()
                        .unwrap_or_default();
                    desc.texture = Some(texture);
                    #[cfg(test)]
                    self.uploaded.push(TestUpload::Texture(
                        texture,
                        *size,
                        chain[..(*size * *size * 4) as usize].to_vec(),
                    ));
                    let material = ctx.gfx.create_material(desc);
                    #[cfg(test)]
                    self.uploaded.push(TestUpload::Material(material, Box::new(desc)));
                    // RGBA with its mipmaps.
                    bytes += crate::inventory::mip_chain_bytes(*size, *size, 4);
                    Some((texture, material))
                }
                _ => None,
            };
            let material = paint.map_or(self.material, |(_, m)| m);
            let made = ctx.gfx.create_mesh(&mesh, material);
            #[cfg(test)]
            self.uploaded
                .push(TestUpload::Mesh(made, Box::new(mesh.clone()), material));
            GpuTile {
                mesh: made,
                paint,
                bytes,
            }
        });
        self.stamps += 1;
        TileData {
            gpu,
            stamp: self.stamps,
            ground: Heightfield::from_vec(heights, self.desc.tile_size(key.level)),
            error,
            min_y,
            max_y,
        }
    }

    /// A tile's entity, showing `mesh` when `shown`.
    fn spawn_tile(&mut self, ctx: &mut Ctx, key: Key, mesh: Mesh, shown: bool) -> Entity {
        let mesh = if shown { mesh } else { Mesh::NONE };
        let at = self.tile_transform(key);
        let shadows = self.desc.shadows;
        ground_entity::spawn(&mut ctx.world, &mut self.owned, at, mesh, self.layers, shadows)
    }

    /// Forgets its entities if a load replaced the world's or a rollback
    /// went back to before they changed: the ids may name others now. First
    /// in every method that uses them.
    fn forget_replaced(&mut self, ctx: &mut Ctx) {
        if !self.owned.replaced(&mut ctx.world) {
            return;
        }
        self.respawn = true;
        for node in self.nodes.values_mut() {
            if let State::Loaded(tile) = &mut node.state {
                tile.entity = None;
            }
        }
        #[cfg(feature = "physics3d")]
        self.forget_colliders();
    }

    /// Gives the loaded tiles new entities after [`Self::forget_replaced`].
    fn respawn_tiles(&mut self, ctx: &mut Ctx) {
        if !std::mem::take(&mut self.respawn) {
            return;
        }
        let mut lost: Vec<(Key, Mesh, bool)> = self
            .nodes
            .iter()
            .filter_map(|(&key, node)| match &node.state {
                State::Loaded(tile) if tile.entity.is_none() => {
                    tile.data.gpu.as_ref().map(|gpu| (key, gpu.mesh, tile.shown))
                }
                _ => None,
            })
            .collect();
        lost.sort_unstable_by_key(|l| l.0);
        for (key, mesh, shown) in lost {
            let entity = self.spawn_tile(ctx, key, mesh, shown);
            if let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) {
                tile.entity = Some(entity);
            }
        }
    }

    /// Walks the tree from the root: marks what's needed this update and
    /// what to draw, and lists the tiles to ask for.
    fn choose(&mut self, eyes: &[Eye], frame: u64) {
        let pixels = eyes.first().map_or(1.0, |e| e.pixels);
        let limit = self.desc.max_screen_error;
        let finest = self.desc.levels - 1;
        self.wanted.clear();
        self.stack.clear();
        self.stack.push(Key::ROOT);
        while let Some(key) = self.stack.pop() {
            let Some(node) = self.nodes.get_mut(&key) else {
                // Only the root gets here unasked; children are asked for below.
                let distance = self.distance(key, 0.0, 0.0, eyes);
                self.wanted.push((key.level, distance, key));
                continue;
            };
            node.used = frame;
            let State::Loaded(tile) = &node.state else { continue };
            let (error, min_y, max_y, was_split) = (tile.data.error, tile.data.min_y, tile.data.max_y, tile.split);
            let distance = self.distance(key, min_y, max_y, eyes);
            // The error assumed against full resolution: the levels below
            // add about as much again as this one's (each halving it).
            let seen = 2.0 * error * pixels / distance.max(1e-3);
            let threshold = if was_split { limit * MERGE_BELOW } else { limit };
            let refine = key.level < finest && seen > threshold;
            let keep_children = key.level < finest && seen > limit * KEEP_CHILDREN_ABOVE;
            let mut all_in = keep_children;
            if keep_children {
                for child in key.children() {
                    let state = self.nodes.get_mut(&child).map(|c| {
                        c.used = frame;
                        matches!(c.state, State::Loaded(_))
                    });
                    all_in &= state == Some(true);
                    if refine && state.is_none() {
                        let d = self.distance(child, min_y, max_y, eyes);
                        self.wanted.push((child.level, d, child));
                    }
                }
            }
            let split = refine && all_in;
            if let Some(Node {
                state: State::Loaded(tile),
                ..
            }) = self.nodes.get_mut(&key)
            {
                tile.split = split;
                tile.draw = !split;
            }
            if split {
                self.stack.extend(key.children());
            }
        }
    }

    /// Keeps every tile over the rectangles of
    /// [`request_region`](Self::request_region), at every level, and asks
    /// for those it lacks.
    fn want_requests(&mut self, eyes: &[Eye], frame: u64) {
        let finest = self.desc.levels - 1;
        for r in 0..self.requests.len() {
            let rect = self.requests[r];
            self.stack.clear();
            self.stack.push(Key::ROOT);
            while let Some(key) = self.stack.pop() {
                if !self.overlaps(key, rect) {
                    continue;
                }
                if let Some(node) = self.nodes.get_mut(&key) {
                    node.used = frame;
                } else if !self.wanted.iter().any(|w| w.2 == key) {
                    let distance = self.distance(key, 0.0, 0.0, eyes);
                    self.wanted.push((key.level, distance, key));
                }
                if key.level < finest {
                    self.stack.extend(key.children());
                }
            }
        }
        self.requests.clear();
    }

    /// Whether `key`'s square touches `rect` (world x, z: min then max).
    fn overlaps(&self, key: Key, [x0, z0, x1, z1]: [f64; 4]) -> bool {
        let tile = f64::from(self.desc.size) / f64::from(1u32 << key.level);
        let [x, z] = self.corner_f64(key);
        x <= x1 && x + tile >= x0 && z <= z1 && z + tile >= z0
    }

    /// Brings the height bounds of the tiles loaded, freed or swapped this
    /// update, and of their ancestors, up to date.
    fn update_bounds(&mut self) {
        let finest = self.desc.levels - 1;
        for k in 0..self.touched.len() {
            let mut key = self.touched[k];
            let mut first = true;
            while let Some(State::Loaded(tile)) = self.nodes.get(&key).map(|n| &n.state) {
                let own = (tile.data.min_y, tile.data.max_y, tile.tree_min, tile.tree_max);
                let (mut lo, mut hi) = (own.0, own.1);
                if key.level < finest {
                    for child in key.children() {
                        if let Some(State::Loaded(c)) = self.nodes.get(&child).map(|n| &n.state) {
                            lo = lo.min(c.tree_min);
                            hi = hi.max(c.tree_max);
                        }
                    }
                }
                // Unchanged: its ancestors are too (but a tile just loaded
                // or swapped tells its parent either way).
                if !first && (lo, hi) == (own.2, own.3) {
                    break;
                }
                if let Some(State::Loaded(tile)) = self.nodes.get_mut(&key).map(|n| &mut n.state) {
                    tile.tree_min = lo;
                    tile.tree_max = hi;
                }
                first = false;
                if key.level == 0 {
                    break;
                }
                key = key.parent();
            }
        }
        self.touched.clear();
    }

    /// Shows and hides tiles as chosen, and frees those not needed; returns
    /// how many were freed.
    fn apply(&mut self, ctx: &mut Ctx, frame: u64) -> u32 {
        self.gone.clear();
        for (&key, node) in &mut self.nodes {
            if node.used != frame {
                self.gone.push(key);
                continue;
            }
            if let State::Loaded(tile) = &mut node.state {
                if tile.draw != tile.shown {
                    tile.shown = tile.draw;
                    self.owned.changed(&mut ctx.world);
                    if let (Some(entity), Some(gpu)) = (tile.entity, &tile.data.gpu)
                        && let Some(model) = ctx.world.get_mut::<Model>(entity)
                    {
                        model.mesh = if tile.draw { gpu.mesh } else { Mesh::NONE };
                    }
                }
                // Chosen afresh every update.
                tile.draw = false;
            }
        }
        let mut frees = 0;
        for k in 0..self.gone.len() {
            let key = self.gone[k];
            if let Some(Node {
                state: State::Loaded(tile),
                ..
            }) = self.nodes.remove(&key)
            {
                let Loaded {
                    data, entity, refresh, ..
                } = *tile;
                if let Some(entity) = entity {
                    ctx.world.despawn(entity);
                    self.owned.changed(&mut ctx.world);
                    frees += 1;
                }
                free_gpu(ctx, data.gpu);
                if key.level > 0 {
                    self.touched.push(key.parent());
                }
                if let Some(refresh) = refresh {
                    // Nothing to wait for here any more.
                    for &call in &refresh.calls {
                        tile_arrived(&mut self.refreshes, &mut self.completed, call);
                    }
                    if let Some((next, _)) = refresh.next {
                        free_gpu(ctx, next.gpu);
                    }
                }
            }
            // A job still building is dropped with its result.
        }
        frees
    }

    /// Swaps in the new data of every tile of the refreshes all of whose
    /// tiles are uploaded now, at once; returns how many tiles.
    fn swap_completed(&mut self, ctx: &mut Ctx) -> u32 {
        if self.completed.is_empty() {
            return 0;
        }
        let mut swaps = 0;
        for (&key, node) in &mut self.nodes {
            let State::Loaded(tile) = &mut node.state else { continue };
            let Some(refresh) = tile.refresh.as_deref_mut() else {
                continue;
            };
            if !refresh.done.iter().any(|c| self.completed.contains(c)) {
                continue;
            }
            let Some((next, _)) = refresh.next.take() else { continue };
            refresh.done.clear();
            let old = std::mem::replace(&mut tile.data, *next);
            self.owned.changed(&mut ctx.world);
            // The entity stays (and keeps its place); its mesh changes in
            // this same update, so no frame shows a hole.
            match (tile.entity, &tile.data.gpu) {
                (Some(entity), Some(gpu)) => {
                    if let Some(model) = ctx.world.get_mut::<Model>(entity) {
                        model.mesh = if tile.shown { gpu.mesh } else { Mesh::NONE };
                    }
                }
                (Some(entity), None) => {
                    ctx.world.despawn(entity);
                    tile.entity = None;
                }
                (None, Some(gpu)) => {
                    let [x, z] = corner_f64(&self.desc, key);
                    let corner = (DVec3::new(x, 0.0, z) - self.engine_origin - self.offset.as_dvec3()).as_vec3();
                    let at = placed(self.place, Vec3::new(x as f32, 0.0, z as f32), corner);
                    let mesh = if tile.shown { gpu.mesh } else { Mesh::NONE };
                    tile.entity = Some(ground_entity::spawn(
                        &mut ctx.world,
                        &mut self.owned,
                        at,
                        mesh,
                        self.layers,
                        self.desc.shadows,
                    ));
                }
                (None, None) => {}
            }
            free_gpu(ctx, old.gpu);
            if refresh.finished() {
                tile.refresh = None;
            }
            self.touched.push(key);
            swaps += 1;
        }
        self.refreshes.retain(|(call, _)| !self.completed.contains(call));
        self.completed.clear();
        swaps
    }

    /// Starts building the tiles asked for and the refreshed tiles to
    /// rebuild, coarser and nearer first, while fewer than `max_loading`
    /// are on the way.
    fn start_loading(&mut self, frame: u64, eyes: &[Eye]) {
        let busy = self
            .nodes
            .values()
            .filter(|n| match &n.state {
                State::Loading(_) | State::Ready(_) => true,
                State::Loaded(tile) => tile.refresh.as_deref().is_some_and(|r| r.building.is_some()),
            })
            .count();
        let room = (self.desc.max_loading as usize).saturating_sub(busy);
        if room == 0 {
            return;
        }
        if self.stale {
            // Refreshed tiles whose newest data isn't building yet.
            self.stale = false;
            for (&key, node) in &self.nodes {
                if let State::Loaded(tile) = &node.state
                    && let Some(refresh) = tile.refresh.as_deref()
                    && refresh.have < refresh.want
                {
                    self.stale = true;
                    if refresh.building.is_none() {
                        let distance = self.distance(key, tile.data.min_y, tile.data.max_y, eyes);
                        self.wanted.push((key.level, distance, key));
                    }
                }
            }
        }
        self.wanted
            .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        for k in 0..self.wanted.len().min(room) {
            let key = self.wanted[k].2;
            let job = self.spawn_build(key);
            self.builds += 1;
            match self.nodes.get_mut(&key).map(|n| &mut n.state) {
                Some(State::Loaded(tile)) => {
                    if let Some(refresh) = tile.refresh.as_deref_mut() {
                        // The build reads data at least as new as this refresh.
                        refresh.have = refresh.want;
                        refresh.building = Some((job, refresh.want));
                    }
                }
                _ => {
                    self.nodes.insert(
                        key,
                        Node {
                            state: State::Loading(job),
                            used: frame,
                        },
                    );
                }
            }
        }
    }

    /// Starts building `key` on a worker.
    fn spawn_build(&self, key: Key) -> Job<Built> {
        let region = self.region(key);
        let fill = Arc::clone(&self.fill);
        let colors = self.colors.as_ref().map(|(size, colors)| {
            let tile = f64::from(self.desc.size) / f64::from(1u32 << key.level);
            let region = TerrainRegion {
                level: key.level,
                corner: self.corner_f64(key),
                spacing: tile / f64::from(size - 1),
                count: *size as usize,
            };
            (region, Arc::clone(colors))
        });
        let shape = TileShape {
            resolution: self.desc.resolution as usize,
            size: self.desc.tile_size(key.level),
            skirts: self.skirts,
            colors: colors.as_ref().map(|c| c.0.count),
            limit: Vec2::splat(self.limit) - {
                let [x, z] = self.corner_f64(key);
                Vec2::new(x as f32, z as f32)
            },
        };
        Job::spawn(move || {
            let mut built = build(&region, &*fill, &shape);
            if let Some((region, colors)) = colors {
                let size = region.count;
                let mut rgba = vec![255; size * size * 4];
                colors(&region, &mut rgba[..]);
                // Its mipmaps too, here rather than on the GPU at upload.
                srgb_mip_chain(size, &mut rgba);
                built.colors = Some(rgba);
            }
            built
        })
    }

    fn refresh_stats(&mut self, uploads: u32, frees: u32, swaps: u32, update_ms: f32) {
        let n = self.desc.resolution as u64;
        let mut stats = LargeTerrainStats {
            uploads,
            frees,
            swaps,
            update_ms,
            builds: self.builds,
            #[cfg(feature = "physics3d")]
            colliders: self.collider_count(),
            ..Default::default()
        };
        for (key, node) in &self.nodes {
            match &node.state {
                State::Loading(_) => stats.loading += 1,
                State::Ready(built) => {
                    stats.loading += 1;
                    stats.cpu_bytes += built.cpu_bytes();
                }
                State::Loaded(tile) => {
                    stats.loaded += 1;
                    stats.cpu_bytes += n * n * 4;
                    stats.gpu_bytes += tile.data.gpu.as_ref().map_or(0, |g| g.bytes);
                    if let Some(refresh) = tile.refresh.as_deref() {
                        stats.refreshing += 1;
                        if let Some((built, _)) = &refresh.built {
                            stats.cpu_bytes += built.cpu_bytes();
                        }
                        if let Some((next, _)) = &refresh.next {
                            stats.cpu_bytes += n * n * 4;
                            stats.gpu_bytes += next.gpu.as_ref().map_or(0, |g| g.bytes);
                        }
                    }
                    if tile.shown {
                        stats.drawn += 1;
                        stats.finest_level = stats.finest_level.max(key.level);
                    }
                }
            }
        }
        self.stats = stats;
    }

    /// Whether it has everything it wants for the last update's eye:
    /// nothing building, waiting to upload or still to ask for, and no
    /// refresh still on the way. A loading screen can update until it is.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.frame > 0
            && self.wanted.is_empty()
            && !self.nodes.values().any(|n| match &n.state {
                State::Loading(_) | State::Ready(_) => true,
                State::Loaded(tile) => tile.refresh.is_some(),
            })
    }

    /// Builds the loaded tiles over the rectangle from `min` to `max` (x,
    /// z, where it's drawn: like [`height_at`](Self::height_at), after the
    /// engine's world origin and the terrain's own
    /// [`offset`](Self::offset)) again, at every level, for heights or
    /// colours that changed there: a crater, a flattened building site, a
    /// road's cutting, a field painted over.
    ///
    /// Change what the fill functions give first, then call it. Each tile
    /// is built again on the workers (with the tiles still to load, at most
    /// [`max_loading`](LargeTerrainDesc::max_loading) at a time) and
    /// uploaded with them (at most
    /// [`max_uploads`](LargeTerrainDesc::max_uploads) a frame). The old
    /// tiles keep drawing meanwhile; once every tile of this refresh is
    /// uploaded, they all swap in within the same update, so the ground
    /// never shows a hole or an edge half rebuilt. From then on
    /// [`height_at`](Self::height_at), [`normal_at`](Self::normal_at) and
    /// [`finest_tile_at`](Self::finest_tile_at) read the new heights.
    ///
    /// A tile still loading when the refresh comes is asked for again, so
    /// data read before the refresh never shows. A tile refreshed again
    /// while it builds is built once more after. Tiles not loaded yet get
    /// the new data when they load; tiles outside the rectangle are not
    /// rebuilt. Only tiles that read a height (including the ring one
    /// beyond their edges, for the normals) or a colour pixel inside the
    /// rectangle are rebuilt: the others' data can't change. Rebuilding a
    /// tile costs what loading it did. A small edit rebuilds a tile or a
    /// few at each fine level, and none at the coarse levels whose
    /// heights lie further apart than the edit is wide (they draw the
    /// edit from afar no differently).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &mut ponko::terrain::LargeTerrain, crater: Vec3) {
    /// // After the fill function gives the crater: the ground 30 m round it.
    /// let at = vec2(crater.x, crater.z);
    /// terrain.refresh_region(ctx, at - Vec2::splat(30.0), at + Vec2::splat(30.0));
    /// # }
    /// ```
    pub fn refresh_region(&mut self, ctx: &Ctx, min: Vec2, max: Vec2) {
        let origin = ctx.gfx.world_origin().position() + self.offset.as_dvec3();
        let lo = [
            f64::from(min.x.min(max.x)) + origin.x,
            f64::from(min.y.min(max.y)) + origin.z,
        ];
        let hi = [
            f64::from(min.x.max(max.x)) + origin.x,
            f64::from(min.y.max(max.y)) + origin.z,
        ];
        let call = self.last_refresh + 1;
        let mut tiles = 0;
        self.gone.clear();
        let desc = self.desc;
        let color_size = self.colors.as_ref().map(|(size, _)| *size as usize);
        for (&key, node) in &mut self.nodes {
            // Only a tile that reads a height or colour inside the
            // rectangle can change: a small edit leaves the coarse tiles,
            // whose points lie far apart, as they are.
            let region = region_of(&desc, key);
            let mut over = region.reads_inside(lo, hi);
            if !over && let Some(size) = color_size {
                let tile = f64::from(desc.size) / f64::from(1u32 << key.level);
                let colors = TerrainRegion {
                    level: key.level,
                    corner: corner_f64(&desc, key),
                    spacing: tile / (size - 1) as f64,
                    count: size,
                };
                over = colors.reads_inside(lo, hi);
            }
            if !over {
                continue;
            }
            match &mut node.state {
                State::Loaded(tile) => {
                    let refresh = tile.refresh.get_or_insert_with(Box::default);
                    refresh.want = call;
                    refresh.calls.push(call);
                    tiles += 1;
                }
                // Read before the refresh: ask again.
                State::Loading(_) | State::Ready(_) => self.gone.push(key),
            }
        }
        for k in 0..self.gone.len() {
            self.nodes.remove(&self.gone[k]);
        }
        if tiles > 0 {
            self.last_refresh = call;
            self.refreshes.push((call, tiles));
            self.stale = true;
        }
    }

    /// Keeps the finest tiles over the rectangle from `min` to `max` (x,
    /// z, where it's drawn) loaded through the next update, with every
    /// coarser tile over it, asking for those it lacks, whether the camera
    /// needs them or not. Call it every frame, before
    /// [`update`](Self::update), while a tool needs exact ground there (a
    /// plot being levelled, a road being laid out); once
    /// [`is_region_ready`](Self::is_region_ready) says so,
    /// [`ground_at`](Self::ground_at), [`profile`](Self::profile) and
    /// [`cast_ray`](Self::cast_ray) answer there from the finest level.
    ///
    /// The tiles load with the others, coarser and nearer first, under
    /// [`max_loading`](LargeTerrainDesc::max_loading) and
    /// [`max_uploads`](LargeTerrainDesc::max_uploads), and cost what the
    /// camera's do; tiles not needed for drawing aren't drawn. A request
    /// covers every tile over it at the finest level, so keep it to the
    /// area the tool works on: a rectangle `w` wide holds about
    /// `(w / finest tile + 1)²` of them.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &mut ponko::terrain::LargeTerrain, plot: Vec2) {
    /// let (min, max) = (plot - Vec2::splat(25.0), plot + Vec2::splat(25.0));
    /// terrain.request_region(ctx, min, max);
    /// terrain.update(ctx);
    /// if terrain.is_region_ready(min, max) {
    ///     // Exact: the finest heights, with every refresh over the plot in.
    /// }
    /// # }
    /// ```
    pub fn request_region(&mut self, ctx: &Ctx, min: Vec2, max: Vec2) {
        let origin = ctx.gfx.world_origin().position() + self.offset.as_dvec3();
        self.requests.push([
            f64::from(min.x.min(max.x)) + origin.x,
            f64::from(min.y.min(max.y)) + origin.z,
            f64::from(min.x.max(max.x)) + origin.x,
            f64::from(min.y.max(max.y)) + origin.z,
        ]);
    }

    /// Whether every point of the rectangle from `min` to `max` (x, z,
    /// where it's drawn) is answered from the finest level, with no
    /// [`refresh_region`](Self::refresh_region) over it still on the way:
    /// what [`ground_at`](Self::ground_at), [`profile`](Self::profile) and
    /// [`cast_ray`](Self::cast_ray) say there is then the terrain at full
    /// resolution, as the fill function gives it now. Parts of the
    /// rectangle outside the terrain don't count. See
    /// [`request_region`](Self::request_region).
    #[must_use]
    pub fn is_region_ready(&self, min: Vec2, max: Vec2) -> bool {
        let total = self.total_origin();
        let finest = self.desc.levels - 1;
        let side = 1u32 << finest;
        let tile = f64::from(self.desc.size) / f64::from(side);
        let index = |v: f32, origin: f64, corner: f32| {
            let t = (f64::from(v) + origin - f64::from(corner)) / tile;
            t.floor().clamp(0.0, f64::from(side - 1)) as u32
        };
        let (lo_x, hi_x) = (min.x.min(max.x), min.x.max(max.x));
        let (lo_z, hi_z) = (min.y.min(max.y), min.y.max(max.y));
        let rect = [
            f64::from(lo_x) + total.x,
            f64::from(lo_z) + total.z,
            f64::from(hi_x) + total.x,
            f64::from(hi_z) + total.z,
        ];
        if !self.overlaps(Key::ROOT, rect) {
            return true;
        }
        let (x0, x1) = (
            index(lo_x, total.x, self.desc.corner.x),
            index(hi_x, total.x, self.desc.corner.x),
        );
        let (z0, z1) = (
            index(lo_z, total.z, self.desc.corner.y),
            index(hi_z, total.z, self.desc.corner.y),
        );
        for z in z0..=z1 {
            for x in x0..=x1 {
                let mut key = Key { level: finest, x, z };
                match self.nodes.get(&key).map(|n| &n.state) {
                    Some(State::Loaded(t)) if t.refresh.is_none() => {}
                    _ => return false,
                }
                // Answers come down the chain of loaded tiles from the root.
                while key.level > 0 {
                    key = key.parent();
                    if !matches!(self.nodes.get(&key).map(|n| &n.state), Some(State::Loaded(_))) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// What it holds and what the last update did.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(terrain: &ponko::terrain::LargeTerrain) {
    /// let stats = terrain.stats();
    /// println!("{} tiles drawn, {} MB on the GPU", stats.drawn, stats.gpu_bytes >> 20);
    /// # }
    /// ```
    #[must_use]
    pub fn stats(&self) -> LargeTerrainStats {
        self.stats
    }

    /// The finest loaded tile under `(x, z)` (where it's drawn), if any:
    /// near the camera, the finest level.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &ponko::terrain::LargeTerrain, player: Vec3) {
    /// if let Some(tile) = terrain.finest_tile_at(player.x, player.z) {
    ///     println!("level {} tile at {}", tile.level, tile.corner);
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn finest_tile_at(&self, x: f32, z: f32) -> Option<LargeTerrainTile<'_>> {
        let (wx, wz) = (
            f64::from(x) + self.total_origin().x,
            f64::from(z) + self.total_origin().z,
        );
        let (u, v) = (
            (wx - f64::from(self.desc.corner.x)) / f64::from(self.desc.size),
            (wz - f64::from(self.desc.corner.y)) / f64::from(self.desc.size),
        );
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        let mut found = None;
        for level in 0..self.desc.levels {
            let side = f64::from(1u32 << level);
            let at = |t: f64| ((t * side) as u32).min((side as u32).saturating_sub(1));
            let key = Key {
                level,
                x: at(u),
                z: at(v),
            };
            match self.nodes.get(&key).map(|n| &n.state) {
                Some(State::Loaded(tile)) => found = Some((key, tile)),
                _ => break,
            }
        }
        let (key, tile) = found?;
        Some(LargeTerrainTile {
            level: key.level,
            corner: self.drawn_corner(key),
            size: self.desc.tile_size(key.level),
            heightfield: &tile.data.ground,
        })
    }

    /// The ground's height at `(x, z)` (where it's drawn) from the finest
    /// loaded tile; `None` outside the terrain, over a hole, or before
    /// anything there has loaded.
    #[must_use]
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        self.ground_at(x, z).map(|g| g.point.y)
    }

    /// Which way the ground faces at `(x, z)`, from the finest loaded tile
    /// (see [`Heightfield::normal_at`]).
    #[must_use]
    pub fn normal_at(&self, x: f32, z: f32) -> Option<Vec3> {
        self.ground_at(x, z).map(|g| g.normal)
    }

    /// An offset of the terrain's own, for a game that keeps an origin of
    /// its own instead of moving the engine's [world origin](crate::origin):
    /// every tile is drawn at its world position less `offset` (and less
    /// the engine's origin, which
    /// the terrain follows by itself: [`origin::shift`](crate::origin::shift)
    /// moves the tiles' transforms with everything else, and the next
    /// update reads the new origin). Moving it moves the tiles' entities at
    /// once; no mesh is rebuilt. Positions the terrain takes and gives (the
    /// eye, `height_at`, tile corners) are where things are drawn, after
    /// the shift.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, terrain: &mut ponko::terrain::LargeTerrain) {
    /// // The camera flew 8 km east: draw the world 8 km further west.
    /// let offset = terrain.offset() + vec3(8000.0, 0.0, 0.0);
    /// terrain.set_offset(ctx, offset);
    /// ctx.scene3d.camera.position.x -= 8000.0;
    /// # }
    /// ```
    pub fn set_offset(&mut self, ctx: &mut Ctx, offset: Vec3) {
        self.offset = offset;
        self.engine_origin = ctx.gfx.world_origin().position();
        self.forget_replaced(ctx);
        for (&key, node) in &self.nodes {
            if let State::Loaded(tile) = &node.state
                && let Some(entity) = tile.entity
                && let Some(transform) = ctx.world.get_mut::<Transform3D>(entity)
            {
                transform.position = self.drawn_corner(key);
            }
        }
        self.owned.changed(&mut ctx.world);
        #[cfg(feature = "physics3d")]
        self.place_colliders(ctx);
    }

    /// Its own offset (see [`set_offset`](Self::set_offset)); zero at first.
    #[must_use]
    pub fn offset(&self) -> Vec3 {
        self.offset
    }

    /// Puts the tiles on `layers` (default
    /// [`RenderLayers::DEFAULT`](crate::camera::RenderLayers::DEFAULT)), those
    /// loaded now and those to come.
    pub fn set_layers(&mut self, ctx: &mut Ctx, layers: crate::camera::RenderLayers) {
        self.layers = layers;
        self.forget_replaced(ctx);
        for node in self.nodes.values() {
            if let State::Loaded(tile) = &node.state
                && let Some(entity) = tile.entity
            {
                ctx.world.insert(entity, layers);
            }
        }
        self.owned.changed(&mut ctx.world);
    }

    /// The render layers its tiles are on.
    #[must_use]
    pub fn layers(&self) -> crate::camera::RenderLayers {
        self.layers
    }

    /// Despawns every tile's entity, frees its mesh (and colour image and
    /// material), despawns its colliders (with `physics3d`) and drops the
    /// tiles still building and the refreshes on the way. The next update starts again from the root.
    pub fn clear(&mut self, ctx: &mut Ctx) {
        self.forget_replaced(ctx);
        #[cfg(feature = "physics3d")]
        self.clear_colliders(ctx);
        for (_, node) in self.nodes.drain() {
            if let State::Loaded(tile) = node.state {
                let Loaded {
                    data, entity, refresh, ..
                } = *tile;
                if let Some(entity) = entity {
                    ctx.world.despawn(entity);
                }
                free_gpu(ctx, data.gpu);
                if let Some((next, _)) = refresh.and_then(|r| r.next) {
                    free_gpu(ctx, next.gpu);
                }
            }
        }
        self.owned.changed(&mut ctx.world);
        self.wanted.clear();
        self.refreshes.clear();
        self.completed.clear();
        self.touched.clear();
        self.requests.clear();
        self.stale = false;
        self.stats = LargeTerrainStats {
            builds: self.builds,
            ..LargeTerrainStats::default()
        };
    }

    /// The tiles drawn now, in no particular order.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(terrain: &ponko::terrain::LargeTerrain) {
    /// let area: f32 = terrain.drawn_tiles().map(|t| t.size * t.size).sum();
    /// # }
    /// ```
    pub fn drawn_tiles(&self) -> impl Iterator<Item = LargeTerrainTile<'_>> + '_ {
        self.nodes.iter().filter_map(|(&key, node)| match &node.state {
            State::Loaded(tile) if tile.shown => Some(LargeTerrainTile {
                level: key.level,
                corner: self.drawn_corner(key),
                size: self.desc.tile_size(key.level),
                heightfield: &tile.data.ground,
            }),
            _ => None,
        })
    }

    /// The engine's origin and the terrain's own offset, together.
    fn total_origin(&self) -> DVec3 {
        self.engine_origin + self.offset.as_dvec3()
    }

    /// Where `key`'s corner is drawn, worked out in double precision.
    fn drawn_corner(&self, key: Key) -> Vec3 {
        let [x, z] = self.corner_f64(key);
        (DVec3::new(x, 0.0, z) - self.total_origin()).as_vec3()
    }

    /// Where `key`'s entity goes.
    fn tile_transform(&self, key: Key) -> Transform3D {
        placed(self.place, self.corner(key), self.drawn_corner(key))
    }

    /// Where `key`'s corner is in the world.
    fn corner(&self, key: Key) -> Vec3 {
        let [x, z] = self.corner_f64(key);
        Vec3::new(x as f32, 0.0, z as f32)
    }

    fn corner_f64(&self, key: Key) -> [f64; 2] {
        corner_f64(&self.desc, key)
    }

    /// How far the nearest of `eyes` is from `key`'s box (heights `min_y` to
    /// `max_y`): those after the first as far as the first would see it as
    /// large as they do.
    fn distance(&self, key: Key, min_y: f32, max_y: f32, eyes: &[Eye]) -> f32 {
        let corner = self.corner(key);
        let size = self.desc.tile_size(key.level);
        let min = Vec3::new(corner.x, min_y, corner.z);
        let max = Vec3::new(corner.x + size, max_y, corner.z + size);
        let pixels = eyes.first().map_or(1.0, |e| e.pixels);
        let far = |e: &Eye| (e.at.clamp(min, max) - e.at).length() * pixels / e.pixels;
        eyes.iter().map(far).fold(f32::INFINITY, f32::min)
    }

    /// The heights to ask for to build `key`: one beyond the tile on every
    /// side, at half its spacing below the finest level.
    fn region(&self, key: Key) -> TerrainRegion {
        region_of(&self.desc, key)
    }
}

/// The place of a tile whose corner is `own` from the terrain's, with the
/// terrain at `place`; else at `drawn`.
fn placed(place: Option<Transform3D>, own: Vec3, drawn: Vec3) -> Transform3D {
    place.map_or(Transform3D::at(drawn), |t| Transform3D {
        position: t.position + t.rotation * (t.scale * own),
        ..t
    })
}

/// [`LargeTerrain::region`] for a terrain of `desc`.
fn region_of(desc: &LargeTerrainDesc, key: Key) -> TerrainRegion {
    let cells = (desc.resolution - 1) as usize;
    let tile = f64::from(desc.size) / f64::from(1u32 << key.level);
    let finer = key.level + 1 < desc.levels;
    let per = if finer { 2 } else { 1 };
    let spacing = tile / (cells * per) as f64;
    let [x, z] = corner_f64(desc, key);
    TerrainRegion {
        level: key.level,
        corner: [x - spacing, z - spacing],
        spacing,
        count: cells * per + 3,
    }
}

impl TerrainRegion {
    /// Whether any of its points lies in the rectangle from `lo` to `hi`
    /// (world x, z), or within rounding of it: the fill function gets each
    /// point in `f32`.
    fn reads_inside(&self, lo: [f64; 2], hi: [f64; 2]) -> bool {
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

/// Where `key`'s corner is in the world, in double precision.
fn corner_f64(desc: &LargeTerrainDesc, key: Key) -> [f64; 2] {
    let tile = f64::from(desc.size) / f64::from(1u32 << key.level);
    [
        f64::from(desc.corner.x) + f64::from(key.x) * tile,
        f64::from(desc.corner.y) + f64::from(key.z) * tile,
    ]
}

/// One more of refresh `call`'s tiles has its new data uploaded (or is
/// gone); once all have, the refresh goes on `completed`.
fn tile_arrived(refreshes: &mut [(u64, u32)], completed: &mut Vec<u64>, call: u64) {
    if let Some((_, left)) = refreshes.iter_mut().find(|(c, _)| *c == call) {
        *left = left.saturating_sub(1);
        if *left == 0 && !completed.contains(&call) {
            completed.push(call);
        }
    }
}

/// Adds the mipmaps of the `size` × `size` sRGB RGBA image in `rgba` after
/// it: each level half as large as the last (rounded down, at least 1),
/// down to 1 × 1, each pixel the mean of the 2 × 2 above it in linear
/// light (alpha as it is), as the GPU's mipmaps of a colour image are.
fn srgb_mip_chain(size: usize, rgba: &mut Vec<u8>) {
    let decode: [f32; 256] = std::array::from_fn(|v| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let encode = |l: f32| {
        let c = if l <= 0.003_130_8 {
            l * 12.92
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0 + 0.5).clamp(0.0, 255.0) as u8
    };
    rgba.reserve(rgba.len() / 3 + 4);
    let (mut from, mut side) = (0, size);
    while side > 1 {
        let half = (side / 2).max(1);
        let start = rgba.len();
        for y in 0..half {
            for x in 0..half {
                let mut sum = [0.0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((2 * x + dx).min(side - 1), (2 * y + dy).min(side - 1));
                    let p = from + (sy * side + sx) * 4;
                    for (c, s) in sum.iter_mut().take(3).enumerate() {
                        *s += decode[rgba[p + c] as usize];
                    }
                    sum[3] += f32::from(rgba[p + 3]);
                }
                for &s in &sum[..3] {
                    rgba.push(encode(s * 0.25));
                }
                rgba.push((sum[3] * 0.25 + 0.5) as u8);
            }
        }
        (from, side) = (start, half);
    }
}

/// Frees a tile's mesh, colour image and material.
fn free_gpu(ctx: &mut Ctx, gpu: Option<GpuTile>) {
    if let Some(gpu) = gpu {
        ctx.gfx.free(gpu.mesh);
        if let Some((texture, material)) = gpu.paint {
            ctx.gfx.free(material);
            ctx.gfx.free(texture);
        }
    }
}

/// How a tile is built, besides its heights.
struct TileShape {
    /// Heights along each side.
    resolution: usize,
    /// How wide it is.
    size: f32,
    skirts: bool,
    /// How many pixels the image of its colours has along a side, if any:
    /// its texture coordinates are on their centres then.
    colors: Option<usize>,
    /// How far (x, z) from its corner the ground goes.
    limit: Vec2,
}

/// Builds the tile `region` was made for.
fn build(
    region: &TerrainRegion,
    fill: &(dyn Fn(&TerrainRegion, &mut [f32]) + Send + Sync),
    shape: &TileShape,
) -> Built {
    let m = region.count;
    let mut fine = vec![f32::NAN; m * m];
    fill(region, &mut fine);
    build_from(&fine, m, shape)
}

/// [`build`] from the heights `fine` (`m × m`, one beyond the tile on
/// each side, at the tile's spacing or half of it).
fn build_from(fine: &[f32], m: usize, shape: &TileShape) -> Built {
    let &TileShape {
        resolution: n,
        size: tile,
        skirts,
        colors,
        limit,
    } = shape;
    let cells = n - 1;
    // Without colours, 0 to 1 over the tile; with them, from the first
    // pixel's centre to the last's, so the repeating sampler never blends
    // in the far edge.
    let (uv_from, uv_span) = match colors {
        Some(px) => (0.5 / px as f32, (px - 1) as f32 / px as f32),
        None => (0.0, 1.0),
    };
    let per = (m - 3) / cells;
    let s = tile / cells as f32;
    let f = s / per as f32;
    let at = |a: usize, b: usize| fine[b * m + a];
    let vertex = |i: usize| 1 + i * per;
    let mut heights = Vec::with_capacity(n * n);
    let mut mesh = MeshData::default();
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for j in 0..n {
        for i in 0..n {
            let (a, b) = (vertex(i), vertex(j));
            let h = at(a, b);
            heights.push(h);
            let here = if h.is_nan() { 0.0 } else { h };
            if h.is_finite() {
                min_y = min_y.min(h);
                max_y = max_y.max(h);
            }
            let solid = |v: f32| if v.is_nan() { here } else { v };
            let mut dx = (solid(at(a + 1, b)) - solid(at(a - 1, b))) / (2.0 * f);
            let mut dz = (solid(at(a, b + 1)) - solid(at(a, b - 1))) / (2.0 * f);
            // The ground ends within the tile: the rest of it lies on the
            // edge, as steep as the last points before.
            let (x, z) = (i as f32 * s, j as f32 * s);
            let before = |k: usize| mesh.normals.get(k).map_or(Vec3::Y, |n| *n / n.y.max(1e-6));
            if x > limit.x + 0.01 * s && i > 0 {
                dx = -before(j * n + i - 1).x;
            }
            if z > limit.y + 0.01 * s && j > 0 {
                dz = -before((j - 1) * n + i).z;
            }
            mesh.positions
                .push(Vec3::new(x.min(limit.x.max(0.0)), here, z.min(limit.y.max(0.0))));
            mesh.normals.push(Vec3::new(-dx, 1.0, -dz).normalize());
            let uv = Vec2::new(i as f32, j as f32) / cells as f32;
            mesh.uvs.push(Vec2::splat(uv_from) + uv * uv_span);
        }
    }
    if min_y > max_y {
        (min_y, max_y) = (0.0, 0.0);
    }
    let open = |i: usize, j: usize| !heights[j * n + i].is_nan();
    let index = |i: usize, j: usize| (j * n + i) as u32;
    let within = |k: usize, limit: f32| (k as f32) * s < limit - 0.01 * s;
    for j in (0..cells).filter(|&j| within(j, limit.y)) {
        for i in (0..cells).filter(|&i| within(i, limit.x)) {
            if open(i, j) && open(i + 1, j) && open(i, j + 1) && open(i + 1, j + 1) {
                let [a, b, c, d] = [index(i, j), index(i + 1, j), index(i, j + 1), index(i + 1, j + 1)];
                mesh.indices.extend([a, c, b, b, c, d]);
            }
        }
    }
    let ground = Heightfield::new(&heights, tile);
    // How far the mesh strays from the finer heights between its corners.
    let mut error = 0.0f32;
    if per > 1 {
        for b in 1..m - 1 {
            for a in 1..m - 1 {
                if (a - 1) % per == 0 && (b - 1) % per == 0 {
                    continue;
                }
                let v = at(a, b);
                let (x, z) = ((a - 1) as f32 * f, (b - 1) as f32 * f);
                if x > limit.x || z > limit.y {
                    continue;
                }
                match ground.height_at(x.min(tile), z.min(tile)) {
                    Some(h) if !v.is_nan() => error = error.max((v - h).abs()),
                    // A hole where there is none, or none where there is one.
                    None if !v.is_nan() => error = error.max(s),
                    Some(_) => error = error.max(s),
                    None => {}
                }
            }
        }
    }
    if skirts && !mesh.indices.is_empty() {
        // Deep enough to cover the gap to a coarser neighbour, and to a
        // finer one (its edge strays at most about twice this tile's error).
        let depth = |k: usize| 1.5 * gap_at(&heights, n, k, s).max(2.0 * error) + 0.5 * s;
        let reaches = |i: usize, j: usize| within(i.saturating_sub(1), limit.x) && within(j.saturating_sub(1), limit.y);
        add_skirts(&mut mesh, n, &|i, j| open(i, j) && reaches(i, j), &depth);
    }
    Built {
        mesh,
        heights,
        error,
        min_y,
        max_y,
        colors: None,
    }
}

/// The `k`-th point of the way around an `n × n` grid's edge.
fn around(n: usize, k: usize) -> (usize, usize) {
    let last = n - 1;
    let along = k % last;
    match k / last {
        0 => (along, 0),
        1 => (last, along),
        2 => (last - along, last),
        _ => (0, last - along),
    }
}

/// How far from the `k`-th height around the edge a coarser tile beside it
/// can lie: its edge runs straight between every 2nd, 4th, ... of these
/// heights. A neighbour more than three levels coarser is far away or nearly
/// flat, so the wide steps count for little (`s`, the spacing): they would
/// hang walls down into the caves under a hill.
fn gap_at(heights: &[f32], n: usize, k: usize, s: f32) -> f32 {
    let last = n - 1;
    let (side, i) = (k / last * last, k % last);
    let height = |i: usize| {
        let (x, z) = around(n, (side + i) % (4 * last));
        heights[z * n + x]
    };
    let mut gap = 0.0f32;
    let mut step = 2;
    while step <= last {
        // Counted from the tile's corner, also on the sides walked back.
        let back = side >= 2 * last;
        let from = if back {
            (last - i) / step * step
        } else {
            i / step * step
        };
        let to = (from + step).min(last);
        let (from, to) = if back { (last - to, last - from) } else { (from, to) };
        if from < i && i < to {
            let t = (i - from) as f32 / (to - from) as f32;
            let line = height(from) + (height(to) - height(from)) * t;
            let off = (height(i) - line).abs();
            if off > gap {
                gap = if step <= 8 { off } else { off.min(gap.max(s)) };
            }
        }
        step *= 2;
    }
    gap
}

/// A wall down from each edge of the `n × n` grid at the start of `mesh`,
/// `depth` at each point [`around`] it, facing out (as
/// [`MeshData::heightfield`] makes them).
fn add_skirts(mesh: &mut MeshData, n: usize, open: &dyn Fn(usize, usize) -> bool, depth: &dyn Fn(usize) -> f32) {
    let index = |i: usize, j: usize| (j * n + i) as u32;
    let edge: Vec<(usize, usize)> = (0..4 * (n - 1)).map(|k| around(n, k)).collect();
    let first = mesh.positions.len() as u32;
    for (k, &(i, j)) in edge.iter().enumerate() {
        let top = index(i, j) as usize;
        mesh.positions.push(mesh.positions[top] - Vec3::Y * depth(k));
        mesh.normals.push(mesh.normals[top]);
        mesh.uvs.push(mesh.uvs[top]);
    }
    for k in 0..edge.len() {
        let next = (k + 1) % edge.len();
        let ((i0, j0), (i1, j1)) = (edge[k], edge[next]);
        if !open(i0, j0) || !open(i1, j1) {
            continue;
        }
        let (a, b) = (index(i0, j0), index(i1, j1));
        let (a_low, b_low) = (first + k as u32, first + next as u32);
        mesh.indices.extend([a, b, a_low, b, b_low, a_low]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(level: u32, spacing: f64, count: usize) -> TerrainRegion {
        TerrainRegion {
            level,
            corner: [-spacing, -spacing],
            spacing,
            count,
        }
    }

    fn filled(r: &TerrainRegion, h: impl Fn(f32, f32) -> f32) -> Vec<f32> {
        let n = r.count;
        (0..n * n)
            .map(|k| {
                let p = r.point(k % n, k / n);
                h(p.x, p.y)
            })
            .collect()
    }

    /// 5 heights over 8 units.
    fn shape(skirts: bool) -> TileShape {
        TileShape {
            resolution: 5,
            size: 8.0,
            skirts,
            colors: None,
            limit: Vec2::INFINITY,
        }
    }

    #[test]
    fn ground_that_ends_within_a_tile_ends_there() {
        let r = region(0, 2.0, 4 + 3);
        let fine = filled(&r, |x, _| x.min(5.0));
        let ends = TileShape {
            limit: Vec2::new(5.0, 8.0),
            ..shape(false)
        };
        let built = build_from(&fine, r.count, &ends);
        built.mesh.check().unwrap();
        let far = built.mesh.positions.iter().map(|p| p.x).fold(0.0, f32::max);
        assert_eq!(far, 5.0);
        assert_eq!(built.mesh.indices.len(), 3 * 4 * 6, "the last column is beyond it");
    }

    #[test]
    fn a_tile_keeps_every_other_height_and_measures_its_error() {
        // 5 heights per side over 8 m, asked for at 1 m (half the 2 m spacing).
        let r = region(0, 1.0, 4 * 2 + 3);
        // A bump at (1, 1), between the tile's corners: only the finer level sees it.
        let fine = filled(&r, |x, z| if x == 1.0 && z == 1.0 { 3.0 } else { 0.0 });
        let built = build_from(&fine, r.count, &shape(true));
        assert_eq!(built.heights, vec![0.0; 25]);
        assert_eq!(built.error, 3.0);
        built.mesh.check().unwrap();
        // The finest level has nothing finer to stray from.
        let r = region(0, 2.0, 4 + 3);
        let fine = filled(&r, |x, z| (x * 0.7).sin() + z);
        assert_eq!(build_from(&fine, r.count, &shape(true)).error, 0.0);
    }

    #[test]
    fn skirts_reach_below_the_gap_to_a_coarser_neighbour() {
        // A spike in the middle of an edge. A neighbour with every 4th height
        // runs straight past it, 4 below; one with every 2nd has it too, and
        // its slopes lie 2 above the heights beside it.
        let r = region(0, 2.0, 4 + 3);
        let fine = filled(&r, |x, z| if x == 4.0 && z == 0.0 { 4.0 } else { 0.0 });
        let built = build_from(&fine, r.count, &shape(true));
        let gaps: Vec<f32> = (0..16).map(|k| gap_at(&built.heights, 5, k, 2.0)).collect();
        assert_eq!(gaps[..5], [0.0, 2.0, 4.0, 2.0, 0.0]);
        assert!(gaps[5..].iter().all(|gap| *gap == 0.0), "{gaps:?}");
        let walls = &built.mesh.positions[25..];
        assert!(walls[2].y < 0.0, "the skirt hangs below the gap ({})", walls[2].y);
        assert!(walls.iter().all(|p| p.y >= -4.0), "and no deeper than it has to");
        let bare = build_from(&fine, r.count, &shape(false));
        assert!(bare.mesh.positions.iter().all(|p| p.y >= 0.0), "no skirt");
    }

    #[test]
    fn no_walls_hang_into_the_caves_under_a_hill() {
        // 32 squares over a round hill, 1 apart.
        let r = region(0, 1.0, 32 + 3);
        let hill = |x: f32, z: f32| 40.0 - ((x - 16.0).powi(2) + (z - 16.0).powi(2)) / 60.0;
        let fine = filled(&r, hill);
        let shape = TileShape {
            resolution: 33,
            size: 32.0,
            limit: Vec2::splat(32.0),
            ..shape(true)
        };
        let built = build_from(&fine, r.count, &shape);
        for p in &built.mesh.positions[33 * 33..] {
            let deep = hill(p.x, p.z) - p.y;
            assert!((0.5..=2.1).contains(&deep), "{deep} at {p}");
        }
    }

    #[test]
    fn shared_edges_ask_for_the_same_points() {
        let desc = LargeTerrainDesc::new(Vec2::new(-128_000.0, -128_000.0), 256_000.0, 12);
        let terrain = LargeTerrain::new(desc, Material { id: 0 }, |_, _| {});
        let left = terrain.region(Key {
            level: 11,
            x: 1500,
            z: 900,
        });
        let right = terrain.region(Key {
            level: 11,
            x: 1501,
            z: 900,
        });
        // The left tile's last column (before its outer ring) is the right one's first.
        let n = left.count;
        for j in 0..n {
            assert_eq!(left.point(n - 2, j), right.point(1, j));
        }
        assert_eq!(left.spacing(), desc.finest_spacing());
        // A coarser level asks for twice its density.
        let parent = terrain.region(Key {
            level: 10,
            x: 750,
            z: 450,
        });
        assert_eq!(parent.spacing(), desc.finest_spacing());
        assert_eq!(parent.point(1, 1), left.point(1, 1));
    }

    #[test]
    fn colour_mipmaps_average_in_linear_light_down_to_one_pixel() {
        // 5 × 5 (odd sizes round down): 5, 2, 1.
        let mut rgba = vec![200u8; 5 * 5 * 4];
        srgb_mip_chain(5, &mut rgba);
        assert_eq!(rgba.len(), (25 + 4 + 1) * 4);
        assert!(rgba.iter().all(|&v| v == 200), "one colour stays that colour");
        // Black and white pixels average to half the light: sRGB 188, not 128.
        let mut checker: Vec<u8> = (0..4 * 4)
            .flat_map(|k| {
                if (k % 4 + k / 4) % 2 == 0 {
                    [0, 0, 0, 255]
                } else {
                    [255, 255, 255, 255]
                }
            })
            .collect();
        srgb_mip_chain(4, &mut checker);
        assert_eq!(checker.len() as u64, crate::inventory::mip_chain_bytes(4, 4, 4));
        let last = &checker[checker.len() - 4..];
        assert_eq!(last, &[188, 188, 188, 255]);
    }

    #[test]
    fn descriptions_that_do_not_fit_are_refused() {
        let ok = LargeTerrainDesc::new(Vec2::ZERO, 1000.0, 4);
        assert!(ok.check().is_ok());
        for bad in [
            ok.with_resolution(64),
            ok.with_resolution(2),
            ok.with_resolution(513),
            ok.with_max_screen_error(0.0),
            ok.with_max_loading(0),
            LargeTerrainDesc::new(Vec2::ZERO, 1000.0, 0),
            LargeTerrainDesc::new(Vec2::ZERO, 1000.0, 25),
            LargeTerrainDesc::new(Vec2::ZERO, -1.0, 4),
            LargeTerrainDesc::new(Vec2::NAN, 1.0, 4),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
