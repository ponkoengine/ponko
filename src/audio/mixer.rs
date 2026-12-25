use super::{Audio, AudioBus, AudioEffects, BusEffect, Ducking, Playing, Sound, SoundParams, SoundStarted};
use crate::error::{Error, OrPanic as _};
use ponko_audio::bus::finite;
impl Audio {
    /// Gets or creates a named bus. Lookup allocates only for a new name;
    /// save the returned handle. This never opens an audio device.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.audio.bus("music"), ctx.audio.bus("music"));
    /// });
    /// ```
    pub fn bus(&mut self, name: &str) -> AudioBus {
        self.backend.buses.named(name)
    }

    /// The bus called `name` that already exists (from a mixer file, an
    /// earlier [`bus`](Self::bus) call, or restored settings), without
    /// making one: resolve it once at setup and keep the handle. A typo
    /// is an error that lists the buses there are, where
    /// [`bus`](Self::bus) would make a new, silent-to-nobody bus of the
    /// typo. `"sfx"`, the default bus, always exists.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) for a name no bus has; its message lists
    /// the bus names.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let music = ctx.audio.bus("music");
    ///     assert_eq!(ctx.audio.find_bus("music").unwrap(), music);
    ///     assert_eq!(ctx.audio.find_bus("sfx").unwrap(), AudioBus::default());
    ///     let err = ctx.audio.find_bus("musci").unwrap_err();
    ///     assert_eq!(err.to_string(), r#"ponko: unknown audio bus "musci" (known: music, sfx)"#);
    /// });
    /// ```
    pub fn find_bus(&self, name: &str) -> Result<AudioBus, Error> {
        let buses = &self.backend.buses;
        match buses.find(name) {
            Some(bus) => Ok(bus),
            // The default bus is made on first use; it exists all along.
            None if buses.entries.is_empty() && name == "sfx" => Ok(AudioBus::default()),
            None => {
                let names = buses.entries.iter().map(|b| b.name.as_str());
                let default = buses.entries.is_empty().then_some("sfx");
                Err(Error::unknown_name("audio bus", name, names.chain(default)))
            }
        }
    }

    /// The names of the buses there are, in the order they were made.
    pub(crate) fn bus_names(&self) -> Vec<String> {
        let entries = &self.backend.buses.entries;
        if entries.is_empty() {
            return vec!["sfx".to_string()];
        }
        entries.iter().map(|bus| bus.name.clone()).collect()
    }

    /// The player's volumes, by bus, with that of everything under `master`.
    pub(crate) fn set_player_volumes(&mut self, volumes: &std::collections::BTreeMap<String, f32>, master: &str) {
        let buses = &mut self.backend.buses;
        let all = volumes.get(master).copied();
        let same = buses.player_master == all
            && buses.player.len() == volumes.len() - usize::from(all.is_some())
            && buses.player.iter().all(|(name, v)| volumes.get(name) == Some(v));
        if same {
            return;
        }
        buses.ensure_default();
        buses.player_master = all;
        let own = volumes.iter().filter(|(name, _)| *name != master);
        buses.player = own.map(|(name, volume)| (name.clone(), *volume)).collect();
        buses.follow_player();
        self.backend.sync_buses();
    }

    /// Changes a bus's linear gain, preserving its mute state. Negative or
    /// nonfinite values become silence. Finished reverb tails decay naturally.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let music = ctx.audio.bus("music");
    /// ctx.audio.set_bus_volume(music, 0.5);
    /// # }
    /// ```
    pub fn set_bus_volume(&mut self, bus: AudioBus, volume: f32) {
        self.backend.buses.ensure_default();
        if let Some(state) = self.backend.buses.entries.get_mut(bus.0) {
            state.volume = finite(volume, 0.0).max(0.0);
        }
        self.backend.buses.blend();
        self.backend.sync_buses();
    }
    /// Mutes or unmutes a bus without losing its configured volume. Existing
    /// reverb tails decay naturally; new input to reverb is muted immediately.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let music = ctx.audio.bus("music");
    /// ctx.audio.mute_bus(music, true);
    /// # }
    /// ```
    pub fn mute_bus(&mut self, bus: AudioBus, muted: bool) {
        self.backend.buses.ensure_default();
        if let Some(state) = self.backend.buses.entries.get_mut(bus.0) {
            state.muted = muted;
        }
        self.backend.sync_buses();
    }

    /// The volume set on a bus with [`set_bus_volume`](Self::set_bus_volume)
    /// (or a mixer file, or restored settings), before snapshots, parents
    /// and mutes. 1 for an unknown bus.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let music = ctx.audio.bus("music");
    ///     ctx.audio.set_bus_volume(music, 0.5);
    ///     assert_eq!(ctx.audio.bus_volume(music), 0.5);
    /// });
    /// ```
    #[must_use]
    pub fn bus_volume(&self, bus: AudioBus) -> f32 {
        self.backend.buses.get(bus).map_or(1.0, |s| s.volume)
    }

    /// Whether a bus is muted with [`mute_bus`](Self::mute_bus).
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let music = ctx.audio.bus("music");
    ///     ctx.audio.mute_bus(music, true);
    ///     assert!(ctx.audio.bus_muted(music));
    /// });
    /// ```
    #[must_use]
    pub fn bus_muted(&self, bus: AudioBus) -> bool {
        self.backend.buses.get(bus).is_some_and(|s| s.muted)
    }

    /// The gain a bus is heard at now: its volume with the started
    /// snapshots blended in, times each parent's, and zero if it or a
    /// parent is muted. Ducking, which follows the sound on the audio
    /// thread, is not included. Headless runs keep it up to date too.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let (music, master) = (ctx.audio.bus("music"), ctx.audio.bus("master"));
    ///     ctx.audio.set_bus_parent(music, Some(master)).unwrap();
    ///     ctx.audio.set_bus_volume(master, 0.5);
    ///     ctx.audio.set_bus_volume(music, 0.5);
    ///     assert_eq!(ctx.audio.bus_gain(music), 0.25);
    /// });
    /// ```
    #[must_use]
    pub fn bus_gain(&self, bus: AudioBus) -> f32 {
        if self.backend.buses.get(bus).is_none() {
            return 1.0;
        }
        self.backend.buses.chain_gain(bus)
    }

    /// Puts a bus under another (`None`: straight to the output). A bus is
    /// heard at its own volume times its parents', a muted parent silences
    /// it, and a parent's effects and ducking act on its children's sound
    /// too. Sounds already playing on the bus (or under it) move along and
    /// carry on from where they were.
    ///
    /// # Errors
    /// [`BadHandle`](crate::error::ErrorKind::BadHandle) for an unknown bus,
    /// [`Invalid`](crate::error::ErrorKind::Invalid) if `parent` is the bus or under it.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let (world, steps) = (ctx.audio.bus("world"), ctx.audio.bus("footsteps"));
    ///     ctx.audio.set_bus_parent(steps, Some(world)).unwrap();
    ///     assert_eq!(ctx.audio.bus_parent(steps), Some(world));
    ///     assert!(ctx.audio.set_bus_parent(world, Some(steps)).is_err());
    /// });
    /// ```
    pub fn set_bus_parent(&mut self, bus: AudioBus, parent: Option<AudioBus>) -> Result<(), Error> {
        self.backend.buses.set_parent(bus, parent)?;
        self.backend.sync_buses();
        Ok(())
    }

    /// The bus a bus is under, if any.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.audio.bus_parent(AudioBus::default()), None);
    /// });
    /// ```
    #[must_use]
    pub fn bus_parent(&self, bus: AudioBus) -> Option<AudioBus> {
        self.backend.buses.get(bus).and_then(|s| s.parent)
    }

    /// The bus's name, if it exists.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let music = ctx.audio.bus("music");
    ///     assert_eq!(ctx.audio.bus_name(music), Some("music"));
    /// });
    /// ```
    #[must_use]
    pub fn bus_name(&self, bus: AudioBus) -> Option<&str> {
        self.backend.buses.get(bus).map(|s| s.name.as_str())
    }

    /// Replaces a bus's effect chain. The chain runs in order on everything
    /// the bus plays (its sounds and child buses), before its volume.
    /// Changing only parameters is smooth; adding, removing or reordering
    /// effects (or changing a delay's time) rebuilds the bus, and its
    /// playing sounds carry on from where they were. Values out of range
    /// are clamped.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::audio::{BusEffect, ReverbEffect};
    /// Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
    ///     let world = ctx.audio.bus("world");
    ///     ctx.audio.set_bus_effects(world, &[BusEffect::Reverb(ReverbEffect { mix: 0.2, ..Default::default() })]);
    ///     assert_eq!(ctx.audio.bus_effects(world).len(), 1);
    /// });
    /// ```
    pub fn set_bus_effects(&mut self, bus: AudioBus, effects: &[BusEffect]) {
        self.backend.buses.set_effects(bus, effects);
        self.backend.sync_buses();
    }

    /// A bus's effect chain as set (clamped), before snapshots.
    #[must_use]
    pub fn bus_effects(&self, bus: AudioBus) -> &[BusEffect] {
        self.backend.buses.get(bus).map_or(&[], |s| &s.effects)
    }

    /// Replaces the buses that duck a bus (at most
    /// [`Ducking::MAX_KEYS`]); an empty slice turns ducking off. See
    /// [`Ducking`].
    ///
    /// # Errors
    /// [`BadHandle`](crate::error::ErrorKind::BadHandle) for an unknown bus,
    /// [`Limit`](crate::error::ErrorKind::Limit) past the maximum, [`Invalid`](crate::error::ErrorKind::Invalid)
    /// if a bus would duck itself. Nothing changes then.
    pub fn set_bus_ducking(&mut self, bus: AudioBus, ducking: &[Ducking]) -> Result<(), Error> {
        self.backend.buses.set_ducking(bus, ducking)?;
        self.backend.sync_buses();
        Ok(())
    }

    /// What ducks a bus, as set (clamped).
    #[must_use]
    pub fn bus_ducking(&self, bus: AudioBus) -> &[Ducking] {
        self.backend.buses.get(bus).map_or(&[], |s| &s.ducking)
    }
    /// Plays a decoded or streamed sound on a bus with per-voice effects.
    /// `ctx.audio.play` and `ctx.audio.play_ex` use `sfx` and default effects.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, sound: Sound) {
    /// let music = ctx.audio.bus("music");
    /// ctx.audio.play_on(sound, SoundParams::default(), music, ponko::audio::AudioEffects::default());
    /// # }
    /// ```
    pub fn play_on(&mut self, sound: Sound, params: SoundParams, bus: AudioBus, effects: AudioEffects) -> Playing {
        let start = f64::from(finite(params.start, 0.0).max(0.0));
        self.play_from(sound, params, bus, effects, start)
    }

    /// [`play_on`](Self::play_on), `from` seconds into the sound (wrapped
    /// into a looping sound's loop). A start past 0 fades in.
    pub(crate) fn play_from(
        &mut self,
        sound: Sound,
        params: SoundParams,
        bus: AudioBus,
        effects: AudioEffects,
        from: f64,
    ) -> Playing {
        let playing = if self.silent_output() {
            self.silent_playing()
        } else {
            Playing(self.backend.play_from(sound.id, params, bus, effects.validated(), from))
        };
        if self.replaying {
            return playing;
        }
        self.started.push(SoundStarted::new(
            playing,
            sound,
            bus,
            params.volume,
            params.speed,
            params.looping,
        ));
        playing
    }
    /// Changes a playing voice's low-pass cutoff and reverb send with Kira
    /// smoothing. Does nothing once it ended.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, voice: Playing) {
    /// ctx.audio.set_effects(voice, ponko::audio::AudioEffects { low_pass_hz: 700.0, reverb: 0.4 });
    /// # }
    /// ```
    pub fn set_effects(&mut self, playing: Playing, effects: AudioEffects) {
        self.backend.effects(playing.0, effects.validated());
    }

    /// Loads music to stream, from an [added asset
    /// source](crate::assets::Assets::add_source) or `assets/`, returning the same kind
    /// of handle as `load_sound`. Each playback opens its own decoder:
    /// samples are decoded on Kira's worker thread as they play rather than
    /// held decoded in memory. A file from `assets/` is read as it plays; a
    /// source's bytes are kept in memory, still encoded. Loading the same
    /// name again returns the same handle. A sound whose
    /// [import settings](crate::import) say `"stream"` is streamed, or not, by
    /// either function. Streams are never hot reloaded, but
    /// each playback opens the file as it is then, with the loop points it has
    /// (see [`load_sound`](Self::load_sound)).
    /// In a browser the fetched (or source) bytes are kept encoded and
    /// decoded a packet at a time as they play, on the page's thread.
    ///
    /// # Panics
    /// If the asset is missing or its header cannot be decoded (with audio
    /// enabled); [`try_load_stream`](Self::try_load_stream) returns the error.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let music = ctx.audio.load_stream("music.ogg");
    /// ctx.audio.play_ex(music, SoundParams::default().with_looping(true));
    /// # }
    /// ```
    #[track_caller]
    pub fn load_stream(&mut self, path: &str) -> Sound {
        self.try_load_stream(path).or_panic()
    }

    /// [`load_stream`](Self::load_stream) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if no source has
    /// it, [`Io`](crate::error::ErrorKind::Io) if it can't be read, or (with the
    /// `audio` feature) [`Decode`](crate::error::ErrorKind::Decode) if its header
    /// can't be decoded.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let music = ctx.audio.try_load_stream("music/theme.ogg");
    ///     assert_eq!(music.unwrap_err().kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_stream(&mut self, path: &str) -> Result<Sound, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_stream", path);
        use crate::assets::Lookup;
        let kind = crate::asset_cache::AssetKind::Stream;
        let found = match self.loaded.lookup(&self.asset_sources, path, kind)? {
            Lookup::Cached(_, sound) => return Ok(sound),
            Lookup::Found(found) => found,
        };
        let said = self.settings(path)?;
        if said.stream == Some(false) {
            return self.try_load_sound(path);
        }
        self.open_stream(path, found, &said)
    }

    /// Streams the sound `found` at `path`, of which `said` is said.
    pub(crate) fn open_stream(
        &mut self,
        path: &str,
        found: crate::assets::Found,
        said: &crate::import::SoundSettings,
    ) -> Result<Sound, crate::error::Error> {
        use crate::asset_cache::AssetKind;
        use crate::assets::Origin;
        let origin = found.origin.clone();
        let mut sniff = None;
        let streamed = match &origin {
            #[cfg(not(target_arch = "wasm32"))]
            Origin::File(file) => self.backend.stream(file.clone()),
            // The web has no files to stream from: stream the fetched copy.
            #[cfg(target_arch = "wasm32")]
            Origin::File(file) => crate::assets::read(file)
                .map_err(|e| e.to_string())
                .and_then(|bytes| self.backend.stream_bytes(bytes)),
            Origin::Source { .. } => {
                let bytes = found.into_bytes().map_err(|e| e.with_path(path))?;
                sniff = Some(crate::assets::sniff::Sniff::of(&bytes));
                self.backend.stream_bytes(bytes)
            }
        };
        let (id, _) = streamed.map_err(|e| {
            let sniff = sniff.unwrap_or_else(|| match &origin {
                Origin::File(file) => crate::assets::sniff::Sniff::of_file(file),
                Origin::Source { .. } => crate::assets::sniff::Sniff::of(&[]),
            });
            crate::audio::sound_error(path, &origin, &sniff, &e)
        })?;
        let seconds = self.backend.tune(id, super::tuning(said));
        self.backend.check_loop(id, path);
        let sound = Sound::new(id, seconds);
        self.sounds_live.insert(id);
        self.ledger.own(crate::inventory::AssetClass::Sound, id, path);
        // `load_sound` gives this one too if that is what is said of it.
        if said.stream == Some(true) {
            self.loaded.insert(origin.clone(), AssetKind::Sound, sound);
            #[cfg(feature = "3d")]
            self.names.set(id, path, sound);
        }
        self.loaded.insert(origin.clone(), AssetKind::Stream, sound);
        if let Origin::File(file) = origin {
            self.watcher.watch(path, file, crate::hot_reload::Asset::Stream(id));
        }
        Ok(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_effects_validate_nonfinite_and_out_of_range_parameters() {
        assert_eq!(
            AudioEffects {
                low_pass_hz: f32::NAN,
                reverb: f32::INFINITY
            }
            .validated(),
            AudioEffects::default()
        );
        assert_eq!(
            AudioEffects {
                low_pass_hz: -100.0,
                reverb: 2.0
            }
            .validated(),
            AudioEffects {
                low_pass_hz: 20.0,
                reverb: 1.0
            }
        );
    }
    #[test]
    fn audio_bus_lookup_reuses_names_and_reserves_default() {
        let mut buses = ponko_audio::bus::BusRegistry::default();
        let music = buses.named("music");
        assert_ne!(music, AudioBus::default());
        assert_eq!(music, buses.named("music"));
        assert_eq!(buses.named("sfx"), AudioBus::default());
        assert_eq!(buses.entries.len(), 2);
    }
    #[test]
    fn audio_headless_buses_and_effects_never_open_device() {
        crate::game::Game::new("audio", 1, 1).run_headless_with(0, |ctx| {
            let music = ctx.audio.bus("music");
            ctx.audio.set_bus_volume(music, 0.4);
            ctx.audio.mute_bus(music, true);
            ctx.audio.mute_bus(music, false);
            assert_eq!(ctx.audio.backend.buses.entries[music.0].volume, 0.4);
            assert!(!ctx.audio.backend.buses.entries[music.0].muted);
            let sound = ctx.audio.create(100, &[0.0; 100]);
            let voice = ctx
                .audio
                .play_on(sound, SoundParams::default(), music, AudioEffects::default());
            ctx.audio.set_effects(
                voice,
                AudioEffects {
                    low_pass_hz: 600.0,
                    reverb: 0.5,
                },
            );
            ctx.audio.stop(voice);
        });
    }
}
