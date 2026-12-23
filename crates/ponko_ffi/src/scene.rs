//! Scenes and prefabs from C: worlds and entities kept as JSON files under
//! `assets/` (see `Ctx::load_scene` and `Ctx::spawn_prefab` in Rust).
use std::ffi::c_char;

use ponko::look::LevelLook;
use ponko_ecs::Entity;

use crate::ctx::{PonkoCtx, ctx_access, out, text};
use crate::types::PonkoVec2;
use crate::{PonkoStatus, boundary, invalid_owned};

/// Replaces the world with the scene in `assets/<path>`; entities keep their
/// ids. Components must be reflected. On an error the world is unchanged.
/// In a lockstep session it works from a sim system or setup (every peer
/// runs those); elsewhere (a frame system) it fails, since it would change
/// only this peer.
/// # Safety
/// Live ctx; `path` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_scene(std::ptr::null_mut(), c"a.json".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_scene(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.load_scene(text(path)?).map_err(invalid_owned)) })
}

/// `ponko_ctx_load_scene` that says what happens to the look of the level
/// (its `LevelLook`: light, sky, fog, weather, picture): it goes over to the
/// new one in `fade_seconds`, 0 for at once. Below 0 everything keeps looking
/// as it does.
/// # Safety
/// Live ctx; `path` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_scene_with(std::ptr::null_mut(), c"a.json".as_ptr(), 1.5) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_scene_with(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    fade_seconds: f32,
) -> PonkoStatus {
    let look = if fade_seconds < 0.0 {
        LevelLook::keep()
    } else {
        LevelLook::fade(fade_seconds)
    };
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.load_scene_with(text(path)?, look).map_err(invalid_owned)) })
}

/// Shows a look now, without loading a level (Rust `Ctx::show_look`): `look`
/// is what a level has as its `LevelLook`, as JSON, such as
/// `{"based_on": "look:evening"}`. The light, the fog and the colours go
/// there in `fade_seconds`; the camera stays. What is wrong in a file it is
/// based on is logged, and the rest counts.
/// # Safety
/// Live ctx; `look` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_show_look(std::ptr::null_mut(), c"{}".as_ptr(), 0.0) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_show_look(
    ctx: *mut PonkoCtx,
    look: *const c_char,
    fade_seconds: f32,
) -> PonkoStatus {
    let show = |c: &mut ponko::prelude::Ctx, text: &str| {
        let look = serde_json::from_str::<LevelLook>(text).map_err(|e| invalid_owned(format!("the look: {e}")))?;
        c.show_look(look, fade_seconds);
        Ok(())
    };
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| show(c, text(look)?)) })
}

/// `ponko_ctx_load_scene`, named for a lockstep game: the same load on
/// every peer at the same tick (`Ctx::load_scene`), with the same
/// rules (a sim system or setup in a session, anywhere offline).
/// # Safety
/// Live ctx; `path` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_scene_lockstep(std::ptr::null_mut(), c"a.json".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_scene_lockstep(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.load_scene(text(path)?).map_err(invalid_owned)) })
}

/// Saves the world's reflected components and resources as a scene in
/// `assets/<path>`, over the file if it exists. Entities spawned from a
/// prefab are saved as a link to its file and what they changed. Not in
/// web builds.
/// # Safety
/// Live ctx; `path` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_save_scene(std::ptr::null_mut(), c"a.json".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_save_scene(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.save_scene(text(path)?).map_err(invalid_owned)) })
}

/// Spawns the prefab in `assets/<path>` with its position at `at`, writing
/// the new entity to `*out_entity`. The file is read once, then kept.
/// # Safety
/// Live ctx; `path` NUL-terminated; `out_entity` writable.
/// ```
/// let mut e = 0;
/// let status = unsafe { ponko_ffi::ponko_ctx_spawn_prefab(std::ptr::null_mut(), c"a.json".as_ptr(), ponko_ffi::PonkoVec2 { x: 0.0, y: 0.0 }, &mut e) };
/// assert_eq!(status as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_prefab(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoVec2,
    out_entity: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let e = ctx_access(ctx, |c| {
            c.spawn_prefab(text(path)?, ponko::prelude::vec2(at.x, at.y))
                .map_err(invalid_owned)
        })?;
        out(out_entity, e.to_bits())
    })
}

/// Saves `entity`'s reflected components as a prefab in `assets/<path>`
/// (without its position). Not in web builds.
/// # Safety
/// Live ctx; `path` NUL-terminated.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_save_prefab(std::ptr::null_mut(), 0, c"a.json".as_ptr()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_save_prefab(ctx: *mut PonkoCtx, entity: u64, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.save_prefab(Entity::from_bits(entity), text(path)?)
                .map_err(invalid_owned)
        })
    })
}
