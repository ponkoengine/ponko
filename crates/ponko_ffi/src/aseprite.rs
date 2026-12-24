//! Aseprite files, and the named clips of a sprite.

use std::ffi::c_char;

use ponko::sheet::{SpriteAnimator, SpriteClips};
use ponko_ecs::Entity;

use crate::ctx::{PonkoCtx, ctx_access, out, text};
use crate::types::{PonkoSprite, sprite_to_c};
use crate::{PonkoStatus, boundary, engine_error, error, invalid};

/// Loads an Aseprite export, returning the sprite for a timeline frame.
/// The context caches the atlas and owns its texture. `layer` is null for
/// a composite export or names the layer when `split_layers` is true.
/// A sprite is a snapshot of the current atlas layout.
///
/// # Safety
/// Live ctx, readable NUL-terminated `path` and `layer` (if non-null),
/// and writable `out_sprite`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_aseprite_frame(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    split_layers: bool,
    frame: u32,
    layer: *const c_char,
    out_sprite: *mut PonkoSprite,
) -> PonkoStatus {
    boundary(|| {
        if out_sprite.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: forwarded caller contract.
        unsafe {
            let path = text(path)?;
            let layer = if layer.is_null() { None } else { Some(text(layer)?) };
            ctx_access(ctx, |c| {
                let atlas = c.gfx.try_load_aseprite(path, split_layers).map_err(engine_error)?;
                let sprite = atlas
                    .sprite(frame, layer)
                    .ok_or_else(|| error(PonkoStatus::PONKO_NOT_FOUND, "unknown Aseprite frame or layer"))?;
                out(out_sprite, sprite_to_c(&sprite))
            })
        }
    })
}

/// Plays clip `clip` of a file on an entity: of an image cut into clips by
/// the `import.json` beside it, or a tag of an Aseprite file. Call it in every
/// tick: nothing happens while the clip plays already, unless `restart` is
/// true. The clip plays to its end once and then goes over to `then`, if that
/// isn't null. `layer` is null, or a layer of an Aseprite file with split
/// layers. The entity gets a sprite if it has none.
///
/// # Safety
/// Live ctx; `path`, `clip` and, if they aren't null, `layer` and `then` are
/// readable NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_play_sprite(
    ctx: *mut PonkoCtx,
    entity: u64,
    path: *const c_char,
    layer: *const c_char,
    clip: *const c_char,
    then: *const c_char,
    restart: bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        let clip = text(clip)?;
        let layer = if layer.is_null() { None } else { Some(text(layer)?) };
        let then = if then.is_null() { None } else { Some(text(then)?) };
        ctx_access(ctx, |c| {
            let entity = Entity::from_bits(entity);
            if !c.world.is_alive(entity) {
                return Err(error(PonkoStatus::PONKO_NOT_FOUND, "no such entity"));
            }
            let clips = match layer {
                None => c.gfx.try_load_sprite_clips(path).map_err(engine_error)?,
                Some(_) => SpriteClips::aseprite(&c.gfx.try_load_aseprite(path, true).map_err(engine_error)?, layer),
            };
            for name in [Some(clip), then].into_iter().flatten() {
                if clips.sprite_at(name, 0.0).is_none() {
                    return Err(error(PonkoStatus::PONKO_NOT_FOUND, "no such sprite clip"));
                }
            }
            if c.world.get::<SpriteAnimator>(entity).is_none() {
                c.world.insert(entity, SpriteAnimator::new(clips.clone(), clip));
            }
            let Some(animator) = c.world.get_mut::<SpriteAnimator>(entity) else {
                return Err(error(PonkoStatus::PONKO_NOT_FOUND, "no such entity"));
            };
            animator.set_clips(clips);
            if restart {
                animator.restart(clip);
            }
            match then {
                Some(then) => animator.play_then(clip, then),
                None => animator.play(clip),
            }
            Ok(())
        })
    })
}
