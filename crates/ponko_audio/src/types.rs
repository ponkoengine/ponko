//! What the calls of the sound service take and give.

use crate::AudioBus;

/// A loaded sound. Cheap to copy. Get one from
/// `Audio::load_sound` or
/// `Audio::create`.
///
/// ```
/// use ponko::prelude::*;
///
/// Game::new("Beep", 1, 1).run_headless_with(0, |ctx| {
///     let silence = ctx.audio.create(1_000, &[0.0; 500]);
///     assert_eq!(silence.seconds(), 0.5);
///     assert!(ctx.audio.is_live(silence));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Sound {
    #[doc(hidden)]
    pub id: u32,
    /// Length in seconds.
    seconds: f32,
}

// A sound's length is never NaN, so equality is an equivalence.
impl Eq for Sound {}

impl std::hash::Hash for Sound {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Equal sounds have equal ids; the length comes with the id.
        self.id.hash(state);
    }
}

impl Sound {
    #[doc(hidden)]
    #[must_use]
    pub const fn new(id: u32, seconds: f32) -> Self {
        Self { id, seconds }
    }

    /// Length in seconds.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(sound: Sound) {
    /// println!("{:.1} s", sound.seconds());
    /// # }
    /// ```
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.seconds
    }
}

/// A sound that was started, to stop it later with
/// `Audio::stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Playing(#[doc(hidden)] pub u64);

/// Optional settings for `Audio::play_ex`.
///
/// It can gain fields in a minor release, so build it from `default()` and
/// the `with_*` methods:
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, music: Sound) {
/// ctx.audio.play_ex(music, SoundParams::default().with_volume(0.5).with_looping(true));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundParams {
    /// 0 is silent, 1 (default) is as recorded.
    pub volume: f32,
    /// Playback speed, which also changes the pitch: 2 is twice as fast
    /// and an octave higher. Default 1.
    pub speed: f32,
    /// Start over at the end, for music and ambience. Default `false`.
    pub looping: bool,
    /// Where it is heard between the speakers: -1 left, 0 (default) the
    /// middle, 1 right. A sound in the 3D world has its place instead, as
    /// far as its `spatial_blend` goes.
    pub pan: f32,
    /// Seconds into the sound to start from, with a 10 ms fade in so it
    /// doesn't click. Default 0. Past the end, a one-shot ends at once and a
    /// looping sound wraps into its loop.
    pub start: f32,
}

impl Default for SoundParams {
    fn default() -> Self {
        Self {
            volume: 1.0,
            speed: 1.0,
            looping: false,
            pan: 0.0,
            start: 0.0,
        }
    }
}

impl SoundParams {
    /// The same, at `volume` (0 is silent, 1 as recorded).
    #[must_use]
    pub const fn with_volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    /// The same, at playback `speed` (2 is twice as fast and an octave higher).
    #[must_use]
    pub const fn with_speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// The same, starting over at the end when `looping`.
    ///
    /// ```
    /// let p = ponko::prelude::SoundParams::default().with_speed(2.0).with_looping(true);
    /// assert_eq!((p.volume, p.speed, p.looping), (1.0, 2.0, true));
    /// ```
    #[must_use]
    pub const fn with_looping(mut self, looping: bool) -> Self {
        self.looping = looping;
        self
    }

    /// The same, heard from `pan`: -1 left, 0 the middle, 1 right.
    #[must_use]
    pub const fn with_pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }

    /// The same, starting `seconds` into the sound.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, rain: Sound) {
    /// // Two rains of one recording, left and right, not in step.
    /// let rainy = SoundParams::default().with_looping(true);
    /// ctx.audio.play_ex(rain, rainy.with_pan(-0.6));
    /// ctx.audio.play_ex(rain, rainy.with_pan(0.6).with_start(rain.seconds() / 2.0));
    /// # }
    /// ```
    #[must_use]
    pub const fn with_start(mut self, seconds: f32) -> Self {
        self.start = seconds;
        self
    }
}

/// A sound that was started: what `Audio::started` lists, so a test (or
/// a tool) can see what a game played, headless runs included.
///
/// ```
/// use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let beep = ctx.audio.create(8000, &[0.0; 800]);
///     let playing = ctx.audio.play_ex(beep, SoundParams::default().with_volume(0.5));
///     let started = ctx.audio.started()[0];
///     assert_eq!((started.playing, started.sound, started.volume), (playing, beep, 0.5));
///     assert_eq!(started.bus, ctx.audio.bus("sfx"));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SoundStarted {
    /// Its handle, as the play call returned it (headless runs hand out
    /// handles too, a different one for each sound).
    pub playing: Playing,
    /// The sound.
    pub sound: Sound,
    /// The bus it plays on: `sfx` for `Audio::play` and `Audio::play_ex`.
    pub bus: AudioBus,
    /// Its volume, 0 to 1 as asked for; for a sound played at a point in the
    /// 3D world, with the distance's fall-off applied at the start.
    pub volume: f32,
    /// Its speed (and pitch), 1 as recorded.
    pub speed: f32,
    /// Whether it starts over at its end.
    pub looping: bool,
}

impl SoundStarted {
    #[doc(hidden)]
    #[must_use]
    pub const fn new(playing: Playing, sound: Sound, bus: AudioBus, volume: f32, speed: f32, looping: bool) -> Self {
        Self {
            playing,
            sound,
            bus,
            volume,
            speed,
            looping,
        }
    }
}

/// What became of a sound that was started, from `Audio::state`.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::audio::SoundState;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let line = ctx.audio.create(8000, &[0.0; 800]);
///     let playing = ctx.audio.play(line);
///     assert_eq!(ctx.audio.state(playing), SoundState::Playing);
///     ctx.audio.stop(playing);
///     assert_eq!(ctx.audio.state(playing), SoundState::Ended);
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SoundState {
    /// Playing (also while it fades out, or is held by a paused bus). A
    /// headless run plays every sound like this, in silence.
    Playing,
    /// Followed but not heard: over the voice limits (`Audio::set_voice_limit`),
    /// too quiet or far away to hear, or there is no output device. It ends
    /// when it would have.
    Virtual,
    /// Waiting for the player's first click or key press in a browser.
    Waiting,
    /// Over: played to its end or stopped.
    Ended,
}

/// An event (`ctx.events`): a sound is over. Each
/// is sent once, at the start of the next frame (the next tick in a headless
/// run), for every sound that was started: also for virtual ones, and in
/// headless runs, which play each sound for its length without a sound.
///
/// Sounds run by the frame's clock, not the simulation's: in a game with
/// rollback, don't let the simulation depend on it.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::audio::SoundEnded;
///
/// struct Dialogue { lines: Vec<Sound>, speaking: Option<Playing> }
///
/// fn next_line(ctx: &mut Ctx) {
///     let over = ctx.events.read::<SoundEnded>().iter().map(|e| e.playing).collect::<Vec<_>>();
///     let dialogue = ctx.world.resource_mut::<Dialogue>();
///     if dialogue.speaking.is_some_and(|line| over.contains(&line)) {
///         dialogue.speaking = (!dialogue.lines.is_empty()).then(|| ctx.audio.play(dialogue.lines.remove(0)));
///     }
/// }
///
/// let world = Game::new("t", 1, 1)
///     .sim_system(next_line)
///     .run_headless_with(60, |ctx| {
///         let mut lines: Vec<Sound> = (0..3).map(|_| ctx.audio.create(1000, &[0.0; 200])).collect();
///         let speaking = Some(ctx.audio.play(lines.remove(0)));
///         ctx.world.insert_resource(Dialogue { lines, speaking });
///     });
/// let dialogue = world.resource::<Dialogue>();
/// assert!(dialogue.lines.is_empty() && dialogue.speaking.is_none(), "all three lines were said");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SoundEnded {
    /// Its handle, as the play call returned it.
    pub playing: Playing,
    /// The sound it played.
    pub sound: Sound,
    /// `false` if it played to its end; `true` if it was cut off: stopped,
    /// faded out, its sound freed, its entity gone, its stream broken, or
    /// asked for before a browser allowed sound.
    pub stopped: bool,
}

/// The priority a sound plays at unless `Audio::set_priority` says
/// otherwise: the middle of 0–255.
pub const DEFAULT_PRIORITY: u8 = 128;

/// An output device sound can play on.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     ctx.audio.open_offline(48_000);
///     let devices = ctx.audio.output_devices();
///     assert!(devices[0].default);
/// });
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct AudioDevice {
    /// What the system calls it, stable across runs where the system can
    /// manage it: save this in the settings.
    pub id: String,
    /// Its name, to show the player.
    pub name: String,
    /// Whether it is the system's default output.
    pub default: bool,
}

/// Something that happened to the output this frame. As JSON (the C
/// API's form): `{"lost": "name"}` or `{"switched": "name"}`.
///
/// ```
/// use ponko::audio::AudioDeviceEvent;
/// let e = AudioDeviceEvent::Switched("Speakers".into());
/// assert!(matches!(e, AudioDeviceEvent::Switched(name) if name == "Speakers"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AudioDeviceEvent {
    /// The device playing (named) went away; a `Switched` follows once
    /// sound plays again.
    Lost(String),
    /// Sound plays on this device (named) now: the system's default after
    /// a loss, the chosen device when it came back, or a new choice.
    Switched(String),
}

/// What `import.json` says of a sound.
#[doc(hidden)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Tune {
    pub volume: Option<f32>,
    pub vary: f32,
    /// In seconds of the file, as `trim` is.
    pub loops: Option<(f64, f64)>,
    /// The part that is used.
    pub trim: Option<(f64, f64)>,
}

/// The highest cutoff: nothing is taken away.
#[doc(hidden)]
pub const OPEN_HZ: f32 = 20_000.0;

#[doc(hidden)]
#[must_use]
pub fn mix(plain: f32, placed: f32, blend: f32) -> f32 {
    plain + (placed - plain) * blend
}
