//! The water kit's shaders, by their source: bodies of water with the same
//! waves and quality share one, and water that leaves the world hands them
//! to water that comes in the same update. A level loaded again brings the
//! water it had, and compiling its shaders again would stop the game for a
//! few tenths of a second.

use crate::d3::Effect;
use crate::error::Error;
use crate::gfx::Graphics;
use crate::handle::GfxHandle;
use crate::render::{Compute, Shader};

/// The kit's shaders and how many bodies of water use each.
#[derive(Default)]
pub(crate) struct WaterShaders {
    surfaces: Vec<Kept<Shader>>,
    effects: Vec<Kept<Effect>>,
    computes: Vec<Kept<Compute>>,
}

struct Kept<H> {
    source: String,
    handle: H,
    users: u32,
}

/// A kind of shader the kit keeps.
pub(crate) trait Shared: GfxHandle + Copy + PartialEq {
    #[doc(hidden)]
    fn kept(all: &mut WaterShaders) -> &mut Vec<Kept<Self>>;
    fn make(gfx: &mut Graphics, name: &str, source: &str) -> Result<Self, Error>;
}

impl Shared for Shader {
    fn kept(all: &mut WaterShaders) -> &mut Vec<Kept<Self>> {
        &mut all.surfaces
    }
    fn make(gfx: &mut Graphics, name: &str, source: &str) -> Result<Self, Error> {
        gfx.try_create_shader(name, source)
    }
}

impl Shared for Effect {
    fn kept(all: &mut WaterShaders) -> &mut Vec<Kept<Self>> {
        &mut all.effects
    }
    fn make(gfx: &mut Graphics, name: &str, source: &str) -> Result<Self, Error> {
        gfx.try_create_effect(name, source)
    }
}

impl Shared for Compute {
    fn kept(all: &mut WaterShaders) -> &mut Vec<Kept<Self>> {
        &mut all.computes
    }
    fn make(gfx: &mut Graphics, name: &str, source: &str) -> Result<Self, Error> {
        gfx.try_create_compute(name, source)
    }
}

/// The shader of `source` for one more water, compiled if there is none.
/// [`give_back`] it when the water is done with it.
pub(crate) fn take<H: Shared>(gfx: &mut Graphics, name: &str, source: &str) -> Result<H, Error> {
    let known = H::kept(&mut gfx.files3d.water_shaders)
        .iter_mut()
        .find(|k| k.source == source);
    if let Some(kept) = known {
        kept.users += 1;
        return Ok(kept.handle);
    }
    let handle = H::make(gfx, name, source)?;
    H::kept(&mut gfx.files3d.water_shaders).push(Kept {
        source: source.to_owned(),
        handle,
        users: 1,
    });
    Ok(handle)
}

/// One water is done with `handle`. It stays for the next that wants it
/// until [`free_unused`].
pub(crate) fn give_back<H: Shared>(gfx: &mut Graphics, handle: H) {
    let kept = H::kept(&mut gfx.files3d.water_shaders);
    if let Some(kept) = kept.iter_mut().find(|k| k.handle == handle) {
        kept.users = kept.users.saturating_sub(1);
    }
}

/// Frees the shaders no water uses.
pub(crate) fn free_unused(gfx: &mut Graphics) {
    fn free<H: Shared>(gfx: &mut Graphics) {
        while let Some(i) = H::kept(&mut gfx.files3d.water_shaders)
            .iter()
            .position(|k| k.users == 0)
        {
            let handle = H::kept(&mut gfx.files3d.water_shaders).swap_remove(i).handle;
            gfx.free(handle);
        }
    }
    free::<Shader>(gfx);
    free::<Effect>(gfx);
    free::<Compute>(gfx);
}
