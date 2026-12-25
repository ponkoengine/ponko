//! Timelines from C (Rust `Timelines`, `WorldTimelines`): what the files of
//! the editor animate, played by name.
use std::ffi::c_char;

use ponko::prelude::{Entity, World, WorldTimelines};

use crate::ctx::text;
use crate::{Failure, PonkoStatus, PonkoWorld, access, boundary, error, invalid};

/// Runs `then` with the entity and the name, once both are good.
unsafe fn on(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
    then: impl FnOnce(&mut World, Entity, &str) -> Result<(), Failure>,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = text(name)?;
        access(world, |w, _| {
            let e = Entity::from_bits(entity);
            if !w.is_alive(e) {
                return Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"));
            }
            then(w, e, name)
        })
    })
}

/// Plays timeline `name` on `entity` (Rust `WorldTimelines::play_timeline`):
/// one of its `Timelines`, or a file in `assets/`. From its start, or with
/// `backwards` from its end to its start; one that is on its way the other
/// way turns round where it is. `PONKO_NOT_FOUND` for a dead entity; the log
/// says if there is no such timeline.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     let mut door = 0;
///     ponko_spawn(w, std::ptr::null(), 0, &mut door);
///     assert_eq!(ponko_world_play_timeline(w, door, c"open.json".as_ptr(), false), PonkoStatus::PONKO_OK);
///     assert_eq!(ponko_world_play_timeline(w, 42, c"open.json".as_ptr(), false), PonkoStatus::PONKO_NOT_FOUND);
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_play_timeline(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
    backwards: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        on(world, entity, name, |w, e, name| {
            if backwards {
                w.play_timeline_backwards(e, name);
            } else {
                w.play_timeline(e, name);
            }
            Ok(())
        })
    }
}

/// Stops timeline `name` on `entity` where it is (Rust
/// `WorldTimelines::stop_timeline`). `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_stop_timeline(w, 42, c"open".as_ptr()), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_stop_timeline(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        on(world, entity, name, |w, e, name| {
            w.stop_timeline(e, name);
            Ok(())
        })
    }
}

/// Brings timeline `name` on `entity` to its end in the next tick (Rust
/// `WorldTimelines::skip_timeline`): a cutscene the player doesn't want to
/// see. The world is as if it had played. `PONKO_NOT_FOUND` for a dead
/// entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_skip_timeline(w, 42, c"intro".as_ptr()), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_skip_timeline(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        on(world, entity, name, |w, e, name| {
            w.skip_timeline(e, name);
            Ok(())
        })
    }
}

/// Writes whether timeline `name` plays on `entity`, and to `out_seconds`,
/// unless that is null, how far it is from its start (Rust
/// `is_timeline_playing`, `timeline_time`; 0 if it doesn't play).
/// `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     let (mut door, mut on, mut seconds) = (0, false, 9.0);
///     ponko_spawn(w, std::ptr::null(), 0, &mut door);
///     ponko_world_play_timeline(w, door, c"open.json".as_ptr(), false);
///     ponko_world_timeline_time(w, door, c"open.json".as_ptr(), &mut on, &mut seconds);
///     assert_eq!((on, seconds), (true, 0.0));
///     ponko_world_free(w);
/// }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string; `out_on`
/// writable; `out_seconds` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_timeline_time(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
    out_on: *mut bool,
    out_seconds: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract; the outputs are checked.
    unsafe {
        on(world, entity, name, |w, e, name| {
            if out_on.is_null() {
                return Err(invalid("output is null"));
            }
            let time = w.timeline_time(e, name);
            *out_on = time.is_some();
            if !out_seconds.is_null() {
                *out_seconds = time.unwrap_or(0.0);
            }
            Ok(())
        })
    }
}

/// Has timeline `name`, which plays on `entity`, go on from `seconds` after
/// its start (Rust `WorldTimelines::seek_timeline`). What lies between isn't
/// played. `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_seek_timeline(w, 42, c"open".as_ptr(), 1.5), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_seek_timeline(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
    seconds: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        on(world, entity, name, |w, e, name| {
            w.seek_timeline(e, name, seconds);
            Ok(())
        })
    }
}

/// How fast timeline `name` goes on, which plays on `entity` (Rust
/// `WorldTimelines::set_timeline_speed`): 1 is as it was made, 0 holds it,
/// less than 0 goes backwards. `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_set_timeline_speed(w, 42, c"saw".as_ptr(), 2.0), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_set_timeline_speed(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
    speed: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        on(world, entity, name, |w, e, name| {
            w.set_timeline_speed(e, name, speed);
            Ok(())
        })
    }
}
