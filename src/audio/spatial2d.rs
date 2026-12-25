//! Sounds with a place in a 2D world: [`AudioSource2D`]
//! ([`d2::AudioSource`](crate::d2::AudioSource)). The mixer applies the
//! volume and pan set here once a frame.

use glam::Vec2;
use ponko_ecs::{Component, Entity};

use super::rooms::{Between, Placed, SoundHeard, muffle};
use super::walls::Muffle;
use super::{Audio, AudioBus, AudioEffects, Playing, Sound, SoundParams};
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::hierarchy::Disabled;

/// A sound that comes from where its entity is in a 2D world: a waterfall, a
/// humming lamp, a machine. Give the entity a
/// [`d2::Transform`](crate::d2::Transform) too.
///
/// It starts by itself, follows the entity, and stops with it. As loud as
/// recorded up to [`near`](Self::near), it fades to nothing at
/// [`far`](Self::far), and is heard left or right as it is seen on the
/// screen. The ear is the middle of the camera's view, or where
/// [`Audio::set_listener2d`] puts it; in a split screen, the camera nearest
/// to the sound hears it.
///
/// In level files it's `"AudioSource2D": { "sound": "water.ogg", "looping":
/// true, "near": 80, "far": 600 }`.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx, cave: Vec2) {
/// let drip = ctx.audio.load_sound("drip.ogg");
/// ctx.world.spawn((d2::Transform::at(cave), d2::AudioSource::looping(drip).range(80.0, 600.0)));
/// # }
/// ```
#[derive(Clone, Debug, Component)]
pub struct AudioSource2D {
    /// What it plays. Another one starts from its beginning.
    pub sound: Sound,
    /// Volume, speed and whether it loops. `looping` and `start` are read
    /// when it starts, the rest while it plays.
    pub params: SoundParams,
    /// The bus it plays on, read when it starts. Default `sfx`.
    pub bus: AudioBus,
    /// Its low-pass filter and reverb.
    pub effects: AudioEffects,
    /// Up to this many pixels from the ear it is as loud as recorded.
    /// Default 100.
    pub near: f32,
    /// From this many pixels on it isn't heard. Default 800.
    pub far: f32,
    /// Start somewhere in the sound instead of at its beginning, so that ten
    /// torches with one recording don't hum in step. Default `false`.
    pub random_start: bool,
    /// How important it is against the voice limits, 0 to 255 (see
    /// [`Audio::set_priority`]).
    pub priority: u8,
    /// How much walls and shut doors muffle it, and how much it echoes: 1
    /// (default) like everything else, 0 not at all.
    pub walls: f32,
    playing: Option<(Playing, u32)>,
}

impl AudioSource2D {
    /// Plays `sound` once.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, thud: Sound, at: Vec2) {
    /// ctx.world.spawn((d2::Transform::at(at), d2::AudioSource::new(thud)));
    /// # }
    /// ```
    #[must_use]
    pub fn new(sound: Sound) -> Self {
        Self {
            sound,
            params: SoundParams::default(),
            bus: AudioBus::default(),
            effects: AudioEffects::default(),
            near: 100.0,
            far: 800.0,
            random_start: false,
            priority: super::DEFAULT_PRIORITY,
            walls: 1.0,
            playing: None,
        }
    }

    /// Plays `sound` again and again.
    #[must_use]
    pub fn looping(sound: Sound) -> Self {
        Self {
            params: SoundParams::default().with_looping(true),
            ..Self::new(sound)
        }
    }

    /// The same, as loud as recorded up to `near` pixels away and silent
    /// from `far` on.
    #[must_use]
    pub fn range(self, near: f32, far: f32) -> Self {
        Self { near, far, ..self }
    }

    /// The same, at `volume` (1 is as recorded).
    #[must_use]
    pub fn volume(self, volume: f32) -> Self {
        Self {
            params: self.params.with_volume(volume),
            ..self
        }
    }

    /// The same, starting at a random place of the sound.
    #[must_use]
    pub fn random_start(self) -> Self {
        Self {
            random_start: true,
            ..self
        }
    }

    /// The sound it started, for [`Audio::is_playing`]; `None` until the end
    /// of the first frame.
    #[must_use]
    pub fn playing(&self) -> Option<Playing> {
        self.playing.map(|(playing, _)| playing)
    }

    /// How loud it is `distance` pixels away, 0 to 1: gently to nothing, so
    /// that crossing the edge isn't heard.
    fn gain(&self, distance: f32) -> f32 {
        let near = self.near.max(0.0);
        let t = (distance - near) / (self.far - near).max(1e-3);
        let left = 1.0 - t.clamp(0.0, 1.0);
        if left.is_finite() { left * left } else { 0.0 }
    }
}

/// Between a sound's plain stereo and its placed value.
#[cfg_attr(not(feature = "audio"), allow(dead_code))]

struct Voice {
    id: Playing,
    entity: Entity,
    effects: AudioEffects,
    priority: u8,
    /// What walls leave of it.
    muffle: Muffle,
    /// Its volume and pan at the last update.
    heard: (f32, f32),
}

/// The sounds [`AudioSource2D`]s started.
#[derive(Default)]
pub(crate) struct State2D {
    voices: Vec<Voice>,
    listener: Option<Vec2>,
}

impl State2D {
    pub(super) fn remove(&mut self, id: Playing) {
        self.voices.retain(|v| v.id != id);
    }

    pub(super) fn heard(&self, id: Playing) -> Option<SoundHeard> {
        let voice = self.voices.iter().find(|voice| voice.id == id)?;
        Some(voice.muffle.heard(voice.heard))
    }
}

impl Audio {
    /// Puts the ear for [`d2::AudioSource`](crate::d2::AudioSource)s
    /// somewhere other than the middle of the camera's view, for example on
    /// the player. `None` goes back to the camera.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, player: Vec2) {
    /// ctx.audio.set_listener2d(Some(player));
    /// # }
    /// ```
    pub fn set_listener2d(&mut self, at: Option<Vec2>) {
        self.placed2d.listener = at;
    }
}

/// How far to a side a sound at the edge of the view is heard: not wholly in
/// one ear, which is tiring with headphones.
const WIDEST: f32 = 0.8;

/// The ear, for the walls around it: in a split screen, the first camera's.
fn ear(ctx: &Ctx) -> Vec2 {
    let seen = || ctx.view2d(0).map(|(_, camera)| camera.visible_rect().center());
    ctx.audio.placed2d.listener.or_else(seen).unwrap_or(Vec2::ZERO)
}

/// Volume and pan of `source` at `at`, for the camera that hears it best, and
/// how far to its side a sound is heard halfway.
fn heard(ctx: &Ctx, source: &AudioSource2D, at: Vec2) -> (f32, f32, f32) {
    let mut best = (0.0, 0.0, 1.0);
    let mut index = 0;
    while let Some((_, camera)) = ctx.view2d(index) {
        index += 1;
        let view = camera.visible_rect();
        let ear = ctx.audio.placed2d.listener.unwrap_or(view.center());
        let gain = source.gain(at.distance(ear));
        if gain > best.0 || index == 1 {
            let aside = at.x - ear.x;
            let half = (view.size().x * 0.5).max(1.0);
            best = (gain, (aside / half).clamp(-1.0, 1.0) * WIDEST, half);
        }
    }
    best
}

/// The world went back in time: a looping sound that ended since, with its
/// entity, starts again.
pub(crate) fn went_back(ctx: &mut Ctx) {
    let voices = &ctx.audio.placed2d.voices;
    let lost = |id: Playing| voices.iter().all(|voice| voice.id != id);
    for source in ctx.world.query::<&mut AudioSource2D>().iter() {
        if source.params.looping && source.playing().is_some_and(lost) {
            source.playing = None;
        }
    }
}

/// Starts, moves and stops the sounds of [`AudioSource2D`]s, once a frame
/// when everything is where it is drawn. Allocates only as sounds start.
pub(crate) fn update_audio2d(ctx: &mut Ctx) {
    let (ear, dt) = (ear(ctx), ctx.time.dt());
    let turn = ctx.audio.around.turn(dt, false);
    #[allow(unused_mut)] // only physics has walls
    let mut walls = ctx.audio.around.flat.take();
    #[allow(unused_mut)]
    let mut between: Option<&mut dyn Between> = None;
    #[cfg(feature = "physics")]
    if crate::audio::walls::Space::fixed_changes(&ctx.physics) > 0 {
        let walls = walls.get_or_insert_with(|| Box::new(crate::audio::walls::Walls::new::<crate::d2::Physics>()));
        walls.advance(&ctx.physics, ear.extend(0.0), dt);
    }
    let mut fresh = Vec::new();
    for (entity, source) in ctx.world.query::<(Entity, &AudioSource2D)>().iter() {
        let begun = source.playing.is_some_and(|(_, sound)| sound == source.sound.id);
        if !begun && ctx.audio.sounds_live.contains(source.sound.id) {
            fresh.push(entity);
        }
    }
    for entity in fresh {
        let (Some(source), Some(at)) = (
            ctx.world.get::<AudioSource2D>(entity),
            ctx.world.get::<Transform2D>(entity),
        ) else {
            continue;
        };
        let (gain, ..) = heard(ctx, source, at.position);
        let mut params = source.params;
        params.volume *= gain;
        if source.random_start {
            let length = source.sound.seconds().max(1e-3);
            params.start = ctx.random().of(entity).range(0.0, length);
        }
        let (sound, bus, effects, priority, old) = (
            source.sound,
            source.bus,
            source.effects,
            source.priority,
            source.playing(),
        );
        if let Some(old) = old {
            ctx.audio.stop(old);
        }
        ctx.audio.backend.begins_later = walls.is_some();
        let id = ctx.audio.play_on(sound, params, bus, effects);
        ctx.audio.backend.begins_later = false;
        ctx.audio.backend.set_priority(id.0, priority);
        if let Some(source) = ctx.world.get_mut::<AudioSource2D>(entity) {
            source.playing = Some((id, sound.id));
        }
        ctx.audio.placed2d.voices.push(Voice {
            id,
            entity,
            effects,
            priority,
            muffle: Muffle::default(),
            heard: (params.volume, 0.0),
        });
    }
    #[cfg(feature = "physics")]
    let mut within;
    #[cfg(feature = "physics")]
    if let Some(walls) = &mut walls {
        within = crate::audio::rooms::In {
            walls,
            space: &ctx.physics,
        };
        between = Some(&mut within);
    }
    let measured = between.as_deref().map(Between::room);
    crate::audio::rooms::follow_room(&mut ctx.audio, &ctx.world, ear.extend(0.0), measured, false, dt);
    let room = ctx.audio.around.echo();
    let mut i = 0;
    while let Some(voice) = ctx.audio.placed2d.voices.get(i) {
        let (id, entity) = (voice.id, voice.entity);
        let source = ctx
            .world
            .get::<AudioSource2D>(entity)
            .filter(|s| s.playing() == Some(id));
        let (Some(source), Some(at)) = (source, ctx.world.get::<Transform2D>(entity)) else {
            ctx.audio.stop(id);
            continue;
        };
        let held = ctx.world.has::<Disabled>(entity);
        let (gain, straight, half) = heard(ctx, source, at.position);
        let (volume, speed) = (source.params.volume * gain, source.params.speed.max(0.01));
        let own_walls = source.walls.clamp(0.0, 1.0);
        let reach = AudioSource2D {
            playing: None,
            ..*source
        };
        let loud = |distance: f32| reach.gain(distance);
        let placed = Placed {
            index: i,
            at: at.position.extend(0.0),
            ear: ear.extend(0.0),
            walls: own_walls * ctx.audio.around.walls,
            loud: &loud,
        };
        let (effects, priority) = (source.effects, source.priority);
        let voice = &mut ctx.audio.placed2d.voices[i];
        muffle(&mut voice.muffle, &mut between, turn, &placed);
        let through = voice.muffle.now;
        let pan = if through.gain < 1.0 {
            // From the door it comes through.
            let aside = through.toward.x * placed.at.distance(placed.ear);
            (aside / half).clamp(-1.0, 1.0) * WIDEST
        } else {
            straight
        };
        let volume = volume * through.gain;
        voice.heard = (volume, pan);
        let backend = &mut ctx.audio.backend;
        if effects != voice.effects {
            voice.effects = effects;
            backend.effects(id.0, effects);
        }
        if priority != voice.priority {
            voice.priority = priority;
            backend.set_priority(id.0, priority);
        }
        backend.hold(id.0, held);
        backend.spatialize(id.0, volume, pan, speed, 1.0);
        let echo = room.sent(through.gain * gain) * own_walls;
        backend.surround(id.0, through.low_pass_hz, echo);
        backend.begin(id.0);
        if backend.is_virtual(id.0).is_none() {
            ctx.audio.placed2d.voices.swap_remove(i);
        } else {
            i += 1;
        }
    }
    ctx.audio.around.flat = walls;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::vec2;

    #[test]
    fn a_sound_is_heard_from_where_it_is_seen() {
        crate::game::Game::new("Sound", 800, 600).run_headless_with(0, |ctx| {
            let sound = ctx.audio.create(1000, &[0.0; 1000]);
            let source = AudioSource2D::looping(sound).range(100.0, 500.0);
            let middle = ctx.camera.visible_rect().center();
            assert_eq!(heard(ctx, &source, middle), (1.0, 0.0, 400.0));
            let (near, right, _) = heard(ctx, &source, middle + vec2(200.0, 0.0));
            assert!(near < 1.0 && near > 0.0 && right > 0.3, "{near} {right}");
            assert_eq!(heard(ctx, &source, middle + vec2(-200.0, 0.0)), (near, -right, 400.0));
            assert_eq!(heard(ctx, &source, middle + vec2(0.0, 900.0)).0, 0.0);
            // From the player instead of the camera.
            ctx.audio.set_listener2d(Some(middle + vec2(200.0, 0.0)));
            assert_eq!(heard(ctx, &source, middle + vec2(200.0, 0.0)), (1.0, 0.0, 400.0));
        });
    }
}
