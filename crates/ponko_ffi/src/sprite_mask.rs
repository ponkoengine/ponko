//! Sprite masks (Rust `d2::SpriteMask`, `d2::MaskedBy`).

use std::mem::offset_of;

use ponko::d2::{MaskedBy, SpriteMask};

use crate::types::PonkoEntity;
use crate::{PonkoStatus, PonkoWorld, builtin};

/// On an entity with a sprite: it is a mask (Rust `d2::SpriteMask`). It isn't
/// drawn itself, and what has a `PonkoMaskedBy` naming it shows only inside,
/// or only outside, its picture. Zeroed is the default. The same layout as in
/// Rust, so it works as a query column; `shown` must be true or false.
/// ```
/// assert_eq!(ponko_ffi::PonkoSpriteMask::default().cutoff, 0.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PonkoSpriteMask {
    /// From which alpha on (0 to 1) the picture counts, and then fully; 0
    /// takes the alpha as it is, soft edges and all.
    pub cutoff: f32,
    /// The mask's sprite is drawn as well.
    pub shown: bool,
}

/// Shows an entity, and everything attached to it, only inside a mask or
/// only outside of it (Rust `d2::MaskedBy`): sprites, tilemaps, particles,
/// skeletons. The same layout as in Rust, so it works as a query column;
/// `outside` must be true or false.
/// ```
/// let by = ponko_ffi::PonkoMaskedBy { mask: ponko_ffi::PonkoEntity { index: 3, generation: 0 }, outside: true };
/// assert!(by.outside);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PonkoMaskedBy {
    /// The entity with the `PonkoSpriteMask`.
    pub mask: PonkoEntity,
    /// Shown outside of the mask instead of inside.
    pub outside: bool,
}

const _: () = {
    assert!(size_of::<PonkoSpriteMask>() == size_of::<SpriteMask>());
    assert!(offset_of!(PonkoSpriteMask, cutoff) == offset_of!(SpriteMask, cutoff));
    assert!(offset_of!(PonkoSpriteMask, shown) == offset_of!(SpriteMask, shown));
    assert!(size_of::<PonkoMaskedBy>() == size_of::<MaskedBy>());
    assert!(offset_of!(PonkoMaskedBy, mask) == offset_of!(MaskedBy, mask));
    assert!(offset_of!(PonkoMaskedBy, outside) == offset_of!(MaskedBy, outside));
};

/// The id of the built-in sprite mask component (`PonkoSpriteMask`).
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 0; assert_eq!(ponko_sprite_mask_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_sprite_mask_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { builtin::<SpriteMask>(world, out_id) }
}

/// The id of the built-in component that names a mask (`PonkoMaskedBy`).
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 0; assert_eq!(ponko_masked_by_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
/// # Safety
/// `world` must be null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_masked_by_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { builtin::<MaskedBy>(world, out_id) }
}
