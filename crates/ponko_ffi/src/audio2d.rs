//! Sounds with a place in the 2D world from C (Rust `d2::AudioSource`).
use ponko::d2::AudioSource;
use ponko::prelude::{Entity, Sound};

use crate::audio3d::{bus_from_c, bus_to_c, effects_from_c, effects_to_c, params_from_c};
use crate::ctx::ctx_access;
use crate::media::sound_from_c;
use crate::types::to_c;
use crate::{
    PonkoAudioBus, PonkoAudioEffects, PonkoCtx, PonkoSound, PonkoSoundParams, PonkoStatus, PonkoVec2, boundary,
    invalid, ponko_sound_params_default,
};

/// How a sound with a place in the 2D world is heard (Rust
/// `d2::AudioSource`). Start with `ponko_audio_source2d_default`.
/// ```
/// assert_eq!(ponko_ffi::ponko_audio_source2d_default().far_distance, 800.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoAudioSource2D {
    /// Volume, speed (pitch) and looping.
    pub params: PonkoSoundParams,
    /// The bus it plays on, chosen when it starts.
    pub bus: PonkoAudioBus,
    /// Its low-pass and reverb.
    pub effects: PonkoAudioEffects,
    /// Up to this many pixels from the ear it is as loud as recorded.
    /// Default 100.
    pub near_distance: f32,
    /// From this many pixels on it isn't heard. Default 800.
    pub far_distance: f32,
    /// Start somewhere in the sound instead of at its beginning.
    pub random_start: bool,
    /// How important it is against the voice limits. Default 128.
    pub priority: u8,
    /// How much walls, shut doors and the room change it; 0 not at all.
    /// Default 1.
    pub walls: f32,
}

/// The defaults: played once, at full volume within 100 pixels, silent from
/// 800 on.
/// ```
/// assert!(!ponko_ffi::ponko_audio_source2d_default().random_start);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_audio_source2d_default() -> PonkoAudioSource2D {
    PonkoAudioSource2D {
        params: ponko_sound_params_default(),
        bus: bus_to_c(Default::default()),
        effects: effects_to_c(Default::default()),
        near_distance: 100.0,
        far_distance: 800.0,
        random_start: false,
        priority: ponko::audio::DEFAULT_PRIORITY,
        walls: 1.0,
    }
}

/// Makes `entity` (which needs a 2D transform) play `sound` from where it is
/// (Rust `d2::AudioSource`); `settings` may be null for the defaults. It
/// starts on the next frame, follows the entity, and is heard from the middle
/// of the camera's view. Setting it again starts it again.
/// ```
/// let s = ponko_ffi::PonkoSound { id: 0, seconds: 0.0 };
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_audio_source2d(std::ptr::null_mut(), 0, s, std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `settings` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_audio_source2d(
    ctx: *mut PonkoCtx,
    entity: u64,
    sound: PonkoSound,
    settings: *const PonkoAudioSource2D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("no such entity"));
            }
            let v = settings
                .as_ref()
                .copied()
                .unwrap_or_else(|| ponko_audio_source2d_default());
            let sound: Sound = sound_from_c(sound);
            let mut source = AudioSource::new(sound).range(v.near_distance, v.far_distance);
            source.params = params_from_c(v.params);
            source.bus = bus_from_c(v.bus);
            source.effects = effects_from_c(&v.effects);
            source.random_start = v.random_start;
            source.priority = v.priority;
            source.walls = v.walls;
            c.world.insert(e, source);
            Ok(())
        })
    })
}

/// Stops the sound of `entity` in the 2D world and takes it off. Does nothing
/// if it has none.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_remove_audio_source2d(std::ptr::null_mut(), 0) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_remove_audio_source2d(ctx: *mut PonkoCtx, entity: u64) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            let e = Entity::from_bits(entity);
            if !c.world.is_alive(e) {
                return Err(invalid("no such entity"));
            }
            c.world.remove::<AudioSource>(e);
            Ok(())
        })
    })
}

/// Puts the ear for sounds in the 2D world somewhere other than the middle of
/// the camera's view, for example on the player; null goes back to the camera
/// (Rust `Audio::set_listener2d`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_audio_listener2d(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `at` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_audio_listener2d(ctx: *mut PonkoCtx, at: *const PonkoVec2) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.audio.set_listener2d(at.as_ref().map(|at| to_c(*at)));
            Ok(())
        })
    })
}
