//! [`Audio`], the sound service at `ctx.audio`: sound effects and music,
//! played with `kira`.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     let hit = ctx.audio.load_sound("hit.ogg");
//!     ctx.audio.play(hit);
//!     let music = ctx.audio.load_sound("theme.ogg");
//!     ctx.audio.play_ex(music, SoundParams::default().with_volume(0.5).with_looping(true));
//! }
//! ```
//!
//! See [Audio](https://ponko.dev/guide/audio.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! **What lives here:** loading and creating sounds ([`Audio::load_sound`],
//! [`Audio::create`], [`Audio::load_stream`]), playing them
//! ([`Audio::play`], [`Audio::play_ex`], [`Audio::play_on`], and
//! `Audio::play_at` for a point in the 3D world, feature `3d`), the handles of what is
//! playing ([`Audio::stop`], [`Audio::set_effects`]), the mixer (buses
//! with [`Audio::bus`], [`Audio::set_bus_volume`], [`Audio::mute_bus`];
//! the bus tree, [`BusEffect`] chains and [`Ducking`];
//! [`MixerSnapshot`]s; [`Audio::load_mixer`] for a mixer file and
//! [`MixerState`] for the settings) and the 3D listener
//! (`Audio::set_listener`, feature `3d`).
//!
//! **When to call it:** load in setup and keep the [`Sound`] handles; play,
//! stop and mix from any system. It only borrows `ctx.audio`, so a sound can
//! be played while iterating `ctx.ui.events()` or a `ctx.world` query.
//!
//! **What it needs:** the `audio` feature and an output device to be heard.
//! The device opens the first time a sound is loaded or played. If there is
//! none (servers, CI), the feature is off, or the run is headless,
//! everything here still works and is simply silent (a game with a window
//! built without the feature says so once, on its first sound), so game
//! code never needs a special case. Sounds with a place in a 2D world are
//! [`d2::AudioSource`](crate::d2::AudioSource)s; those in 3D need the `3d` feature.

#![deny(missing_docs)]

#[cfg(feature = "3d")]
mod ambient;
#[cfg(feature = "3d")]
pub(crate) mod spatial;
pub(crate) mod spatial2d;
use crate::error::OrPanic as _;
#[cfg(feature = "3d")]
pub use ambient::{AmbientEmitter, AmbientHeard, AmbientId, AmbientShape, AmbientStats};
#[cfg(feature = "3d")]
pub use spatial::AudioRolloff;
#[cfg(feature = "3d")]
pub(crate) use spatial::*;
pub use spatial2d::AudioSource2D;
pub(crate) use spatial2d::update_audio2d;

mod device;
mod mixer;
mod mixer_file;
pub(crate) mod music;
mod pause;
mod rooms;
mod session;
mod snapshots;
mod voices;
// Walls are bodies: without physics there are none to hear through.
#[cfg(all(test, feature = "audio"))]
mod completeness_render_tests;
#[cfg(all(test, feature = "audio"))]
mod mixer_render_tests;
#[cfg_attr(not(any(feature = "physics", feature = "physics3d")), allow(dead_code))]
pub(crate) mod walls;

pub use music::Song;
use ponko_audio::backend;
#[cfg(target_arch = "wasm32")]
pub(crate) use ponko_audio::silence_page;
pub use ponko_audio::{
    AudioBus, AudioDevice, AudioDeviceEvent, AudioEffects, BusEffect, BusSnapshot, CompressorEffect, DEFAULT_PRIORITY,
    DelayEffect, Ducking, EffectOverride, FilterEffect, FilterMode, MixerSnapshot, PitchShiftEffect, Playing, Quantize,
    ReverbEffect, Sound, SoundEnded, SoundParams, SoundStarted, SoundState,
};
pub use rooms::{Echo, RoomEcho, SoundHeard, SoundRoom};
pub use session::AudioSessionCategory;
pub use snapshots::{MixerState, SavedBus, SavedSnapshot, SnapshotId, SnapshotRef};
pub use voices::VoiceCount;

/// The player: kira, or the silent stand-in without the `audio` feature.
pub(crate) use ponko_audio::backend::Audio as Backend;

/// Sounds, playing handles, buses and the listener: `ctx.audio`.
///
/// Every call is spelled here: [`load_sound`](Self::load_sound) and
/// [`play`](Self::play) as `ctx.audio.load_sound(..)` and `ctx.audio.play(..)`.
///
/// - **What lives here:** loading and creating sounds, playing them (also
///   at a point in the 3D world), the handles of what is playing, mixer
///   buses and the 3D listener.
/// - **When to call it:** load in setup and keep the [`Sound`] handles;
///   play, stop and mix from any system. It borrows only `ctx.audio`, so a
///   sound can play while `ctx.ui.events()` or a `ctx.world` query is
///   being read.
/// - **What it needs:** the `audio` feature and an output device to be
///   heard. Without them, and in headless runs, every call still works and
///   is silent. Positional sound needs the `3d` feature.
///
/// ```
/// use ponko::prelude::*;
///
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let beep = ctx.audio.create(8000, &[0.0; 800]);
///     let music = ctx.audio.bus("music");
///     ctx.audio.set_bus_volume(music, 0.5);
///     let playing = ctx.audio.play_on(beep, SoundParams::default(), music, ponko::audio::AudioEffects::default());
///     ctx.audio.stop(playing);
/// });
/// ```
#[derive(Default)]
pub struct Audio {
    /// Keep the sound of a hidden web page playing.
    pub(crate) play_while_hidden: bool,
    /// The mixer: kira, or the silent stand-in without the `audio` feature.
    pub(crate) backend: Backend,
    /// The ear, and the sounds placed around it.
    #[cfg(feature = "3d")]
    pub(crate) spatial: spatial::SpatialState,
    /// The game's sounds, by id, live or freed.
    pub(crate) sounds_live: ponko_base::slots::SlotLiveSet,
    /// Sounds and streams loaded from files, by origin: loading one again
    /// returns the same handle.
    pub(crate) loaded: crate::asset_cache::AssetCache<Sound>,
    /// Their file names, by which the world saves the sounds in it.
    pub(crate) names: crate::reflect::SoundNames,
    /// Where named assets come from, shared with the other loading services.
    pub(crate) asset_sources: crate::assets::SharedSources,
    pub(crate) imports: crate::import::Imports,
    /// Hot reload: which files sounds came from.
    pub(crate) watcher: crate::hot_reload::SharedWatcher,
    /// The game's pause, as the sounds follow it.
    pub(crate) game_pause: pause::GamePause,
    /// No window: nothing is played.
    pub(crate) headless: bool,
    /// How many handles were given out for sounds that are dropped.
    pub(crate) silent: u64,
    /// The sounds started since the last tick ended or frame began ([`Audio::started`]).
    pub(crate) started: Vec<SoundStarted>,
    /// A rollback simulates a tick again: sounds started now were heard
    /// the first time, so they are dropped.
    pub(crate) replaying: bool,
    /// When each live sound was made and which file it came from.
    pub(crate) ledger: crate::inventory::Ledger,
    /// The music as the game side follows it.
    pub(crate) music: music::MusicModel,
    /// Mixing into memory ([`Audio::open_offline`]): played even when headless.
    pub(crate) offline: bool,
    pub(crate) offline_rate: u32,
    /// The device asked for ([`Audio::set_output_device`]).
    pub(crate) chosen_device: Option<String>,
    /// Loop points by sound id ([`Audio::set_loop`]).
    pub(crate) loops: std::collections::HashMap<u32, (f32, Option<f32>)>,
    /// The sounds of `AudioSource2D`s.
    pub(crate) placed2d: spatial2d::State2D,
    /// The walls and rooms around the ear.
    pub(crate) around: rooms::Surroundings,
    /// Ambient emitters and their grid ([`Audio::add_ambient`]).
    #[cfg(feature = "3d")]
    pub(crate) ambient: ambient::AmbientState,
}

/// What the fuzz target `sound` does with the bytes of a sound file: every
/// way the engine reads one (decoded whole, in slices, streamed from memory
/// and as a video's soundtrack is) must refuse it with an error or accept
/// it, never crash, hang or allocate without bound. Returns the frames and
/// sample rate of the whole decode when it accepted the file; the target
/// checks them against the limits of `sound_file`.
#[cfg(all(fuzzing, feature = "audio"))]
#[doc(hidden)]
pub fn fuzz_sound(bytes: &[u8]) -> Option<(u64, u32)> {
    let decoded = backend::decode_detached(bytes.to_vec())
        .ok()
        .map(|sound| (sound.frames.len() as u64, sound.sample_rate));
    let _ = backend::Audio::default().stream_bytes(bytes.to_vec());
    ponko_audio::stream_decoder::fuzz_stream(bytes);
    ponko_audio::chunked::fuzz_stream(bytes);
    decoded
}

/// What the fuzz target `webm_audio` does with the bytes of a WebM file:
/// what a video reads before its soundtrack (the container's tracks), then
/// the soundtrack as a video plays it (its header read, then decoded a
/// packet at a time with seeks and a loop). The soundtrack runs even when
/// the track check would refuse the file, so the fuzzer reaches the audio
/// decoder without having to build a valid picture track first.
#[cfg(all(fuzzing, feature = "audio", feature = "video"))]
#[doc(hidden)]
pub fn fuzz_webm_audio(bytes: &[u8]) {
    let shared: std::sync::Arc<[u8]> = bytes.into();
    let seconds = crate::video::fuzz_tracks(&shared).unwrap_or(0.0);
    let _ = backend::Audio::default().soundtrack(shared, seconds as f32);
    ponko_audio::chunked::fuzz_stream(bytes);
}

/// The error for a sound file that didn't decode: the decoder's words, what
/// the file looks like instead, and the formats that load.
pub(crate) fn sound_error(
    path: &str,
    origin: &crate::assets::Origin,
    sniff: &crate::assets::sniff::Sniff,
    detail: &str,
) -> crate::error::Error {
    let what = match origin {
        crate::assets::Origin::File(file) => format!("{:?}", file.display().to_string()),
        crate::assets::Origin::Source { .. } => origin.describe(path),
    };
    crate::error::Error::decode(path, crate::assets::sniff::not_a_sound(&what, sniff, detail))
}

fn not_decoded(sniff: &crate::assets::sniff::Sniff, detail: &str) -> crate::error::Error {
    let text = crate::assets::sniff::not_a_sound("the sound", sniff, detail);
    crate::error::Error::new(crate::error::ErrorKind::Decode, text)
}

/// The samples in a sound file, for drawing its waveform or measuring it.
/// Playing one needs no samples: see [`Audio::load_sound`].
///
/// ```no_run
/// use ponko::audio::SoundSamples;
///
/// let samples = SoundSamples::decode(std::fs::read("assets/coin.wav")?)?;
/// let peak = samples.frames.iter().flatten().fold(0.0f32, |m, s| m.max(s.abs()));
/// println!("{:.1} s, as loud as {peak}", samples.seconds());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg(feature = "audio")]
#[derive(Debug, Clone, PartialEq)]
pub struct SoundSamples {
    /// Frames a second.
    pub rate: u32,
    /// Left and right, in -1..1. A mono file has the same in both.
    pub frames: Vec<[f32; 2]>,
}

#[cfg(feature = "audio")]
impl SoundSamples {
    /// Decodes the bytes of a sound file, of any kind
    /// [`Audio::load_sound`] reads, on any thread.
    ///
    /// # Errors
    /// [`Decode`](crate::error::ErrorKind::Decode) if it can't be decoded.
    pub fn decode(bytes: Vec<u8>) -> Result<Self, crate::error::Error> {
        let sniff = crate::assets::sniff::Sniff::of(&bytes);
        let sound = decode_sound(bytes).map_err(|e| not_decoded(&sniff, &e))?;
        Ok(Self {
            rate: sound.sample_rate,
            frames: sound.frames.iter().map(|f| [f.left, f.right]).collect(),
        })
    }

    /// Length in seconds.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.frames.len() as f32 / self.rate.max(1) as f32
    }
}

/// A sound decoded on a worker thread, for [`Audio::adopt_decoded`].
pub(crate) type DecodedSound = backend::Decoded;

/// Decodes a sound file's bytes on any thread, as [`Audio::load_sound`] does
/// (nothing without the `audio` feature).
pub(crate) fn decode_sound(bytes: Vec<u8>) -> Result<DecodedSound, String> {
    backend::decode_detached(bytes)
}

/// What `import.json` says of a sound, as the player takes it.
fn tuning(said: &crate::import::SoundSettings) -> ponko_audio::Tune {
    let pair = |[start, end]: [f64; 2]| (start, end);
    ponko_audio::Tune {
        volume: said.volume,
        vary: said.vary.unwrap_or(0.0),
        loops: said.loops.map(pair),
        trim: said.trim.map(pair),
    }
}

impl Audio {
    /// Loads a sound from an [added asset source](crate::assets::Assets::add_source) or the
    /// `assets/` folder: OGG Vorbis, MP3, FLAC, WAV (PCM, float or IMA
    /// ADPCM) or AIFF, told apart by their first bytes. Loading the same file
    /// again returns the same handle. Only a file from `assets/` is hot reloaded.
    ///
    /// Loop points in a WAV, OGG Vorbis or FLAC file become the sound's, as if
    /// [`set_loop`](Self::set_loop) had been called with them.
    ///
    /// Without the `audio` feature nothing is decoded: the file only has to
    /// exist, and the sound lasts zero seconds.
    ///
    /// # Panics
    /// With a clear message if the file is missing or, with the `audio`
    /// feature, can't be decoded.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let hit = ctx.audio.load_sound("hit.ogg");
    /// ctx.audio.play(hit);
    /// # }
    /// ```
    #[track_caller]
    pub fn load_sound(&mut self, path: &str) -> Sound {
        self.try_load_sound(path).or_panic()
    }

    /// [`load_sound`](Self::load_sound) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound),
    /// [`Io`](crate::error::ErrorKind::Io), or (with the `audio` feature)
    /// [`Decode`](crate::error::ErrorKind::Decode) if it can't be decoded.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     if let Ok(music) = ctx.audio.try_load_sound("music/bonus.ogg") {
    ///         ctx.audio.play(music);
    ///     }
    /// });
    /// ```
    pub fn try_load_sound(&mut self, path: &str) -> Result<Sound, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_sound", path);
        let found = match self
            .loaded
            .lookup(&self.asset_sources, path, crate::asset_cache::AssetKind::Sound)?
        {
            crate::assets::Lookup::Cached(_, sound) => return Ok(sound),
            crate::assets::Lookup::Found(found) => found,
        };
        let said = self.settings(path)?;
        if said.stream == Some(true) {
            return self.open_stream(path, found, &said);
        }
        let origin = found.origin.clone();
        let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
        let sniff = crate::assets::sniff::Sniff::of(&bytes);
        let (id, _) = self
            .backend
            .load(bytes)
            .map_err(|e| sound_error(path, &origin, &sniff, &e))?;
        let seconds = self.backend.tune(id, tuning(&said));
        self.backend.check_loop(id, path);
        let sound = Sound::new(id, seconds);
        self.sounds_live.insert(id);
        self.ledger.own(crate::inventory::AssetClass::Sound, id, path);
        self.loaded
            .insert(origin.clone(), crate::asset_cache::AssetKind::Sound, sound);
        self.names.set(id, path, sound);
        if let crate::assets::Origin::File(file) = origin {
            self.watcher.watch(path, file, crate::hot_reload::Asset::Sound(id));
        }
        Ok(sound)
    }

    /// Loads a sound from the bytes of a sound file, of any kind
    /// [`load_sound`](Self::load_sound) reads: one that was downloaded, or
    /// that a tool shows. Every call makes a new sound;
    /// [`free`](Self::free) it when it isn't needed any more.
    ///
    /// # Errors
    /// [`Decode`](crate::error::ErrorKind::Decode) if it can't be decoded
    /// (never without the `audio` feature).
    pub fn load_sound_bytes(&mut self, bytes: Vec<u8>) -> Result<Sound, crate::error::Error> {
        let sniff = crate::assets::sniff::Sniff::of(&bytes);
        let (id, seconds) = self.backend.load(bytes).map_err(|e| not_decoded(&sniff, &e))?;
        self.sounds_live.insert(id);
        self.ledger.made(crate::inventory::AssetClass::Sound, id);
        Ok(Sound::new(id, seconds))
    }

    /// Whether [`load_sound`](Self::load_sound) has the file at `origin`.
    pub(crate) fn has_loaded(&self, origin: &crate::assets::Origin) -> bool {
        self.loaded.get(origin, crate::asset_cache::AssetKind::Sound).is_some()
    }

    /// Adds a sound an asset group read and [decoded](decode_sound)
    /// on a worker, as [`try_load_sound`](Self::try_load_sound) would have: cached by
    /// where it came from (one loaded meanwhile is kept instead), and
    /// watched if it came from `assets/`.
    /// Returns the sound if this made it, `None` if it was loaded already.
    pub(crate) fn adopt_decoded(
        &mut self,
        path: &str,
        origin: crate::assets::Origin,
        data: DecodedSound,
    ) -> Result<Option<Sound>, crate::error::Error> {
        if self.has_loaded(&origin) {
            return Ok(None);
        }
        let said = self.settings(path)?;
        let (id, _) = self.backend.load_decoded(data);
        let seconds = self.backend.tune(id, tuning(&said));
        self.backend.check_loop(id, path);
        let sound = Sound::new(id, seconds);
        self.sounds_live.insert(id);
        self.ledger.own(crate::inventory::AssetClass::Sound, id, path);
        self.loaded
            .insert(origin.clone(), crate::asset_cache::AssetKind::Sound, sound);
        self.names.set(id, path, sound);
        if let crate::assets::Origin::File(file) = origin {
            self.watcher.watch(path, file, crate::hot_reload::Asset::Sound(id));
        }
        Ok(Some(sound))
    }

    /// What is said of the sound `path`.
    pub(crate) fn settings(&self, path: &str) -> Result<crate::import::SoundSettings, crate::error::Error> {
        self.imports.sound(&self.asset_sources, &self.watcher, path)
    }

    /// Hot reload of the file of sound `id`, or of what is said of it.
    pub(crate) fn reload_sound(&mut self, id: u32, file: &std::path::Path, name: &str) -> Result<(), String> {
        self.tune(id, name).map_err(String::from)?;
        let bytes = crate::assets::read(file).map_err(|e| e.to_string())?;
        self.backend.replace(id, bytes, name)
    }

    /// Has sound `id` be what is said of its file `name`.
    pub(crate) fn tune(&mut self, id: u32, name: &str) -> Result<(), crate::error::Error> {
        let said = self.settings(name)?;
        self.backend.tune(id, tuning(&said));
        self.backend.check_loop(id, name);
        Ok(())
    }

    /// Makes a sound from mono samples in -1..1 at `sample_rate` Hz, for
    /// generated effects.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// // A short 880 Hz beep that fades out.
    /// let rate = 44_100;
    /// let beep: Vec<f32> = (0..rate / 10)
    ///     .map(|i| {
    ///         let t = i as f32 / rate as f32;
    ///         (t * 880.0 * std::f32::consts::TAU).sin() * (1.0 - t * 10.0) * 0.3
    ///     })
    ///     .collect();
    /// let beep = ctx.audio.create(rate, &beep);
    /// assert!((beep.seconds() - 0.1).abs() < 0.001);
    /// # }
    /// # Game::new("t", 1, 1).run_headless_with(0, setup);
    /// ```
    ///
    /// # Panics
    ///
    /// If `sample_rate` is 0.
    pub fn create(&mut self, sample_rate: u32, samples: &[f32]) -> Sound {
        assert!(sample_rate > 0, "ponko: the sample rate must not be zero");
        let (id, seconds) = self.backend.create(sample_rate, samples);
        self.sounds_live.insert(id);
        self.ledger.made(crate::inventory::AssetClass::Sound, id);
        Sound::new(id, seconds)
    }

    /// Plays `sound` once at full volume. Silent in headless runs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, click: Sound) {
    /// if ctx.input.mouse_pressed(MouseButton::Left) {
    ///     ctx.audio.play(click);
    /// }
    /// # }
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #     let click = ctx.audio.create(1_000, &[0.0; 10]);
    /// #     ctx.input.feed(ponko::actions::InputEvent::Mouse(MouseButton::Left, true));
    /// #     f(ctx, click);
    /// # });
    /// ```
    pub fn play(&mut self, sound: Sound) -> Playing {
        self.play_ex(sound, SoundParams::default())
    }

    /// Plays `sound` with a volume, speed, pan or start, or looping.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, step: Sound) {
    /// let speed = 0.9 + ctx.random().stream(0).f32() * 0.2; // vary the pitch a little
    /// ctx.audio.play_ex(step, SoundParams::default().with_volume(0.4).with_speed(speed));
    /// # }
    /// ```
    pub fn play_ex(&mut self, sound: Sound, params: SoundParams) -> Playing {
        self.play_on(sound, params, AudioBus::default(), AudioEffects::default())
    }

    /// The sounds started in this tick, oldest first: by the systems of the
    /// tick that is running, or, in a frame system, by the frame's systems
    /// so far. The list is emptied when a tick ends and when a frame
    /// begins. Every way of playing adds to it ([`play`](Self::play),
    /// [`play_ex`](Self::play_ex), [`play_on`](Self::play_on), and
    /// positional sound with the `3d` feature), and so do headless runs,
    /// which play nothing, so a test asserts what the game played:
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let world = Game::new("t", 1, 1)
    ///     .setup(|ctx| {
    ///         let beep = ctx.audio.create(8000, &[0.0; 800]);
    ///         ctx.world.insert_resource(beep);
    ///         ctx.world.insert_resource(0u32);
    ///     })
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         if ctx.time.sim_tick() == 2 {
    ///             let beep = *ctx.world.resource::<Sound>();
    ///             ctx.audio.play(beep);
    ///         }
    ///     })
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         let heard = ctx.audio.started().len() as u32;
    ///         *ctx.world.resource_mut::<u32>() += heard * (1 + ctx.time.sim_tick() as u32);
    ///     })
    ///     .run_headless(5);
    /// assert_eq!(*world.resource::<u32>(), 3, "one sound, seen on tick 2 only");
    /// ```
    #[must_use]
    pub fn started(&self) -> &[SoundStarted] {
        &self.started
    }

    /// The tick ended or a frame began: [`started`](Self::started) starts over.
    pub(crate) fn forget_started(&mut self) {
        self.started.clear();
    }

    /// Whether browser audio is ready. Browser output opens after the player
    /// first clicks, taps or presses a key. This stays `false` if the output
    /// fails to open. Before the gesture, looping sounds (music, ambience)
    /// wait and one-shots are dropped. Returns `true` on the desktop, in
    /// headless runs and when the `audio` feature is disabled.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if !ctx.audio.unlocked() {
    ///     ctx.gfx.draw_text("Click to start", vec2(20.0, 20.0), 24.0, Color::WHITE);
    /// }
    /// # }
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| assert!(ctx.audio.unlocked()));
    /// ```
    pub fn unlocked(&self) -> bool {
        self.backend.unlocked()
    }

    /// Whether sounds started now are dropped: a tick a rollback simulates
    /// again, which was heard the first time.
    pub(crate) fn silent_output(&self) -> bool {
        self.replaying
    }

    /// Whether no device opens: what is played runs its length in silence.
    pub(crate) fn set_headless(&mut self, headless: bool) {
        self.headless = headless;
        self.backend.set_headless(headless);
    }

    /// The handle of a sound that is dropped: over from the start, and none
    /// that the mixer gives out.
    pub(crate) fn silent_playing(&mut self) -> Playing {
        self.silent += 1;
        Playing(self.silent | 1 << 63)
    }

    /// Frees sound `id` (see [`Ctx::free`]).
    pub(crate) fn free_id(&mut self, id: u32) {
        if !self.sounds_live.remove(id) {
            return;
        }
        self.loops.remove(&id);
        self.names.remove(id);
        self.ledger.freed(crate::inventory::AssetClass::Sound, id);
        {
            use crate::asset_cache::AssetKind::{Sound, Stream};
            self.loaded.release(&[Sound, Stream], |s| s.id == id);
        }
        self.watcher.forget(
            |a| matches!(a, crate::hot_reload::Asset::Sound(s) | crate::hot_reload::Asset::Stream(s) if *s == id),
        );
        self.backend.free(id);
    }

    /// Stops a sound started with [`play`](Self::play) (with a
    /// short fade). Does nothing if it already finished.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, music: Sound) {
    /// let song = ctx.audio.play_ex(music, SoundParams::default().with_looping(true));
    /// // ... later
    /// ctx.audio.stop(song);
    /// # }
    /// ```
    pub fn stop(&mut self, playing: Playing) {
        #[cfg(feature = "3d")]
        self.spatial.remove(playing);
        self.placed2d.remove(playing);
        self.backend.stop(playing.0);
    }

    /// Holds a sound where it is, silent, or lets it go on from there.
    pub(crate) fn hold(&mut self, playing: Playing, held: bool) {
        self.backend.hold(playing.0, held);
    }
}
