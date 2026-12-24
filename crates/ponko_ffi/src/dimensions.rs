//! Additive native access to dimension-independent query and prefab placement behavior.
use std::ffi::c_char;

use crate::ctx::{ctx_access, ctx_access_calling_back, out, text};
use crate::types::{PonkoEntity, PonkoTransform2D, PonkoVec2, to_c};
use crate::{
    PonkoCtx, PonkoRayHit, PonkoStatus, PonkoTransform3D, PonkoVec3, boundary, engine_error, invalid, invalid_owned,
};

/// Which colliders a filtered 2D query sees; zero initialization selects solids only.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoQueryFilter2D {
    /// Look through `exclude_entity` when true.
    pub exclude: bool,
    /// Entity ignored when `exclude` is true.
    pub exclude_entity: u64,
    /// Include sensors as well as solids.
    pub sensors: bool,
}

#[cfg(feature = "physics")]
impl PonkoQueryFilter2D {
    fn into_engine(self) -> ponko::d2::QueryFilter {
        ponko::d2::QueryFilter {
            exclude: self.exclude.then(|| ponko_ecs::Entity::from_bits(self.exclude_entity)),
            layers: Default::default(),
            sensors: self.sensors,
        }
    }
}

/// Closest 2D hit using an explicit filter. The old three-argument ray API is unchanged.
/// # Safety
/// Live context outside query callbacks; both outputs writable and non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_cast_ray_filtered(
    ctx: *mut PonkoCtx,
    origin: PonkoVec2,
    direction: PonkoVec2,
    max_distance: f32,
    filter: PonkoQueryFilter2D,
    out_found: *mut bool,
    out_hit: *mut PonkoRayHit,
) -> PonkoStatus {
    boundary(|| {
        if out_found.is_null() || out_hit.is_null() {
            return Err(invalid("output is null"));
        }
        #[cfg(feature = "physics")]
        {
            if !origin.x.is_finite()
                || !origin.y.is_finite()
                || !direction.x.is_finite()
                || !direction.y.is_finite()
                || !max_distance.is_finite()
                || max_distance < 0.0
            {
                return Err(invalid("ray values must be finite and distance non-negative"));
            }
            // SAFETY: the caller supplies a live context; ctx_access enforces its borrow guard.
            let hit = unsafe {
                ctx_access(ctx, |c| {
                    Ok(c.physics
                        .cast_ray(to_c(origin), to_c(direction), max_distance, filter.into_engine()))
                })?
            };
            // SAFETY: outputs were checked non-null and the caller supplies writable storage.
            unsafe {
                if let Some(h) = hit {
                    out_hit.write(PonkoRayHit {
                        entity: to_c(h.entity),
                        point: to_c(h.point),
                        normal: to_c(h.normal),
                        distance: h.distance,
                    });
                }
                out(out_found, hit.is_some())
            }
        }
        #[cfg(not(feature = "physics"))]
        {
            let _ = (ctx, origin, direction, max_distance, filter);
            Err(invalid("filtered 2D queries require the physics feature"))
        }
    })
}

/// Filtered ball overlap (a circle in 2D). Counts all matches and writes up to capacity.
/// # Safety
/// Live context outside query callbacks; output writable for capacity elements (null for
/// zero capacity is allowed), and a writable non-null count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_overlap_ball(
    ctx: *mut PonkoCtx,
    center: PonkoVec2,
    radius: f32,
    filter: PonkoQueryFilter2D,
    out_entities: *mut PonkoEntity,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_count.is_null() || (out_entities.is_null() && capacity != 0) {
            return Err(invalid("output buffer or count is null"));
        }
        #[cfg(feature = "physics")]
        {
            use std::cell::RefCell;
            thread_local! { static FOUND: RefCell<Vec<ponko_ecs::Entity>> = const { RefCell::new(Vec::new()) }; }
            if !center.x.is_finite() || !center.y.is_finite() || !radius.is_finite() || radius < 0.0 {
                return Err(invalid("overlap center must be finite and radius non-negative"));
            }
            FOUND.with_borrow_mut(|found| {
                // SAFETY: the caller's context and output contracts are forwarded; ctx_access
                // guards the world and collect validates/caps every output write.
                unsafe {
                    ctx_access(ctx, |c| {
                        c.physics
                            .overlap_circle(to_c(center), radius, filter.into_engine(), found);
                        Ok(())
                    })?;
                    let mut n = 0;
                    crate::ctx::collect(out_entities, capacity, out_count, &mut n, |sink| {
                        for e in found {
                            sink.push(to_c(*e));
                        }
                    })
                }
            })
        }
        #[cfg(not(feature = "physics"))]
        {
            let _ = (ctx, center, radius, filter);
            Err(invalid("filtered 2D queries require the physics feature"))
        }
    })
}

unsafe fn spawn_placed(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: ponko::prelude::Placement,
    output: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if output.is_null() {
            return Err(invalid("entity output is null"));
        }
        // SAFETY: forwarded live-context/string/output contract; validate strings before spawning.
        unsafe {
            let path = text(path)?;
            let entity = ctx_access(ctx, |c| c.spawn_prefab(path, at).map_err(invalid_owned))?;
            out(output, entity.to_bits())
        }
    })
}

/// Repositions a 3D prefab, preserving its saved rotation and scale.
/// # Safety
/// Live context, NUL-terminated UTF-8 path, writable non-null entity output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_prefab3d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec3,
    output: *mut u64,
) -> PonkoStatus {
    let position: ponko::prelude::Vec3 = to_c(at);
    // SAFETY: forwards the caller's context, path and output contract.
    unsafe { spawn_placed(ctx, path, position.into(), output) }
}

/// Places a 3D prefab with a complete position, rotation and scale.
/// # Safety
/// Live context, NUL-terminated UTF-8 path, writable non-null entity output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_prefab_transform3d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoTransform3D,
    output: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwards the caller's context, path and output contract.
    unsafe { spawn_placed(ctx, path, crate::three::transform_from_c(at).into(), output) }
}

/// Places a 2D prefab with a complete position, rotation and scale; the old Vec2 API stays available.
/// # Safety
/// Live context, NUL-terminated UTF-8 path, writable non-null entity output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_prefab_transform2d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoTransform2D,
    output: *mut u64,
) -> PonkoStatus {
    let transform: ponko::d2::Transform = to_c(at);
    // SAFETY: forwards the caller's context, path and output contract.
    unsafe { spawn_placed(ctx, path, transform.into(), output) }
}

unsafe fn spawn_scene(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: ponko::prelude::Placement,
    out_root: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if out_root.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let path = text(path)?;
            ctx_access_calling_back(ctx, |c| {
                out(out_root, c.spawn_scene(path, at).map_err(engine_error)?.to_bits())
            })
        }
    })
}

/// Spawns the level file `path` (what `ponko_ctx_save_scene` and the editor
/// write) into the running world, beside what is there, and writes its root
/// (Rust's `Ctx::spawn_scene`). What is 2D in it is moved, turned and scaled
/// by `at`. `ponko_ctx_despawn_level` takes all of it away again.
/// `PONKO_GROUP_SCENE` loads it ahead; `ponko_ctx_enter_level` spawns one
/// that remembers what happens in it.
/// ```
/// use ponko_ffi::*;
/// let null = std::ptr::null_mut();
/// assert_eq!(unsafe { ponko_ctx_spawn_scene(null, c"a.json".as_ptr(), Default::default(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `path` NUL-terminated; output writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_scene(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoTransform2D,
    out_root: *mut u64,
) -> PonkoStatus {
    let at: ponko::d2::Transform = to_c(at);
    // SAFETY: forwarded caller contract.
    unsafe { spawn_scene(ctx, path, at.into(), out_root) }
}

/// The entity that has the id `id` in the file of the level `root`, which
/// `ponko_ctx_spawn_scene` or `ponko_ctx_enter_level` returned (Rust
/// `SceneRoot::entity`). `*out_found` is false if the file has no such
/// entity, or it is gone by now.
/// ```
/// let (mut e, mut found) = (0, true);
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_scene_entity(std::ptr::null_mut(), 0, 1, &mut e, &mut found) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_scene_entity(
    ctx: *mut PonkoCtx,
    root: u64,
    id: u64,
    out_entity: *mut u64,
    out_found: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_entity.is_null() || out_found.is_null() {
                return Err(invalid("output is null"));
            }
            let found = scene_root(c, root)?.entity(id).filter(|&e| c.world.is_alive(e));
            out_found.write(found.is_some());
            out(out_entity, found.map_or(0, |e| e.to_bits()))
        })
    })
}

/// The entities that came with the level `root` and are still there, in the
/// file's order (Rust `SceneRoot::entities`). The first `capacity` are
/// written and `*out_count` is how many there are.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_scene_entities(std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `entities` writable for `capacity` values (or null
/// with capacity 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_scene_entities(
    ctx: *mut PonkoCtx,
    root: u64,
    entities: *mut u64,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if out_count.is_null() || (entities.is_null() && capacity > 0) {
                return Err(invalid("output is null"));
            }
            let mut count = 0;
            for e in scene_root(c, root)?.entities().filter(|&e| c.world.is_alive(e)) {
                if count < capacity {
                    entities.add(count).write(e.to_bits());
                }
                count += 1;
            }
            out(out_count, count)
        })
    })
}

fn scene_root(c: &ponko::prelude::Ctx, root: u64) -> Result<&ponko::prelude::SceneRoot, crate::Failure> {
    c.world
        .get::<ponko::prelude::SceneRoot>(ponko_ecs::Entity::from_bits(root))
        .ok_or_else(|| {
            crate::error(
                PonkoStatus::PONKO_NOT_FOUND,
                "the entity is not the root of a spawned level",
            )
        })
}

/// `ponko_ctx_spawn_scene` for a 3D level: `at` moves what is 3D in it.
/// ```
/// use ponko_ffi::*;
/// let null = std::ptr::null_mut();
/// assert_eq!(unsafe { ponko_ctx_spawn_scene3d(null, c"a.json".as_ptr(), ponko_transform3d_at(Default::default()), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_ctx_spawn_scene`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_scene3d(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoTransform3D,
    out_root: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { spawn_scene(ctx, path, crate::three::transform_from_c(at).into(), out_root) }
}
