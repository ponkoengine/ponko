//! Names, bars and arrows over things in the world (Rust `UiBuilder::pin_to`
//! and `Ui::set_world_pin`).

use ponko::prelude::{Entity, Vec3};
use ponko::ui::{BehindWalls, UiWorldPin};

use crate::ctx::out;
use crate::three::PonkoVec3;
use crate::types::{PonkoVec2, to_c};
use crate::ui_retained::{PONKO_UI_NONE, PONKO_UI_SCREEN, existing, with_ui};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// What a pinned node does while a wall is between the camera and its entity
/// (Rust `BehindWalls`).
/// ```
/// assert_eq!(ponko_ffi::PonkoUiBehindWalls::PONKO_UI_BEHIND_WALLS_HIDE as u32, 2);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoUiBehindWalls {
    /// Shows all the same.
    PONKO_UI_BEHIND_WALLS_SHOW = 0,
    /// Shows faintly.
    PONKO_UI_BEHIND_WALLS_FADE = 1,
    /// Doesn't show.
    PONKO_UI_BEHIND_WALLS_HIDE = 2,
}

/// How a UI node stays over an entity (Rust `UiWorldPin`); start from
/// `ponko_ui_world_pin`.
/// ```
/// let pin = ponko_ffi::ponko_ui_world_pin(7, ponko_ffi::PonkoVec3 { x: 0.0, y: 2.1, z: 0.0 });
/// assert_eq!((pin.entity, pin.at_edges), (7, -1.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PonkoUiWorldPin {
    /// What it stays over.
    pub entity: u64,
    /// From the entity's position, in world units (z is for 3D); it doesn't
    /// turn with it.
    pub offset: PonkoVec3,
    /// Which point of the node sits there, as a part of its size.
    pub anchor: PonkoVec2,
    /// On a split screen, whose view it is in: 0 is the main camera, 1 the
    /// first view.
    pub view: u32,
    /// How far from the camera it still shows, in 3D; 0: 40 units, and no end
    /// with `at_edges`.
    pub max_distance: f32,
    /// What walls do (3D physics): a `PonkoUiBehindWalls`.
    pub behind_walls: u32,
    /// Smaller when far away, in 3D.
    pub scale_with_distance: bool,
    /// Moves up where it would cover a nearer one that says so too.
    pub keep_apart: bool,
    /// Stays on the screen, this far from its edge, instead of leaving it;
    /// below 0: it leaves.
    pub at_edges: f32,
    /// A node turned towards the entity and shown only while the pin is held
    /// at the edge, drawn pointing right; `PONKO_UI_NONE` for none.
    pub arrow: u64,
    /// How long it stays when the entity is gone, in seconds.
    pub keep: f32,
    /// How long it lives, in seconds, whatever the entity does; 0: for good.
    pub seconds: f32,
}

/// A pin over `entity`, `offset` from its position (Rust `UiWorldPin::new`):
/// the middle of the node's lower edge sits there.
/// ```
/// let pin = ponko_ffi::ponko_ui_world_pin(7, ponko_ffi::PonkoVec3 { x: 0.0, y: 2.1, z: 0.0 });
/// assert_eq!(pin.anchor.y, 1.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_ui_world_pin(entity: u64, offset: PonkoVec3) -> PonkoUiWorldPin {
    PonkoUiWorldPin {
        entity,
        offset,
        anchor: PonkoVec2 { x: 0.5, y: 1.0 },
        view: 0,
        max_distance: 0.0,
        behind_walls: PonkoUiBehindWalls::PONKO_UI_BEHIND_WALLS_SHOW as u32,
        scale_with_distance: false,
        keep_apart: false,
        at_edges: -1.0,
        arrow: PONKO_UI_NONE,
        keep: 0.0,
        seconds: 0.0,
    }
}

/// The parent for nodes pinned to things in the world: in the screen's UI,
/// under the HUD and every screen, and it takes no clicks (Rust
/// `Ui::world_layer`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_world_layer(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `out_id` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_world_layer(ctx: *mut PonkoCtx, out_id: *mut u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let out_id = out(out_id)?;
        *out_id = with_ui(ctx, PONKO_UI_SCREEN, |ui| Ok(ui.make_world_layer().bits()))?;
        Ok(())
    })
}

/// Keeps node `id` of the screen's UI over an entity, or changes how. It is
/// placed after the cameras have moved, isn't shown while the entity is off
/// the screen, and is removed with it (Rust `Ui::set_world_pin`).
/// ```
/// let pin = ponko_ffi::ponko_ui_world_pin(7, ponko_ffi::PonkoVec3 { x: 0.0, y: 2.1, z: 0.0 });
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_ui_pin_to(std::ptr::null_mut(), 0, &pin) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `pin` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_ui_pin_to(ctx: *mut PonkoCtx, id: u64, pin: *const PonkoUiWorldPin) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let p = pin.as_ref().ok_or_else(|| invalid("pin is null"))?;
        with_ui(ctx, PONKO_UI_SCREEN, |ui| {
            let id = existing(ui, id)?;
            let mut to = UiWorldPin::new(
                Entity::from_bits(p.entity),
                Vec3::new(p.offset.x, p.offset.y, p.offset.z),
            );
            to.anchor = to_c(p.anchor);
            to.view = p.view as usize;
            to.max_distance = (p.max_distance > 0.0).then_some(p.max_distance);
            to.behind_walls = match p.behind_walls {
                0 => BehindWalls::Show,
                1 => BehindWalls::Fade,
                2 => BehindWalls::Hide,
                _ => return Err(invalid("behind_walls is not a PonkoUiBehindWalls")),
            };
            to.scale_with_distance = p.scale_with_distance;
            to.keep_apart = p.keep_apart;
            to.at_edges = (p.at_edges >= 0.0).then_some(p.at_edges);
            to.arrow = (p.arrow != PONKO_UI_NONE).then(|| existing(ui, p.arrow)).transpose()?;
            to.keep = p.keep;
            to.seconds = (p.seconds > 0.0).then_some(p.seconds);
            ui.set_world_pin(id, to);
            ui.set_pointer_events(id, false);
            Ok(())
        })
    })
}
