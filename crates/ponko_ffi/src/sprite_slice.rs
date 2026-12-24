//! Sprites of any size (Rust `d2::SpriteSlice`), sprites that follow part of
//! the camera's movement (Rust `Parallax`) and animated tiles on an entity
//! (Rust `AnimatedTile`).

use std::ffi::c_char;
use std::mem::offset_of;

use ponko::d2::{Backdrop, SpriteSlice};
use ponko::tilemap::{AnimatedTile, Parallax, TileAnimation};
use ponko_ecs::Entity;

use crate::ctx::{PonkoCtx, ctx_access, out, text};
use crate::tiles::{PonkoSpriteSheet, sheet_from_c};
use crate::types::{PonkoSprite, PonkoVec2, sprite_to_c};
use crate::{PonkoStatus, PonkoWorld, boundary, builtin, engine_error, error, invalid};

/// On an entity with a sprite: the sprite is `size` big, whatever the size
/// of its picture (Rust `d2::SpriteSlice`). The picture is cut by its border
/// into nine parts: the corners keep their size, the edges and the middle
/// fill what is between them, stretched or, with `tiled`, repeated. The same
/// layout as in Rust, so it works as a query column; `tiled` must be true or
/// false.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoSpriteSlice>(), 28);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoSpriteSlice {
    /// How big it is, in pixels of the picture (world units at a scale of 1).
    pub size: PonkoVec2,
    /// How much of the picture's left side keeps its width, in its pixels.
    pub left: f32,
    /// How much of its top keeps its height.
    pub top: f32,
    /// How much of its right side keeps its width.
    pub right: f32,
    /// How much of its bottom keeps its height.
    pub bottom: f32,
    /// The edges and the middle repeat instead of being stretched.
    pub tiled: bool,
}

/// On an entity with a sprite: the sprite follows only part of the camera's
/// movement (Rust `Parallax`). The same layout as in Rust, so it works as a
/// query column.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoParallax>(), 16);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoParallax {
    /// How much of the camera's movement it follows: (1, 1) moves with the
    /// world, (0, 0) stays on the screen.
    pub factor: PonkoVec2,
    /// The camera center at which it is drawn at its own position.
    pub origin: PonkoVec2,
}

/// On an entity with a sprite: the sprite is a backdrop that scrolls slower
/// than the camera, repeats and leaves no gap in a window of any shape (Rust
/// `d2::Backdrop`). Start from `ponko_backdrop`. The same layout as in Rust,
/// so it works as a query column; the switches must be true or false.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoBackdrop>(), 20);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoBackdrop {
    /// How much of the camera's movement it follows: (0, 0) stays on the
    /// screen, (1, 1) moves with the level.
    pub parallax: PonkoVec2,
    /// How far it moves by itself in a second, in world units.
    pub drift: PonkoVec2,
    /// It repeats sideways.
    pub repeat_x: bool,
    /// It repeats up and down.
    pub repeat_y: bool,
    /// Where it doesn't repeat, the pixels at its edge go on.
    pub extend: bool,
}

/// A backdrop that follows `parallax` of the camera's movement both ways and
/// repeats sideways (Rust `Backdrop::new`).
/// ```
/// assert!(ponko_ffi::ponko_backdrop(0.3).repeat_x);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_backdrop(parallax: f32) -> PonkoBackdrop {
    let b = Backdrop::new(parallax);
    let vec = |v: ponko::prelude::Vec2| PonkoVec2 { x: v.x, y: v.y };
    PonkoBackdrop {
        parallax: vec(b.parallax),
        drift: vec(b.drift),
        repeat_x: b.repeat_x,
        repeat_y: b.repeat_y,
        extend: b.extend,
    }
}

/// One frame of an animated tile.
/// ```
/// assert_eq!(std::mem::size_of::<ponko_ffi::PonkoTileFrame>(), 8);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoTileFrame {
    /// The frame of the sheet to show.
    pub tile: u16,
    /// How long it stays, in seconds.
    pub seconds: f32,
}

macro_rules! same_layout {
    ($c:ty, $rust:ty, $($f:ident),*) => {
        const _: () = {
            assert!(size_of::<$c>() == size_of::<$rust>());
            assert!(align_of::<$c>() == align_of::<$rust>());
            $(assert!(offset_of!($c, $f) == offset_of!($rust, $f));)*
        };
    };
}
same_layout!(PonkoSpriteSlice, SpriteSlice, size, left, top, right, bottom, tiled);
same_layout!(PonkoParallax, Parallax, factor, origin);
same_layout!(PonkoBackdrop, Backdrop, parallax, drift, repeat_x, repeat_y, extend);

/// The id of the built-in sprite slice component (`PonkoSpriteSlice`).
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 0; assert_eq!(ponko_sprite_slice_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_sprite_slice_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { builtin::<SpriteSlice>(world, out_id) }
}

/// The id of the built-in parallax component (`PonkoParallax`).
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 0; assert_eq!(ponko_parallax_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_parallax_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { builtin::<Parallax>(world, out_id) }
}

/// The id of the built-in backdrop component (`PonkoBackdrop`).
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 0; assert_eq!(ponko_backdrop_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_backdrop_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { builtin::<Backdrop>(world, out_id) }
}

/// What the slice `name` of an Aseprite file holds at a timeline frame, as a
/// sprite and the border drawn in Aseprite ("9-slices" in the slice's
/// properties). `out_slice` starts as big as the slice was drawn: set its
/// `size`. `layer` as in `ponko_ctx_aseprite_frame`.
///
/// # Safety
/// Live ctx, readable NUL-terminated `path`, `name` and `layer` (if
/// non-null), and writable outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_aseprite_slice(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    split_layers: bool,
    name: *const c_char,
    frame: u32,
    layer: *const c_char,
    out_sprite: *mut PonkoSprite,
    out_slice: *mut PonkoSpriteSlice,
) -> PonkoStatus {
    boundary(|| {
        if out_sprite.is_null() || out_slice.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let (path, name) = (text(path)?, text(name)?);
            let layer = if layer.is_null() { None } else { Some(text(layer)?) };
            ctx_access(ctx, |c| {
                let atlas = c.gfx.try_load_aseprite(path, split_layers).map_err(engine_error)?;
                let (sprite, slice) = atlas
                    .nine_slice(name, frame, layer)
                    .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "unknown Aseprite slice, frame or layer"))?;
                out(out_sprite, sprite_to_c(&sprite))?;
                let slice = PonkoSpriteSlice {
                    size: PonkoVec2 {
                        x: slice.size.x,
                        y: slice.size.y,
                    },
                    left: slice.left,
                    top: slice.top,
                    right: slice.right,
                    bottom: slice.bottom,
                    tiled: slice.tiled,
                };
                out(out_slice, slice)
            })
        }
    })
}

/// The sprite of `entity` plays these `count` frames of `sheet` in a loop,
/// each for its own time, in step with every other tile that does (Rust
/// `AnimatedTile`; levels put it on objects that show an animated tile).
/// With a `count` of 0 it stops.
///
/// # Safety
/// Live ctx; `frames` readable for `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_animate_tile(
    ctx: *mut PonkoCtx,
    entity: u64,
    sheet: PonkoSpriteSheet,
    frames: *const PonkoTileFrame,
    count: usize,
) -> PonkoStatus {
    boundary(|| {
        if count > 0 && (frames.is_null() || !frames.is_aligned()) {
            return Err(invalid("frames is null or misaligned"));
        }
        if count > 0 && sheet.columns == 0 {
            return Err(invalid("the sheet has no columns; make it with ponko_sprite_sheet"));
        }
        let frames: Vec<(u16, f32)> = if count == 0 {
            Vec::new()
        } else {
            // SAFETY: checked above; the caller says `count` values are there.
            unsafe { std::slice::from_raw_parts(frames, count) }
                .iter()
                .map(|f| (f.tile, f.seconds))
                .collect()
        };
        // SAFETY: forwarded caller contract.
        unsafe {
            ctx_access(ctx, |c| {
                let entity = Entity::from_bits(entity);
                if !c.world.is_alive(entity) {
                    return Err(error(PonkoStatus::PONKO_NOT_FOUND, "no such entity"));
                }
                match frames.first() {
                    None => {
                        c.world.remove::<AnimatedTile>(entity);
                    }
                    Some(&(tile, _)) => {
                        let animation = TileAnimation { tile, frames };
                        c.world
                            .insert(entity, AnimatedTile::new(sheet_from_c(sheet), animation));
                    }
                }
                Ok(())
            })
        }
    })
}
