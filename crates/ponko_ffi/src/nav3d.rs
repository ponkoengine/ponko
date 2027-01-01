//! 3D navigation meshes from C (Rust `NavMesh3D`, `NavSource`,
//! `NavBakeSettings`, `NavAgent3D`, `NavObstacle3D`, `step_navmesh3d`).
//! Gather walkable triangles in a `PonkoNavSources`, bake them into the
//! context's navmesh, then query paths or give entities agents.

use ponko::d3::NavAgent as NavAgent3D;
use ponko::d3::NavAgentStatus;
use ponko::d3::NavMesh as NavMesh3D;
use ponko::d3::NavObstacle as NavObstacle3D;
use ponko::d3::{NavLink, NavLinkKind};
use ponko::flow::{Arrangement, Formation, OrderId};
use ponko::nav::NavBakeSettings;
use ponko::nav::NavPathError;
use ponko::nav::NavSource;
use ponko::nav::{NavArea, NavRules, NavZone};
use ponko::prelude::{Ctx, Entity, Vec3};

use crate::ctx::{ctx_access, out};
use crate::three::{PonkoMeshData, PonkoTransform3D, PonkoVec3, transform_from_c};
use crate::types::to_c;
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, engine_error, error, invalid, invalid_owned};

/// Walkable geometry to bake, from `ponko_nav_sources_new`. Free it with
/// `ponko_nav_sources_free`.
#[derive(Default)]
pub struct PonkoNavSources(Vec<NavSource>, NavArea);

/// How a navmesh is baked (Rust `NavBakeSettings`). Start from
/// `ponko_nav_bake_settings_default()`.
/// ```
/// assert_eq!(ponko_ffi::ponko_nav_bake_settings_default().agent_height, 1.8);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoNavBakeSettings {
    /// How far agents keep from walls, in meters. Default 0.3.
    pub agent_radius: f32,
    /// The headroom agents need. Default 1.8.
    pub agent_height: f32,
    /// The highest step agents climb. Default 0.35.
    pub step_height: f32,
    /// The steepest walkable slope, in radians, below a quarter turn. Default 45 degrees.
    pub max_slope: f32,
    /// Sampling size across the ground; smaller is finer and slower. Default 0.16.
    pub cell_size: f32,
    /// Sampling size in height. Default 0.05.
    pub cell_height: f32,
    /// Cells per tile side (8 to 255), grown automatically for very large levels
    /// (a navmesh holds at most 16,384 tiles). Default 40.
    pub tile_size: u32,
    /// Keep cached layers so carving obstacles can cut real holes. Costs bake
    /// time and memory; without it carving obstacles block like ordinary ones.
    /// Default false.
    pub carving: bool,
}

/// The default bake: a 0.3 m wide, 1.8 m tall agent on 45° slopes.
/// ```
/// assert_eq!(ponko_ffi::ponko_nav_bake_settings_default().max_slope, 45f32.to_radians());
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_nav_bake_settings_default() -> PonkoNavBakeSettings {
    settings_to_c(NavBakeSettings::default())
}
/// The bake for this character (Rust `NavBakeSettings::for_character`): its
/// radius, height, steepest slope and highest step, with cells small enough
/// that no path leads it where it can't climb. A null `character` gives the
/// defaults.
/// ```
/// let hero = ponko_ffi::ponko_character3d(1.8, 0.3);
/// let settings = unsafe { ponko_ffi::ponko_nav_bake_settings_for_character(&hero) };
/// assert!(settings.step_height <= hero.step_height);
/// ```
/// # Safety
/// `character` is null or readable.
#[cfg(feature = "physics3d")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_bake_settings_for_character(
    character: *const crate::physics3d::PonkoCharacter3D,
) -> PonkoNavBakeSettings {
    // SAFETY: null or readable, by the caller's contract.
    let Some(c) = (unsafe { character.as_ref() }) else {
        return ponko_nav_bake_settings_default();
    };
    let mut hero = ponko::d3::Character::new(c.height, c.radius);
    hero.max_slope = c.max_slope;
    hero.step_height = c.step_height;
    settings_to_c(NavBakeSettings::for_character(&hero))
}
fn settings_to_c(s: NavBakeSettings) -> PonkoNavBakeSettings {
    PonkoNavBakeSettings {
        agent_radius: s.agent_radius,
        agent_height: s.agent_height,
        step_height: s.step_height,
        max_slope: s.max_slope,
        cell_size: s.cell_size,
        cell_height: s.cell_height,
        tile_size: s.tile_size,
        carving: s.carving,
    }
}
fn settings_from_c(s: &PonkoNavBakeSettings) -> NavBakeSettings {
    NavBakeSettings::default()
        .with_agent_radius(s.agent_radius)
        .with_agent_height(s.agent_height)
        .with_step_height(s.step_height)
        .with_max_slope(s.max_slope)
        .with_cell_size(s.cell_size)
        .with_cell_height(s.cell_height)
        .with_tile_size(s.tile_size)
        .with_carving(s.carving)
}
fn sources<'a>(s: *mut PonkoNavSources) -> Result<&'a mut PonkoNavSources, Failure> {
    // SAFETY: callers pass null or live sources.
    unsafe { s.as_mut() }.ok_or_else(|| invalid("sources is null"))
}
fn entity(c: &Ctx, bits: u64) -> Result<Entity, Failure> {
    let e = Entity::from_bits(bits);
    if c.world.is_alive(e) {
        Ok(e)
    } else {
        Err(invalid("no such entity"))
    }
}
fn navmesh(c: &Ctx) -> Result<&NavMesh3D, Failure> {
    c.world
        .get_resource::<NavMesh3D>()
        .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "no navmesh: bake one first"))
}

/// An empty set of walkable geometry.
///
/// Ownership: the returned source list is the caller's (null on failure); free
/// it with ponko_nav_sources_free.
///
/// ```
/// let s = ponko_ffi::ponko_nav_sources_new();
/// unsafe { ponko_ffi::ponko_nav_sources_free(s) };
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_nav_sources_new() -> *mut PonkoNavSources {
    Box::into_raw(Box::default())
}

/// Frees sources. Null does nothing.
/// ```
/// unsafe { ponko_ffi::ponko_nav_sources_free(std::ptr::null_mut()) };
/// ```
/// # Safety
/// `sources` null or live; not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_sources_free(sources: *mut PonkoNavSources) {
    if !sources.is_null() {
        // SAFETY: forwarded caller contract.
        drop(unsafe { Box::from_raw(sources) });
    }
}

/// Adds `count` world-space triangles: `3 * count` corners at `corners`,
/// counter-clockwise seen from above.
/// ```
/// let s = ponko_ffi::ponko_nav_sources_new();
/// assert_eq!(unsafe { ponko_ffi::ponko_nav_sources_add_triangles(s, std::ptr::null(), 0) } as u32, 0);
/// unsafe { ponko_ffi::ponko_nav_sources_free(s) };
/// ```
/// # Safety
/// `sources` null or live; `corners` readable for `3 * count` points.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_sources_add_triangles(
    sources_: *mut PonkoNavSources,
    corners: *const PonkoVec3,
    count: usize,
) -> PonkoStatus {
    boundary(|| {
        let s = sources(sources_)?;
        if count == 0 {
            return Ok(());
        }
        if corners.is_null() {
            return Err(invalid("corners is null"));
        }
        let len = count.checked_mul(3).ok_or_else(|| invalid("too many triangles"))?;
        // SAFETY: forwarded caller contract.
        let corners = unsafe { std::slice::from_raw_parts(corners, len) };
        let triangles = corners
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| [to_c(t[0]), to_c(t[1]), to_c(t[2])])
            .collect::<Vec<[Vec3; 3]>>();
        s.0.push(NavSource {
            triangles,
            area: s.1,
            ..Default::default()
        });
        Ok(())
    })
}

/// Adds a mesh's triangles placed by `transform` (e.g. the ground's model).
/// ```
/// let t = ponko_ffi::ponko_transform3d_at(Default::default());
/// assert_eq!(unsafe { ponko_ffi::ponko_nav_sources_add_mesh(std::ptr::null_mut(), std::ptr::null(), t) } as u32, 1);
/// ```
/// # Safety
/// `sources` null or live; `data` null or live mesh data.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_sources_add_mesh(
    sources_: *mut PonkoNavSources,
    data: *const PonkoMeshData,
    transform: PonkoTransform3D,
) -> PonkoStatus {
    boundary(|| {
        let s = sources(sources_)?;
        // SAFETY: forwarded caller contract.
        let data = unsafe { data.as_ref() }.ok_or_else(|| invalid("mesh data is null"))?;
        let source = NavSource::from_mesh(&data.0, transform_from_c(transform));
        s.0.push(source.with_area(s.1));
        Ok(())
    })
}

/// `ponko_ctx_bake_navmesh_ex`, its descriptor read.
/// # Safety
/// As `ponko_ctx_bake_navmesh_ex`.
pub(crate) unsafe fn bake_navmesh(
    ctx: *mut PonkoCtx,
    sources_: *const PonkoNavSources,
    settings: *const PonkoNavBakeSettings,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let s = sources_.as_ref().ok_or_else(|| invalid("sources is null"))?;
            let settings = settings.as_ref().map_or_else(NavBakeSettings::default, settings_from_c);
            let nav = NavMesh3D::bake(&s.0, settings).map_err(|e| invalid_owned(format!("navmesh: {e}")))?;
            c.world.insert_resource(nav);
            Ok(())
        })
    })
}

/// Bakes only the part of the context's navmesh again that the box of whole
/// `size` around `center` touches: a wall fell, a house was built (Rust
/// `NavMesh::rebake`). `sources` is the whole level as it is now. `*out_tiles`
/// gets how many tiles that were. `PONKO_NOT_FOUND` with no navmesh;
/// `PONKO_INVALID_ARGUMENT`, and the mesh stays as it was, for broken geometry
/// or a change that reaches past the ground the mesh was baked for.
/// ```
/// let v = ponko_ffi::PonkoVec3::default();
/// let bad = unsafe { ponko_ffi::ponko_ctx_navmesh_rebake(std::ptr::null_mut(), std::ptr::null(), v, v, std::ptr::null_mut()) };
/// assert_eq!(bad as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `sources` null or live; `out_tiles` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_rebake(
    ctx: *mut PonkoCtx,
    sources: *const PonkoNavSources,
    center: PonkoVec3,
    size: PonkoVec3,
    out_tiles: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let sources = sources.as_ref().ok_or_else(|| invalid("sources is null"))?;
            navmesh(c)?;
            let nav = c.world.resource_mut::<NavMesh3D>();
            let tiles = nav
                .rebake(&sources.0, to_c(center), to_c(size))
                .map_err(|e| invalid_owned(format!("navmesh: {e}")))?;
            if !out_tiles.is_null() {
                out_tiles.write(tiles);
            }
            Ok(())
        })
    })
}

/// Writes the context's baked navmesh as bytes for a file (Rust
/// `NavMesh3D::to_bytes`): `out_len` gets their length, and if `capacity`
/// holds them they are written to `buffer`. Call with capacity 0 first to
/// learn the length. The file holds the bake only: obstacles and carving are
/// not in it (a carved mesh saves as it was baked). `PONKO_NOT_FOUND` when
/// nothing is baked.
///
/// Ownership: `buffer` and `out_len` are the caller's, written during the
/// call only.
/// ```
/// let mut len = 0usize;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_to_bytes(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut len) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `buffer` writable for `capacity` bytes (or null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_to_bytes(
    ctx: *mut PonkoCtx,
    buffer: *mut u8,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_len.is_null() || (buffer.is_null() && capacity != 0) {
                return Err(invalid("output is null"));
            }
            let bytes = navmesh(c)?.to_bytes();
            out_len.write(bytes.len());
            if bytes.len() <= capacity {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len());
            }
            Ok(())
        })
    })
}

/// Makes the navmesh saved in `data` (`ponko_ctx_navmesh_to_bytes`' bytes)
/// this context's navmesh instead of baking one, replacing any old one
/// (agents replan). Bytes that aren't a navmesh file, are from another
/// version of Ponko (the error names both versions), are damaged or cut short
/// are `PONKO_INVALID_ARGUMENT` and leave the old navmesh as it was
/// (`ponko_last_error` says why): bake again then. Compare
/// `ponko_ctx_navmesh_inputs_hash` with `ponko_nav_hash_inputs` of the level's
/// sources to know whether the file is stale.
///
/// Ownership: `data` is read during the call only; the mesh is copied.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_navmesh_bytes(std::ptr::null_mut(), c"no".as_ptr().cast(), 2) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `data` readable for `size` bytes (or null with size 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_navmesh_bytes(
    ctx: *mut PonkoCtx,
    data: *const std::ffi::c_void,
    size: usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if data.is_null() && size > 0 {
                return Err(invalid("data is null"));
            }
            let bytes = if size == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(data.cast::<u8>(), size)
            };
            let nav = NavMesh3D::from_bytes(bytes).map_err(engine_error)?;
            c.world.insert_resource(nav);
            Ok(())
        })
    })
}

/// Loads a navmesh saved with `ponko_ctx_navmesh_to_bytes` from an added
/// asset source or the `assets/` folder and makes it this context's navmesh
/// (Rust `NavMesh3D::load`). A missing file is `PONKO_NOT_FOUND`; one that
/// can't be used `PONKO_INVALID_ARGUMENT` (`ponko_last_error` names it); the
/// old navmesh stays as it was then.
///
/// Ownership: `path` is read during the call only.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_navmesh(std::ptr::null_mut(), c"village.nav".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_navmesh(ctx: *mut PonkoCtx, path: *const std::ffi::c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let path = crate::ctx::text(path)?;
            let nav = NavMesh3D::load(c, path).map_err(engine_error)?;
            c.world.insert_resource(nav);
            Ok(())
        })
    })
}

/// A hash of what a bake is made from (Rust `NavMesh3D::hash_inputs`): the
/// settings (`settings` may be null for the defaults), every triangle of
/// `sources` in order, and the baker itself. Compare it with
/// `ponko_ctx_navmesh_inputs_hash` of a loaded navmesh to know whether the
/// file still matches the level. Stable across platforms; not cryptographic.
///
/// Ownership: `sources` and `settings` are read during the call only;
/// `out_hash` is the caller's.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_nav_hash_inputs(std::ptr::null(), std::ptr::null(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `sources` null or live; `settings` null or readable; `out_hash` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_hash_inputs(
    sources_: *const PonkoNavSources,
    settings: *const PonkoNavBakeSettings,
    out_hash: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let s = sources_.as_ref().ok_or_else(|| invalid("sources is null"))?;
        let settings = settings.as_ref().map_or_else(NavBakeSettings::default, settings_from_c);
        out(out_hash, NavMesh3D::hash_inputs(&s.0, &settings))
    })
}

/// The hash of what this context's navmesh was baked from (Rust
/// `NavMesh3D::inputs_hash`); a loaded navmesh reports the file's.
/// `PONKO_NOT_FOUND` when nothing is baked.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_inputs_hash(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_hash` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_inputs_hash(ctx: *mut PonkoCtx, out_hash: *mut u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_hash, navmesh(c)?.inputs_hash())) })
}

/// The nearest walkable point within `max_distance` of `point`;
/// `*out_found` is false when there is none.
/// ```
/// let p = ponko_ffi::PonkoVec3::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_sample_position(std::ptr::null_mut(), p, 1.0, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_sample_position(
    ctx: *mut PonkoCtx,
    point: PonkoVec3,
    max_distance: f32,
    out_point: *mut PonkoVec3,
    out_found: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_point.is_null() || out_found.is_null() {
                return Err(invalid("output is null"));
            }
            match navmesh(c)?.sample_position(to_c(point), max_distance) {
                Some(p) => {
                    out_point.write(to_c(p));
                    out(out_found, true)
                }
                None => out(out_found, false),
            }
        })
    })
}

/// A path from `from` to `to` along the navmesh: its corners, start and end
/// included. Writes up to `capacity` corners to `out_corners` and the full
/// count to `*out_len` (call again with more room if it's larger).
/// `*out_len` is 0 when there is no path.
/// ```
/// let p = ponko_ffi::PonkoVec3::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_find_path(std::ptr::null_mut(), p, p, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_corners` writable for `capacity` points (or
/// null with capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_find_path(
    ctx: *mut PonkoCtx,
    from: PonkoVec3,
    to: PonkoVec3,
    out_corners: *mut PonkoVec3,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_corners.is_null() && capacity > 0 {
                return Err(invalid("output is null"));
            }
            let path = navmesh(c)?.find_path(to_c(from), to_c(to));
            write_path(path, out_corners, capacity, out_len, std::ptr::null_mut())
        })
    })
}

/// What a path search found (Rust `find_path`'s `Result` and `NavPathError`),
/// from `ponko_ctx_navmesh_find_path_ex` and `ponko_nav_view_find_path_ex`.
/// ```
/// assert_eq!(ponko_ffi::PonkoNavPathResult::PONKO_NAV_PATH_FOUND as u32, 0);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoNavPathResult {
    /// There is a path, and the corners are it.
    PONKO_NAV_PATH_FOUND = 0,
    /// No way there, or an end isn't near a walkable surface.
    PONKO_NAV_PATH_NO_ROUTE = 1,
    /// The search gave up at 8192 polygons: there may be a way.
    PONKO_NAV_PATH_SEARCH_LIMIT = 2,
}

/// Writes a search's corners, their count and (unless null) its result.
///
/// # Safety
/// `corners` writable for `capacity` points, `len` null or writable,
/// `result` null or writable.
pub(crate) unsafe fn write_path(
    path: Result<Vec<Vec3>, NavPathError>,
    corners: *mut PonkoVec3,
    capacity: usize,
    len: *mut usize,
    result: *mut u32,
) -> Result<(), Failure> {
    let found = match &path {
        Ok(_) => PonkoNavPathResult::PONKO_NAV_PATH_FOUND,
        Err(NavPathError::SearchLimit) => PonkoNavPathResult::PONKO_NAV_PATH_SEARCH_LIMIT,
        Err(_) => PonkoNavPathResult::PONKO_NAV_PATH_NO_ROUTE,
    };
    let path = path.unwrap_or_default();
    // SAFETY: forwarded caller contract.
    unsafe {
        for (i, p) in path.iter().take(capacity).enumerate() {
            corners.add(i).write(to_c(*p));
        }
        out(len, path.len())?;
        if !result.is_null() {
            result.write(found as u32);
        }
    }
    Ok(())
}

/// `ponko_ctx_navmesh_find_path` that also says why there is no path:
/// `*out_result` gets a `PonkoNavPathResult`, which tells "no route" from
/// "the search gave up".
/// ```
/// let p = ponko_ffi::PonkoVec3::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_find_path_ex(std::ptr::null_mut(), p, p, std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_corners` writable for `capacity` points (or
/// null with capacity 0); `out_len` writable; `out_result` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_find_path_ex(
    ctx: *mut PonkoCtx,
    from: PonkoVec3,
    to: PonkoVec3,
    out_corners: *mut PonkoVec3,
    capacity: usize,
    out_len: *mut usize,
    out_result: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_corners.is_null() && capacity > 0 {
                return Err(invalid("output is null"));
            }
            let path = navmesh(c)?.find_path(to_c(from), to_c(to));
            write_path(path, out_corners, capacity, out_len, out_result)
        })
    })
}

/// Makes `entity` (with a 3D transform) a navmesh agent walking at `speed`
/// (m/s), speeding up by `acceleration`, `radius` wide (at most the bake's
/// agent radius). Keeps its destination if it already was one. The game
/// moves it every tick, after physics.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_agent(std::ptr::null_mut(), 0, 3.0, 0.3, 10.0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_agent(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    speed: f32,
    radius: f32,
    acceleration: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            if !(speed > 0.0 && speed.is_finite() && acceleration > 0.0 && acceleration.is_finite() && radius >= 0.0) {
                return Err(invalid(
                    "agent speed and acceleration must be positive, radius not negative",
                ));
            }
            if let Some(a) = c.world.get_mut::<NavAgent3D>(e) {
                (a.speed, a.radius, a.acceleration) = (speed, radius, acceleration);
            } else {
                let mut a = NavAgent3D::default();
                (a.speed, a.radius, a.acceleration) = (speed, radius, acceleration);
                c.world.insert(e, a);
            }
            Ok(())
        })
    })
}

/// Sends `entity`'s agent to `destination`, or stops it when that is null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_destination(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `destination` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_destination(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    destination: *const PonkoVec3,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            let a = c
                .world
                .get_mut::<NavAgent3D>(e)
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "that entity is not a nav agent"))?;
            a.destination = destination.as_ref().map(|d| to_c(*d));
            Ok(())
        })
    })
}

/// Makes `entity` an obstacle: a box (`center` and whole `size`, world space)
/// that agents path around; the navmesh polygons it touches are blocked.
/// Setting it again moves it.
/// ```
/// let v = ponko_ffi::PonkoVec3::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_obstacle(std::ptr::null_mut(), 0, v, v) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_obstacle(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    center: PonkoVec3,
    size: PonkoVec3,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            c.world.insert(e, NavObstacle3D::cuboid(to_c(center), to_c(size)));
            Ok(())
        })
    })
}

/// Sets an axis-aligned carving obstacle. Tile updates run during simulation or
/// through `ponko_ctx_navmesh_update_carving`.
/// ```
/// let v = ponko_ffi::PonkoVec3::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_carve_obstacle(std::ptr::null_mut(), 0, v, v) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_carve_obstacle(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    center: PonkoVec3,
    size: PonkoVec3,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            let mut obstacle = NavObstacle3D::cuboid(to_c(center), to_c(size));
            obstacle.carve = true;
            c.world.insert(e, obstacle);
            Ok(())
        })
    })
}

/// Runs at most `budget` tile-cache updates, reporting steps and pending work.
/// Call after a simulation tick has gathered obstacle components.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_update_carving(std::ptr::null_mut(), 1, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; outputs null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_update_carving(
    ctx: *mut PonkoCtx,
    budget: usize,
    steps: *mut usize,
    pending: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let nav = c
                .world
                .get_resource_mut::<NavMesh3D>()
                .ok_or_else(|| invalid("no navmesh"))?;
            let n = nav.update_carving(budget).map_err(|e| invalid_owned(e.to_string()))?;
            out(steps, n)?;
            out(pending, nav.carving_pending())?;
            Ok(())
        })
    })
}

/// Takes `entity`'s agent, obstacle and link off (whichever it has).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_remove_nav(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_remove_nav(ctx: *mut PonkoCtx, entity_bits: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            c.world.remove::<NavAgent3D>(e);
            c.world.remove::<NavObstacle3D>(e);
            c.world.remove::<NavLink>(e);
            Ok(())
        })
    })
}

/// Whether an agent walks around the others instead of through them, which it
/// does unless this turns it off, with its nonnegative separation weight and
/// positive neighbour distance (2 and 3.6 by default). Those without it are
/// ignored by the others and cost less. The collision time horizon is Detour's
/// default 2.5 seconds.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_avoidance(std::ptr::null_mut(), 0, true, 2.0, 3.6) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_avoidance(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    enabled: bool,
    weight: f32,
    neighbour_distance: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            if !weight.is_finite() || weight < 0.0 || !neighbour_distance.is_finite() || neighbour_distance <= 0.0 {
                return Err(invalid(
                    "avoidance weight must be nonnegative and neighbour distance positive",
                ));
            }
            let a = c
                .world
                .get_mut::<NavAgent3D>(e)
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "that entity is not a nav agent"))?;
            a.avoidance = enabled;
            a.avoidance_weight = weight;
            a.neighbour_distance = neighbour_distance;
            Ok(())
        })
    })
}

/// What everything costs an agent and what it stays off, for
/// `ponko_ctx_set_nav_rules`: how many kinds of ground there are.
pub const PONKO_NAV_AREAS: usize = 15;

fn area(number: u8) -> Result<NavArea, Failure> {
    NavArea::try_from(number).map_err(invalid)
}

fn agent(c: &mut Ctx, bits: u64) -> Result<&mut NavAgent3D, Failure> {
    let e = entity(c, bits)?;
    c.world
        .get_mut::<NavAgent3D>(e)
        .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "that entity is not a nav agent"))
}

/// Says which kind of ground (0 to 14, Rust `NavArea`) the triangles and
/// meshes are that are added after this. 0, the start, is plain ground; your
/// game gives the others their meaning, such as road, mud or water.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_nav_sources_set_area(std::ptr::null_mut(), 1) } as u32, 1);
/// ```
/// # Safety
/// `sources` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_sources_set_area(sources_: *mut PonkoNavSources, area_: u8) -> PonkoStatus {
    boundary(|| {
        let area = area(area_)?;
        sources(sources_)?.1 = area;
        Ok(())
    })
}

/// Paints a kind of ground onto the level (Rust `NavZone::cuboid`): the ground
/// inside the box of whole `size` around `center` is `area`. Later zones cover
/// earlier ones.
/// ```
/// let v = ponko_ffi::PonkoVec3::default();
/// assert_eq!(unsafe { ponko_ffi::ponko_nav_sources_add_zone(std::ptr::null_mut(), v, v, 1) } as u32, 1);
/// ```
/// # Safety
/// `sources` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_nav_sources_add_zone(
    sources_: *mut PonkoNavSources,
    center: PonkoVec3,
    size: PonkoVec3,
    area_: u8,
) -> PonkoStatus {
    boundary(|| {
        let zone = NavZone::cuboid(to_c(center), to_c(size), area(area_)?)
            .ok_or_else(|| invalid("a zone needs a finite center and a positive size"))?;
        sources(sources_)?.0.push(NavSource::zone(zone));
        Ok(())
    })
}

/// Sets what a meter on `area` costs, 1 at first: with 4, agents go up to four
/// times as far to get around it (Rust `NavMesh::set_area_cost`). It belongs to
/// the navmesh in use, not to its file. `PONKO_NOT_FOUND` with no navmesh.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_set_area_cost(std::ptr::null_mut(), 1, 4.0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_set_area_cost(ctx: *mut PonkoCtx, area_: u8, cost: f32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let area = area(area_)?;
            if !(cost.is_finite() && cost > 0.0) {
                return Err(invalid("a cost must be a positive number"));
            }
            navmesh(c)?;
            c.world.resource_mut::<NavMesh3D>().set_area_cost(area, cost);
            Ok(())
        })
    })
}

/// Gives an agent rules of its own (Rust `NavRules`), instead of those it had.
/// `costs` has what a meter costs it on each of the `PONKO_NAV_AREAS` kinds of
/// ground: 0 for what it costs everybody, a negative number for ground it never
/// enters; null for 0 everywhere. Without `links` it only walks.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_rules(std::ptr::null_mut(), 0, std::ptr::null(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `costs` null or readable for `PONKO_NAV_AREAS` numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_rules(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    costs: *const f32,
    links: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let mut rules = NavRules::default();
            let costs = if costs.is_null() {
                [0.0; PONKO_NAV_AREAS]
            } else {
                costs.cast::<[f32; PONKO_NAV_AREAS]>().read()
            };
            for (i, cost) in costs.into_iter().enumerate() {
                if !cost.is_finite() {
                    return Err(invalid("a cost must be a number"));
                }
                let area = area(i as u8)?;
                rules = if cost < 0.0 {
                    rules.never(area)
                } else {
                    rules.with_cost(area, cost)
                };
            }
            agent(c, entity_bits)?.rules = if links { rules } else { rules.without_links() };
            Ok(())
        })
    })
}

/// How an agent gets over a link (Rust `NavLinkKind`).
/// ```
/// assert_eq!(ponko_ffi::PonkoNavLinkKind::PONKO_NAV_LINK_LADDER as u32, 2);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoNavLinkKind {
    /// Straight there, such as over a plank.
    PONKO_NAV_LINK_WALK = 0,
    /// In an arc.
    PONKO_NAV_LINK_JUMP = 1,
    /// Straight up from its foot and onto the edge, or the other way round.
    PONKO_NAV_LINK_LADDER = 2,
    /// Over the edge and down, falling.
    PONKO_NAV_LINK_DROP = 3,
    /// Straight through, such as a door that opens.
    PONKO_NAV_LINK_DOOR = 4,
    /// At once.
    PONKO_NAV_LINK_TELEPORT = 5,
}

/// A way that isn't walked: a jump, a ladder, a drop, a door, a teleporter
/// (Rust `NavLink`). Start from `ponko_nav_link_default`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoNavLink {
    /// Where it starts, in the world, on the ground or at most a step from it.
    pub from: PonkoVec3,
    /// Where it leads.
    pub to: PonkoVec3,
    /// A `PonkoNavLinkKind`.
    pub kind: u32,
    /// How long getting over it takes; 0: as the agent's speed gives it.
    pub seconds: f32,
    /// Its kind of ground (0 to 14), for a cost or for agents that stay off.
    pub area: u8,
    /// It can be taken from `to` to `from` as well.
    pub both_ways: bool,
    /// False closes it: agents look for another way.
    pub open: bool,
    /// Agents wait at the start until your game calls
    /// `ponko_ctx_end_nav_crossing`; otherwise the engine moves them over it.
    pub by_game: bool,
}

/// An open link of a `PonkoNavLinkKind`: a ladder and a door go both ways, and
/// agents wait at a door until your game lets them through. An unknown `kind`
/// is refused by `ponko_ctx_set_nav_link`.
/// ```
/// use ponko_ffi::*;
/// let (foot, top) = (PonkoVec3 { x: 4.0, y: 0.0, z: 0.0 }, PonkoVec3 { x: 5.0, y: 3.0, z: 0.0 });
/// let ladder = ponko_nav_link_default(PonkoNavLinkKind::PONKO_NAV_LINK_LADDER as u32, foot, top);
/// assert!(ladder.both_ways && ladder.open && !ladder.by_game);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_nav_link_default(kind: u32, from: PonkoVec3, to: PonkoVec3) -> PonkoNavLink {
    let door = kind == PonkoNavLinkKind::PONKO_NAV_LINK_DOOR as u32;
    PonkoNavLink {
        from,
        to,
        kind,
        seconds: 0.0,
        area: 0,
        both_ways: door || kind == PonkoNavLinkKind::PONKO_NAV_LINK_LADDER as u32,
        open: true,
        by_game: door,
    }
}

fn link_kind(kind: u32) -> Result<NavLinkKind, Failure> {
    Ok(match kind {
        0 => NavLinkKind::Walk,
        1 => NavLinkKind::Jump,
        2 => NavLinkKind::Ladder,
        3 => NavLinkKind::Drop,
        4 => NavLinkKind::Door,
        5 => NavLinkKind::Teleport,
        _ => return Err(invalid("unknown kind of nav link")),
    })
}

/// Makes `entity` a link of the navmesh, or changes the one it is. Agents take
/// it when that is shorter. `ponko_ctx_remove_nav` takes it off.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_nav_link(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `link` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_nav_link(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    link: *const PonkoNavLink,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            let l = link.as_ref().ok_or_else(|| invalid("link is null"))?;
            let (from, to): (Vec3, Vec3) = (to_c(l.from), to_c(l.to));
            if !from.is_finite() || !to.is_finite() || !l.seconds.is_finite() || l.seconds < 0.0 {
                return Err(invalid("a link needs finite points and no negative time"));
            }
            let link = NavLink {
                from,
                to,
                kind: link_kind(l.kind)?,
                both_ways: l.both_ways,
                open: l.open,
                area: area(l.area)?,
                seconds: (l.seconds > 0.0).then_some(l.seconds),
                by_game: l.by_game,
            };
            c.world.insert(e, link);
            Ok(())
        })
    })
}

/// An agent on its way over a link (Rust `NavCrossing`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoNavCrossing {
    /// The link's entity, to open its door for example. 0 just after the agent
    /// was loaded from a save.
    pub link: u64,
    /// Where it left the ground.
    pub from: PonkoVec3,
    /// Where it comes down.
    pub to: PonkoVec3,
    /// A `PonkoNavLinkKind`: which animation to play.
    pub kind: u32,
    /// How much of the time is over, 0 to 1. Stays 0 for a link by the game.
    pub progress: f32,
}

/// The link an agent is on, for its animation (Rust `NavAgent::crossing`).
/// `PONKO_NOT_FOUND` when it is on none; its status is
/// `PONKO_NAV_AGENT_CROSSING` when it is.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_nav_crossing(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `crossing` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_nav_crossing(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    crossing: *mut PonkoNavCrossing,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let on = agent(c, entity_bits)?
                .crossing()
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "that agent is not on a link"))?;
            let value = PonkoNavCrossing {
                link: on.link.map_or(0, Entity::to_bits),
                from: to_c(on.from),
                to: to_c(on.to),
                kind: match on.kind {
                    NavLinkKind::Jump => PonkoNavLinkKind::PONKO_NAV_LINK_JUMP,
                    NavLinkKind::Ladder => PonkoNavLinkKind::PONKO_NAV_LINK_LADDER,
                    NavLinkKind::Drop => PonkoNavLinkKind::PONKO_NAV_LINK_DROP,
                    NavLinkKind::Door => PonkoNavLinkKind::PONKO_NAV_LINK_DOOR,
                    NavLinkKind::Teleport => PonkoNavLinkKind::PONKO_NAV_LINK_TELEPORT,
                    _ => PonkoNavLinkKind::PONKO_NAV_LINK_WALK,
                } as u32,
                progress: on.progress,
            };
            out(crossing, value)
        })
    })
}

/// Ends an agent's way over a link. With `across` it is at the other end in the
/// next step and walks on (Rust `NavAgent::finish_crossing`): how a door lets
/// it through. Without, it looks for a way from where it is
/// (`cancel_crossing`); close the link first. Nothing happens when it is on
/// none.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_end_nav_crossing(std::ptr::null_mut(), 0, true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_end_nav_crossing(ctx: *mut PonkoCtx, entity_bits: u64, across: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let agent = agent(c, entity_bits)?;
            if across {
                agent.finish_crossing();
            } else {
                agent.cancel_crossing();
            }
            Ok(())
        })
    })
}

/// How a group stands at the end of `ponko_ctx_order_move` (Rust
/// `Formation`).
/// ```
/// assert_eq!(ponko_ffi::PonkoFormation::PONKO_FORMATION_LOOSE as u32, 0);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoFormation {
    /// Around the target, close together, the big ones in the middle.
    PONKO_FORMATION_LOOSE = 0,
    /// Lines of `columns` units across the direction they go in, the first
    /// one at the front.
    PONKO_FORMATION_ROWS = 1,
    /// The shape they stand in now, moved.
    PONKO_FORMATION_KEEP = 2,
}

/// Sends `count` agents to `target` (Rust `Ctx::order_move`): each gets a
/// place of its own, on ground that leads there, and stands still on it. A
/// destination set later takes an agent out of the order.
///
/// `formation` is a `PonkoFormation`; `columns` counts for rows only.
/// `facing` turns the formation (x and z), null: the way they come.
/// `at_one_speed` makes all walk as fast as the slowest until the first is
/// there. `*out_order` gets the order's name for `ponko_ctx_order_done`.
///
/// `PONKO_NOT_FOUND`, and nobody moves, when nothing is baked, `target` is
/// more than 5 m from the navmesh, or none of `units` is an agent with a
/// transform.
///
/// Ownership: `units` and `facing` are read during the call only.
/// ```
/// let to = ponko_ffi::PonkoVec3::default();
/// let bad = unsafe {
///     ponko_ffi::ponko_ctx_order_move(std::ptr::null_mut(), std::ptr::null(), 0, to, 0, 0, std::ptr::null(), false, std::ptr::null_mut())
/// };
/// assert_eq!(bad as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `units` readable for `count` ids (or null with count
/// 0); `facing` null or readable; `out_order` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_order_move(
    ctx: *mut PonkoCtx,
    units: *const u64,
    count: usize,
    target: PonkoVec3,
    formation: u32,
    columns: u32,
    facing: *const PonkoVec3,
    at_one_speed: bool,
    out_order: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if units.is_null() && count > 0 {
                return Err(invalid("units is null"));
            }
            let formation = match formation {
                f if f == PonkoFormation::PONKO_FORMATION_LOOSE as u32 => Formation::Loose,
                f if f == PonkoFormation::PONKO_FORMATION_ROWS as u32 && columns > 0 => Formation::Rows { columns },
                f if f == PonkoFormation::PONKO_FORMATION_KEEP as u32 => Formation::Keep,
                f if f == PonkoFormation::PONKO_FORMATION_ROWS as u32 => {
                    return Err(invalid("rows need at least one column"));
                }
                _ => return Err(invalid("unknown formation")),
            };
            let mut arrangement = Arrangement::from(formation);
            if let Some(d) = facing.as_ref() {
                let d: Vec3 = to_c(*d);
                arrangement = arrangement.facing(d);
            }
            if at_one_speed {
                arrangement = arrangement.at_one_speed();
            }
            let units: Vec<Entity> = if count == 0 {
                Vec::new()
            } else {
                let ids = std::slice::from_raw_parts(units, count);
                ids.iter().map(|&bits| Entity::from_bits(bits)).collect()
            };
            let order = c.order_move(&units, to_c(target), arrangement).ok_or_else(|| {
                error(
                    PonkoStatus::PONKO_NOT_FOUND,
                    "no navmesh within 5 m of the target, or no agents to send",
                )
            })?;
            if !out_order.is_null() {
                out_order.write(order.id.to_bits());
            }
            Ok(())
        })
    })
}

/// Whether nobody of an order is on the way any more: all stand on their
/// places or as near as they get, were sent elsewhere, or are gone (Rust
/// `Ctx::order_done`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_order_done(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_done` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_order_done(ctx: *mut PonkoCtx, order: u64, out_done: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_done, c.order_done(OrderId::from_bits(order)))) })
}

/// The version of `PonkoNavCrowdStats` this header describes.
pub const PONKO_NAV_CROWD_STATS_VERSION: u32 = 1;

/// What the navmesh's crowd has done since it was baked (Rust
/// `NavCrowdStats`). A versioned descriptor: set `struct_size` and
/// `version`, then `ponko_ctx_navmesh_crowd_stats` fills it. All three
/// counts only grow; for crowds of the same density `work / agent_steps`
/// stays about the same however many agents there are.
/// ```
/// let s = ponko_ffi::PonkoNavCrowdStats::default();
/// assert_eq!((s.version, s.steps), (ponko_ffi::PONKO_NAV_CROWD_STATS_VERSION, 0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PonkoNavCrowdStats {
    /// `sizeof(PonkoNavCrowdStats)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_NAV_CROWD_STATS_VERSION` as the caller compiled it.
    pub version: u32,
    /// Crowd steps run: one a tick while any agent avoids others, more when
    /// a long tick is split into 60 Hz steps.
    pub steps: u64,
    /// Agents moved, added up over the steps.
    pub agent_steps: u64,
    /// The navigation backend's work units, added up over the steps.
    pub work: u64,
}

impl Default for PonkoNavCrowdStats {
    fn default() -> Self {
        Self {
            struct_size: size_of::<Self>() as u32,
            version: PONKO_NAV_CROWD_STATS_VERSION,
            steps: 0,
            agent_steps: 0,
            work: 0,
        }
    }
}

impl crate::descriptors::Versioned for PonkoNavCrowdStats {
    const NAME: &'static str = "PonkoNavCrowdStats";
    const VERSION: u32 = PONKO_NAV_CROWD_STATS_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(std::mem::offset_of!(Self, work) + size_of::<u64>()),
            _ => None,
        }
    }
}

/// Reads what the context's navmesh's crowd has done since it was baked
/// (Rust `NavMesh::crowd_stats`): the steps, the agents moved and the
/// backend's work, for tests that check the crowd's cost by counting
/// rather than timing. No navmesh is `PONKO_NOT_FOUND`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_navmesh_crowd_stats(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `stats` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_navmesh_crowd_stats(
    ctx: *mut PonkoCtx,
    stats: *mut PonkoNavCrowdStats,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let s = c
                .world
                .get_resource::<NavMesh3D>()
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "no navmesh: bake one first"))?
                .crowd_stats();
            let value = PonkoNavCrowdStats {
                steps: s.steps,
                agent_steps: s.agent_steps,
                work: s.work,
                ..Default::default()
            };
            crate::descriptors::write_desc(stats, &value)
        })
    })
}

/// How a nav agent is getting on (Rust `NavAgentStatus`).
/// ```
/// assert_eq!(ponko_ffi::PonkoNavAgentStatus::PONKO_NAV_AGENT_IDLE as u32, 0);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoNavAgentStatus {
    /// It has no destination (or no navigation step has run yet).
    PONKO_NAV_AGENT_IDLE = 0,
    /// On its way.
    PONKO_NAV_AGENT_MOVING = 1,
    /// At its destination, or on the ground below it.
    PONKO_NAV_AGENT_ARRIVED = 2,
    /// It stands still: it isn't above an open part of the mesh.
    PONKO_NAV_AGENT_NO_ROUTE = 3,
    /// It stands still: its settings can't move it, such as a radius larger
    /// than the bake's or a speed of 0.
    PONKO_NAV_AGENT_INVALID_SETTINGS = 4,
    /// It stands still as near to its destination as it can get: nothing
    /// leads there.
    PONKO_NAV_AGENT_AS_NEAR_AS_POSSIBLE = 5,
    /// On a link: `ponko_ctx_nav_crossing` says which.
    PONKO_NAV_AGENT_CROSSING = 6,
    /// It has a destination, but there is no navmesh to walk on: bake one,
    /// also after loading a save.
    PONKO_NAV_AGENT_NO_NAVMESH = 7,
}

/// The version of `PonkoNavAgentState` this header describes.
pub const PONKO_NAV_AGENT_STATE_VERSION: u32 = 1;

/// How a nav agent got on in the last navigation step. A versioned
/// descriptor: set `struct_size` and `version`, then
/// `ponko_ctx_nav_agent_state` fills it.
/// ```
/// let s = ponko_ffi::PonkoNavAgentState::default();
/// assert_eq!((s.version, s.status), (ponko_ffi::PONKO_NAV_AGENT_STATE_VERSION, 0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoNavAgentState {
    /// `sizeof(PonkoNavAgentState)` as the caller compiled it.
    pub struct_size: u32,
    /// `PONKO_NAV_AGENT_STATE_VERSION` as the caller compiled it.
    pub version: u32,
    /// A `PonkoNavAgentStatus`.
    pub status: u32,
    /// How fast it goes and where to, in m/s (for its walk animation).
    pub velocity: PonkoVec3,
    /// How far it has left to go, in meters; 0 without a route. With
    /// avoidance it is exact near the end and a little short further away.
    pub remaining_distance: f32,
}

impl Default for PonkoNavAgentState {
    fn default() -> Self {
        Self {
            struct_size: size_of::<Self>() as u32,
            version: PONKO_NAV_AGENT_STATE_VERSION,
            status: PonkoNavAgentStatus::PONKO_NAV_AGENT_IDLE as u32,
            velocity: PonkoVec3::default(),
            remaining_distance: 0.0,
        }
    }
}

impl crate::descriptors::Versioned for PonkoNavAgentState {
    const NAME: &'static str = "PonkoNavAgentState";
    const VERSION: u32 = PONKO_NAV_AGENT_STATE_VERSION;
    fn len_of(version: u32) -> Option<usize> {
        match version {
            1 => Some(std::mem::offset_of!(Self, remaining_distance) + size_of::<f32>()),
            _ => None,
        }
    }
}

/// Reads how `entity`'s agent got on in the last navigation step: whether it
/// is walking, has arrived or has no route, its velocity and the distance
/// left (Rust `NavAgent::status`, `velocity` and `remaining_distance`).
/// `PONKO_NOT_FOUND` when the entity is not a nav agent.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_nav_agent_state(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `state` null or a writable descriptor with its header set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_nav_agent_state(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    state: *mut PonkoNavAgentState,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let a = c
                .world
                .get::<NavAgent3D>(entity(c, entity_bits)?)
                .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "that entity is not a nav agent"))?;
            let status = match a.status() {
                NavAgentStatus::Moving => PonkoNavAgentStatus::PONKO_NAV_AGENT_MOVING,
                NavAgentStatus::Arrived => PonkoNavAgentStatus::PONKO_NAV_AGENT_ARRIVED,
                NavAgentStatus::AsNearAsPossible => PonkoNavAgentStatus::PONKO_NAV_AGENT_AS_NEAR_AS_POSSIBLE,
                NavAgentStatus::Crossing => PonkoNavAgentStatus::PONKO_NAV_AGENT_CROSSING,
                NavAgentStatus::NoRoute => PonkoNavAgentStatus::PONKO_NAV_AGENT_NO_ROUTE,
                NavAgentStatus::InvalidSettings => PonkoNavAgentStatus::PONKO_NAV_AGENT_INVALID_SETTINGS,
                NavAgentStatus::NoNavMesh => PonkoNavAgentStatus::PONKO_NAV_AGENT_NO_NAVMESH,
                _ => PonkoNavAgentStatus::PONKO_NAV_AGENT_IDLE,
            };
            let value = PonkoNavAgentState {
                status: status as u32,
                velocity: to_c(a.velocity()),
                remaining_distance: a.remaining_distance(),
                ..Default::default()
            };
            crate::descriptors::write_desc(state, &value)
        })
    })
}
