//! Save slots and the state of the player's storage (Rust
//! `Storage::world_slots`, `Storage::delete_world`, `Storage::is_persistent`,
//! `Storage::is_saving`, `Storage::take_write_errors`), and what a load menu
//! shows (`Ctx::save_slot`, `Storage::slots`, `Storage::latest_slot`).
use crate::ctx::{ctx_access, out, text};
use crate::perf::write_text;
use crate::types::PonkoTexture;
use crate::{PonkoCtx, PonkoStatus, boundary, engine_error, invalid};
use ponko::storage::{SaveNote, SaveSlot};
use std::ffi::{CString, c_char};

/// The save slots `ponko_ctx_save_world` wrote, sorted, one per line (`\n`
/// between them), as NUL-terminated text: `*out_len` is always the length;
/// the text is copied only when it fits.
/// ```
/// let mut n = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_storage_world_slots(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `buffer` writable for `capacity` bytes (or null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_storage_world_slots(
    ctx: *mut PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let slots = ctx_access(ctx, |c| c.storage.world_slots().map_err(engine_error))?;
        if out_len.is_null() || (buffer.is_null() && capacity > 0) {
            return Err(invalid("buffer or out_len is null"));
        }
        write_text(buffer, capacity, out_len, &slots.join("\n"));
        Ok(())
    })
}

/// Deletes save slot `slot` and its backup; a missing slot is fine.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_delete_world(std::ptr::null_mut(), c"slot1".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `slot` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_delete_world(ctx: *mut PonkoCtx, slot: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| c.storage.delete_world(text(slot)?).map_err(engine_error)) })
}

/// Whether stored files outlive the run: `true` for a folder, and on the web
/// when the page's database opened (some private windows refuse it; files
/// then last only until the page closes). `false` without an app id.
/// ```
/// let mut p = true;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_storage_is_persistent(std::ptr::null_mut(), &mut p) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_persistent` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_storage_is_persistent(ctx: *mut PonkoCtx, out_persistent: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_persistent, c.storage.is_persistent())) })
}

/// Whether writes are still on their way to the disk: on the web, while the
/// browser hasn't confirmed every stored change; always `false` on the
/// desktop, where a write returns once the file is there. A game can show
/// "saving..." while it is `true`. `false` doesn't say that the browser kept
/// them: `ponko_ctx_storage_take_write_errors` has what failed.
/// ```
/// let mut s = true;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_storage_is_saving(std::ptr::null_mut(), &mut s) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_saving` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_storage_is_saving(ctx: *mut PonkoCtx, out_saving: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_saving, c.storage.is_saving())) })
}

/// The writes that failed after their call returned, one per line
/// (`<file>: <reason>`), as NUL-terminated text; empty when none did. That
/// happens on the web, where the browser may reject a write later (usually
/// because the site's storage is full); the file then holds what it held
/// before. Ask once a frame and tell the player. `*out_len` is always the
/// length; the text is copied only when it fits, and each failure is told
/// once: copying them (with room for the NUL) takes them.
/// ```
/// let mut n = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_storage_take_write_errors(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `buffer` writable for `capacity` bytes (or null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_storage_take_write_errors(
    ctx: *mut PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_len.is_null() || (buffer.is_null() && capacity > 0) {
            return Err(invalid("buffer or out_len is null"));
        }
        let mut lines = String::new();
        ctx_access(ctx, |c| {
            c.storage.take_write_errors_if(|errors| {
                let line = |e: &ponko::error::Error| {
                    let reason = e.to_string();
                    let reason = reason.trim_start_matches("ponko: ").replace('\n', " ");
                    format!("{}: {reason}", e.path().unwrap_or_default())
                };
                lines = errors.iter().map(line).collect::<Vec<_>>().join("\n");
                lines.len() < capacity
            });
            Ok(())
        })?;
        write_text(buffer, capacity, out_len, &lines);
        Ok(())
    })
}

/// # Safety
/// `note` null or NUL-terminated.
unsafe fn save_note(note: *const c_char, picture: bool) -> Result<SaveNote, crate::Failure> {
    // SAFETY: forwarded caller contract.
    let note = SaveNote::text(if note.is_null() { "" } else { unsafe { text(note)? } });
    Ok(if picture { note.with_picture() } else { note })
}

/// `ponko_ctx_save_world` with a line of text for the load menu ("Forest,
/// level 7"; null for none) and, with `picture`, a small picture of the
/// world as the next frame shows it, without the UI (Rust
/// `Ctx::save_slot`). `ponko_ctx_save_slots` lists what was saved.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_save_slot(std::ptr::null_mut(), c"slot1".as_ptr(), c"Forest".as_ptr(), true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `slot` NUL-terminated; `note` too, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_save_slot(
    ctx: *mut PonkoCtx,
    slot: *const c_char,
    note: *const c_char,
    picture: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.save_slot(text(slot)?, save_note(note, picture)?)
                .map_err(engine_error)
        })
    })
}

/// What every `ponko_ctx_save_world` from now on says about itself, as
/// `ponko_ctx_save_slot` does for one (Rust `Storage::set_save_note`): set it
/// where the player gets to a new place, and an autosave has it too.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_save_note(std::ptr::null_mut(), c"Forest".as_ptr(), false) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `note` NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_save_note(
    ctx: *mut PonkoCtx,
    note: *const c_char,
    picture: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.storage.set_save_note(save_note(note, picture)?);
            Ok(())
        })
    })
}

/// A save slot as a load menu shows it (Rust `SaveSlot`). The texts belong
/// to the list it came from.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PonkoSaveSlot {
    /// The slot, for `ponko_ctx_load_world` and `ponko_ctx_delete_world`.
    pub name: *const c_char,
    /// The line of text it was saved with; empty for none.
    pub text: *const c_char,
    /// When it was saved, in milliseconds since 1970 (UTC); -1 if that isn't
    /// known.
    pub saved_at_ms: i64,
    /// How long ago that was, in seconds; -1 if that isn't known.
    pub seconds_ago: f64,
    /// How long it was played, in seconds; -1 if that isn't known.
    pub playtime: f64,
    /// A newer version of the game made it: this one can't load it.
    pub from_newer_version: bool,
    /// The save is damaged: it can only be deleted.
    pub broken: bool,
}

/// The save slots at one moment, from `ponko_ctx_save_slots`.
pub struct PonkoSaveSlots(Vec<(SaveSlot, CString, CString)>);

/// Lists the save slots, the newest first (Rust `Storage::slots`). No world
/// is read. A damaged save is in the list as `broken`, so that the menu can
/// say so.
///
/// Ownership: `out_slots` receives an owned list; free it with
/// `ponko_save_slots_free`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_save_slots(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_slots` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_save_slots(ctx: *mut PonkoCtx, out_slots: *mut *mut PonkoSaveSlots) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_slots.is_null() {
            return Err(invalid("output is null"));
        }
        let slots = ctx_access(ctx, |c| c.storage.slots().map_err(engine_error))?;
        let c_text = |s: &str| CString::new(s.replace('\0', "")).unwrap_or_default();
        let kept = slots.into_iter().map(|s| {
            let (name, text) = (c_text(&s.name), c_text(&s.text));
            (s, name, text)
        });
        out_slots.write(Box::into_raw(Box::new(PonkoSaveSlots(kept.collect()))));
        Ok(())
    })
}

/// How many slots are in the list; 0 for null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_save_slots_count(std::ptr::null()) }, 0);
/// ```
/// # Safety
/// `slots` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_save_slots_count(slots: *const PonkoSaveSlots) -> usize {
    // SAFETY: caller supplies a live list or null.
    unsafe { slots.as_ref() }.map_or(0, |slots| slots.0.len())
}

/// Slot `index` of the list. Its texts last as long as the list does.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_save_slots_get(std::ptr::null(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `slots` null or live; `out_slot` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_save_slots_get(
    slots: *const PonkoSaveSlots,
    index: usize,
    out_slot: *mut PonkoSaveSlot,
) -> PonkoStatus {
    // SAFETY: caller supplies a live list or null, and a writable output.
    boundary(|| unsafe {
        let slots = slots.as_ref().ok_or_else(|| invalid("slots is null"))?;
        let (slot, name, text) = slots.0.get(index).ok_or_else(|| invalid("no slot with this index"))?;
        let saved_at = slot
            .saved_at
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
        out(
            out_slot,
            PonkoSaveSlot {
                name: name.as_ptr(),
                text: text.as_ptr(),
                saved_at_ms: saved_at.map_or(-1, |at| at.as_millis() as i64),
                seconds_ago: slot.ago().map_or(-1.0, |ago| ago.as_secs_f64()),
                playtime: slot.playtime.map_or(-1.0, |time| time.as_secs_f64()),
                from_newer_version: slot.from_newer_version,
                broken: slot.broken,
            },
        )
    })
}

/// The picture slot `index` was saved with, as a texture of its own; each
/// call makes one: free it with `ponko_ctx_handle_free` when the menu closes.
/// `*out_found` is false, and the texture none, for a save without one.
/// ```
/// let null = std::ptr::null_mut();
/// assert_eq!(unsafe { ponko_ffi::ponko_save_slots_picture(null, 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `slots` null or live; `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_save_slots_picture(
    slots: *const PonkoSaveSlots,
    index: usize,
    ctx: *mut PonkoCtx,
    out_texture: *mut PonkoTexture,
    out_found: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies a live list or null, a live context, and writable outputs.
    boundary(|| unsafe {
        let slots = slots.as_ref().ok_or_else(|| invalid("slots is null"))?;
        let (slot, ..) = slots.0.get(index).ok_or_else(|| invalid("no slot with this index"))?;
        if out_texture.is_null() || out_found.is_null() {
            return Err(invalid("output is null"));
        }
        let picture = ctx_access(ctx, |c| Ok(slot.picture(&mut c.gfx)))?;
        out_found.write(picture.is_some());
        out(
            out_texture,
            crate::types::texture_to_c(picture.unwrap_or(<ponko::prelude::Texture as ponko::prelude::Handle>::NONE)),
        )
    })
}

/// Frees a list from `ponko_ctx_save_slots`; null is ignored.
/// ```
/// unsafe { ponko_ffi::ponko_save_slots_free(std::ptr::null_mut()) };
/// ```
/// # Safety
/// `slots` null, or live and not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_save_slots_free(slots: *mut PonkoSaveSlots) {
    if !slots.is_null() {
        // SAFETY: caller hands over the list exactly once.
        drop(unsafe { Box::from_raw(slots) });
    }
}

/// The name of the newest save that can be loaded, for "Continue" (Rust
/// `Storage::latest_slot`): one that is damaged or from a newer version of
/// the game is passed over. Empty if there is none. Written as
/// `ponko_ctx_storage_world_slots` writes its text.
/// ```
/// let mut n = 0;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_latest_save_slot(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `buffer` writable for `capacity` bytes (or null with
/// capacity 0); `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_latest_save_slot(
    ctx: *mut PonkoCtx,
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_len.is_null() || (buffer.is_null() && capacity > 0) {
            return Err(invalid("buffer or out_len is null"));
        }
        let latest = ctx_access(ctx, |c| c.storage.latest_slot().map_err(engine_error))?;
        write_text(buffer, capacity, out_len, latest.as_ref().map_or("", |slot| &slot.name));
        Ok(())
    })
}
