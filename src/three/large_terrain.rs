//! [`LargeTerrain`]: ground for worlds hundreds of kilometres across, a
//! quadtree of tiles streamed in and out around the camera.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use ponko_ecs::Entity;

use super::{Heightfield, Material, Mesh, MeshData, Model, ShadowMesh};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use crate::streaming::Job;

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

/// A tile: level, then column and row within the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    level: u32,
    x: u32,
    z: u32,
}

impl Key {
    const ROOT: Key = Key { level: 0, x: 0, z: 0 };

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
}

struct Loaded {
    /// Its entity and mesh; none for a tile that's all holes.
    shown_as: Option<(Entity, Mesh)>,
    ground: Heightfield,
    error: f32,
    min_y: f32,
    max_y: f32,
    gpu_bytes: u64,
    /// Drawn now.
    shown: bool,
    /// Draw this update.
    draw: bool,
    /// Its children are drawn instead (kept for the hysteresis).
    split: bool,
}

enum State {
    Loading(Job<Built>),
    Ready(Box<Built>),
    Loaded(Box<Loaded>),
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
/// gap to a coarser neighbour can be, so there are no cracks between
/// levels.
///
/// For a world of a few kilometres, [`TerrainTile`](crate::terrain::TerrainTile)s and a
/// [`FarTerrain`](crate::terrain::FarTerrain) give the game more control (the guide's
/// "Large terrain" compares them).
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
/// Game::new("t", 640, 360).run_headless(0, |ctx| {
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
    nodes: HashMap<Key, Node>,
    frame: u64,
    /// The terrain's own offset, on top of the engine's origin ([`LargeTerrain::set_offset`]).
    offset: Vec3,
    /// The engine's world origin at the last update.
    engine_origin: DVec3,
    layers: crate::camera::RenderLayers,
    /// Skirts on the tiles (off only for the render test's negative control).
    pub(crate) skirts: bool,
    stats: LargeTerrainStats,
    // Kept between updates, so steady flying allocates nothing.
    stack: Vec<Key>,
    wanted: Vec<(u32, f32, Key)>,
    ready: Vec<(u32, f32, Key)>,
    gone: Vec<Key>,
    /// Every mesh uploaded, in order (for render tests).
    #[cfg(test)]
    pub(crate) uploaded: Vec<MeshData>,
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
    /// same point every time. Nothing is loaded until the first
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
            nodes: HashMap::new(),
            frame: 0,
            offset: Vec3::ZERO,
            engine_origin: DVec3::ZERO,
            layers: crate::camera::RenderLayers::DEFAULT,
            skirts: true,
            stats: LargeTerrainStats::default(),
            stack: Vec::new(),
            wanted: Vec::new(),
            ready: Vec::new(),
            gone: Vec::new(),
            #[cfg(test)]
            uploaded: Vec::new(),
        })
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
        let start = crate::perf::Instant::now();
        self.frame += 1;
        let frame = self.frame;
        // The engine's origin moved every tile's transform with it already.
        self.engine_origin = ctx.gfx.world_origin().position();
        let world_eye = (self.total_origin() + eye.as_dvec3()).as_vec3();
        let height = ctx.window_size().y.max(1.0);
        let fov = ctx.scene3d.camera.fov_y.clamp(1e-3, 3.1);
        // Pixels per world unit of error, one unit from the eye.
        let pixels = height / (2.0 * (fov * 0.5).tan());
        self.collect_built();
        let uploads = self.upload_ready(ctx, world_eye);
        self.choose(world_eye, pixels, frame);
        let frees = self.apply(ctx, frame);
        self.start_loading(frame);
        let elapsed = start.elapsed().as_secs_f32() * 1000.0;
        self.refresh_stats(uploads, frees, elapsed);
    }

    /// Moves the built tiles that finished building out of their jobs.
    fn collect_built(&mut self) {
        for node in self.nodes.values_mut() {
            if let State::Loading(job) = &mut node.state
                && let Some(built) = job.take()
            {
                node.state = State::Ready(Box::new(built));
            }
        }
    }

    /// Puts up to `max_uploads` built tiles on the GPU, coarser and nearer
    /// first; returns how many.
    fn upload_ready(&mut self, ctx: &mut Ctx, eye: Vec3) -> u32 {
        self.ready.clear();
        for (&key, node) in &self.nodes {
            if let State::Ready(built) = &node.state {
                let distance = self.distance(key, built.min_y, built.max_y, eye);
                self.ready.push((key.level, distance, key));
            }
        }
        self.ready
            .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut uploads = 0;
        for k in 0..self.ready.len().min(self.desc.max_uploads as usize) {
            let key = self.ready[k].2;
            let corner = self.drawn_corner(key);
            let Some(Node {
                state: State::Ready(built),
                used,
            }) = self.nodes.remove(&key)
            else {
                continue;
            };
            let Built {
                mesh,
                heights,
                error,
                min_y,
                max_y,
            } = *built;
            let shown_as = (!mesh.indices.is_empty()).then(|| {
                let made = ctx.gfx.create_mesh(&mesh, self.material);
                let entity = ctx
                    .world
                    .spawn((Transform3D::at(corner), Model::new(Mesh::NONE), self.layers));
                if !self.desc.shadows {
                    ctx.world.insert(entity, ShadowMesh(None));
                }
                (entity, made)
            });
            let gpu_bytes = if shown_as.is_some() {
                super::mesh_gpu_bytes(&mesh)
            } else {
                0
            };
            let tile = self.desc.tile_size(key.level);
            let state = State::Loaded(Box::new(Loaded {
                shown_as,
                ground: Heightfield::new(&heights, tile),
                error,
                min_y,
                max_y,
                gpu_bytes,
                shown: false,
                draw: false,
                split: false,
            }));
            self.nodes.insert(key, Node { state, used });
            #[cfg(test)]
            if shown_as.is_some() {
                self.uploaded.push(mesh);
            }
            uploads += 1;
        }
        uploads
    }

    /// Walks the tree from the root: marks what's needed this update and
    /// what to draw, and lists the tiles to ask for.
    fn choose(&mut self, eye: Vec3, pixels: f32, frame: u64) {
        let limit = self.desc.max_screen_error;
        let finest = self.desc.levels - 1;
        self.wanted.clear();
        self.stack.clear();
        self.stack.push(Key::ROOT);
        while let Some(key) = self.stack.pop() {
            let Some(node) = self.nodes.get_mut(&key) else {
                // Only the root gets here unasked; children are asked for below.
                let distance = self.distance(key, 0.0, 0.0, eye);
                self.wanted.push((key.level, distance, key));
                continue;
            };
            node.used = frame;
            let State::Loaded(tile) = &node.state else { continue };
            let (error, min_y, max_y, was_split) = (tile.error, tile.min_y, tile.max_y, tile.split);
            let distance = self.distance(key, min_y, max_y, eye);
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
                        let d = self.distance(child, min_y, max_y, eye);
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
                    if let Some((entity, mesh)) = tile.shown_as
                        && let Some(model) = ctx.world.get_mut::<Model>(entity)
                    {
                        model.mesh = if tile.draw { mesh } else { Mesh::NONE };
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
                && let Some((entity, mesh)) = tile.shown_as
            {
                ctx.world.despawn(entity);
                ctx.gfx.free(mesh);
                frees += 1;
            }
            // A job still building is dropped with its result.
        }
        frees
    }

    /// Starts building the tiles asked for, coarser and nearer first, while
    /// fewer than `max_loading` are on the way.
    fn start_loading(&mut self, frame: u64) {
        let busy = self
            .nodes
            .values()
            .filter(|n| matches!(n.state, State::Loading(_) | State::Ready(_)))
            .count();
        let room = (self.desc.max_loading as usize).saturating_sub(busy);
        if room == 0 {
            return;
        }
        self.wanted
            .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        for k in 0..self.wanted.len().min(room) {
            let key = self.wanted[k].2;
            let region = self.region(key);
            let fill = Arc::clone(&self.fill);
            let (resolution, tile, skirts) = (
                self.desc.resolution as usize,
                self.desc.tile_size(key.level),
                self.skirts,
            );
            let job = Job::spawn(move || build(&region, &*fill, resolution, tile, skirts));
            self.nodes.insert(
                key,
                Node {
                    state: State::Loading(job),
                    used: frame,
                },
            );
        }
    }

    fn refresh_stats(&mut self, uploads: u32, frees: u32, update_ms: f32) {
        let n = self.desc.resolution as u64;
        let mut stats = LargeTerrainStats {
            uploads,
            frees,
            update_ms,
            ..Default::default()
        };
        for (key, node) in &self.nodes {
            match &node.state {
                State::Loading(_) => stats.loading += 1,
                State::Ready(built) => {
                    stats.loading += 1;
                    stats.cpu_bytes += built.heights.len() as u64 * 4 + super::mesh_gpu_bytes(&built.mesh);
                }
                State::Loaded(tile) => {
                    stats.loaded += 1;
                    stats.cpu_bytes += n * n * 4;
                    stats.gpu_bytes += tile.gpu_bytes;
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
    /// nothing building, waiting to upload or still to ask for. A loading
    /// screen can update until it is.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.frame > 0
            && self.wanted.is_empty()
            && !self
                .nodes
                .values()
                .any(|n| matches!(n.state, State::Loading(_) | State::Ready(_)))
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
            heightfield: &tile.ground,
        })
    }

    /// The ground's height at `(x, z)` (where it's drawn) from the finest
    /// loaded tile; `None` outside the terrain, over a hole, or before
    /// anything there has loaded.
    #[must_use]
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let tile = self.finest_tile_at(x, z)?;
        let h = tile.heightfield.height_at(x - tile.corner.x, z - tile.corner.z)?;
        Some(h + tile.corner.y)
    }

    /// Which way the ground faces at `(x, z)`, from the finest loaded tile
    /// (see [`Heightfield::normal_at`]).
    #[must_use]
    pub fn normal_at(&self, x: f32, z: f32) -> Option<Vec3> {
        let tile = self.finest_tile_at(x, z)?;
        tile.heightfield.normal_at(x - tile.corner.x, z - tile.corner.z)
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
        for (&key, node) in &self.nodes {
            if let State::Loaded(tile) = &node.state
                && let Some((entity, _)) = tile.shown_as
                && let Some(transform) = ctx.world.get_mut::<Transform3D>(entity)
            {
                transform.position = self.drawn_corner(key);
            }
        }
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
        for node in self.nodes.values() {
            if let State::Loaded(tile) = &node.state
                && let Some((entity, _)) = tile.shown_as
            {
                ctx.world.insert(entity, layers);
            }
        }
    }

    /// The render layers its tiles are on.
    #[must_use]
    pub fn layers(&self) -> crate::camera::RenderLayers {
        self.layers
    }

    /// Despawns every tile's entity, frees its mesh and drops the tiles
    /// still building. The next update starts again from the root.
    pub fn clear(&mut self, ctx: &mut Ctx) {
        for (_, node) in self.nodes.drain() {
            if let State::Loaded(tile) = node.state
                && let Some((entity, mesh)) = tile.shown_as
            {
                ctx.world.despawn(entity);
                ctx.gfx.free(mesh);
            }
        }
        self.wanted.clear();
        self.stats = LargeTerrainStats::default();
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
                heightfield: &tile.ground,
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

    /// Where `key`'s corner is in the world.
    fn corner(&self, key: Key) -> Vec3 {
        let [x, z] = self.corner_f64(key);
        Vec3::new(x as f32, 0.0, z as f32)
    }

    fn corner_f64(&self, key: Key) -> [f64; 2] {
        let tile = f64::from(self.desc.size) / f64::from(1u32 << key.level);
        [
            f64::from(self.desc.corner.x) + f64::from(key.x) * tile,
            f64::from(self.desc.corner.y) + f64::from(key.z) * tile,
        ]
    }

    /// How far `eye` is from `key`'s box (heights `min_y` to `max_y`).
    fn distance(&self, key: Key, min_y: f32, max_y: f32, eye: Vec3) -> f32 {
        let corner = self.corner(key);
        let size = self.desc.tile_size(key.level);
        let min = Vec3::new(corner.x, min_y, corner.z);
        let max = Vec3::new(corner.x + size, max_y, corner.z + size);
        (eye.clamp(min, max) - eye).length()
    }

    /// The heights to ask for to build `key`: one beyond the tile on every
    /// side, at half its spacing below the finest level.
    fn region(&self, key: Key) -> TerrainRegion {
        let cells = (self.desc.resolution - 1) as usize;
        let tile = f64::from(self.desc.size) / f64::from(1u32 << key.level);
        let finer = key.level + 1 < self.desc.levels;
        let per = if finer { 2 } else { 1 };
        let spacing = tile / (cells * per) as f64;
        let [x, z] = self.corner_f64(key);
        TerrainRegion {
            level: key.level,
            corner: [x - spacing, z - spacing],
            spacing,
            count: cells * per + 3,
        }
    }
}

/// Builds the tile `region` was made for: `resolution` heights along each
/// side over `tile` world units, with skirts when `skirts`.
fn build(
    region: &TerrainRegion,
    fill: &(dyn Fn(&TerrainRegion, &mut [f32]) + Send + Sync),
    resolution: usize,
    tile: f32,
    skirts: bool,
) -> Built {
    let m = region.count;
    let mut fine = vec![f32::NAN; m * m];
    fill(region, &mut fine);
    build_from(&fine, m, resolution, tile, skirts)
}

/// [`build`] from the heights `fine` (`m × m`, one beyond the tile on
/// each side, at the tile's spacing or half of it).
fn build_from(fine: &[f32], m: usize, n: usize, tile: f32, skirts: bool) -> Built {
    let cells = n - 1;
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
            let dx = (solid(at(a + 1, b)) - solid(at(a - 1, b))) / (2.0 * f);
            let dz = (solid(at(a, b + 1)) - solid(at(a, b - 1))) / (2.0 * f);
            mesh.positions.push(Vec3::new(i as f32 * s, here, j as f32 * s));
            mesh.normals.push(Vec3::new(-dx, 1.0, -dz).normalize());
            mesh.uvs
                .push(Vec2::new(i as f32 / cells as f32, j as f32 / cells as f32));
        }
    }
    if min_y > max_y {
        (min_y, max_y) = (0.0, 0.0);
    }
    let open = |i: usize, j: usize| !heights[j * n + i].is_nan();
    let index = |i: usize, j: usize| (j * n + i) as u32;
    for j in 0..cells {
        for i in 0..cells {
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
                if v.is_nan() {
                    continue;
                }
                let (x, z) = ((a - 1) as f32 * f, (b - 1) as f32 * f);
                if let Some(h) = ground.height_at(x.min(tile), z.min(tile)) {
                    error = error.max((v - h).abs());
                }
            }
        }
    }
    if skirts && !mesh.indices.is_empty() {
        // Deep enough to cover the gap to a coarser neighbour (whose edge
        // runs straight between every 2nd, 4th, ... of these edge heights)
        // and to a finer one (its edge strays at most about twice this
        // tile's error).
        let depth = 1.5 * edge_gap(&heights, n).max(2.0 * error) + 0.5 * s;
        add_skirts(&mut mesh, n, &open, depth);
    }
    Built {
        mesh,
        heights,
        error,
        min_y,
        max_y,
    }
}

/// The largest gap along `n × n` `heights`' edges to a coarser tile beside
/// it: how far each edge height strays from the straight line between the
/// heights every 2nd, 4th, ... apart around it.
fn edge_gap(heights: &[f32], n: usize) -> f32 {
    let cells = n - 1;
    let mut gap = 0.0f32;
    let edges: [&dyn Fn(usize) -> f32; 4] = [
        &|i| heights[i],
        &|i| heights[cells * n + i],
        &|j| heights[j * n],
        &|j| heights[j * n + cells],
    ];
    for edge in edges {
        let mut step = 2;
        while step <= cells {
            for i in 0..=cells {
                let lo = i / step * step;
                let hi = (lo + step).min(cells);
                if lo == i || lo == hi {
                    continue;
                }
                let (a, b, h) = (edge(lo), edge(hi), edge(i));
                if a.is_nan() || b.is_nan() || h.is_nan() {
                    continue;
                }
                let t = (i - lo) as f32 / (hi - lo) as f32;
                gap = gap.max((a + (b - a) * t - h).abs());
            }
            step *= 2;
        }
    }
    gap
}

/// A wall `depth` down from each edge of the `n × n` grid at the start of
/// `mesh`, facing out (as [`MeshData::heightfield`] makes them).
fn add_skirts(mesh: &mut MeshData, n: usize, open: &dyn Fn(usize, usize) -> bool, depth: f32) {
    let last = n - 1;
    let index = |i: usize, j: usize| (j * n + i) as u32;
    let edge: Vec<(usize, usize)> = (0..last)
        .map(|i| (i, 0))
        .chain((0..last).map(|j| (last, j)))
        .chain((0..last).map(|i| (last - i, last)))
        .chain((0..last).map(|j| (0, last - j)))
        .collect();
    let first = mesh.positions.len() as u32;
    for &(i, j) in &edge {
        let top = index(i, j) as usize;
        mesh.positions.push(mesh.positions[top] - Vec3::Y * depth);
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

    #[test]
    fn a_tile_keeps_every_other_height_and_measures_its_error() {
        // 5 heights per side over 8 m, asked for at 1 m (half the 2 m spacing).
        let r = region(0, 1.0, 4 * 2 + 3);
        // A bump at (1, 1), between the tile's corners: only the finer level sees it.
        let fine = filled(&r, |x, z| if x == 1.0 && z == 1.0 { 3.0 } else { 0.0 });
        let built = build_from(&fine, r.count, 5, 8.0, true);
        assert_eq!(built.heights, vec![0.0; 25]);
        assert_eq!(built.error, 3.0);
        built.mesh.check().unwrap();
        // The finest level has nothing finer to stray from.
        let r = region(0, 2.0, 4 + 3);
        let fine = filled(&r, |x, z| (x * 0.7).sin() + z);
        assert_eq!(build_from(&fine, r.count, 5, 8.0, true).error, 0.0);
    }

    #[test]
    fn skirts_reach_below_the_gap_to_a_coarser_neighbour() {
        // A spike in the middle of an edge: a neighbour with every 2nd
        // height runs straight past it, 4 below.
        let r = region(0, 2.0, 4 + 3);
        let fine = filled(&r, |x, z| if x == 4.0 && z == 0.0 { 4.0 } else { 0.0 });
        let built = build_from(&fine, r.count, 5, 8.0, true);
        assert_eq!(edge_gap(&built.heights, 5), 4.0);
        let lowest = built.mesh.positions.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        assert!(lowest <= -4.0, "the skirt hangs below the gap ({lowest})");
        let bare = build_from(&fine, r.count, 5, 8.0, false);
        assert!(bare.mesh.positions.iter().all(|p| p.y >= 0.0), "no skirt");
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
