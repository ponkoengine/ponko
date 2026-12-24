//! Tweens from C (Rust `Tween`, `WorldTweens`), given as JSON: the form that
//! scene files and saves hold them in.
use std::ffi::c_char;

use ponko::prelude::{Entity, Tween, World, WorldTweens};

use crate::ctx::text;
use crate::{Failure, PonkoStatus, PonkoWorld, access, boundary, error, invalid};

fn alive(world: &World, entity: u64) -> Result<Entity, Failure> {
    let e = Entity::from_bits(entity);
    if world.is_alive(e) {
        Ok(e)
    } else {
        Err(error(PonkoStatus::PONKO_NOT_FOUND, "entity not found"))
    }
}

/// Plays a tween on `entity` (Rust `WorldTweens::tween`): something goes from
/// where it is to a value over a time. `json` is the tween as scene files
/// hold it, a list of `steps`: what each changes (`"position"`, `"rotation"`,
/// `"scale"`, `"color"`, `"alpha"`, `{"field": "PointLight.intensity"}`,
/// `{"material": "roughness"}` or `"wait"`), where `to` or how far `by`,
/// when (`at`), for how many `seconds` and with which `ease`. Beside the
/// steps: `times` (0 is for ever), `there_and_back`, `then_despawn`, `name`.
/// `PONKO_NOT_FOUND` for a dead entity, `PONKO_INVALID_ARGUMENT` for JSON
/// that isn't a tween.
/// ```
/// use ponko_ffi::*;
/// let up = c"{\"steps\": [{\"change\": \"position\", \"by\": [0, -80], \"seconds\": 2}]}";
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_tween(w, 42, up.as_ptr()), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `json` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_tween(world: *mut PonkoWorld, entity: u64, json: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let tween: Tween =
            serde_json::from_str(text(json)?).map_err(|e| crate::invalid_owned(format!("not a tween: {e}")))?;
        access(world, |w, _| {
            let e = alive(w, entity)?;
            w.tween(e, tween);
            Ok(())
        })
    })
}

/// Stops the tweens called `name` on `entity` where they are, or with a null
/// `name` all of them (Rust `stop_tween`, `stop_tweens`).
/// `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_stop_tweens(w, 42, std::ptr::null()), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `name` null or a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_stop_tweens(
    world: *mut PonkoWorld,
    entity: u64,
    name: *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let name = if name.is_null() { None } else { Some(text(name)?) };
        access(world, |w, _| {
            let e = alive(w, entity)?;
            match name {
                Some(name) => w.stop_tween(e, name),
                None => w.stop_tweens(e),
            }
            Ok(())
        })
    })
}

/// Writes whether a tween plays on `entity` (Rust `is_tweening`).
/// `PONKO_NOT_FOUND` for a dead entity.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut on = false; assert_eq!(ponko_world_is_tweening(w, 42, &mut on), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_on` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_is_tweening(
    world: *mut PonkoWorld,
    entity: u64,
    out_on: *mut bool,
) -> PonkoStatus {
    boundary(|| {
        if out_on.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; `out_on` checked non-null.
        unsafe {
            access(world, |w, _| {
                let e = alive(w, entity)?;
                *out_on = w.is_tweening(e);
                Ok(())
            })
        }
    })
}
