//! Fog of war from C (Rust `ponko::fog`): the map with its walls and hills,
//! who sees, what each team sees, and how it looks.
use ponko::fog::{FogLook, FogOfWar, FogPicture, HiddenInFog, RememberedInFog, Sight, Team};
use ponko::prelude::{Ctx, Entity, UVec2, Vec2, uvec2};

use crate::ctx::{ctx_access, out};
use crate::types::{PonkoColor, PonkoVec2, to_c};
use crate::{Failure, PonkoCtx, PonkoStatus, boundary, invalid};

/// What an entity sees, and for whom (Rust `fog::Sight` and `fog::Team`).
/// ```
/// let eyes = ponko_ffi::PonkoSight { range: 12.0, cone: 360.0, above: 0, team: 0 };
/// assert_eq!(eyes.team, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoSight {
    /// How far it sees, in world units (at most 255 cells).
    pub range: f32,
    /// How wide, in degrees, around where it faces: 360 is all around.
    pub cone: f32,
    /// How many levels above the ground its eyes are (a tower's, a flyer's).
    pub above: u32,
    /// Whose eyes they are, 0 to 31.
    pub team: u32,
}

/// How the fog looks (Rust `fog::FogLook`).
/// ```
/// use ponko_ffi::*;
/// let look = ponko_fog_look_default();
/// assert_eq!((look.fade, look.softness), (0.25, 1.0));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoFogLook {
    /// The colour where nobody has been.
    pub unseen: PonkoColor,
    /// How bright it is where somebody has been and nobody looks now, 0 to 1.
    pub remembered: f32,
    /// How colourful it is there, 0 (gray) to 1.
    pub saturation: f32,
    /// Seconds a place takes to light up or go dark.
    pub fade: f32,
    /// How soft the edges are: 1 round and blurred, 0 the cells as they are.
    pub softness: f32,
}

/// The look a game starts with: black, darker and nearly gray where somebody
/// has been, soft at the edges (Rust `FogLook::default`).
/// ```
/// assert_eq!(ponko_ffi::ponko_fog_look_default().remembered, 0.55);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_fog_look_default() -> PonkoFogLook {
    let look = FogLook::default();
    PonkoFogLook {
        unseen: to_c(look.unseen),
        remembered: look.remembered,
        saturation: look.saturation,
        fade: look.fade,
        softness: look.softness,
    }
}

fn team(number: u32) -> Result<Team, Failure> {
    match u8::try_from(number) {
        Ok(n) if n < 32 => Ok(Team(n)),
        _ => Err(invalid("a fog team is 0 to 31")),
    }
}

fn entity(c: &Ctx, bits: u64) -> Result<Entity, Failure> {
    let e = Entity::from_bits(bits);
    c.world
        .is_alive(e)
        .then_some(e)
        .ok_or_else(|| invalid("no such entity"))
}

fn fog(c: &mut Ctx) -> Result<&mut FogOfWar, Failure> {
    c.world
        .get_resource_mut::<FogOfWar>()
        .ok_or_else(|| invalid("there is no fog: call ponko_ctx_fog_start first"))
}

fn cell(fog: &FogOfWar, x: u32, y: u32) -> Result<UVec2, Failure> {
    let (cell, size) = (uvec2(x, y), fog.size());
    if cell.x < size.x && cell.y < size.y {
        Ok(cell)
    } else {
        Err(invalid("the cell is outside the fog's map"))
    }
}

/// Puts fog over a map of `width` by `height` cells, each `cell_size` world
/// units wide, beginning at `origin`: nobody has seen any of it (Rust
/// `FogOfWar::new`, a resource). With `on_ground` the cells lie on the ground
/// of a 3D world: every place in these functions is then an x and a z.
///
/// `walls` (null: none) has a byte for each cell, row by row: other than 0,
/// nobody sees through. `levels` (null: flat) has the height of each cell's
/// ground in steps: one sees up to one's own height. The game works out who
/// sees what at the end of every tick, and draws it.
/// # Safety
/// `ctx` null or live; `walls` and `levels` null or `width * height` bytes.
/// ```
/// use ponko_ffi::*;
/// let s = unsafe { ponko_ctx_fog_start(std::ptr::null_mut(), 8, 8, 1.0, PonkoVec2 { x: 0.0, y: 0.0 }, false, std::ptr::null(), std::ptr::null()) };
/// assert_eq!(s as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_start(
    ctx: *mut PonkoCtx,
    width: u32,
    height: u32,
    cell_size: f32,
    origin: PonkoVec2,
    on_ground: bool,
    walls: *const u8,
    levels: *const u8,
) -> PonkoStatus {
    boundary(|| {
        let count = u64::from(width) * u64::from(height);
        if count == 0 || count > 1 << 26 {
            return Err(invalid("a fog's map has at least 1 and at most 2^26 cells"));
        }
        if !(cell_size.is_finite() && cell_size > 0.0) {
            return Err(invalid("a fog's cell_size must be finite and > 0"));
        }
        let bytes = |data: *const u8| {
            // SAFETY: caller passes null or `width * height` bytes.
            (!data.is_null()).then(|| unsafe { std::slice::from_raw_parts(data, count as usize) })
        };
        let (walls, levels) = (bytes(walls), bytes(levels));
        let size = uvec2(width, height);
        let mut fog = if on_ground {
            FogOfWar::on_ground(size, cell_size)
        } else {
            FogOfWar::new(size, cell_size)
        };
        let index = |at: Vec2| {
            let cell = (at / cell_size).as_uvec2().min(size - 1);
            (cell.y * width + cell.x) as usize
        };
        if let Some(levels) = levels {
            let lowest = levels.iter().copied().min().unwrap_or(0);
            // Levels count from the lowest: only their differences matter.
            fog.levels_from(1.0, |at| f32::from(levels[index(at)] - lowest));
        }
        if let Some(walls) = walls {
            fog.block_where(|at| walls[index(at)] != 0);
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            ctx_access(ctx, |c| {
                c.world.insert_resource(fog.with_origin(to_c(origin)));
                Ok(())
            })
        }
    })
}

/// Takes the fog away: nothing is dark or hidden any more.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_fog_stop(std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_stop(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.world.remove_resource::<FogOfWar>();
            Ok(())
        })
    })
}

/// Makes cell (`x`, `y`) a wall, or no longer one: a door (Rust
/// `FogOfWar::set_blocked`). Who looks there looks again.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_fog_set_wall(std::ptr::null_mut(), 0, 0, true) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_set_wall(ctx: *mut PonkoCtx, x: u32, y: u32, wall: bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let fog = fog(c)?;
            let cell = cell(fog, x, y)?;
            fog.set_blocked(cell, wall);
            Ok(())
        })
    })
}

/// Gives `entity` eyes from where its transform is (Rust `fog::Sight` and
/// `fog::Team`), or takes them away with a null `sight`; its team stays.
/// # Safety
/// `ctx` null or live; `sight` null or readable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_fog_set_sight(std::ptr::null_mut(), 0, std::ptr::null()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_set_sight(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    sight: *const PonkoSight,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            // SAFETY: caller passes null or a readable sight.
            let Some(sight) = sight.as_ref() else {
                c.world.remove::<Sight>(e);
                return Ok(());
            };
            let above = u8::try_from(sight.above).map_err(|_| invalid("eyes are at most 255 levels above"))?;
            let sees = Sight::new(sight.range).cone(sight.cone).above(above);
            let team = team(sight.team)?;
            c.world.insert(e, sees);
            c.world.insert(e, team);
            Ok(())
        })
    })
}

/// Draws `entity` only while the team on the screen sees it, or always again
/// (Rust `fog::HiddenInFog`): an enemy of team `of_team`, which always sees
/// it itself.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_fog_hide(std::ptr::null_mut(), 0, 1, true) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_hide(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    of_team: u32,
    hidden: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let (e, team) = (entity(c, entity_bits)?, team(of_team)?);
            c.world.insert(e, team);
            if hidden {
                c.world.insert(e, HiddenInFog);
            } else {
                c.world.remove::<HiddenInFog>(e);
            }
            Ok(())
        })
    })
}

/// Draws `entity` as the team on the screen saw it last (Rust
/// `fog::RememberedInFog`): a building of team `of_team` that reaches
/// `radius` world units around its middle. A negative `radius` stops it.
/// # Safety
/// `ctx` null or live.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_fog_remember(std::ptr::null_mut(), 0, 1, 2.0) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_remember(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    of_team: u32,
    radius: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let (e, team) = (entity(c, entity_bits)?, team(of_team)?);
            c.world.insert(e, team);
            if radius >= 0.0 {
                c.world.insert(e, RememberedInFog::new(radius));
            } else {
                c.world.remove::<RememberedInFog>(e);
            }
            Ok(())
        })
    })
}

/// Whether team `of_team` sees the place `at` now, and whether it ever has
/// (Rust `FogOfWar::visible` and `explored`), as of the end of the last tick.
/// Either output may be null. Without fog, both are true.
/// # Safety
/// `ctx` null or live; the outputs null or writable.
/// ```
/// use ponko_ffi::*;
/// let s = unsafe { ponko_ctx_fog_at(std::ptr::null_mut(), 0, PonkoVec2 { x: 0.0, y: 0.0 }, std::ptr::null_mut(), std::ptr::null_mut()) };
/// assert_eq!(s as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_at(
    ctx: *mut PonkoCtx,
    of_team: u32,
    at: PonkoVec2,
    out_visible: *mut bool,
    out_explored: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let (team, at): (Team, Vec2) = (team(of_team)?, to_c(at));
            let fog = c.world.get_resource::<FogOfWar>();
            if !out_visible.is_null() {
                out(out_visible, fog.is_none_or(|fog| fog.visible(team, at)))?;
            }
            if !out_explored.is_null() {
                out(out_explored, fog.is_none_or(|fog| fog.explored(team, at)))?;
            }
            Ok(())
        })
    })
}

/// Whether the fog on this machine's screen hides `entity`, or what it hangs
/// off (Rust `Ctx::hidden_in_fog`): for what a game draws itself, such as a
/// bar over an enemy.
/// # Safety
/// `ctx` null or live; `out_hidden` writable.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_hidden_in_fog(std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_hidden_in_fog(
    ctx: *mut PonkoCtx,
    entity_bits: u64,
    out_hidden: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = entity(c, entity_bits)?;
            out(out_hidden, c.hidden_in_fog(e))
        })
    })
}

/// Team `of_team` has seen everything within `radius` of `at` from now on,
/// without looking there (Rust `FogOfWar::reveal`): a map that fills in.
/// # Safety
/// `ctx` null or live.
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_ctx_fog_reveal(std::ptr::null_mut(), 0, PonkoVec2 { x: 0.0, y: 0.0 }, 5.0) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_reveal(
    ctx: *mut PonkoCtx,
    of_team: u32,
    at: PonkoVec2,
    radius: f32,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let team = team(of_team)?;
            let at: Vec2 = to_c(at);
            fog(c)?.reveal(team, at, radius);
            Ok(())
        })
    })
}

/// Whose fog this machine draws, and how (Rust `fog::FogPicture`): what the
/// `count` teams of `teams` see, together. With no teams everything is seen,
/// for a replay or a player who is out. A null `look` is the usual one. A game
/// that never calls it draws team 0's.
/// # Safety
/// `ctx` null or live; `teams` null or `count` numbers; `look` null or readable.
/// ```
/// use ponko_ffi::*;
/// assert_eq!(unsafe { ponko_ctx_fog_show(std::ptr::null_mut(), [1].as_ptr(), 1, std::ptr::null()) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_fog_show(
    ctx: *mut PonkoCtx,
    teams: *const u32,
    count: usize,
    look: *const PonkoFogLook,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            if teams.is_null() && count > 0 {
                return Err(invalid("teams is null"));
            }
            let teams = if count == 0 {
                &[]
            } else {
                // SAFETY: caller passes `count` numbers.
                std::slice::from_raw_parts(teams, count)
            };
            let mut picture: Option<FogPicture> = None;
            for &number in teams {
                let team = team(number)?;
                picture = Some(match picture {
                    Some(picture) => picture.and(team),
                    None => FogPicture::of(team),
                });
            }
            let on = picture.is_some();
            // SAFETY: caller passes null or a readable look.
            let look = look.as_ref().map_or_else(FogLook::default, |look| FogLook {
                unseen: to_c(look.unseen),
                remembered: look.remembered,
                saturation: look.saturation,
                fade: look.fade,
                softness: look.softness,
            });
            let mut picture = picture.unwrap_or_default().with_look(look);
            picture.on = on;
            c.world.insert_resource(picture);
            Ok(())
        })
    })
}
