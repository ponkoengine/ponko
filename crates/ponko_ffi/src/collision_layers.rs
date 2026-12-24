//! Collision layers from C: names for what a collider is, and which of them
//! touch (Rust `CollisionLayers`). One table for 2D and 3D.
use std::ffi::c_char;

use ponko::collision::{CollisionGroups, CollisionLayer, SeenLayers};

use crate::{Failure, PonkoCollisionGroups, PonkoCtx, PonkoGame, PonkoStatus, boundary, invalid, invalid_owned, text};

/// Two collision layers, by name (`ponko_game_collision_layers`).
/// ```
/// let pair = ponko_ffi::PonkoLayerPair { a: c"enemy".as_ptr(), b: c"pickup".as_ptr() };
/// assert!(!pair.a.is_null());
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoLayerPair {
    /// The one layer.
    pub a: *const c_char,
    /// The other, or the same.
    pub b: *const c_char,
}

pub(crate) fn layer_from_c(g: PonkoCollisionGroups) -> CollisionLayer {
    CollisionGroups::new(g.memberships, g.filter).into()
}

pub(crate) fn layer_to_c(layer: CollisionLayer) -> PonkoCollisionGroups {
    raw(layer.to_raw())
}

pub(crate) fn seen_from_c(g: PonkoCollisionGroups) -> SeenLayers {
    CollisionGroups::new(g.memberships, g.filter).into()
}

#[cfg(feature = "physics3d")]
pub(crate) fn seen_to_c(layers: SeenLayers) -> PonkoCollisionGroups {
    raw(layers.to_raw())
}

fn raw(g: CollisionGroups) -> PonkoCollisionGroups {
    PonkoCollisionGroups {
        memberships: g.memberships,
        filter: g.filter,
    }
}

/// `count` names.
unsafe fn names<'a>(names: *const *const c_char, count: usize) -> Result<Vec<&'a str>, Failure> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if names.is_null() {
        return Err(invalid("names is null with a nonzero count"));
    }
    // SAFETY: the caller supplies `count` readable strings.
    unsafe { (0..count).map(|i| text(*names.add(i))).collect() }
}

/// The collision layer `name` (`ponko_game_collision_layers` declares them),
/// to put where a collider, a character or a vehicle has its groups:
///
/// ```c
/// PonkoCollider3D shot = ponko_collider3d_sphere(0.1f);
/// shot.groups = ponko_collision_layer("bullet");
/// ```
///
/// As the groups of a query it sees that layer only
/// (`ponko_collision_layers` for several). A name the game doesn't declare is
/// an error on stderr, with the closest one that is, when it is used. An
/// empty name, or one longer than 64 bytes, gives
/// `ponko_collision_groups_all()` and sets the last error.
/// # Safety
/// `name` null or a NUL-terminated string.
/// ```
/// use ponko_ffi::*;
/// let bullet = unsafe { ponko_collision_layer(c"bullet".as_ptr()) };
/// assert_eq!(bullet, unsafe { ponko_collision_layer(c"bullet".as_ptr()) });
/// assert_ne!(bullet, ponko_collision_groups_all());
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_collision_layer(name: *const c_char) -> PonkoCollisionGroups {
    let mut layer = crate::ponko_collision_groups_all();
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let name = unsafe { text(name)? };
        layer = layer_to_c(CollisionLayer::try_named(name).map_err(invalid_owned)?);
        Ok(())
    });
    layer
}

/// The groups of a query that sees the colliders on these layers and no
/// others (Rust `QueryFilter::layers`). No names see nothing; bad ones give
/// `ponko_collision_groups_all()` and set the last error.
/// # Safety
/// `names` holds `count` NUL-terminated strings (or null with count 0).
/// ```
/// use ponko_ffi::*;
/// let names = [c"wall".as_ptr(), c"door".as_ptr()];
/// let solid = unsafe { ponko_collision_layers(names.as_ptr(), 2) };
/// assert_ne!(solid, ponko_collision_groups_all());
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_collision_layers(layers: *const *const c_char, count: usize) -> PonkoCollisionGroups {
    let mut seen = crate::ponko_collision_groups_all();
    boundary(|| {
        // SAFETY: forwarded caller contract.
        let names = unsafe { names(layers, count)? };
        seen = raw(SeenLayers::try_named(&names).map_err(invalid_owned)?.to_raw());
        Ok(())
    });
    seen
}

/// Names the game's collision layers, at most 30, for 2D and 3D (Rust
/// `Game::collision_layers`). They all touch each other, except the `ignored`
/// pairs. `"default"`, the layer of a collider that names none, is always
/// there: leave it out of `names`; it can be in a pair.
///
/// ```c
/// const char* names[] = {"player", "enemy", "bullet", "wall"};
/// PonkoLayerPair ignored[] = {{"bullet", "bullet"}};
/// ponko_game_collision_layers(game, names, 4, ignored, 1);
/// ```
/// # Safety
/// `game` null or live; `names` holds `count` NUL-terminated strings and
/// `ignored` `ignored_count` pairs of them (or null with count 0).
/// ```
/// use ponko_ffi::*;
/// let s = unsafe { ponko_game_collision_layers(std::ptr::null_mut(), std::ptr::null(), 0, std::ptr::null(), 0) };
/// assert_eq!(s, PonkoStatus::PONKO_INVALID_ARGUMENT); // no game
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_game_collision_layers(
    game: *mut PonkoGame,
    names: *const *const c_char,
    count: usize,
    ignored: *const PonkoLayerPair,
    ignored_count: usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::declare(game, names, count, ignored, ignored_count) }
}

/// Lets the layers `a` and `b` touch or pass through each other from the next
/// physics step on (Rust `CollisionLayers::set_touch`).
/// # Safety
/// Live ctx, outside query callbacks; `a` and `b` NUL-terminated strings.
/// ```
/// use ponko_ffi::*;
/// let s = unsafe { ponko_ctx_set_layers_touch(std::ptr::null_mut(), c"player".as_ptr(), c"enemy".as_ptr(), false) };
/// assert_eq!(s, PonkoStatus::PONKO_INVALID_ARGUMENT); // no context
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_layers_touch(
    ctx: *mut PonkoCtx,
    a: *const c_char,
    b: *const c_char,
    touch: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::set_touch(ctx, a, b, touch) }
}

/// Why the colliders of `a` and `b` don't touch, in words, one sentence per
/// line (Rust `ctx.why_no_contact`): layers that pass through each other, two
/// bodies that never move, a missing component, how far apart they are. Never
/// empty: when they do touch, it says so. Written as `ponko_ctx_ui_text`
/// writes text.
/// # Safety
/// Live ctx, outside query callbacks; `buffer` writable for `capacity` bytes
/// (or null with capacity 0); `out_len` writable.
/// ```
/// use ponko_ffi::*;
/// let s = unsafe { ponko_ctx_why_no_contact(std::ptr::null_mut(), 0, 0, std::ptr::null_mut(), 0, &mut 0) };
/// assert_eq!(s, PonkoStatus::PONKO_INVALID_ARGUMENT); // no context
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_why_no_contact(
    ctx: *mut PonkoCtx,
    a: u64,
    b: u64,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { imp::why(ctx, a, b, buffer, capacity, out_len) }
}

#[cfg(any(feature = "physics", feature = "physics3d"))]
mod imp {
    use std::ffi::c_char;

    use ponko::collision::CollisionLayers;
    use ponko_ecs::Entity;

    use super::*;
    use crate::ctx::ctx_access;
    use crate::game::{build, ok};
    use crate::write_text;

    pub(super) unsafe fn declare(
        game: *mut PonkoGame,
        names: *const *const c_char,
        count: usize,
        ignored: *const PonkoLayerPair,
        ignored_count: usize,
    ) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        let layers = || unsafe {
            let mut layers = CollisionLayers::from_names(super::names(names, count)?).map_err(invalid_owned)?;
            if ignored.is_null() && ignored_count != 0 {
                return Err(invalid("ignored is null with a nonzero count"));
            }
            for i in 0..ignored_count {
                let pair = *ignored.add(i);
                layers
                    .set_touch(text(pair.a)?, text(pair.b)?, false)
                    .map_err(invalid_owned)?;
            }
            Ok(layers)
        };
        // SAFETY: forwarded caller contract.
        unsafe {
            build(game, |g| match layers() {
                Ok(layers) => ok(g.collision_layers(layers)),
                Err(f) => (g, Err(f)),
            })
        }
    }

    pub(super) unsafe fn set_touch(ctx: *mut PonkoCtx, a: *const c_char, b: *const c_char, touch: bool) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        boundary(|| unsafe {
            let (a, b) = (text(a)?, text(b)?);
            ctx_access(ctx, |c| {
                let layers = c.world.resource_mut::<CollisionLayers>();
                layers.set_touch(a, b, touch).map_err(invalid_owned)
            })
        })
    }

    pub(super) unsafe fn why(
        ctx: *mut PonkoCtx,
        a: u64,
        b: u64,
        buffer: *mut c_char,
        capacity: usize,
        out_len: *mut usize,
    ) -> PonkoStatus {
        // SAFETY: forwarded caller contract.
        boundary(|| unsafe {
            ctx_access(ctx, |c| {
                let reasons = c.why_no_contact(Entity::from_bits(a), Entity::from_bits(b));
                write_text(buffer, capacity, out_len, &reasons.join("\n"))
            })
        })
    }
}

#[cfg(not(any(feature = "physics", feature = "physics3d")))]
mod imp {
    //! Without the features: every call fails, saying why.
    use std::ffi::c_char;

    use super::*;

    fn off() -> Result<(), Failure> {
        Err(invalid(
            "ponko_ffi was built without the `physics` and `physics3d` features",
        ))
    }
    pub(super) unsafe fn declare(
        _: *mut PonkoGame,
        _: *const *const c_char,
        _: usize,
        _: *const PonkoLayerPair,
        _: usize,
    ) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn set_touch(_: *mut PonkoCtx, _: *const c_char, _: *const c_char, _: bool) -> PonkoStatus {
        boundary(off)
    }
    pub(super) unsafe fn why(_: *mut PonkoCtx, _: u64, _: u64, _: *mut c_char, _: usize, _: *mut usize) -> PonkoStatus {
        boundary(off)
    }
}
