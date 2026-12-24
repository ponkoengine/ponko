//! What a level's objects become, by class (Rust `Game::level_class`), and
//! what a collision touched, by component (`Ctx::touches`, `touched_by`).
use std::ffi::{c_char, c_void};

use ponko::prelude::Ctx;
use ponko::tilemap::ClassObject;
use ponko_ecs::{ComponentId, Entity, World};

use crate::ctx::{PonkoCtx, ctx_kept, out, text, with_ctx};
use crate::game::{PonkoGame, build, ok};
use crate::types::PonkoColor;
use crate::{Failure, PonkoStatus, boundary, error, invalid, write_text};

/// The object of a level a `PonkoLevelClassFn` is called for (Rust
/// `ClassObject`): reads the properties set in the level editor. Valid until
/// the function returns.
pub struct PonkoClassObject<'a>(&'a ClassObject<'a>);

/// Gives an object of a level its components: `entity` already has its
/// transform and is a level object (`ponko_level_object_get`), with the
/// prefab's components if it spawned one. `ctx` and `object` are valid until
/// it returns; use this `ctx`, as the one that spawns the level is taken.
/// ```
/// let none: ponko_ffi::PonkoLevelClassFn = None;
/// assert!(none.is_none());
/// ```
pub type PonkoLevelClassFn = Option<
    unsafe extern "C" fn(ctx: *mut PonkoCtx, entity: u64, object: *const PonkoClassObject<'_>, user: *mut c_void),
>;

/// The C callback and its user data, kept with the game.
struct Make {
    make: unsafe extern "C" fn(*mut PonkoCtx, u64, *const PonkoClassObject<'_>, *mut c_void),
    user: *mut c_void,
}

// SAFETY: levels spawn on the game's thread only, where `make` is called; the
// caller promises `user` stays valid while the game runs.
unsafe impl Send for Make {}
// SAFETY: as above; `Make` itself is never written after it's made.
unsafe impl Sync for Make {}

/// Says what the objects of `class` in Tiled and LDtk levels become (Rust
/// `Game::level_class`): `make` runs on the entity of each of them, whichever
/// level it is in, when the level spawns and again when its file changes and
/// it reloads. Registering a class again adds to it.
///
/// Ownership: `user` stays the caller's; it must stay valid until the game is
/// freed (or its run returns).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_game_level_class(std::ptr::null_mut(), c"Coin".as_ptr(), None, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live game; `class` NUL-terminated; `make` and `user` valid while the game runs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_game_level_class(
    game: *mut PonkoGame,
    class: *const c_char,
    make: PonkoLevelClassFn,
    user: *mut c_void,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        let checked = make
            .ok_or_else(|| invalid("make is null"))
            .and_then(|make| Ok((text(class)?.to_string(), Make { make, user })));
        build(game, |g| match checked {
            Ok((class, c)) => ok(g.level_class(class, move |e, object| {
                let c = &c;
                let bits = e.id().to_bits();
                let object = PonkoClassObject(object);
                // SAFETY: the caller of ponko_game_level_class promised both stay valid while the game runs.
                with_ctx(e.ctx(), |ctx| (c.make)(ctx, bits, &object, c.user));
            })),
            Err(e) => (g, Err(e)),
        })
    }
}

/// Reads one property with `read`, which notes what is wrong when `there` is
/// false.
unsafe fn property<R>(
    object: *const PonkoClassObject<'_>,
    name: *const c_char,
    there: impl FnOnce(&ClassObject, &str) -> bool,
    read: impl FnOnce(&ClassObject, &str) -> R,
    write: impl FnOnce(R) -> Result<(), Failure>,
) -> PonkoStatus {
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let object = unsafe { object.as_ref() }.ok_or_else(|| invalid("object is null"))?.0;
        // SAFETY: forwarded caller contract.
        let name = unsafe { text(name)? };
        let there = there(object, name);
        write(read(object, name))?;
        if there {
            Ok(())
        } else {
            Err(error(
                PonkoStatus::PONKO_NOT_FOUND,
                "the property is missing or has another type: the level won't spawn",
            ))
        }
    })
}

/// A text property the class needs. Writes its length to `out_len` and the
/// text to `buffer` when it fits. If it is missing or no text this is
/// `PONKO_NOT_FOUND` and an empty text, and spawning the level fails with an
/// error that names the level, the object and the property. Read one that may
/// be missing with `ponko_level_property_json`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_class_object_text(std::ptr::null(), c"to".as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `object` null or live; `property` NUL-terminated; `buffer` holds
/// `capacity` bytes (or null with 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_class_object_text(
    object: *const PonkoClassObject<'_>,
    property: *const c_char,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        self::property(
            object,
            property,
            |o, p| o.properties.str(p).is_some(),
            |o, p| o.text(p),
            |s| write_text(buffer, capacity, out_len, &s),
        )
    }
}

/// A number property the class needs, as `ponko_class_object_text`: 0 if it
/// is missing.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_class_object_f32(std::ptr::null(), c"speed".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `object` null or live; `property` NUL-terminated; `out_value` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_class_object_f32(
    object: *const PonkoClassObject<'_>,
    property: *const c_char,
    out_value: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        self::property(
            object,
            property,
            |o, p| o.properties.f32(p).is_some(),
            |o, p| o.f32(p),
            |v| out(out_value, v),
        )
    }
}

/// A whole-number property the class needs, as `ponko_class_object_text`: 0
/// if it is missing.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_class_object_i64(std::ptr::null(), c"coins".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `object` null or live; `property` NUL-terminated; `out_value` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_class_object_i64(
    object: *const PonkoClassObject<'_>,
    property: *const c_char,
    out_value: *mut i64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        self::property(
            object,
            property,
            |o, p| o.properties.i64(p).is_some(),
            |o, p| o.i64(p),
            |v| out(out_value, v),
        )
    }
}

/// A true or false property the class needs, as `ponko_class_object_text`:
/// false if it is missing.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_class_object_bool(std::ptr::null(), c"locked".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `object` null or live; `property` NUL-terminated; `out_value` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_class_object_bool(
    object: *const PonkoClassObject<'_>,
    property: *const c_char,
    out_value: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        self::property(
            object,
            property,
            |o, p| o.properties.bool(p).is_some(),
            |o, p| o.bool(p),
            |v| out(out_value, v),
        )
    }
}

/// A color property the class needs, as `ponko_class_object_text`: white if
/// it is missing.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_class_object_color(std::ptr::null(), c"tint".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `object` null or live; `property` NUL-terminated; `out_value` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_class_object_color(
    object: *const PonkoClassObject<'_>,
    property: *const c_char,
    out_value: *mut PonkoColor,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        self::property(
            object,
            property,
            |o, p| o.properties.color(p).is_some(),
            |o, p| o.color(p),
            |c| {
                let ponko::color::Color { r, g, b, a } = c;
                out(out_value, PonkoColor { r, g, b, a })
            },
        )
    }
}

/// Two entities that began to touch, from `ponko_ctx_touch_pairs`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoTouchPair>(), 16);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PonkoTouchPair {
    /// The entity with the first component.
    pub a: u64,
    /// The entity with the second.
    pub b: u64,
}

fn id(w: &World, id: u32) -> Result<ComponentId, Failure> {
    w.component_at(id as usize)
        .ok_or_else(|| invalid("component id is not registered in this world"))
}

fn has(w: &World, e: Entity, id: ComponentId) -> bool {
    w.raw_ref().get_dynamic(e, id).is_some()
}

/// The pairs `pick` takes of those that began to touch.
#[cfg(any(feature = "physics", feature = "physics3d"))]
fn touching(
    c: &mut Ctx,
    pick: impl Fn(&World, Entity, Entity, &mut Vec<(Entity, Entity)>),
) -> Result<impl Iterator<Item = (Entity, Entity)>, Failure> {
    Ok(c.touches_where(pick))
}

#[cfg(not(any(feature = "physics", feature = "physics3d")))]
fn touching(
    _: &mut Ctx,
    _: impl Fn(&World, Entity, Entity, &mut Vec<(Entity, Entity)>),
) -> Result<std::iter::Empty<(Entity, Entity)>, Failure> {
    Err(invalid(
        "ponko_ffi was built without the `physics` and `physics3d` features",
    ))
}

/// Every pair of an entity with component `a` and one with component `b` that
/// began to touch, in 2D or 3D, always in this order (Rust `Ctx::touches`):
/// `out_count` of them at `*out_pairs`. Unlike `ponko_ctx_collisions`, a
/// system may ask several times in one run and gets them all. Entities that
/// are gone are left out; if your loop despawns, check the later pairs with
/// `ponko_is_alive`. Not inside `ponko_query`.
///
/// Ownership: `out_pairs` receives a view of an array the engine owns, valid
/// until the system returns; never free it.
/// ```
/// let (mut p, mut n) = (std::ptr::null(), 0usize);
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_touch_pairs(std::ptr::null_mut(), 0, 0, &mut p, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_touch_pairs(
    ctx: *mut PonkoCtx,
    a: u32,
    b: u32,
    out_pairs: *mut *const PonkoTouchPair,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_pairs.is_null() || out_count.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; the array holds plain values.
        unsafe {
            let (ptr, len) = ctx_kept(ctx, |c| {
                let (a, b) = (id(&c.world, a)?, id(&c.world, b)?);
                let touches = touching(c, |w, x, y, list| {
                    if has(w, x, a) && has(w, y, b) {
                        list.push((x, y));
                    }
                    if a != b && has(w, y, a) && has(w, x, b) {
                        list.push((y, x));
                    }
                })?;
                Ok(touches
                    .map(|(a, b)| PonkoTouchPair {
                        a: a.to_bits(),
                        b: b.to_bits(),
                    })
                    .collect())
            })?;
            out(out_pairs, ptr)?;
            out(out_count, len)
        }
    })
}

/// The entities with component `component` that `entity` began to touch, in
/// 2D or 3D (Rust `Ctx::touched_by`): `out_count` of them at `*out_entities`.
/// The rest is as with `ponko_ctx_touch_pairs`.
///
/// Ownership: `out_entities` receives a view of an array the engine owns,
/// valid until the system returns; never free it.
/// ```
/// let (mut p, mut n) = (std::ptr::null(), 0usize);
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_touched_by(std::ptr::null_mut(), 0, 0, &mut p, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_touched_by(
    ctx: *mut PonkoCtx,
    entity: u64,
    component: u32,
    out_entities: *mut *const u64,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_entities.is_null() || out_count.is_null() {
            return Err(invalid("output is null"));
        }
        let entity = Entity::from_bits(entity);
        // SAFETY: forwarded caller contract; the array holds plain values.
        unsafe {
            let (ptr, len) = ctx_kept(ctx, |c| {
                let component = id(&c.world, component)?;
                let touches = touching(c, |w, a, b, list| {
                    for (it, other) in [(a, b), (b, a)] {
                        if it == entity && has(w, other, component) {
                            list.push((it, other));
                        }
                    }
                })?;
                Ok(touches.map(|(_, other)| other.to_bits()).collect())
            })?;
            out(out_entities, ptr)?;
            out(out_count, len)
        }
    })
}
