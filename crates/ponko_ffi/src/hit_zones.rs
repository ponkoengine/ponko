//! Hit zones from C (Rust `d3::HitZones`, `Hit::zone`): the head, torso, arms
//! and legs of an animated character, for queries with
//! `PonkoQueryFilterEx.shots`.
#![cfg_attr(not(feature = "physics3d"), allow(unused_variables))]
use std::ffi::c_char;

use crate::{PonkoCtx, PonkoStatus, PonkoVec3};

/// `PonkoHit3D.zone` where no hit zone was hit.
pub const PONKO_NO_ZONE: u32 = u32::MAX;

/// The shape of a `PonkoHitZone` (Rust `d3::ZoneShape`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoZoneShape {
    /// Along the bone, from its joint to the next one, `radius` thick.
    PONKO_ZONE_CAPSULE = 0,
    /// A ball around the joint.
    PONKO_ZONE_SPHERE = 1,
    /// A box of `size` around the joint, its sides along the character's own
    /// directions as it stands at rest.
    PONKO_ZONE_CUBOID = 2,
    /// A cylinder around the joint, `size.y` tall with `radius`, upright as
    /// the character stands at rest.
    PONKO_ZONE_CYLINDER = 3,
}

/// One zone a character can be hit in, hanging from a joint of its skeleton
/// (Rust `d3::HitZone`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoHitZone {
    /// What a hit calls it (a C string, read during the call). Several zones
    /// may share a name.
    pub name: *const c_char,
    /// The joint it moves with (a C string, read during the call).
    pub joint: *const c_char,
    /// A `PonkoZoneShape`.
    pub shape: u32,
    /// Of a capsule, a sphere and a cylinder.
    pub radius: f32,
    /// Of a cuboid: its whole width, height and depth. Of a cylinder: `y` is
    /// its height.
    pub size: PonkoVec3,
    /// Where it is from the joint, in the directions of the character
    /// standing at rest (Y is up). It turns with the joint.
    pub offset: PonkoVec3,
}

/// Gives `entity` hit zones (Rust `d3::HitZones`), in place of those it has:
/// with `humanoid`, `head`, `torso`, `arms` and `legs` found by the names of
/// its bones, and the `count` zones of your own. The entity has the skeleton
/// or its model is attached to it. Neither one takes its zones away.
///
/// Queries whose filter has `shots` hit the zones, not the character's own
/// collider; `ponko_ctx_hit_zone` names the zone.
/// # Safety
/// `ctx` null or live, outside query callbacks; `zones` points to `count`
/// zones whose names are C strings.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_hit_zones(std::ptr::null_mut(), 0, true, std::ptr::null(), 0) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_hit_zones(
    ctx: *mut PonkoCtx,
    entity: u64,
    humanoid: bool,
    zones: *const PonkoHitZone,
    count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::set(ctx, entity, humanoid, zones, count) }
}

/// The name of zone `zone` of `entity`, as a `PonkoHit3D` has them (Rust
/// `d3::Hit::zone`), into `buffer`: empty for `PONKO_NO_ZONE` and for one it
/// hasn't. Writes its length in bytes to `out_len`; a buffer too small for it
/// and its final zero stays empty.
/// # Safety
/// `ctx` null or live; `buffer` holds `capacity` bytes, or is null with
/// capacity 0; `out_len` writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_hit_zone(std::ptr::null_mut(), 0, 0, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_hit_zone(
    ctx: *mut PonkoCtx,
    entity: u64,
    zone: u32,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::name(ctx, entity, zone, buffer, capacity, out_len) }
}

#[cfg(feature = "physics3d")]
mod imp {
    use super::*;
    use crate::ctx::{ctx_access, text};
    use crate::{boundary, invalid, write_text};
    use ponko::d3::{Hit, HitZone, HitZones, ZoneShape};
    use ponko::prelude::{Entity, Vec3};

    pub(super) unsafe fn set(
        ctx: *mut PonkoCtx,
        entity: u64,
        humanoid: bool,
        zones: *const PonkoHitZone,
        count: usize,
    ) -> PonkoStatus {
        boundary(|| {
            if zones.is_null() && count > 0 {
                return Err(invalid("zones is null"));
            }
            let raw = if count == 0 {
                &[][..]
            } else {
                // SAFETY: caller guarantees `count` readable zones.
                unsafe { std::slice::from_raw_parts(zones, count) }
            };
            let mut own = Vec::with_capacity(count);
            for z in raw {
                let shape = match z.shape {
                    0 => ZoneShape::Capsule { radius: z.radius },
                    1 => ZoneShape::Sphere { radius: z.radius },
                    2 => ZoneShape::Cuboid { size: vec(z.size) },
                    3 => ZoneShape::Cylinder {
                        height: z.size.y,
                        radius: z.radius,
                    },
                    _ => return Err(invalid("a hit zone's shape is not a PonkoZoneShape")),
                };
                own.push(HitZone {
                    // SAFETY: caller guarantees C strings.
                    name: unsafe { text(z.name) }?.into(),
                    // SAFETY: as above.
                    joint: unsafe { text(z.joint) }?.into(),
                    shape,
                    offset: vec(z.offset),
                });
            }
            let entity = Entity::from_bits(entity);
            // SAFETY: forwarded caller contract.
            unsafe {
                ctx_access(ctx, |c| {
                    if !c.world.is_alive(entity) {
                        return Err(invalid("no such entity"));
                    }
                    if !humanoid && own.is_empty() {
                        c.world.remove::<HitZones>(entity);
                        return Ok(());
                    }
                    let mut zones = HitZones::new();
                    (zones.humanoid, zones.zones) = (humanoid, std::mem::take(&mut own));
                    c.world.insert(entity, zones);
                    Ok(())
                })
            }
        })
    }

    pub(super) unsafe fn name(
        ctx: *mut PonkoCtx,
        entity: u64,
        zone: u32,
        buffer: *mut c_char,
        capacity: usize,
        out_len: *mut usize,
    ) -> PonkoStatus {
        boundary(|| {
            let hit = Hit {
                entity: Entity::from_bits(entity),
                point: Vec3::ZERO,
                normal: Vec3::ZERO,
                distance: 0.0,
                triangle: None,
                zone: Some(zone),
            };
            // SAFETY: forwarded caller contract.
            unsafe {
                ctx_access(ctx, |c| {
                    write_text(buffer, capacity, out_len, hit.zone(c).unwrap_or(""))
                })
            }
        })
    }

    fn vec(v: PonkoVec3) -> Vec3 {
        Vec3::new(v.x, v.y, v.z)
    }
}

#[cfg(not(feature = "physics3d"))]
mod imp {
    use super::*;
    use crate::{boundary, invalid};

    pub(super) unsafe fn set(_: *mut PonkoCtx, _: u64, _: bool, _: *const PonkoHitZone, _: usize) -> PonkoStatus {
        off()
    }
    pub(super) unsafe fn name(
        _: *mut PonkoCtx,
        _: u64,
        _: u32,
        _: *mut c_char,
        _: usize,
        _: *mut usize,
    ) -> PonkoStatus {
        off()
    }
    fn off() -> PonkoStatus {
        boundary(|| Err(invalid("ponko_ffi was built without the `physics3d` feature")))
    }
}
