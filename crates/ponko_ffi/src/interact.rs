//! "Press E" from C: things that can be used, who uses them, and who used
//! what (Rust `interact::{Usable, Uses, Used}`).

use std::ffi::c_char;

use ponko::interact::{Usable, Used, Uses};
use ponko::prelude::{Entity, Vec3};

use crate::ctx::{ctx_access, events_kept, out, text};
use crate::three::PonkoVec3;
use crate::types::to_c;
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// Something that can be used: a door, a chest, a person to talk to (Rust
/// `Usable`). `ponko_usable_defaults` fills it in.
/// ```
/// let u = ponko_ffi::ponko_usable_defaults(c"Open".as_ptr());
/// assert!(u.enabled && u.within == 0.0 && u.height < 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoUsable {
    /// What the prompt says, or a key of the string tables. Copied.
    pub text: *const c_char,
    /// How far away its user may be; 0 is 2 units in 3D and 48 pixels in 2D.
    pub within: f32,
    /// Seconds the button must be held; 0 uses it at once.
    pub hold: f32,
    /// How high above its position the prompt stands; negative is just above
    /// its collider.
    pub height: f32,
    /// Offered through walls as well.
    pub through_walls: bool,
    /// False: nothing to do here now.
    pub enabled: bool,
}

/// A `PonkoUsable` with `text` and the usual settings.
/// ```
/// assert!(ponko_ffi::ponko_usable_defaults(std::ptr::null()).text.is_null());
/// ```
/// `text` is kept in the result, not copied: `ponko_ctx_set_usable` reads it.
#[unsafe(no_mangle)]
pub extern "C" fn ponko_usable_defaults(text: *const c_char) -> PonkoUsable {
    PonkoUsable {
        text,
        within: 0.0,
        hold: 0.0,
        height: -1.0,
        through_walls: false,
        enabled: true,
    }
}

/// Lets `entity` be used as `usable` says, in place of what it had; null
/// takes it away (Rust `world.insert(entity, Usable::new("Open"))`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_usable(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `usable` null or valid with a NUL-terminated text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_usable(
    ctx: *mut PonkoCtx,
    entity: u64,
    usable: *const PonkoUsable,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let usable = match usable.as_ref() {
            None => None,
            Some(u) => {
                let mut new = Usable::new(text(u.text)?)
                    .within(u.within)
                    .hold(u.hold)
                    .enabled(u.enabled);
                new.height = (u.height >= 0.0).then_some(u.height);
                new.through_walls = u.through_walls;
                Some(new)
            }
        };
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("the entity is gone"));
            }
            match usable {
                Some(usable) => drop(c.world.insert(e, usable)),
                None => drop(c.world.remove::<Usable>(e)),
            }
            Ok(())
        })
    })
}

/// Lets `entity` use things with the action `action`, for `player` on a
/// shared screen (from 0), with the engine's prompt or without; a null
/// action takes it away (Rust `Uses::on("interact")`). What it looks at and
/// presses stays when it is set again.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_uses(std::ptr::null_mut(), 0, c"use".as_ptr(), 0, true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `action` null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_uses(
    ctx: *mut PonkoCtx,
    entity: u64,
    action: *const c_char,
    player: u32,
    prompt: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let action = if action.is_null() {
            None
        } else {
            Some(text(action)?.to_string())
        };
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("the entity is gone"));
            }
            let Some(action) = action else {
                c.world.remove::<Uses>(e);
                return Ok(());
            };
            let mut uses = c.world.get::<Uses>(e).cloned().unwrap_or_default();
            uses.action = action;
            uses.player = player as usize;
            uses.no_prompt = !prompt;
            c.world.insert(e, uses);
            Ok(())
        })
    })
}

/// # Safety
/// `ctx` null or live.
unsafe fn with_uses(ctx: *mut PonkoCtx, entity: u64, change: impl FnOnce(&mut Uses)) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let uses = c.world.get_mut::<Uses>(Entity::from_bits(entity));
            change(uses.ok_or_else(|| invalid("the entity uses nothing: call ponko_ctx_set_uses first"))?);
            Ok(())
        })
    })
}

/// Where `entity` looks, so that only what lies that way counts (in 2D the x
/// and y); a zero direction leaves it to the engine again (Rust
/// `Uses::looking`).
/// ```
/// let to = ponko_ffi::PonkoVec3 { x: 1.0, y: 0.0, z: 0.0 };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_uses_look(std::ptr::null_mut(), 0, to) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_uses_look(ctx: *mut PonkoCtx, entity: u64, direction: PonkoVec3) -> PonkoStatus {
    let look: Vec3 = to_c(direction);
    // SAFETY: forwarded caller contract.
    unsafe {
        with_uses(ctx, entity, |u| {
            u.looking = (look != Default::default()).then_some(look)
        })
    }
}

/// Whether the button is down for `entity`, whose input isn't this
/// machine's: a player on the server, a bot. Call it every tick; from the
/// first call on the action is no longer asked (Rust `Uses::down`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_uses_press(std::ptr::null_mut(), 0, true) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_uses_press(ctx: *mut PonkoCtx, entity: u64, down: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { with_uses(ctx, entity, |u| u.down = Some(down)) }
}

/// What `entity` would use now, for a prompt of your own: 0 if nothing (Rust
/// `Uses::target`). `out_held` (may be null) receives how many seconds the
/// button has been held for it.
/// ```
/// let mut t = 7;
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_uses_target(std::ptr::null_mut(), 0, &mut t, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_target` writable, `out_held` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_uses_target(
    ctx: *mut PonkoCtx,
    entity: u64,
    out_target: *mut u64,
    out_held: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let uses = c.world.get::<Uses>(Entity::from_bits(entity));
            if !out_held.is_null() {
                out(out_held, uses.map_or(0.0, Uses::held))?;
            }
            out(out_target, uses.and_then(Uses::target).map_or(0, Entity::to_bits))
        })
    })
}

/// Someone used something (Rust `Used`), from `ponko_ctx_used`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoUsed>(), 16);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PonkoUsed {
    /// Who: the entity from `ponko_ctx_set_uses`.
    pub by: u64,
    /// What: the entity from `ponko_ctx_set_usable`.
    pub thing: u64,
}

/// What was used since this system last read it (Rust
/// `ctx.events.read::<Used>()`), oldest first: `out_count` of them at
/// `*out_used`. Read it in a simulation system, once per system; not in
/// `ponko_query_par`.
///
/// Ownership: `out_used` receives a borrowed view of an array the engine
/// owns, valid until the system returns; never free it.
/// ```
/// let (mut e, mut n) = (std::ptr::null(), 0usize);
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_used(std::ptr::null_mut(), &mut e, &mut n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_used(
    ctx: *mut PonkoCtx,
    out_used: *mut *const PonkoUsed,
    out_count: *mut usize,
) -> PonkoStatus {
    boundary(|| {
        if out_used.is_null() || out_count.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract; the array holds plain values.
        unsafe {
            let (ptr, len) = events_kept(ctx, |events| {
                Ok(events
                    .read::<Used>()
                    .iter()
                    .map(|u| PonkoUsed {
                        by: u.by.to_bits(),
                        thing: u.thing.to_bits(),
                    })
                    .collect())
            })?;
            out(out_used, ptr)?;
            out(out_count, len)
        }
    })
}
