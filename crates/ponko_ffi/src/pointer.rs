//! Pointing at things in the world from C: what is under the mouse, what was
//! clicked and what was dragged where (Rust `ctx.pointer`).

use ponko::pointer::{Clickable, Draggable, Drop, SelectionBox};
use ponko::prelude::{Component, Entity, Rect, Vec3};

use crate::ctx::{ctx_access, out};
use crate::keys::button_from_c;
use crate::three::PonkoVec3;
use crate::touch::write_list;
use crate::types::{PonkoColor, PonkoRect, PonkoVec2, to_c};
use crate::window::cursor_icon;
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// Something the pointer can hit (Rust `Clickable`). All zero: what is drawn
/// of it.
/// ```
/// let c = ponko_ffi::PonkoClickable { size: ponko_ffi::PonkoVec3 { x: 32.0, y: 32.0, z: 0.0 }, pixels: false };
/// assert_eq!(c.size.x, 32.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoClickable {
    /// How large it is to the pointer, around its position and before its
    /// scale (z is for 3D); zero: what is drawn.
    pub size: PonkoVec3,
    /// See-through pixels of the sprite's picture aren't hit.
    pub pixels: bool,
}

/// Something the player can pick up and move (Rust `Draggable`); it needs a
/// `PonkoClickable` too.
/// ```
/// let d = ponko_ffi::PonkoDraggable { normal: ponko_ffi::PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 }, raise: 10.0 };
/// assert_eq!(d.raise, 10.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoDraggable {
    /// The way up from the plane it moves on in 3D; zero: +Y, the ground.
    pub normal: PonkoVec3,
    /// How much higher it is while it is held.
    pub raise: f32,
}

/// # Safety
/// `ctx` null or live.
unsafe fn set<C: Component>(ctx: *mut PonkoCtx, entity: u64, value: Option<C>) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("the entity is gone"));
            }
            match value {
                Some(value) => drop(c.world.insert(e, value)),
                None => drop(c.world.remove::<C>(e)),
            }
            Ok(())
        })
    })
}

/// Lets the pointer hit `entity`, a sprite or a model; null: no more (Rust
/// `world.insert(entity, Clickable::default())`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_clickable(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `clickable` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_clickable(
    ctx: *mut PonkoCtx,
    entity: u64,
    clickable: *const PonkoClickable,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        let value = clickable.as_ref().map(|c| {
            let mut new = Clickable::default();
            (new.size, new.pixels) = (to_c(c.size), c.pixels);
            new
        });
        set(ctx, entity, value)
    }
}

/// Lets the player drag `entity`; null: no more (Rust
/// `world.insert(entity, Draggable::default())`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_draggable(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `draggable` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_draggable(
    ctx: *mut PonkoCtx,
    entity: u64,
    draggable: *const PonkoDraggable,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe {
        let value = draggable.as_ref().map(|d| {
            let normal: Vec3 = to_c(d.normal);
            Draggable::on_plane(if normal == Vec3::ZERO { Vec3::Y } else { normal }).with_raise(d.raise)
        });
        set(ctx, entity, value)
    }
}

/// What is under the mouse, and what the player is dragging: 0 for nothing
/// (Rust `ctx.pointer.hovered()` and `dragged()`). Either may be null.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_hovered(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_hovered(
    ctx: *mut PonkoCtx,
    out_hovered: *mut u64,
    out_dragged: *mut u64,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            for (to, what) in [(out_hovered, c.pointer.hovered()), (out_dragged, c.pointer.dragged())] {
                if !to.is_null() {
                    out(to, what.map_or(0, Entity::to_bits))?;
                }
            }
            Ok(())
        })
    })
}

/// A click on something in the world (Rust `pointer::Click`), from
/// `ponko_ctx_clicks`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoClick>(), 32);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoClick {
    /// What was clicked.
    pub entity: u64,
    /// With which button (a PonkoMouseButton value); a finger is the left.
    pub button: u32,
    /// Where on the screen, in window pixels.
    pub screen: PonkoVec2,
    /// Where on the thing, in the world (z is 0 in 2D).
    pub point: PonkoVec3,
}

/// The clicks on things in the world this frame, or since the last tick
/// (Rust `ctx.pointer.clicks()`). Writes up to `capacity` of them and sets
/// `*out_count` to how many there are.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_clicks(std::ptr::null_mut(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_clicks` writable for `capacity` (may be null if
/// 0); writable count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_clicks(
    ctx: *mut PonkoCtx,
    out_clicks: *mut PonkoClick,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let clicks = c.pointer.clicks().iter().map(|click| PonkoClick {
                entity: click.entity.to_bits(),
                button: (0..5).find(|&b| button_from_c(b) == Some(click.button)).unwrap_or(0),
                screen: to_c(click.screen),
                point: to_c(click.point),
            });
            write_list(clicks, out_clicks, capacity, out_count)
        })
    })
}

/// Something was dragged and let go (Rust `pointer::Drop`), from
/// `ponko_ctx_drops`.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoDrop>(), 40);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoDrop {
    /// What was dragged.
    pub entity: u64,
    /// What it was dropped on; 0 for nothing.
    pub onto: u64,
    /// Where it was before (z is 0 in 2D).
    pub start: PonkoVec3,
    /// Where it is now.
    pub end: PonkoVec3,
}

/// What was dragged and let go this frame, or since the last tick (Rust
/// `ctx.pointer.dropped()`); outputs as `ponko_ctx_clicks`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_drops(std::ptr::null_mut(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_ctx_clicks`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_drops(
    ctx: *mut PonkoCtx,
    out_drops: *mut PonkoDrop,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let drops = c.pointer.dropped();
            let drops = drops.iter().map(|d| PonkoDrop {
                entity: d.entity.to_bits(),
                onto: d.onto.map_or(0, Entity::to_bits),
                start: to_c(d.start),
                end: to_c(d.end),
            });
            write_list(drops, out_drops, capacity, out_count)
        })
    })
}

/// Sends what was dropped back to where it was within `seconds` (Rust
/// `Drop::put_back`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_put_back(std::ptr::null_mut(), std::ptr::null(), 0.2) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `dropped` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_put_back(
    ctx: *mut PonkoCtx,
    dropped: *const PonkoDrop,
    seconds: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let d = dropped.as_ref().ok_or_else(|| invalid("dropped is null"))?;
        ctx_access(ctx, |c| {
            let back = Drop {
                entity: Entity::from_bits(d.entity),
                onto: None,
                start: to_c(d.start),
                end: to_c(d.end),
            };
            back.put_back(c, seconds);
            Ok(())
        })
    })
}

/// The box the player draws with `button` (a PonkoMouseButton value) on
/// empty ground, in window pixels: `*out_found` says whether there is one,
/// `*out_done` that the button was let go (Rust
/// `ctx.pointer.selection_box`).
/// ```
/// let n = std::ptr::null_mut();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_selection_box(std::ptr::null_mut(), 0, std::ptr::null_mut(), n, n) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; the outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_selection_box(
    ctx: *mut PonkoCtx,
    button: u32,
    out_rect: *mut PonkoRect,
    out_done: *mut bool,
    out_found: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let button = button_from_c(button).ok_or_else(|| invalid("unknown mouse button"))?;
            let found = c.pointer.selection_box(button);
            if let Some(b) = found {
                out(out_rect, to_c(b.rect))?;
                out(out_done, b.done)?;
            }
            out(out_found, found.is_some())
        })
    })
}

/// Draws a selection box this frame, `rect` in window pixels: a line around
/// it in `color`, and a tint of that inside (Rust `SelectionBox::draw`).
/// ```
/// use ponko_ffi::*;
/// let (r, white) = (PonkoRect::default(), PonkoColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
/// assert_eq!(unsafe { ponko_ctx_draw_selection_box(std::ptr::null_mut(), r, white) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_draw_selection_box(
    ctx: *mut PonkoCtx,
    rect: PonkoRect,
    color: PonkoColor,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            SelectionBox {
                rect: to_c(rect),
                done: false,
            }
            .draw(&mut c.gfx, to_c(color));
            Ok(())
        })
    })
}

/// The sprites and models whose middle is seen in `rect`, in window pixels
/// (Rust `ctx.inside_box`): pick yours by their components. Outputs as
/// `ponko_ctx_clicks`.
/// ```
/// let r = ponko_ffi::PonkoRect { min: ponko_ffi::PonkoVec2 { x: 0.0, y: 0.0 }, max: ponko_ffi::PonkoVec2 { x: 1.0, y: 1.0 } };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_inside_box(std::ptr::null_mut(), r, std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// As `ponko_ctx_clicks`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_inside_box(
    ctx: *mut PonkoCtx,
    rect: PonkoRect,
    out_entities: *mut u64,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    let rect: Rect = to_c(rect);
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let found = c.all_inside_box(rect);
            write_list(found.iter().map(|e| e.to_bits()), out_entities, capacity, out_count)
        })
    })
}

/// The cursor over things that can be clicked, a PonkoCursorIcon value;
/// `UINT32_MAX`: the game's own (Rust `ctx.pointer.cursor_over`). The hand
/// until the game says otherwise.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_cursor_over(std::ptr::null_mut(), u32::MAX) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_cursor_over(ctx: *mut PonkoCtx, icon: u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let icon = if icon == u32::MAX {
            None
        } else {
            Some(cursor_icon(icon)?)
        };
        ctx_access(ctx, |c| {
            c.pointer.cursor_over(icon);
            Ok(())
        })
    })
}
