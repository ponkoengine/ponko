//! Positional playback without custom DSP: Kira applies the gain, pan and rate.
use super::rooms::{Between, Placed, SoundHeard, muffle};
use super::walls::Muffle;
use super::{Audio, AudioBus, AudioEffects, Playing, Sound, SoundParams};
use crate::ctx::Ctx;
use crate::d3::Transform as Transform3D;
use glam::{Quat, Vec3};
use ponko_audio::mix;
use ponko_ecs::{Component, Entity};

/// Distance gain curve. Keyed curves use normalized distance and linear gain;
/// keys must be sorted by distance. Values outside the keys use the nearest key.
/// ```
/// use ponko::audio::AudioRolloff;
/// let curve = ponko::audio::AudioRolloff::Keyed(&[(0.0, 1.0), (0.5, 0.3), (1.0, 0.0)]);
/// ```
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub enum AudioRolloff {
    /// Inverse distance inside the range, silent at the maximum distance.
    #[default]
    Logarithmic,
    /// Linear fade between the minimum and maximum distances.
    Linear,
    /// Sorted (normalized distance, gain) keys; an empty curve is silent.
    Keyed(&'static [(f32, f32)]),
}

/// Settings for a positional voice. Distances are in world units (metres for
/// doppler); pitch is controlled by `sound.speed`. Invalid ranges are clamped.
/// ```
/// use ponko::prelude::*;
/// let settings = ponko::d3::AudioSettings::default().with_max_distance(80.0).with_doppler(0.0);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct AudioSettings3D {
    /// Volume, pitch/playback speed and looping.
    pub sound: SoundParams,
    /// Routing bus, selected when playback starts. Defaults to `sfx`.
    /// ```
    /// # use ponko::prelude::*;
    /// let settings = ponko::d3::AudioSettings::default().with_bus(AudioBus::default());
    /// ```
    pub bus: AudioBus,
    /// Initial per-voice low-pass and shared reverb send. Update live voices
    /// with `Audio::set_effects` (including positional voices).
    /// ```
    /// # use ponko::prelude::*;
    /// let settings = ponko::d3::AudioSettings::default().with_effects(ponko::audio::AudioEffects::default());
    /// ```
    pub effects: AudioEffects,
    /// Full-volume radius, clamped to at least 0.001.
    pub min_distance: f32,
    /// Silent beyond this radius; clamped above the minimum radius.
    pub max_distance: f32,
    /// Distance gain curve.
    pub rolloff: AudioRolloff,
    /// Velocity multiplier; zero disables doppler. Default 1, sound speed 343 m/s.
    pub doppler: f32,
    /// How much of its place is heard: 1 (default) fully placed in the world,
    /// 0 plain stereo (its own volume and pan, no distance or doppler), and
    /// in between a mix of both. For an engine or ambience that moves
    /// between outside and inside; it can change while the sound plays.
    pub spatial_blend: f32,
    /// How much walls and shut doors muffle it, and how much it echoes: 1
    /// (default) like everything else, 0 not at all, for a voice in the
    /// player's head or on the radio.
    pub walls: f32,
}

impl AudioSettings3D {
    /// The same, with [`sound`](Self::sound) set to `sound`.
    #[must_use]
    pub const fn with_sound(mut self, sound: SoundParams) -> Self {
        self.sound = sound;
        self
    }

    /// The same, with [`bus`](Self::bus) set to `bus`.
    #[must_use]
    pub const fn with_bus(mut self, bus: AudioBus) -> Self {
        self.bus = bus;
        self
    }

    /// The same, with [`effects`](Self::effects) set to `effects`.
    #[must_use]
    pub const fn with_effects(mut self, effects: AudioEffects) -> Self {
        self.effects = effects;
        self
    }

    /// The same, with [`min_distance`](Self::min_distance) set to `min_distance`.
    #[must_use]
    pub const fn with_min_distance(mut self, min_distance: f32) -> Self {
        self.min_distance = min_distance;
        self
    }

    /// The same, with [`max_distance`](Self::max_distance) set to `max_distance`.
    #[must_use]
    pub const fn with_max_distance(mut self, max_distance: f32) -> Self {
        self.max_distance = max_distance;
        self
    }

    /// The same, with [`rolloff`](Self::rolloff) set to `rolloff`.
    #[must_use]
    pub const fn with_rolloff(mut self, rolloff: AudioRolloff) -> Self {
        self.rolloff = rolloff;
        self
    }

    /// The same, with [`doppler`](Self::doppler) set to `doppler`.
    #[must_use]
    pub const fn with_doppler(mut self, doppler: f32) -> Self {
        self.doppler = doppler;
        self
    }

    /// The same, with [`spatial_blend`](Self::spatial_blend) set to `spatial_blend`.
    #[must_use]
    pub const fn with_spatial_blend(mut self, spatial_blend: f32) -> Self {
        self.spatial_blend = spatial_blend;
        self
    }

    /// The same, with [`walls`](Self::walls) set to `walls`.
    #[must_use]
    pub const fn with_walls(mut self, walls: f32) -> Self {
        self.walls = walls;
        self
    }
}
impl Default for AudioSettings3D {
    fn default() -> Self {
        Self {
            sound: SoundParams::default(),
            bus: AudioBus::default(),
            effects: AudioEffects::default(),
            min_distance: 1.0,
            max_distance: 100.0,
            rolloff: AudioRolloff::default(),
            doppler: 1.0,
            spatial_blend: 1.0,
            walls: 1.0,
        }
    }
}

/// Where the ears are. By default they follow `ctx.scene3d.camera`; set your own with
/// [`Audio::set_listener`]. Velocity (for doppler) is estimated from frame
/// to frame.
/// ```
/// use ponko::prelude::*;
/// let listener = ponko::d3::AudioListener { position: Vec3::ZERO, rotation: Quat::IDENTITY };
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioListener3D {
    /// Ear position in world space.
    pub position: Vec3,
    /// Orientation: +X is right and -Z is forward.
    pub rotation: Quat,
}

/// A sound that plays from an entity, paired with `Transform3D`. It starts by
/// itself and follows the entity every frame. Removing the component or the
/// entity stops it. One-shots don't restart after they finish.
///
/// In scene files it's `"AudioSource3D": { "sound": "river.ogg", "looping":
/// true }`; settings that are left out have their defaults.
/// ```
/// use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx, sound: Sound) {
/// ctx.world.spawn((ponko::d3::Transform::default(), ponko::d3::AudioSource::new(sound, ponko::d3::AudioSettings::default())));
/// # }
/// ```
#[derive(Clone, Debug, Component)]
pub struct AudioSource3D {
    /// Clip to play. Changes apply when the component is replaced.
    pub sound: Sound,
    /// Live volume, pitch, attenuation, effects and looping settings (looping applies at start).
    pub settings: AudioSettings3D,
    /// How important it is against the voice limits, 0–255 (see
    /// [`Audio::set_priority`]). A change applies while it plays, at the
    /// frame's positional update: raise a sound that becomes important (an
    /// enemy that starts chasing) so the limits keep it.
    pub priority: u8,
    playing: Option<Playing>,
}
impl AudioSource3D {
    /// Creates an unstarted source. Looping follows `settings.sound.looping`.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(sound: Sound) {
    /// let source = ponko::d3::AudioSource::new(sound, ponko::d3::AudioSettings::default());
    /// # }
    /// ```
    pub fn new(sound: Sound, settings: AudioSettings3D) -> Self {
        Self {
            sound,
            settings,
            priority: crate::audio::DEFAULT_PRIORITY,
            playing: None,
        }
    }

    /// The same source at `priority` against the voice limits (0–255,
    /// higher first): the player's own sounds over a crowd's.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(sound: Sound) {
    /// let steps = ponko::d3::AudioSource::new(sound, ponko::d3::AudioSettings::default()).with_priority(200);
    /// assert_eq!(steps.priority, 200);
    /// # }
    /// ```
    #[must_use]
    pub fn with_priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }

    /// The sound it started, for [`Audio::is_playing`] and the event
    /// [`SoundEnded`](crate::audio::SoundEnded); `None` until the frame's
    /// positional update starts it.
    #[must_use]
    pub fn playing(&self) -> Option<Playing> {
        self.playing
    }

    /// Whether the positional update has started this source, for tests of
    /// when in the frame that update runs.
    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.playing.is_some()
    }
}

struct Voice {
    id: Playing,
    entity: Option<Entity>,
    position: Vec3,
    motion: Motion,
    settings: AudioSettings3D,
    /// Its entity is disabled: held where it is until that is enabled.
    held: bool,
    /// The priority the backend has for it, so a change is sent once.
    priority: u8,
    /// What walls leave of it.
    muffle: Muffle,
    /// Its volume and pan at the last update.
    heard: (f32, f32),
}
#[derive(Default)]
pub(crate) struct SpatialState {
    /// The listener of the last update, for its velocity.
    listener: Option<AudioListener3D>,
    motion: Motion,
    /// The game's own listener, instead of the camera.
    custom: Option<AudioListener3D>,
    /// Where `ctx.scene3d.camera` was when the running system started (and when
    /// the frame's positional sound was updated): the default listener.
    pub(crate) camera: AudioListener3D,
    voices: Vec<Voice>,
}

impl SpatialState {
    pub(super) fn remove(&mut self, id: Playing) {
        self.voices.retain(|voice| voice.id != id);
    }

    pub(super) fn heard(&self, id: Playing) -> Option<SoundHeard> {
        let voice = self.voices.iter().find(|voice| voice.id == id)?;
        Some(voice.muffle.heard(voice.heard))
    }

    /// Where each positional voice was at the last update, for tests of
    /// when in the frame that update runs.
    #[cfg(test)]
    pub(crate) fn voice_positions(&self) -> Vec<Vec3> {
        self.voices.iter().map(|v| v.position).collect()
    }
}

pub(super) fn gain(distance: f32, settings: AudioSettings3D) -> f32 {
    let min = settings.min_distance.max(0.001);
    let max = settings.max_distance.max(min + 0.001);
    if distance >= max {
        return 0.0;
    }
    if distance <= min {
        return 1.0;
    }
    let t = (distance - min) / (max - min);
    match settings.rolloff {
        AudioRolloff::Linear => 1.0 - t,
        AudioRolloff::Logarithmic => min / distance,
        AudioRolloff::Keyed(keys) => {
            let Some(&(mut x, mut y)) = keys.first() else {
                return 0.0;
            };
            for &(next_x, next_y) in &keys[1..] {
                if t <= next_x {
                    return (y + (next_y - y) * ((t - x) / (next_x - x).max(f32::EPSILON)).clamp(0.0, 1.0)).max(0.0);
                }
                (x, y) = (next_x, next_y);
            }
            y.max(0.0)
        }
    }
}
/// `spatial_blend` as a number from 0 to 1.
pub(super) fn blend(settings: &AudioSettings3D) -> f32 {
    if settings.spatial_blend.is_finite() {
        settings.spatial_blend.clamp(0.0, 1.0)
    } else {
        1.0
    }
}
pub(super) fn pan(offset: Vec3, rotation: Quat) -> f32 {
    offset.normalize_or_zero().dot(rotation * Vec3::X).clamp(-1.0, 1.0)
}
pub(super) fn doppler(direction: Vec3, emitter: Vec3, listener: Vec3, factor: f32) -> f32 {
    let factor = factor.max(0.0);
    let radial = |velocity: Vec3| (velocity.dot(direction) * factor).clamp(-300.0, 300.0);
    ((343.0 + radial(listener)) / (343.0 + radial(emitter))).clamp(0.25, 4.0)
}

/// How long a change of speed takes to be heard, in seconds: longer than the
/// time between two simulation steps, which may be several frames.
const SETTLE: f32 = 0.05;
/// A move at more than this speed that is unlike the move before it is a
/// jump (a camera cut, a teleport), not a movement. In metres a second.
const JUMP_SPEED: f32 = 10.0;

/// The speed of the listener or of a sound, for doppler, from how far it
/// moved each frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Motion {
    /// Smoothed twice, so that something that moves once per simulation step
    /// has a steady speed at any frame rate.
    velocity: Vec3,
    halfway: Vec3,
    /// The last move, a jump too.
    last: Vec3,
    /// Whether it has moved since it is followed.
    moved: bool,
}
impl Motion {
    /// One frame along: it moved by `delta` in `dt` seconds, of a game whose
    /// simulation steps are `step` seconds long. Returns its velocity.
    pub(super) fn advance(&mut self, delta: Vec3, dt: f32, step: f32) -> Vec3 {
        if dt <= 0.0 {
            return Vec3::ZERO; // the game stands still
        }
        let mut heard = delta / dt;
        if delta != Vec3::ZERO {
            let velocity = delta / dt.max(step);
            // Twice as fast is not unlike: a frame can hold two steps, the next one.
            let unlike = (velocity - self.last).length() > velocity.length() * 0.6;
            let jump = velocity.length() > JUMP_SPEED && unlike;
            self.last = velocity;
            if jump {
                heard = self.velocity;
            } else if !self.moved {
                // It was under way before it was followed: nothing to settle.
                self.moved = true;
                (self.velocity, self.halfway) = (velocity, velocity);
                return velocity;
            }
        }
        let share = 1.0 - (-dt / SETTLE).exp();
        self.halfway += (heard - self.halfway) * share;
        self.velocity += (self.halfway - self.velocity) * share;
        self.velocity
    }
}

impl Audio {
    /// Plays a sound from a point in the world. Volume, panning and doppler
    /// follow the listener every frame. A looping sound (`settings.sound.looping`)
    /// plays until `stop_sound`.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, sound: Sound) {
    /// ctx.audio.play_at(sound, vec3(3.0, 0.0, -5.0), ponko::d3::AudioSettings::default());
    /// # }
    /// ```
    pub fn play_at(&mut self, sound: Sound, position: Vec3, settings: AudioSettings3D) -> Playing {
        let listener = self.listener();
        let offset = position - listener.position;
        let mut params = settings.sound;
        params.volume *= mix(1.0, gain(offset.length(), settings), blend(&settings));
        // Behind a wall it must not begin as if there were none.
        self.backend.begins_later = self.around.solid.is_some();
        let id = self.play_on(sound, params, settings.bus, settings.effects);
        self.backend.begins_later = false;
        self.backend.spatialize(
            id.0,
            params.volume,
            pan(offset, listener.rotation),
            params.speed.max(0.01),
            blend(&settings),
        );
        self.spatial.voices.push(Voice {
            id,
            entity: None,
            position,
            motion: Motion::default(),
            settings,
            held: false,
            priority: crate::audio::DEFAULT_PRIORITY,
            muffle: Muffle::default(),
            heard: (params.volume, pan(offset, listener.rotation)),
        });
        id
    }
}

impl Audio {
    /// Changes how much of its place a sound started with
    /// [`play_at`](Self::play_at) is heard: 1 fully placed, 0 plain stereo
    /// (see [`AudioSettings3D::spatial_blend`]). It applies at the frame's
    /// positional update; to move it over a time, change it a little each
    /// frame. For a sound on an entity, set
    /// `source.settings.spatial_blend` instead.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, engine: Playing, inside: f32) {
    /// ctx.audio.set_spatial_blend(engine, 1.0 - inside);
    /// # }
    /// ```
    pub fn set_spatial_blend(&mut self, playing: Playing, spatial_blend: f32) {
        if let Some(voice) = self.spatial.voices.iter_mut().find(|v| v.id == playing) {
            voice.settings.spatial_blend = spatial_blend;
        }
    }

    /// Puts the ears somewhere other than the camera, such as on the player in
    /// a third-person game. `None` goes back to following `ctx.scene3d.camera`.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, player: Vec3) {
    /// ctx.audio.set_listener(Some(ponko::d3::AudioListener { position: player, rotation: Quat::IDENTITY }));
    /// # }
    /// ```
    pub fn set_listener(&mut self, listener: Option<AudioListener3D>) {
        self.spatial.custom = listener;
    }

    /// Where the ears are: the listener set with
    /// [`set_listener`](Self::set_listener), or else `ctx.scene3d.camera` as it
    /// was when the running system started. The frame's positional sound
    /// update, after the last system, uses the camera's final place.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) {
    /// let ears = ctx.audio.listener().position;
    /// # }
    /// ```
    pub fn listener(&self) -> AudioListener3D {
        self.spatial.custom.unwrap_or(self.spatial.camera)
    }

    /// Moves every positional voice and the listener by `-delta`, for
    /// [`origin::shift`](crate::origin::shift): a sound
    /// playing at a place keeps playing there, and nothing seems to move
    /// (no doppler jump).
    pub(crate) fn shift_origin(&mut self, delta: Vec3) {
        let spatial = &mut self.spatial;
        for voice in &mut spatial.voices {
            voice.position -= delta;
        }
        for listener in [&mut spatial.listener, &mut spatial.custom].into_iter().flatten() {
            listener.position -= delta;
        }
        spatial.camera.position -= delta;
    }
}

/// The world went back in time: a looping sound that ended since, with its
/// entity, starts again.
pub(crate) fn went_back(ctx: &mut Ctx) {
    let voices = &ctx.audio.spatial.voices;
    let lost = |id: Playing| voices.iter().all(|voice| voice.id != id);
    for source in ctx.world.query::<&mut AudioSource3D>().iter() {
        if source.settings.sound.looping && source.playing.is_some_and(lost) {
            source.playing = None;
        }
    }
}

/// Moves every positional sound to this frame's listener and emitters. The
/// game runs it after the frame's systems; no allocations unless a voice starts.
pub(crate) fn update_audio3d(ctx: &mut Ctx) {
    ctx.sync_audio_camera();
    let listener = ctx.audio.listener();
    let (dt, step) = (ctx.time.dt(), ctx.time.fixed_dt());
    let spatial = &mut ctx.audio.spatial;
    let moved = spatial
        .listener
        .map_or(Vec3::ZERO, |old| listener.position - old.position);
    let velocity = spatial.motion.advance(moved, dt, step);
    spatial.listener = Some(listener);
    let turn = ctx.audio.around.turn(dt, true);
    #[cfg_attr(not(feature = "physics3d"), allow(unused_mut))]
    let mut walls = ctx.audio.around.solid.take();
    #[allow(unused_mut)]
    let mut between: Option<&mut dyn Between> = None;
    #[cfg(feature = "physics3d")]
    let mut within;
    #[cfg(feature = "physics3d")]
    if crate::audio::walls::Space::fixed_changes(&ctx.physics3d) > 0 {
        let walls = walls.get_or_insert_with(|| Box::new(crate::audio::walls::Walls::new::<crate::d3::Physics>()));
        walls.advance(&ctx.physics3d, listener.position, dt);
        within = crate::audio::rooms::In {
            walls,
            space: &ctx.physics3d,
        };
        between = Some(&mut within);
    }
    let measured = between.as_deref().map(Between::room);
    crate::audio::rooms::follow_room(&mut ctx.audio, &ctx.world, listener.position, measured, true, dt);
    let room = ctx.audio.around.echo();
    let walls_do = ctx.audio.around.walls;
    // Split fields rather than gathering the query into an allocated buffer.
    for (entity, transform, source) in ctx.world.query::<(Entity, &Transform3D, &mut AudioSource3D)>().iter() {
        if source.playing.is_none() && ctx.audio.sounds_live.contains(source.sound.id) {
            let offset = transform.position - listener.position;
            let mut params = source.settings.sound;
            let blend = blend(&source.settings);
            params.volume *= mix(1.0, gain(offset.length(), source.settings), blend);
            ctx.audio.backend.begins_later = between.is_some();
            let id = ctx
                .audio
                .play_on(source.sound, params, source.settings.bus, source.settings.effects);
            ctx.audio.backend.begins_later = false;
            if source.priority != crate::audio::DEFAULT_PRIORITY {
                ctx.audio.backend.set_priority(id.0, source.priority);
            }
            source.playing = Some(id);
            ctx.audio.spatial.voices.push(Voice {
                id,
                entity: Some(entity),
                position: transform.position,
                motion: Motion::default(),
                settings: source.settings,
                held: false,
                priority: source.priority,
                muffle: Muffle::default(),
                heard: (params.volume, 0.0),
            });
        }
    }
    // Ambient emitters are placed in absolute coordinates: the ears too.
    let ears = ctx.gfx.world_origin().to_absolute(listener.position);
    ctx.audio
        .update_ambient(ears, listener, velocity, (turn, step), &mut between);
    let mut i = 0;
    while i < ctx.audio.spatial.voices.len() {
        let voice = &mut ctx.audio.spatial.voices[i];
        let mut position = voice.position;
        let mut changed_effects = None;
        let mut changed_priority = None;
        if let Some(entity) = voice.entity {
            match (
                ctx.world.get::<Transform3D>(entity),
                ctx.world.get::<AudioSource3D>(entity),
            ) {
                (Some(transform), Some(source)) if source.playing == Some(voice.id) => {
                    position = transform.position;
                    if ctx.world.has::<crate::hierarchy::Disabled>(entity) {
                        voice.held = true;
                        voice.position = position;
                        let id = voice.id;
                        ctx.audio.backend.hold(id.0, true);
                        i += 1;
                        continue;
                    }
                    if std::mem::take(&mut voice.held) {
                        let id = voice.id;
                        ctx.audio.backend.hold(id.0, false);
                    }
                    let voice = &mut ctx.audio.spatial.voices[i];
                    let looping = voice.settings.sound.looping;
                    if source.settings.effects != voice.settings.effects {
                        changed_effects = Some(source.settings.effects);
                    }
                    voice.settings = source.settings;
                    voice.settings.sound.looping = looping;
                    if source.priority != voice.priority {
                        voice.priority = source.priority;
                        changed_priority = Some(source.priority);
                    }
                }
                _ => {
                    let id = voice.id;
                    ctx.audio.backend.stop(id.0);
                    ctx.audio.spatial.voices.swap_remove(i);
                    continue;
                }
            }
        }
        let voice = &mut ctx.audio.spatial.voices[i];
        let emitter_velocity = voice.motion.advance(position - voice.position, dt, step);
        let offset = position - listener.position;
        let settings = voice.settings;
        let blend = blend(&settings);
        let shift = doppler(offset.normalize_or_zero(), emitter_velocity, velocity, settings.doppler);
        let speed = settings.sound.speed.max(0.01) * mix(1.0, shift, blend);
        voice.position = position;
        let loud = |distance: f32| gain(distance, settings);
        let own_walls = blend * settings.walls.clamp(0.0, 1.0);
        let placed = Placed {
            index: i,
            at: position,
            ear: listener.position,
            walls: own_walls * walls_do,
            loud: &loud,
        };
        muffle(&mut voice.muffle, &mut between, turn, &placed);
        let through = voice.muffle.now;
        let (id, volume, panning) = (
            voice.id,
            settings.sound.volume * through.gain * mix(1.0, loud(offset.length()), blend),
            pan(through.toward, listener.rotation),
        );
        voice.heard = (volume, panning);
        // The mixer knows when a sound ends, whatever speed it was given.
        let finished = ctx.audio.backend.is_virtual(id.0).is_none();
        if let Some(effects) = changed_effects {
            // Kira smooths the change, so a filter can follow the game (a
            // door closing, the camera moving inside).
            ctx.audio.backend.effects(id.0, effects);
        }
        if let Some(priority) = changed_priority {
            ctx.audio.backend.set_priority(id.0, priority);
        }
        ctx.audio.backend.spatialize(id.0, volume, panning, speed, blend);
        let echo = room.sent(through.gain * loud(offset.length())) * own_walls;
        ctx.audio.backend.surround(id.0, through.low_pass_hz, echo);
        ctx.audio.backend.begin(id.0);
        if finished {
            ctx.audio.spatial.voices.swap_remove(i);
        } else {
            i += 1;
        }
    }
    ctx.audio.around.solid = walls;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "audio")]
    #[test]
    fn a_disabled_sources_sound_is_held_where_it_is_and_goes_on() {
        use crate::hierarchy::WorldHierarchy;
        let mut ctx = Ctx::new(0.1, crate::math::Vec2::ZERO);
        ctx.audio.open_offline(48_000);
        // Two seconds, rising from silence: how loud it is tells where it is.
        let ramp: Vec<f32> = (0..96_000).map(|i| i as f32 / 96_000.0).collect();
        let sound = ctx.audio.create(48_000, &ramp);
        let settings = AudioSettings3D {
            max_distance: 1000.0,
            ..Default::default()
        };
        let e = ctx
            .world
            .spawn((Transform3D::default(), AudioSource3D::new(sound, settings)));
        let frames = |ctx: &mut Ctx, n: usize| -> f32 {
            let mut last = 0.0f32;
            for _ in 0..n {
                update_audio3d(ctx);
                ctx.audio.backend.update(0.1);
                last = (ctx.audio.render_offline(0.1).iter()).fold(0.0, |m, s| m.max(s[0].abs()));
            }
            last
        };
        let before = frames(&mut ctx, 5);
        assert!(before > 0.01, "{before}");
        let playing = ctx.world.get::<AudioSource3D>(e).unwrap().playing.unwrap();
        ctx.world.set_disabled(e, true);
        // Longer than what is left of it.
        assert_eq!(frames(&mut ctx, 30), 0.0, "silent");
        ctx.world.set_disabled(e, false);
        let after = frames(&mut ctx, 3);
        assert_eq!(ctx.world.get::<AudioSource3D>(e).unwrap().playing, Some(playing));
        assert!(
            after > before && after < before * 2.5,
            "it goes on: {before} then {after}"
        );
        frames(&mut ctx, 20);
        assert_eq!(ctx.audio.backend.voice_count(), (0, 0), "and ends");
    }

    /// The pitch of a sound that comes straight at the listener, frame by
    /// frame for `seconds`, moved by `place` (the simulation's steps so far)
    /// at `fps` frames a second.
    fn pitches(fps: u32, seconds: f32, place: impl Fn(u32) -> f32) -> Vec<f32> {
        let (mut motion, mut last) = (Motion::default(), place(0));
        let dt = 1.0 / fps as f32;
        (1..=(seconds * fps as f32) as u32)
            .map(|frame| {
                let at = place(frame * 60 / fps);
                let velocity = motion.advance(Vec3::X * (at - last), dt, 1.0 / 60.0);
                last = at;
                doppler(Vec3::X, velocity, Vec3::ZERO, 1.0)
            })
            .collect()
    }

    #[test]
    fn a_steady_movement_in_the_simulation_keeps_a_steady_pitch_at_any_frame_rate() {
        for (speed, fps) in [
            (10.0, 60),
            (10.0, 120),
            (10.0, 144),
            (10.0, 50),
            (60.0, 60),
            (60.0, 144),
        ] {
            let heard = pitches(fps, 1.0, |step| -speed * step as f32 / 60.0);
            let exact = 343.0 / (343.0 - speed);
            // Within a tenth of a semitone once it settled.
            for pitch in &heard[heard.len() / 2..] {
                assert!(
                    (pitch / exact - 1.0).abs() < 0.005,
                    "{speed} m/s at {fps}: {pitch} for {exact}"
                );
            }
        }
    }

    #[test]
    fn a_jump_does_not_change_the_pitch() {
        // Standing still, and moving at 10 m/s: a cut of 50 m after half a second.
        for speed in [0.0, 10.0] {
            for fps in [60, 144] {
                let jump = |step: u32| -speed * step as f32 / 60.0 - if step >= 30 { 50.0 } else { 0.0 };
                let (cut, smooth) = (
                    pitches(fps, 1.0, jump),
                    pitches(fps, 1.0, |step| -speed * step as f32 / 60.0),
                );
                for (cut, smooth) in cut.iter().zip(&smooth) {
                    assert!(
                        (cut / smooth - 1.0).abs() < 0.005,
                        "{speed} m/s at {fps}: {cut} for {smooth}"
                    );
                }
            }
        }
    }

    /// A frame of `1 / fps` seconds, then the positional update.
    fn frame(ctx: &mut Ctx, fps: f32) {
        ctx.time.begin_frame(crate::time::FrameTiming {
            dt: 1.0 / fps,
            seconds: 1.0 / f64::from(fps),
            fixed_steps: 1,
            alpha: 0.0,
            game: 1.0 / f64::from(fps),
        });
        update_audio3d(ctx);
    }

    #[test]
    fn cuts_and_teleports_leave_the_ears_and_a_sound_at_rest_but_movement_is_heard() {
        let mut ctx = Ctx::new(1.0 / 60.0, crate::math::Vec2::ZERO);
        let hum = ctx.audio.create(1000, &[0.0; 1000]);
        let settings = AudioSettings3D {
            sound: SoundParams::default().with_looping(true),
            ..Default::default()
        };
        let source = AudioSource3D::new(hum, settings);
        let drone = ctx.world.spawn((Transform3D::at(Vec3::Z), source));
        let speeds = |ctx: &Ctx| {
            let spatial = &ctx.audio.spatial;
            (spatial.motion.velocity, spatial.voices[0].motion.velocity)
        };
        // The camera is cut, and the drone teleported, back and forth.
        for x in [0.0, 0.0, 50.0, 50.0, 0.0, 0.0] {
            ctx.scene3d.camera.position = Vec3::X * x;
            ctx.world.get_mut::<Transform3D>(drone).unwrap().position = Vec3::new(0.0, x, 1.0);
            frame(&mut ctx, 60.0);
            assert_eq!(speeds(&ctx), (Vec3::ZERO, Vec3::ZERO), "at {x}");
        }
        // At 120 frames a second, both move at 6 m/s in every second frame.
        for i in 0..240 {
            if i % 2 == 0 {
                ctx.scene3d.camera.position.x += 0.1;
                ctx.world.get_mut::<Transform3D>(drone).unwrap().position.y += 0.1;
            }
            frame(&mut ctx, 120.0);
            let (ears, sound) = speeds(&ctx);
            assert!(
                (ears.x - 6.0).abs() < 1.0 && (sound.y - 6.0).abs() < 1.0,
                "{ears} {sound}"
            );
        }
    }

    #[test]
    fn audio_distance_curves_and_boundaries() {
        let mut settings = AudioSettings3D {
            min_distance: 1.0,
            max_distance: 11.0,
            rolloff: AudioRolloff::Linear,
            ..Default::default()
        };
        assert_eq!(gain(0.0, settings), 1.0);
        assert_eq!(gain(6.0, settings), 0.5);
        assert_eq!(gain(11.0, settings), 0.0);
        settings.rolloff = AudioRolloff::Logarithmic;
        assert_eq!(gain(2.0, settings), 0.5);
        settings.rolloff = AudioRolloff::Keyed(&[(0.0, 1.0), (1.0, 0.2)]);
        assert!((gain(6.0, settings) - 0.6).abs() < 1e-6);
    }
    #[test]
    fn audio_pan_and_doppler_follow_listener_orientation_and_velocity() {
        assert_eq!(pan(Vec3::X, Quat::IDENTITY), 1.0);
        assert_eq!(pan(-Vec3::X, Quat::IDENTITY), -1.0);
        assert_eq!(pan(Vec3::ZERO, Quat::IDENTITY), 0.0);
        assert!(doppler(Vec3::X, -Vec3::X * 20.0, Vec3::ZERO, 1.0) > 1.0);
        assert!(doppler(Vec3::X, Vec3::X * 20.0, Vec3::ZERO, 1.0) < 1.0);
        assert_eq!(doppler(Vec3::X, Vec3::X, Vec3::ZERO, 0.0), 1.0);
    }
    #[test]
    fn audio_headless_sources_start_update_and_cleanup_without_device() {
        crate::game::Game::new("audio test", 1, 1)
            .system(|ctx: &mut Ctx| {
                update_audio3d(ctx);
                assert!(ctx.world.query::<&AudioSource3D>().iter().all(|s| s.playing.is_some()));
            })
            .run_headless_with(2, |ctx| {
                let sound = ctx.audio.create(100, &[0.0; 100]);
                let entity = ctx.world.spawn((
                    Transform3D::default(),
                    AudioSource3D::new(sound, AudioSettings3D::default()),
                ));
                update_audio3d(ctx);
                assert_eq!(ctx.audio.spatial.voices.len(), 1);
                ctx.world.get_mut::<Transform3D>(entity).unwrap().position = Vec3::X * 5.0;
                update_audio3d(ctx);
                assert_eq!(ctx.audio.spatial.voices[0].position, Vec3::X * 5.0);
                ctx.world.despawn(entity);
                update_audio3d(ctx);
                assert!(ctx.audio.spatial.voices.is_empty());
            });
    }
    #[cfg(feature = "audio")]
    #[test]
    fn a_positional_sounds_priority_change_applies_while_it_plays() {
        crate::game::Game::new("audio test", 1, 1).run_headless_with(0, |ctx| {
            const RATE: u32 = 48_000;
            let (backend, out) = super::super::Backend::with_buffer_output(RATE);
            ctx.audio = crate::audio::Audio {
                backend,
                ..Default::default()
            };
            ctx.audio.set_voice_limit(1);
            let looping = AudioSettings3D {
                sound: crate::audio::SoundParams::default().with_looping(true),
                ..Default::default()
            };
            let source = |ctx: &mut Ctx, hz: f32, priority: u8| {
                let samples: Vec<f32> = (0..RATE as usize)
                    .map(|i| (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 0.3)
                    .collect();
                let sound = ctx.audio.create(RATE, &samples);
                ctx.world.spawn((
                    Transform3D::default(),
                    AudioSource3D::new(sound, looping).with_priority(priority),
                ))
            };
            let (guard, chaser) = (source(ctx, 300.0, 200), source(ctx, 500.0, 100));
            let frame = |ctx: &mut Ctx| {
                update_audio3d(ctx);
                ctx.audio.advance_mixer(1.0 / 60.0);
                out.render(1.0 / 60.0);
            };
            let playing = |ctx: &Ctx, e| ctx.world.get::<AudioSource3D>(e).unwrap().playing.unwrap();
            frame(ctx);
            let (g, c) = (playing(ctx, guard), playing(ctx, chaser));
            assert!(
                !ctx.audio.is_virtual(g) && ctx.audio.is_virtual(c),
                "the higher priority is heard"
            );
            // The chaser becomes the important one while both play.
            ctx.world.get_mut::<AudioSource3D>(chaser).unwrap().priority = 250;
            frame(ctx);
            assert!(
                ctx.audio.is_virtual(g) && !ctx.audio.is_virtual(c),
                "the raised one takes the voice"
            );
            assert_eq!(playing(ctx, chaser), c, "the same voice, not a restart");
        });
    }
    #[cfg(feature = "audio")]
    #[test]
    fn a_spatial_blend_goes_from_the_place_to_plain_stereo() {
        crate::game::Game::new("audio test", 1, 1).run_headless_with(0, |ctx| {
            const RATE: u32 = 48_000;
            ctx.audio.open_offline(RATE);
            ctx.audio.set_listener(Some(AudioListener3D {
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
            }));
            let sound = ctx.audio.create(RATE, &[0.5; RATE as usize]);
            let settings = AudioSettings3D {
                sound: SoundParams::default().with_looping(true),
                ..Default::default()
            };
            // Two metres to the right: half as loud, on the right.
            let engine = ctx.audio.play_at(sound, Vec3::X * 2.0, settings);
            let mut sides = |blend: f32| {
                ctx.audio.set_spatial_blend(engine, blend);
                let mut last = [0.0; 2];
                for _ in 0..12 {
                    update_audio3d(ctx);
                    ctx.audio.advance_mixer(1.0 / 60.0);
                    last = *ctx.audio.render_offline(1.0 / 60.0).last().unwrap();
                }
                last
            };
            let [left, right] = sides(1.0);
            assert!(left < 0.01 && right > 0.2, "placed: {left} {right}");
            let [flat_left, flat_right] = sides(0.0);
            assert!(
                (flat_left - 0.5).abs() < 0.01 && (flat_right - 0.5).abs() < 0.01,
                "plain: {flat_left} {flat_right}"
            );
            let [left, right] = sides(0.5);
            assert!(
                left > 0.05 && left < flat_left && right > left,
                "between: {left} {right}"
            );
        });
    }
    #[cfg(feature = "audio")]
    #[test]
    fn a_slowed_sound_follows_the_listener_until_it_ends() {
        crate::game::Game::new("audio test", 1, 1).run_headless_with(0, |ctx| {
            const RATE: u32 = 48_000;
            let (backend, out) = super::super::Backend::with_buffer_output(RATE);
            ctx.audio = crate::audio::Audio {
                backend,
                ..Default::default()
            };
            let ears = |turned: f32| {
                Some(AudioListener3D {
                    position: Vec3::ZERO,
                    rotation: Quat::from_rotation_y(turned),
                })
            };
            ctx.audio.set_listener(ears(0.0));
            let sound = ctx.audio.create(RATE, &[0.5; RATE as usize / 2]);
            let playing = ctx.audio.play_at(sound, Vec3::X, AudioSettings3D::default());
            ctx.audio.set_speed(playing, 0.5, 0.0);
            // Left and right at the end of `seconds`.
            let heard = |ctx: &mut Ctx, seconds: f32| {
                let mut last = [0.0; 2];
                for _ in 0..(seconds * 60.0) as u32 {
                    update_audio3d(ctx);
                    ctx.audio.advance_mixer(1.0 / 60.0);
                    last = *out.render(1.0 / 60.0).last().unwrap();
                }
                last
            };
            let [left, right] = heard(ctx, 0.7);
            assert!(right > 0.3 && left < 0.05, "on the right: {left} {right}");
            // Over half of it played, longer than it is at full speed.
            ctx.audio.set_listener(ears(std::f32::consts::PI));
            let [left, right] = heard(ctx, 0.2);
            assert!(left > 0.3 && right < 0.05, "turned round: {left} {right}");
            heard(ctx, 0.3);
            assert!(ctx.audio.spatial.voices.is_empty(), "let go once it ended");
        });
    }
    #[test]
    fn a_scene_load_stops_voices_of_replaced_entities_only() {
        use crate::reflect::WorldReflect;
        crate::game::Game::new("audio test", 1, 1).run_headless_with(0, |ctx| {
            ctx.world.reflect::<Transform3D>();
            let sound = ctx.audio.create(100, &[0.0; 100]);
            let looping = AudioSettings3D {
                sound: crate::audio::SoundParams::default().with_looping(true),
                ..Default::default()
            };
            // The scene has one entity at index 0, without a sound source.
            let e = ctx.world.spawn((Transform3D::default(),));
            let save = ctx.world.save().unwrap();
            ctx.world.insert(e, AudioSource3D::new(sound, looping));
            update_audio3d(ctx);
            assert_eq!(ctx.audio.spatial.voices.len(), 1);
            ctx.world.load(&save).unwrap();
            assert!(ctx.world.is_alive(e), "same id, new entity");
            update_audio3d(ctx);
            assert!(ctx.audio.spatial.voices.is_empty(), "the old entity's voice stops");
        });
    }
}
