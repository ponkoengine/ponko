//! The 3D physics queries 2D also has (the `physics3d` feature): an oriented
//! box cast, a point overlap, the closest point and penetration depths. The
//! same rules as Rust's `d3::Physics` queries (and the 2D ones): values pass
//! through unchanged, so a zero direction, a negative range or a non-finite
//! origin or rotation finds nothing rather than failing. Without the feature
//! every call here fails with an error naming it.
//!
//! The queries only read the physics world, so they work inside a
//! `ponko_query` callback too (a ground check for each entity a query
//! visits), though not in `ponko_query_par`.
//!
//! The exported calls are in `collision_ex.rs`: they read the versioned
//! `PonkoQueryFilterEx` and call the functions here.
use crate::physics3d::QueryFilterArgs;
use crate::three::{PonkoQuat, PonkoVec3};
use crate::types::PonkoEntity;
use crate::{PonkoCollider3D, PonkoCtx, PonkoHit3D, PonkoStatus};

/// The nearest point of a 3D collider to a point
/// (`ponko_ctx_closest_point3d_ex`; Rust `d3::PointHit`).
/// ```
/// let h = ponko_ffi::PonkoPointHit3D::default();
/// assert!(!h.inside);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoPointHit3D {
    /// Whose collider.
    pub entity: PonkoEntity,
    /// Its nearest point: the query point itself when that is inside.
    pub point: PonkoVec3,
    /// From the query point to `point` (0 inside).
    pub distance: f32,
    /// Whether the query point is inside the collider.
    pub inside: bool,
}

/// How deep a shape sinks into one 3D collider and the way out
/// (`ponko_ctx_penetrations3d_ex`; Rust `d3::Penetration`).
/// ```
/// let p = ponko_ffi::PonkoPenetration3D::default();
/// assert_eq!(p.depth, 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoPenetration3D {
    /// Whose collider.
    pub entity: PonkoEntity,
    /// The collider's deepest point inside the shape.
    pub point: PonkoVec3,
    /// The direction that moves the shape out.
    pub normal: PonkoVec3,
    /// How far to move along `normal` to just touch (0 when they only touch).
    pub depth: f32,
}

/// `ponko_ctx_cast_box3d_ex`, its descriptor read.
/// # Safety
/// As `ponko_ctx_cast_box3d_ex`.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn cast_box3d(
    ctx: *mut PonkoCtx,
    origin: PonkoVec3,
    size: PonkoVec3,
    rotation: PonkoQuat,
    direction: PonkoVec3,
    max_distance: f32,
    filter: QueryFilterArgs,
    out_found: *mut bool,
    out_hit: *mut PonkoHit3D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        imp::cast_box(
            ctx,
            origin,
            size,
            rotation,
            direction,
            max_distance,
            filter,
            out_found,
            out_hit,
        )
    }
}

/// `ponko_ctx_overlap_point3d_ex`, its descriptor read.
/// # Safety
/// As `ponko_ctx_overlap_point3d_ex`.
pub(crate) unsafe fn overlap_point3d(
    ctx: *mut PonkoCtx,
    point: PonkoVec3,
    filter: QueryFilterArgs,
    out_entities: *mut PonkoEntity,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::overlap_point(ctx, point, filter, out_entities, capacity, out_count) }
}

/// `ponko_ctx_closest_point3d_ex`, its descriptor read.
/// # Safety
/// As `ponko_ctx_closest_point3d_ex`.
pub(crate) unsafe fn closest_point3d(
    ctx: *mut PonkoCtx,
    point: PonkoVec3,
    max_distance: f32,
    filter: QueryFilterArgs,
    out_found: *mut bool,
    out_hit: *mut PonkoPointHit3D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::closest_point(ctx, point, max_distance, filter, out_found, out_hit) }
}

/// `ponko_ctx_penetrations3d_ex`, its descriptor read.
/// # Safety
/// As `ponko_ctx_penetrations3d_ex`.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn penetrations3d(
    ctx: *mut PonkoCtx,
    shape: PonkoCollider3D,
    position: PonkoVec3,
    rotation: PonkoQuat,
    filter: QueryFilterArgs,
    out_penetrations: *mut PonkoPenetration3D,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        imp::penetrations(
            ctx,
            shape,
            position,
            rotation,
            filter,
            out_penetrations,
            capacity,
            out_count,
        )
    }
}

#[cfg(feature = "physics3d")]
mod imp {
    use std::cell::RefCell;

    use ponko::d3::{Collider, Hit, Penetration, QueryFilter};
    use ponko::prelude::{Quat, Vec3};
    use ponko_ecs::Entity;

    use super::*;
    use crate::ctx::{collect, out, physics3d_read};
    use crate::types::to_c;
    use crate::{CMirror, boundary, invalid};

    fn filter_from_c(f: QueryFilterArgs) -> QueryFilter {
        QueryFilter {
            exclude: f.exclude.to_engine(),
            layers: crate::collision_layers::seen_from_c(f.groups),
            sensors: f.sensors,
            shots: f.shots,
        }
    }

    fn hit_to_c(h: Hit) -> PonkoHit3D {
        PonkoHit3D {
            entity: to_c(h.entity),
            point: to_c(h.point),
            normal: to_c(h.normal),
            distance: h.distance,
            triangle: h.triangle.unwrap_or(crate::PONKO_NO_TRIANGLE),
            zone: h.zone.unwrap_or(crate::PONKO_NO_ZONE),
        }
    }

    fn vec(v: PonkoVec3) -> Vec3 {
        Vec3::new(v.x, v.y, v.z)
    }

    fn quat(q: PonkoQuat) -> Quat {
        Quat::from_xyzw(q.x, q.y, q.z, q.w)
    }

    thread_local! {
        /// Reused between queries, so they don't allocate each time.
        static FOUND: RefCell<Vec<Entity>> = const { RefCell::new(Vec::new()) };
        static PUSHES: RefCell<Vec<Penetration>> = const { RefCell::new(Vec::new()) };
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn cast_box(
        ctx: *mut PonkoCtx,
        origin: PonkoVec3,
        size: PonkoVec3,
        rotation: PonkoQuat,
        direction: PonkoVec3,
        max_distance: f32,
        filter: QueryFilterArgs,
        out_found: *mut bool,
        out_hit: *mut PonkoHit3D,
    ) -> PonkoStatus {
        boundary(|| {
            if out_found.is_null() || out_hit.is_null() {
                return Err(invalid("output is null"));
            }
            let filter = filter_from_c(filter);
            // SAFETY: forwarded caller contract.
            let hit = unsafe {
                physics3d_read(ctx, |p| {
                    Ok(p.cast_box(
                        vec(origin),
                        vec(size),
                        quat(rotation),
                        vec(direction),
                        max_distance,
                        filter,
                    ))
                })?
            };
            // SAFETY: checked non-null; the caller supplies writable outputs.
            unsafe {
                if let Some(h) = hit {
                    out_hit.write(hit_to_c(h));
                }
                out(out_found, hit.is_some())
            }
        })
    }

    pub(super) unsafe fn overlap_point(
        ctx: *mut PonkoCtx,
        point: PonkoVec3,
        filter: QueryFilterArgs,
        out_entities: *mut PonkoEntity,
        capacity: usize,
        out_count: *mut usize,
    ) -> PonkoStatus {
        boundary(|| {
            FOUND.with_borrow_mut(|found| {
                let filter = filter_from_c(filter);
                // SAFETY: forwarded caller contract.
                unsafe {
                    physics3d_read(ctx, |p| {
                        p.overlap_point(vec(point), filter, found);
                        Ok(())
                    })?;
                    let mut n = 0;
                    collect(out_entities, capacity, out_count, &mut n, |sink| {
                        for &e in found.iter() {
                            sink.push(to_c(e));
                        }
                    })
                }
            })
        })
    }

    pub(super) unsafe fn closest_point(
        ctx: *mut PonkoCtx,
        point: PonkoVec3,
        max_distance: f32,
        filter: QueryFilterArgs,
        out_found: *mut bool,
        out_hit: *mut PonkoPointHit3D,
    ) -> PonkoStatus {
        boundary(|| {
            if out_found.is_null() || out_hit.is_null() {
                return Err(invalid("output is null"));
            }
            let filter = filter_from_c(filter);
            // SAFETY: forwarded caller contract.
            let hit = unsafe { physics3d_read(ctx, |p| Ok(p.closest_point(vec(point), max_distance, filter)))? };
            // SAFETY: checked non-null; the caller supplies writable outputs.
            unsafe {
                if let Some(h) = hit {
                    out_hit.write(PonkoPointHit3D {
                        entity: to_c(h.entity),
                        point: to_c(h.point),
                        distance: h.distance,
                        inside: h.inside,
                    });
                }
                out(out_found, hit.is_some())
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn penetrations(
        ctx: *mut PonkoCtx,
        shape: PonkoCollider3D,
        position: PonkoVec3,
        rotation: PonkoQuat,
        filter: QueryFilterArgs,
        out_penetrations: *mut PonkoPenetration3D,
        capacity: usize,
        out_count: *mut usize,
    ) -> PonkoStatus {
        boundary(|| {
            // Sizes are checked as a collider's; the other settings don't matter.
            let shape = Collider::from_c(&PonkoCollider3D {
                density: 1.0,
                friction: 0.0,
                restitution: 0.0,
                offset: PonkoVec3::default(),
                ..shape
            })?
            .shape;
            let filter = filter_from_c(filter);
            PUSHES.with_borrow_mut(|pushes| {
                // SAFETY: forwarded caller contract.
                unsafe {
                    physics3d_read(ctx, |p| {
                        p.penetrations(shape, vec(position), quat(rotation), filter, pushes);
                        Ok(())
                    })?;
                    let mut n = 0;
                    collect(out_penetrations, capacity, out_count, &mut n, |sink| {
                        for p in pushes.iter() {
                            sink.push(PonkoPenetration3D {
                                entity: to_c(p.entity),
                                point: to_c(p.point),
                                normal: to_c(p.normal),
                                depth: p.depth,
                            });
                        }
                    })
                }
            })
        })
    }
}

#[cfg(not(feature = "physics3d"))]
#[allow(clippy::too_many_arguments)]
mod imp {
    use super::*;
    use crate::{boundary, invalid};

    fn off() -> PonkoStatus {
        boundary(|| Err::<(), _>(invalid("3D physics queries need the physics3d feature")))
    }

    pub(super) unsafe fn cast_box(
        _: *mut PonkoCtx,
        _: PonkoVec3,
        _: PonkoVec3,
        _: PonkoQuat,
        _: PonkoVec3,
        _: f32,
        _: QueryFilterArgs,
        _: *mut bool,
        _: *mut PonkoHit3D,
    ) -> PonkoStatus {
        off()
    }
    pub(super) unsafe fn overlap_point(
        _: *mut PonkoCtx,
        _: PonkoVec3,
        _: QueryFilterArgs,
        _: *mut PonkoEntity,
        _: usize,
        _: *mut usize,
    ) -> PonkoStatus {
        off()
    }
    pub(super) unsafe fn closest_point(
        _: *mut PonkoCtx,
        _: PonkoVec3,
        _: f32,
        _: QueryFilterArgs,
        _: *mut bool,
        _: *mut PonkoPointHit3D,
    ) -> PonkoStatus {
        off()
    }
    pub(super) unsafe fn penetrations(
        _: *mut PonkoCtx,
        _: PonkoCollider3D,
        _: PonkoVec3,
        _: PonkoQuat,
        _: QueryFilterArgs,
        _: *mut PonkoPenetration3D,
        _: usize,
        _: *mut usize,
    ) -> PonkoStatus {
        off()
    }
}
