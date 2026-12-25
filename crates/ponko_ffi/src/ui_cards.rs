//! What a card game does with its nodes, from C (Rust `Ui::set_image`,
//! `Ui::set_pivot`, `Ui::flip`, `Ui::fly_to`, `Ui::set_glides`,
//! `Ui::hovered`, `Ui::children`, `ui::fan`): parts of one picture, a hand
//! laid out as a fan, cards that turn over and fly to their new place.
use ponko::prelude::{Rect, Vec2};
use ponko::ui::{UiImage, fan};

use crate::ctx::out;
use crate::tiles::{PonkoSpriteSheet, sheet_from_c};
use crate::types::{PonkoRect, PonkoTexture, PonkoVec2, texture_from_c, to_c};
use crate::ui_retained::{existing, id_to_c, with_ui};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, invalid};

/// A picture in the UI, or a part of one (Rust `UiImage`): a card out of the
/// image that holds all of them. `ponko_ui_sheet_image` is one frame of a
/// sheet.
/// ```
/// let texture = ponko_ffi::PonkoTexture { id: 0, width: 64, height: 64 };
/// let whole = ponko_ffi::PonkoUiImage { texture, region: Default::default() };
/// assert_eq!(whole.region.max.x, 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoUiImage {
    /// The whole picture.
    pub texture: PonkoTexture,
    /// The part of it that is shown, in its pixels; all zero: the whole of
    /// it. What is around the part never shows at its edges.
    pub region: PonkoRect,
}

/// The place of one card of a hand (`ponko_ui_fan`).
/// ```
/// assert_eq!(ponko_ffi::PonkoUiFanPlace::default().rotation, 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoUiFanPlace {
    /// How far its middle is from the middle of the hand, right and down.
    pub offset: PonkoVec2,
    /// How far it is turned, in radians, clockwise.
    pub rotation: f32,
}

fn image_from_c(image: &PonkoUiImage) -> Result<UiImage, Failure> {
    let texture = UiImage::from(texture_from_c(image.texture));
    if image.region == PonkoRect::default() {
        return Ok(texture);
    }
    let region: Rect = to_c(image.region);
    let whole = region.min.is_finite() && region.max.is_finite();
    if !whole || region.min.cmpge(region.max).any() {
        return Err(invalid("an image's region must be finite, its max after its min"));
    }
    Ok(texture.region(region))
}

/// Frame `index` of a sheet as a picture for the UI, wrapping past the end
/// (Rust `SpriteSheet::image`).
/// ```
/// use ponko_ffi::*;
/// let sheet = PonkoSpriteSheet { texture: PonkoTexture { id: 0, width: 64, height: 32 }, frame_size: PonkoVec2 { x: 16.0, y: 16.0 }, columns: 4, len: 8 };
/// assert_eq!(ponko_ui_sheet_image(sheet, 5).region.min, PonkoVec2 { x: 16.0, y: 16.0 });
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_ui_sheet_image(sheet: PonkoSpriteSheet, index: u32) -> PonkoUiImage {
    let region = if sheet.columns == 0 {
        PonkoRect::default()
    } else {
        to_c(sheet_from_c(sheet).frame(index))
    };
    PonkoUiImage {
        texture: sheet.texture,
        region,
    }
}

/// Writes where the `count` cards of a hand go to `out_places` (Rust
/// `ui::fan`). `angle` is between one card and the next, in radians, and
/// `radius` how far away the point is that they are turned around: the
/// larger, the flatter the hand. Give each card its `offset` in its layout,
/// pinned to the middle, and its `rotation` with `ponko_ctx_ui_set_rotation`.
/// ```
/// use ponko_ffi::*;
/// let mut places = [PonkoUiFanPlace::default(); 3];
/// assert_eq!(unsafe { ponko_ui_fan(3, 0.1, 900.0, places.as_mut_ptr()) }, PonkoStatus::PONKO_OK);
/// assert_eq!((places[1].rotation, places[2].rotation), (0.0, 0.1));
/// ```
/// # Safety
/// `out_places` writable for `count` places (or null with `count` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ui_fan(
    count: usize,
    angle: f32,
    radius: f32,
    out_places: *mut PonkoUiFanPlace,
) -> PonkoStatus {
    boundary(|| {
        if count == 0 {
            return Ok(());
        }
        if out_places.is_null() {
            return Err(invalid("the places' output is null"));
        }
        for (i, (offset, rotation)) in fan(count, angle, radius).into_iter().enumerate() {
            let offset = to_c(offset);
            // SAFETY: the caller gives room for `count` places.
            unsafe { out_places.add(i).write(PonkoUiFanPlace { offset, rotation }) };
        }
        Ok(())
    })
}

/// Shows another picture, or a part of one, on an image node or behind any
/// other (Rust `Ui::set_image`): the front of a card, a frame of a sheet.
/// `PONKO_INVALID_ARGUMENT` for a region that is empty or not finite.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_image(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `image` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_image(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    image: *const PonkoUiImage,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let Some(image) = image.as_ref() else {
            return Err(invalid("image is null"));
        };
        let image = image_from_c(image)?;
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.set_image(id, image);
            Ok(())
        })
    })
}

/// Sets what a node is turned and scaled around, from (0, 0) at its top left
/// to (1, 1) at its bottom right (Rust `Ui::set_pivot`): its middle by
/// default. It can be outside: (0.5, 1.2) is a card held below its edge.
/// ```
/// let below = ponko_ffi::PonkoVec2 { x: 0.5, y: 1.2 };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_pivot(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, below) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_pivot(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    pivot: PonkoVec2,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let pivot: Vec2 = to_c(pivot);
        if !pivot.is_finite() {
            return Err(invalid("a pivot must be finite"));
        }
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.set_pivot(id, pivot);
            Ok(())
        })
    })
}

/// Writes what a node is turned and scaled around (Rust `Ui::pivot`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_pivot(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, &mut Default::default()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_pivot` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_pivot(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    out_pivot: *mut PonkoVec2,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            out(out_pivot, to_c(ui.pivot(id)))
        })
    })
}

/// Writes the angle a node was turned by (Rust `Ui::rotation`), in radians.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_rotation(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, &mut 0.0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_angle` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_rotation(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    out_angle: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            out(out_angle, ui.rotation(id))
        })
    })
}

/// Turns a node over in `seconds`, as a card (Rust `Ui::flip`): it gets
/// narrow until it is seen from the side, shows `other_side` and gets wide
/// again. When it is seen from the side a `PONKO_UI_EVENT_TURNED` is queued:
/// change what else is different on the other side then (with a null
/// `other_side`, all of it). A `PONKO_UI_EVENT_ANIMATION_DONE` follows at the
/// end. With reduced motion both come at once.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_flip(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, 0.3, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `other_side` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_flip(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    seconds: f32,
    other_side: *const PonkoUiImage,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let other_side = other_side.as_ref().map(image_from_c).transpose()?;
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.flip(id, seconds, move |ui, id| {
                if let Some(image) = other_side {
                    ui.set_image(id, image);
                }
            });
            Ok(())
        })
    })
}

/// Moves a node under `parent`, as its last child, and lets it fly there
/// from where it is drawn now in `seconds` (Rust `Ui::fly_to`): a card from
/// the hand to the table. Its size and turn change on the way, it is over
/// everything else in its screen, and a `PONKO_UI_EVENT_ANIMATION_DONE`
/// follows when it is there. A node that was just made starts in the middle
/// of the parent it was made in, one that was dropped where it was let go.
/// `PONKO_INVALID_ARGUMENT` for a move into itself or one of its own
/// children.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_fly_to(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, 1, 0.3) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_fly_to(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    parent: u64,
    seconds: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let (id, parent) = (existing(ui, id)?, existing(ui, parent)?);
            if !ui.fly_to(id, parent, seconds) {
                return Err(invalid("a node can't move into itself or its own children"));
            }
            Ok(())
        })
    })
}

/// Lets the children of a node glide to their new places in `seconds` when a
/// layout moves them (Rust `Ui::set_glides`): the cards of a hand that close
/// the gap where one was played. 0, the default, lets them jump.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_set_glides(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, 0.2) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_set_glides(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    seconds: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            ui.set_glides(id, seconds);
            Ok(())
        })
    })
}

/// Writes how long the children of a node take to a new place (Rust
/// `Ui::glides`), in seconds.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_glides(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, &mut 0.0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_seconds` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_glides(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    out_seconds: *mut f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        with_ui(ctx, target, |ui| {
            let id = existing(ui, id)?;
            out(out_seconds, ui.glides(id))
        })
    })
}

/// Writes the node under the pointer to `out_id` (Rust `Ui::hovered`): of a
/// button the button, not the label or the picture in it. `PONKO_UI_NONE` when
/// there is none, or while a finger or a controller is all there is.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_hovered(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_hovered(ctx: *mut PonkoCtx, target: u64, out_id: *mut u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { with_ui(ctx, target, |ui| out(out_id, id_to_c(ui.hovered()))) })
}

/// Writes the nodes in node `id`, in the order they are laid out, to
/// `out_ids`, and how many there are to `out_count` (Rust `Ui::children`). A
/// short buffer loses the later ones and `*out_count > capacity` says so;
/// call it with a null buffer and capacity 0 to learn the count.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_children(std::ptr::null_mut(), ponko_ffi::PONKO_UI_SCREEN, 0, std::ptr::null_mut(), 0, &mut 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_ids` writable for `capacity` ids (or null with
/// capacity 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_children(
    ctx: *mut PonkoCtx,
    target: u64,
    id: u64,
    out_ids: *mut u64,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_ids.is_null() && capacity > 0 {
            return Err(invalid("the ids' output is null"));
        }
        with_ui(ctx, target, |ui| {
            let children = ui.children(existing(ui, id)?);
            out(out_count, children.len())?;
            for (i, child) in children.iter().take(capacity).enumerate() {
                out_ids.add(i).write(child.bits());
            }
            Ok(())
        })
    })
}
