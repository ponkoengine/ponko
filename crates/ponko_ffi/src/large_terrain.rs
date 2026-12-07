//! Large terrain from C (Rust `LargeTerrain`): a quadtree of terrain tiles
//! for worlds hundreds of kilometres across, its heights filled by a C
//! callback on worker threads.

use std::ffi::c_void;
use std::mem::offset_of;
use std::sync::Arc;

use ponko::terrain::{LargeTerrain, LargeTerrainDesc, LargeTerrainStats, TerrainRegion};

use crate::ctx::{ctx_access, out};
use crate::descriptors::{Versioned, read_desc, write_desc};
use crate::three::{PonkoMaterial, PonkoVec3};
use crate::types::{PonkoVec2, to_c};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid, invalid_owned};

/// The version of `PonkoLargeTerrainDesc` this header describes.
pub const PONKO_LARGE_TERRAIN_DESC_VERSION: u32 = 1;

/// What a large terrain covers and how finely (Rust `LargeTerrainDesc`): a
/// square `size` wide from `corner`, split into a quadtree `levels` deep,
/// `resolution` heights along each tile's side. A versioned descriptor: set
/// `struct_size` and `version`, then fill it with `ponko_large_terrain_desc`.
///
/// Version 1: every field below.
/// ```
/// use ponko_ffi::*;
/// let mut d: PonkoLargeTerrainDesc = unsafe { std::mem::zeroed() };
/// (d.struct_size, d.version) = (size_of::<PonkoLargeTerrainDesc>() as u32, PONKO_LARGE_TERRAIN_DESC_VERSION);
/// assert_eq!(unsafe { ponko_large_terrain_desc(PonkoVec2::default(), 4096.0, 4, &mut d) }, PonkoStatus::PONKO_OK);
/// assert_eq!((d.resolution, d.max_screen_error), (65, 2.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoLargeTerrainDesc {
    /// `sizeof(PonkoLargeTerrainDesc)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_LARGE_TERRAIN_DESC_VERSION` as the caller compiled it.
    pub version: u32,
    /// The world corner (x, z) of the square.
    pub corner: PonkoVec2,
    /// How wide the square is, in world units.
    pub size: f32,
    /// Quadtree levels, 1 to 24.
    pub levels: u32,
    /// Heights along each side of a tile: one more than a power of two, 3 to 257.
    pub resolution: u32,
    /// How far, in pixels, the drawn ground may stray from full resolution.
    pub max_screen_error: f32,
    /// Tiles building on worker threads at once.
    pub max_loading: u32,
    /// Built tiles uploaded per update.
    pub max_uploads: u32,
    /// Whether the tiles cast shadows.
    pub shadows: bool,
}
const _: () =
    assert!(offset_of!(PonkoLargeTerrainDesc, struct_size) == 0 && offset_of!(PonkoLargeTerrainDesc, version) == 4);

impl Versioned for PonkoLargeTerrainDesc {
    const NAME: &'static str = "PonkoLargeTerrainDesc";
    const VERSION: u32 = PONKO_LARGE_TERRAIN_DESC_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(offset_of!(PonkoLargeTerrainDesc, shadows) + size_of::<bool>()),
            _ => None,
        }
    }
}

fn desc_to_c(d: &LargeTerrainDesc) -> PonkoLargeTerrainDesc {
    PonkoLargeTerrainDesc {
        struct_size: size_of::<PonkoLargeTerrainDesc>() as u32,
        version: PONKO_LARGE_TERRAIN_DESC_VERSION,
        corner: PonkoVec2 {
            x: d.corner.x,
            y: d.corner.y,
        },
        size: d.size,
        levels: d.levels,
        resolution: d.resolution,
        max_screen_error: d.max_screen_error,
        max_loading: d.max_loading,
        max_uploads: d.max_uploads,
        shadows: d.shadows,
    }
}

/// Fills the fields of `out_desc`'s version with a large terrain over a
/// square `size` wide from `corner`, `levels` deep, everything else as by
/// default (Rust `LargeTerrainDesc::new`). `struct_size` and `version` must
/// be set first.
///
/// # Safety
/// `out_desc` null or a writable descriptor with its header set.
/// ```
/// use ponko_ffi::*;
/// let mut d: PonkoLargeTerrainDesc = unsafe { std::mem::zeroed() };
/// assert_eq!(unsafe { ponko_large_terrain_desc(PonkoVec2::default(), 1.0, 1, &mut d) }, PonkoStatus::PONKO_INVALID_ARGUMENT);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_desc(
    corner: PonkoVec2,
    size: f32,
    levels: u32,
    out_desc: *mut PonkoLargeTerrainDesc,
) -> PonkoStatus {
    let desc = desc_to_c(&LargeTerrainDesc::new(to_c(corner), size, levels));
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { write_desc(out_desc, &desc) })
}

/// The heights a large terrain asks for (Rust `TerrainRegion`): `count` x
/// `count` of them, `spacing` apart, row after row along +Z, the first at
/// (`corner_x`, `corner_z`). Height `(i, j)` is at `corner + (i, j) *
/// spacing`; work it out in double precision, so neighbouring tiles ask for
/// the same points along their shared edge.
/// ```
/// let r = ponko_ffi::PonkoTerrainRegion { level: 0, count: 3, corner_x: 0.0, corner_z: 0.0, spacing: 1.0 };
/// assert_eq!(r.count, 3);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoTerrainRegion {
    /// The quadtree level of the tile it's for (0 is the coarsest).
    pub level: u32,
    /// Heights along each side.
    pub count: u32,
    /// Where the first height lies along X.
    pub corner_x: f64,
    /// Where the first height lies along Z.
    pub corner_z: f64,
    /// How far apart the heights are.
    pub spacing: f64,
}

/// Fills a region's heights for a large terrain: write `count` floats
/// (`region->count` squared) to `out`, NaN for a hole. Called on worker
/// threads, several at once, so it must be safe to call concurrently with
/// the same `user`; it must give the same height for the same point every
/// time, and must not call into the engine.
/// ```
/// let none: ponko_ffi::PonkoTerrainFillFn = None;
/// assert!(none.is_none());
/// ```
pub type PonkoTerrainFillFn =
    Option<unsafe extern "C" fn(user: *mut c_void, region: *const PonkoTerrainRegion, out: *mut f32, count: usize)>;

/// The C callback and its user data, shared by the worker threads.
struct CFill {
    fill: unsafe extern "C" fn(*mut c_void, *const PonkoTerrainRegion, *mut f32, usize),
    user: *mut c_void,
}

// SAFETY: the caller promises `fill` may be called from any thread with
// `user`, concurrently (see `PonkoTerrainFillFn`).
unsafe impl Send for CFill {}
// SAFETY: as above; `CFill` itself is never written after it's made.
unsafe impl Sync for CFill {}

impl CFill {
    fn call(&self, region: &TerrainRegion, out: &mut [f32]) {
        let ([x, z], spacing) = region.exact();
        let c = PonkoTerrainRegion {
            level: region.level(),
            count: region.count() as u32,
            corner_x: x,
            corner_z: z,
            spacing,
        };
        // SAFETY: the callback writes `out.len()` floats (its contract);
        // `c` lives for the call.
        unsafe { (self.fill)(self.user, &c, out.as_mut_ptr(), out.len()) };
    }
}

/// A large terrain (Rust `LargeTerrain`). Make it with
/// `ponko_large_terrain_new`.
pub struct PonkoLargeTerrain {
    terrain: LargeTerrain,
    material: ponko::render::Material,
    /// Shared with the tiles building, so `free` can wait for them.
    fill: Arc<CFill>,
}

/// Makes a large terrain over `desc`'s square, drawn with `material`, its
/// heights from `fill` (see `PonkoTerrainFillFn`). Nothing loads until
/// `ponko_large_terrain_update`. Null (see `ponko_last_error`) for a bad
/// description or a null `fill`.
///
/// Ownership: the returned terrain is the caller's (null on failure); free it
/// with ponko_large_terrain_free. `user` is borrowed: it must stay valid, and
/// `fill` callable with it, until ponko_large_terrain_free returns.
///
/// # Safety
/// `desc` null or a readable descriptor with its header set; `fill` safe to
/// call from any thread with `user`.
/// ```
/// use ponko_ffi::*;
/// assert!(unsafe { ponko_large_terrain_new(std::ptr::null(), Default::default(), None, std::ptr::null_mut()) }.is_null());
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_new(
    desc: *const PonkoLargeTerrainDesc,
    material: PonkoMaterial,
    fill: PonkoTerrainFillFn,
    user: *mut c_void,
) -> *mut PonkoLargeTerrain {
    let mut made = std::ptr::null_mut();
    let status = boundary(|| {
        let Some(fill) = fill else {
            return Err(invalid("fill is null"));
        };
        let defaults = desc_to_c(&LargeTerrainDesc::new(ponko::prelude::Vec2::ZERO, 0.0, 0));
        // SAFETY: forwarded caller contract.
        let d = unsafe { read_desc(desc, defaults)? };
        let rust = LargeTerrainDesc::new(to_c(d.corner), d.size, d.levels)
            .with_resolution(d.resolution)
            .with_max_screen_error(d.max_screen_error)
            .with_max_loading(d.max_loading)
            .with_max_uploads(d.max_uploads)
            .with_shadows(d.shadows);
        let material = to_c(material);
        let shared = Arc::new(CFill { fill, user });
        let worker = Arc::clone(&shared);
        let terrain = LargeTerrain::try_new(rust, material, move |region, out| worker.call(region, out))
            .map_err(invalid_owned)?;
        made = Box::into_raw(Box::new(PonkoLargeTerrain {
            terrain,
            material,
            fill: shared,
        }));
        Ok(())
    });
    if status == PonkoStatus::PONKO_OK {
        made
    } else {
        std::ptr::null_mut()
    }
}

/// Frees a large terrain, waiting for the tiles still building on worker
/// threads, so `fill` is never called again once it returns. Null is
/// ignored. Its entities and meshes stay in the world:
/// `ponko_large_terrain_clear` them first.
/// ```
/// unsafe { ponko_ffi::ponko_large_terrain_free(std::ptr::null_mut()) };
/// ```
/// # Safety
/// `terrain` must be null or live, and not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_free(terrain: *mut PonkoLargeTerrain) {
    if terrain.is_null() {
        return;
    }
    // SAFETY: caller passes a terrain from ponko_large_terrain_new, once.
    let PonkoLargeTerrain { terrain, fill, .. } = *unsafe { Box::from_raw(terrain) };
    drop(terrain);
    // Each tile still building holds the callback; they finish on their own.
    while Arc::strong_count(&fill) > 1 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

unsafe fn terrain_mut<'a>(terrain: *mut PonkoLargeTerrain) -> Result<&'a mut PonkoLargeTerrain, crate::Failure> {
    // SAFETY: caller supplies a live terrain with no concurrent use.
    unsafe { terrain.as_mut() }.ok_or_else(|| invalid("large terrain is null"))
}

/// Picks the tiles to draw for an eye at `eye` (where it's drawn: the
/// camera's position, usually) with the 3D camera's field of view and the
/// window's height, uploads finished tiles, asks for those it lacks and
/// frees those it no longer needs (Rust `LargeTerrain::update_from`). Call
/// it once a frame.
/// # Safety
/// `terrain` and `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_large_terrain_update(std::ptr::null_mut(), std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_update(
    terrain: *mut PonkoLargeTerrain,
    ctx: *mut PonkoCtx,
    eye: PonkoVec3,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let t = unsafe { terrain_mut(terrain)? };
        // SAFETY: forwarded caller contract.
        unsafe {
            ctx_access(ctx, |c| {
                if !c.gfx.is_live(t.material) {
                    return Err(invalid("that material wasn't made by this game"));
                }
                t.terrain.update_from(c, ponko::prelude::vec3(eye.x, eye.y, eye.z));
                Ok(())
            })
        }
    })
}

/// Despawns every tile's entity, frees its mesh and drops the tiles still
/// building (Rust `LargeTerrain::clear`).
/// # Safety
/// `terrain` and `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_large_terrain_clear(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_clear(terrain: *mut PonkoLargeTerrain, ctx: *mut PonkoCtx) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let t = unsafe { terrain_mut(terrain)? };
        // SAFETY: forwarded caller contract.
        unsafe {
            ctx_access(ctx, |c| {
                t.terrain.clear(c);
                Ok(())
            })
        }
    })
}

/// Sets an offset of the terrain's own (Rust `LargeTerrain::set_offset`),
/// for a game that keeps its own origin instead of moving the engine's
/// world origin: every tile is drawn at its world position less `offset`;
/// no mesh is rebuilt. The
/// terrain follows `ponko_ctx_shift_origin` by itself, with no call.
/// # Safety
/// `terrain` and `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_large_terrain_set_offset(std::ptr::null_mut(), std::ptr::null_mut(), Default::default()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_set_offset(
    terrain: *mut PonkoLargeTerrain,
    ctx: *mut PonkoCtx,
    offset: PonkoVec3,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let t = unsafe { terrain_mut(terrain)? };
        // SAFETY: forwarded caller contract.
        unsafe {
            ctx_access(ctx, |c| {
                t.terrain
                    .set_offset(c, ponko::prelude::vec3(offset.x, offset.y, offset.z));
                Ok(())
            })
        }
    })
}

/// The ground's height and facing at (`x`, `z`), where it's drawn, from
/// the finest loaded tile (Rust `LargeTerrain::height_at` and `normal_at`).
/// `*out_found` is false outside the terrain, over a hole or before
/// anything there has loaded; `out_height` and `out_normal` (either may be
/// null) are then left alone.
/// # Safety
/// `terrain` null or live; outputs null or writable.
/// ```
/// let mut found = true;
/// assert_eq!(unsafe { ponko_ffi::ponko_large_terrain_height_at(std::ptr::null_mut(), 0.0, 0.0, &mut found, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_height_at(
    terrain: *mut PonkoLargeTerrain,
    x: f32,
    z: f32,
    out_found: *mut bool,
    out_height: *mut f32,
    out_normal: *mut PonkoVec3,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let t = unsafe { terrain_mut(terrain)? };
        let found = t.terrain.height_at(x, z).zip(t.terrain.normal_at(x, z));
        // SAFETY: forwarded caller contract.
        unsafe {
            out(out_found, found.is_some())?;
            if let Some((h, n)) = found {
                if !out_height.is_null() {
                    out_height.write(h);
                }
                if !out_normal.is_null() {
                    out_normal.write(PonkoVec3 { x: n.x, y: n.y, z: n.z });
                }
            }
        }
        Ok(())
    })
}

/// The finest loaded tile under a point (Rust `LargeTerrainTile`), for a
/// collider of the ground there.
/// ```
/// let t = ponko_ffi::PonkoLargeTerrainTile::default();
/// assert!(t.heights.is_null());
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoLargeTerrainTile {
    /// Its quadtree level.
    pub level: u32,
    /// Where its corner is drawn.
    pub corner: PonkoVec3,
    /// How wide it is.
    pub size: f32,
    /// Its heights, `count` of them (n x n, row after row along +Z), as
    /// `ponko_ctx_create_terrain_tile` and heightfield colliders take them.
    pub heights: *const f32,
    /// How many heights.
    pub count: usize,
}

impl Default for PonkoLargeTerrainTile {
    fn default() -> Self {
        Self {
            level: 0,
            corner: PonkoVec3::default(),
            size: 0.0,
            heights: std::ptr::null(),
            count: 0,
        }
    }
}

/// The finest loaded tile under (`x`, `z`), where it's drawn (Rust
/// `LargeTerrain::finest_tile_at`). `*out_found` is false where nothing is
/// loaded; `out_tile` is then left alone.
///
/// Ownership: `out_tile->heights` is the terrain's, valid until the next
/// ponko_large_terrain_update, ponko_large_terrain_clear or
/// ponko_large_terrain_free.
/// # Safety
/// `terrain` null or live; outputs null or writable.
/// ```
/// let mut found = true;
/// assert_eq!(unsafe { ponko_ffi::ponko_large_terrain_finest_tile(std::ptr::null_mut(), 0.0, 0.0, &mut found, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_finest_tile(
    terrain: *mut PonkoLargeTerrain,
    x: f32,
    z: f32,
    out_found: *mut bool,
    out_tile: *mut PonkoLargeTerrainTile,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let t = unsafe { terrain_mut(terrain)? };
        let tile = t.terrain.finest_tile_at(x, z).map(|tile| {
            let heights = tile.heightfield.heights();
            PonkoLargeTerrainTile {
                level: tile.level,
                corner: PonkoVec3 {
                    x: tile.corner.x,
                    y: tile.corner.y,
                    z: tile.corner.z,
                },
                size: tile.size,
                heights: heights.as_ptr(),
                count: heights.len(),
            }
        });
        // SAFETY: forwarded caller contract.
        unsafe {
            out(out_found, tile.is_some())?;
            if let Some(tile) = tile
                && !out_tile.is_null()
            {
                out_tile.write(tile);
            }
        }
        Ok(())
    })
}

/// The version of `PonkoLargeTerrainStats` this header describes.
pub const PONKO_LARGE_TERRAIN_STATS_VERSION: u32 = 1;

/// What a large terrain holds and what its last update did (Rust
/// `LargeTerrainStats`). A versioned output: set `struct_size` and
/// `version`, then fill it with `ponko_large_terrain_stats`.
///
/// Version 1: every field below.
/// ```
/// let s: ponko_ffi::PonkoLargeTerrainStats = unsafe { std::mem::zeroed() };
/// assert_eq!(s.loaded, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoLargeTerrainStats {
    /// `sizeof(PonkoLargeTerrainStats)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_LARGE_TERRAIN_STATS_VERSION` as the caller compiled it.
    pub version: u32,
    /// Tiles on the GPU.
    pub loaded: u64,
    /// Tiles drawn now.
    pub drawn: u64,
    /// Tiles building, or built and waiting to upload.
    pub loading: u64,
    /// The finest level drawn now.
    pub finest_level: u32,
    /// Tiles uploaded by the last update.
    pub uploads: u32,
    /// Tiles freed by the last update.
    pub frees: u32,
    /// The last update's time on the game's thread, in milliseconds.
    pub update_ms: f32,
    /// Bytes of heights and built meshes on the CPU.
    pub cpu_bytes: u64,
    /// Bytes of the loaded tiles' vertex and index buffers on the GPU.
    pub gpu_bytes: u64,
}
const _: () =
    assert!(offset_of!(PonkoLargeTerrainStats, struct_size) == 0 && offset_of!(PonkoLargeTerrainStats, version) == 4);

impl Versioned for PonkoLargeTerrainStats {
    const NAME: &'static str = "PonkoLargeTerrainStats";
    const VERSION: u32 = PONKO_LARGE_TERRAIN_STATS_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(offset_of!(PonkoLargeTerrainStats, gpu_bytes) + size_of::<u64>()),
            _ => None,
        }
    }
}

fn stats_to_c(s: &LargeTerrainStats) -> PonkoLargeTerrainStats {
    PonkoLargeTerrainStats {
        struct_size: size_of::<PonkoLargeTerrainStats>() as u32,
        version: PONKO_LARGE_TERRAIN_STATS_VERSION,
        loaded: s.loaded as u64,
        drawn: s.drawn as u64,
        loading: s.loading as u64,
        finest_level: s.finest_level,
        uploads: s.uploads,
        frees: s.frees,
        update_ms: s.update_ms,
        cpu_bytes: s.cpu_bytes,
        gpu_bytes: s.gpu_bytes,
    }
}

/// Fills the fields of `out_stats`'s version with what the terrain holds
/// and what its last update did (Rust `LargeTerrain::stats`), and
/// `*out_settled` (may be null) with whether it has everything it wants
/// (Rust `LargeTerrain::is_settled`). `struct_size` and `version` must be
/// set first.
/// # Safety
/// `terrain` null or live; `out_stats` null or a writable output with its
/// header set; `out_settled` null or writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_large_terrain_stats(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_large_terrain_stats(
    terrain: *mut PonkoLargeTerrain,
    out_stats: *mut PonkoLargeTerrainStats,
    out_settled: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let t = unsafe { terrain_mut(terrain)? };
        let stats = stats_to_c(&t.terrain.stats());
        // SAFETY: forwarded caller contract.
        unsafe {
            write_desc(out_stats, &stats)?;
            if !out_settled.is_null() {
                out_settled.write(t.terrain.is_settled());
            }
        }
        Ok(())
    })
}
