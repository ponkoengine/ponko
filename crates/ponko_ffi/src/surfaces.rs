//! What things are made of (Rust `Surface`, `Ctx::surface`) and the entities a
//! query looks through (Rust `QueryFilter::exclude`, `exclude_tree`).
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::sync::{Mutex, PoisonError};

use ponko::collision::{Excluded, Surface, SurfaceId};

use crate::ctx::text;
use crate::{
    CMirror, Failure, Mirror, PonkoCtx, PonkoHit3D, PonkoRayHit, PonkoStatus, PonkoWorld, boundary, invalid, mirror,
};

/// `PonkoHit3D.triangle` where no triangle of a mesh was hit.
pub const PONKO_NO_TRIANGLE: u32 = u32::MAX;

/// The built-in `Surface` component in C layout (Rust `Surface`): what an
/// entity is made of, and everything attached to it. Make one with
/// `ponko_surface`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoSurface {
    /// Its name as a number (`ponko_surface_id`); 0 for none.
    pub name: u32,
    /// `friction` counts, in place of its collider's.
    pub has_friction: bool,
    /// 0 ice, 1 rubber.
    pub friction: f32,
    /// `restitution` counts, in place of its collider's.
    pub has_restitution: bool,
    /// Bounciness: 0 none, 1 keeps all its speed.
    pub restitution: f32,
}

/// The entities a query looks through, up to eight. All zero for none; add
/// them with `ponko_excluded_add`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PonkoExcluded {
    /// The entities, `count` of them.
    pub entities: [u64; 8],
    /// How many there are.
    pub count: u32,
    /// Bit `i` set: also everything attached to `entities[i]`.
    pub trees: u32,
}

const _: () = assert!(Excluded::MAX == 8);

/// The number of the surface called `name`, the same as long as the program
/// runs: compare it with `PonkoCharacter3D.ground_surface` and what
/// `ponko_ctx_surface` gives. 0 for an empty name; a null one or one that
/// isn't UTF-8 gives 0 as well and sets the last error.
/// # Safety
/// `name` null or a NUL-terminated string.
/// ```
/// use ponko_ffi::*;
/// let wood = unsafe { ponko_surface_id(c"wood".as_ptr()) };
/// assert!(wood != 0 && wood == unsafe { ponko_surface_id(c"wood".as_ptr()) });
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_surface_id(name: *const c_char) -> u32 {
    let mut id = 0;
    boundary(|| {
        // SAFETY: forwarded caller contract.
        id = SurfaceId::from(unsafe { text(name)? }).to_raw();
        Ok(())
    });
    id
}

/// The name of surface `id` as UTF-8, `""` for 0 and unknown numbers.
///
/// Ownership: the returned string is borrowed and stays valid as long as the
/// program runs.
/// ```
/// use ponko_ffi::*;
/// let wood = unsafe { ponko_surface_id(c"wood".as_ptr()) };
/// assert_eq!(unsafe { std::ffi::CStr::from_ptr(ponko_surface_name(wood)) }, c"wood");
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_surface_name(id: u32) -> *const c_char {
    // Names are few and never forgotten, so neither are their C strings.
    static NAMES: Mutex<BTreeMap<u32, &'static CStr>> = Mutex::new(BTreeMap::new());
    let surface = SurfaceId::from_raw(id);
    if surface.is_empty() || surface.as_str().is_empty() {
        return c"".as_ptr();
    }
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let name = names.entry(id).or_insert_with(|| {
        let name = CString::new(surface.as_str().replace('\0', "")).unwrap_or_default();
        Box::leak(name.into_boxed_c_str())
    });
    name.as_ptr()
}

/// A `Surface` called `name`, with its collider's friction and bounciness.
/// # Safety
/// As `ponko_surface_id`.
/// ```
/// use ponko_ffi::*;
/// let wood = unsafe { ponko_surface(c"wood".as_ptr()) };
/// assert!(wood.name != 0 && !wood.has_friction);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_surface(name: *const c_char) -> PonkoSurface {
    PonkoSurface {
        // SAFETY: forwarded caller contract.
        name: unsafe { ponko_surface_id(name) },
        ..PonkoSurface::default()
    }
}

/// The id of the built-in `Surface` component (`PonkoSurface`), registering
/// it if needed.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_surface_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_surface_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { crate::builtin::<Surface>(world, out_id) }
}

/// Adds `entity` to what a query looks through, with everything attached to
/// it if `tree` (Rust `QueryFilter::exclude`, `exclude_tree`):
///
/// ```c
/// PonkoQueryFilterEx filter = ...; // ponko_query_filter_ex_defaults
/// ponko_excluded_add(&filter.exclude, player, true); // and the gun in their hand
/// ```
///
/// More than eight are an error: put them on a collision layer of their own.
/// # Safety
/// `excluded` null or writable.
/// ```
/// use ponko_ffi::*;
/// let mut through = PonkoExcluded::default();
/// assert_eq!(unsafe { ponko_excluded_add(&mut through, 7, true) }, PonkoStatus::PONKO_OK);
/// assert_eq!((through.entities[0], through.count, through.trees), (7, 1, 1));
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_excluded_add(excluded: *mut PonkoExcluded, entity: u64, tree: bool) -> PonkoStatus {
    boundary(|| {
        // SAFETY: null or writable, says the caller.
        let through = unsafe { excluded.as_mut() }.ok_or_else(|| invalid("excluded is null"))?;
        let at = through.count as usize;
        let Some(place) = through.entities.get_mut(at) else {
            return Err(invalid(
                "a query looks through eight entities at most: put the others on a collision layer of their own",
            ));
        };
        *place = entity;
        through.trees |= u32::from(tree) << at;
        through.count += 1;
        Ok(())
    })
}

impl PonkoExcluded {
    /// `entity` alone.
    #[must_use]
    pub const fn one(entity: u64) -> Self {
        Self {
            entities: [entity, 0, 0, 0, 0, 0, 0, 0],
            count: 1,
            trees: 0,
        }
    }

    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub(crate) fn to_engine(self) -> Excluded {
        let mut through = Excluded::default();
        for (i, &bits) in self.entities.iter().enumerate().take(self.count as usize) {
            through.add(ponko_ecs::Entity::from_bits(bits), self.trees & (1 << i) != 0);
        }
        through
    }
}

/// What the thing a 2D query `hit` is made of: its number, 0 if nobody said
/// (Rust `Ctx::surface`). Of a level's tiles, their class.
/// # Safety
/// Live context, `hit` readable, `out_surface` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_surface(
    ctx: *mut PonkoCtx,
    hit: *const PonkoRayHit,
    out_surface: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::surface(ctx, hit, out_surface) }
}

/// What the thing a 3D query `hit` is made of there: its number, 0 if nobody
/// said (Rust `Ctx::surface`). The entity's `Surface`, else the material of
/// the triangle, the strongest layer painted on a terrain, or the `Surface`
/// of what the entity is attached to.
/// # Safety
/// As `ponko_ctx_surface`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_surface3d(
    ctx: *mut PonkoCtx,
    hit: *const PonkoHit3D,
    out_surface: *mut u32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp3d::surface(ctx, hit, out_surface) }
}

#[cfg(feature = "physics")]
mod imp {
    use super::*;
    use crate::ctx::{ctx_access, out};

    pub(super) unsafe fn surface(ctx: *mut PonkoCtx, hit: *const PonkoRayHit, out_surface: *mut u32) -> PonkoStatus {
        boundary(|| {
            // SAFETY: null or readable, says the caller.
            let hit = unsafe { hit.as_ref() }.ok_or_else(|| invalid("hit is null"))?;
            let hit = ponko::d2::Hit {
                entity: crate::types::to_c(hit.entity),
                point: ponko::prelude::Vec2::new(hit.point.x, hit.point.y),
                normal: ponko::prelude::Vec2::new(hit.normal.x, hit.normal.y),
                distance: hit.distance,
            };
            // SAFETY: forwarded caller contract.
            unsafe { ctx_access(ctx, |c| out(out_surface, c.surface(&hit).to_raw())) }
        })
    }
}

#[cfg(feature = "physics3d")]
mod imp3d {
    use super::*;
    use crate::ctx::{ctx_access, out};

    pub(super) unsafe fn surface(ctx: *mut PonkoCtx, hit: *const PonkoHit3D, out_surface: *mut u32) -> PonkoStatus {
        boundary(|| {
            // SAFETY: null or readable, says the caller.
            let hit = unsafe { hit.as_ref() }.ok_or_else(|| invalid("hit is null"))?;
            let hit = ponko::d3::Hit {
                entity: crate::types::to_c(hit.entity),
                point: ponko::prelude::Vec3::new(hit.point.x, hit.point.y, hit.point.z),
                normal: ponko::prelude::Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
                distance: hit.distance,
                triangle: (hit.triangle != PONKO_NO_TRIANGLE).then_some(hit.triangle),
                zone: None,
            };
            // SAFETY: forwarded caller contract.
            unsafe { ctx_access(ctx, |c| out(out_surface, c.surface(&hit).to_raw())) }
        })
    }
}

#[cfg(not(feature = "physics"))]
mod imp {
    use super::*;
    pub(super) unsafe fn surface(_: *mut PonkoCtx, _: *const PonkoRayHit, _: *mut u32) -> PonkoStatus {
        boundary(|| Err(invalid("ponko_ffi was built without the `physics` feature")))
    }
}

#[cfg(not(feature = "physics3d"))]
mod imp3d {
    use super::*;
    pub(super) unsafe fn surface(_: *mut PonkoCtx, _: *const PonkoHit3D, _: *mut u32) -> PonkoStatus {
        boundary(|| Err(invalid("ponko_ffi was built without the `physics3d` feature")))
    }
}

impl CMirror for Surface {
    type C = PonkoSurface;
    fn from_c(c: &PonkoSurface) -> Result<Self, Failure> {
        let amount = |has: bool, value: f32| match has {
            false => Ok(None),
            true if value.is_finite() && value >= 0.0 => Ok(Some(value)),
            true => Err(invalid(
                "a surface's friction and restitution must be finite and not negative",
            )),
        };
        let mut surface = Surface::new(SurfaceId::from_raw(c.name));
        surface.friction = amount(c.has_friction, c.friction)?;
        surface.restitution = amount(c.has_restitution, c.restitution)?;
        Ok(surface)
    }
    fn to_c(&self) -> PonkoSurface {
        PonkoSurface {
            name: self.name.to_raw(),
            has_friction: self.friction.is_some(),
            friction: self.friction.unwrap_or(0.0),
            has_restitution: self.restitution.is_some(),
            restitution: self.restitution.unwrap_or(0.0),
        }
    }
}

pub(crate) static SURFACE: Mirror = mirror::<Surface>();
