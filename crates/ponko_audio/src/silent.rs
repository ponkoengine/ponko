//! The same without the feature `audio`: every sound plays in silence.

use super::{AudioBus, AudioEffects, BusRegistry, Playing, Sound, SoundEnded, SoundParams, SoundState};
use std::collections::HashMap;
/// A sound that plays in silence.
struct Voice {
    sound: Sound,
    /// Seconds of it left at its recorded speed.
    left: f32,
    params: SoundParams,
    /// `set_speed`'s, on top of the params'.
    rate: f32,
    bus: AudioBus,
    /// Seconds until a fade out is over.
    fade_out: Option<f32>,
    /// Held where it is (its entity is disabled).
    held: bool,
    /// Held as well, by the game's pause.
    waits: bool,
}
/// Nothing is decoded without the `audio` feature.
/// A sound decoded on a worker: nothing without the `audio` feature.
pub struct Decoded;
/// Nothing to decode: the file only has to exist.
pub fn decode_detached(_bytes: Vec<u8>) -> Result<Decoded, String> {
    Ok(Decoded)
}
#[derive(Default)]
pub struct Audio {
    /// Sound ids: a freed sound's slot goes to the next one made.
    ids: ponko_base::slots::SlotCounter,
    /// Sounds made and not freed (`Ctx::free` frees each id once).
    live: u32,
    next: u64,
    pub buses: BusRegistry,
    voice_limit: Option<u32>,
    /// How long the sounds made from samples are; files count as 0.
    lengths: HashMap<u32, f32>,
    playing: HashMap<u64, Voice>,
    pub ended: Vec<SoundEnded>,
    headless: bool,
    /// The playing song's layers.
    layers: Vec<u64>,
    /// Asked for by the mixer with sound; here a sound just is.
    pub begins_later: bool,
}
impl Audio {
    pub fn set_headless(&mut self, headless: bool) {
        self.headless = headless;
    }
    fn start(&mut self, sound: u32, params: SoundParams, bus: AudioBus, from: f64) -> u64 {
        self.next += 1;
        let length = self.lengths.get(&sound).copied().unwrap_or(0.0);
        let voice = Voice {
            sound: Sound::new(sound, length),
            left: length - from as f32,
            params,
            rate: 1.0,
            bus,
            fade_out: None,
            held: false,
            waits: false,
        };
        self.playing.insert(self.next, voice);
        self.next
    }
    fn end(&mut self, id: u64, stopped: bool) {
        if let Some(voice) = self.playing.remove(&id) {
            self.ended.push(SoundEnded {
                playing: Playing(id),
                sound: voice.sound,
                stopped,
            });
        }
    }
    pub fn state(&self, id: u64) -> SoundState {
        if self.playing.contains_key(&id) {
            SoundState::Playing
        } else {
            SoundState::Ended
        }
    }
    /// For tools: this build has no audio output.
    pub fn device_state(&self) -> &'static str {
        "compiled_out"
    }
    /// Nothing to wait for: there is no sound.
    pub fn unlocked(&self) -> bool {
        true
    }
    pub fn user_gesture(&mut self) {}
    pub fn waits(&self) -> bool {
        false
    }
    #[cfg(target_arch = "wasm32")]
    pub fn pause_page(&mut self, _paused: bool) {}
    pub fn load(&mut self, _bytes: Vec<u8>) -> Result<(u32, f32), String> {
        Ok((self.make(), 0.0))
    }
    /// Nothing decoded: see `load`.
    pub fn load_decoded(&mut self, _data: Decoded) -> (u32, f32) {
        (self.make(), 0.0)
    }
    fn make(&mut self) -> u32 {
        self.live += 1;
        self.ids.make("sound")
    }
    /// The file isn't read: no loop points.
    pub fn loop_points(&self, _id: u32) -> (f64, Option<f64>) {
        (0.0, None)
    }
    pub fn check_loop(&self, _id: u32, _name: &str) {}
    /// The file isn't read, so its length stays unknown.
    pub fn tune(&mut self, id: u32, _tune: super::Tune) -> f32 {
        self.lengths.get(&id).copied().unwrap_or(0.0)
    }
    /// Slots given out, live, freed or retired.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slots(&self) -> usize {
        self.ids.slots()
    }
    /// Sounds made and not freed; nothing is decoded without the
    /// `audio` feature.
    pub fn inventory(&self) -> (usize, u64) {
        (self.live as usize, 0)
    }
    pub fn sound_bytes(&self, _id: u32) -> u64 {
        0
    }
    pub fn stream(&mut self, _path: std::path::PathBuf) -> Result<(u32, f32), String> {
        self.load(Vec::new())
    }
    pub fn stream_bytes(&mut self, _bytes: Vec<u8>) -> Result<(u32, f32), String> {
        self.load(Vec::new())
    }
    pub fn replace(&mut self, _id: u32, _bytes: Vec<u8>, _name: &str) -> Result<(), String> {
        Ok(())
    }
    pub fn free(&mut self, id: u32) {
        let voices: Vec<u64> = self
            .playing
            .iter()
            .filter(|(_, v)| v.sound.id == id)
            .map(|(&v, _)| v)
            .collect();
        for voice in voices {
            self.end(voice, true);
        }
        self.lengths.remove(&id);
        self.live -= 1;
        self.ids.release(id);
    }
    pub fn create(&mut self, sample_rate: u32, samples: &[f32]) -> (u32, f32) {
        let (id, seconds) = (self.make(), samples.len() as f32 / sample_rate.max(1) as f32);
        self.lengths.insert(id, seconds);
        (id, seconds)
    }
    pub fn play_from(&mut self, sound: u32, p: SoundParams, bus: AudioBus, _effects: AudioEffects, from: f64) -> u64 {
        if !self.headless {
            // A game with a window played a sound it will never hear.
            // Said once.
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                ponko_base::messages::say_plain(ponko_base::messages::Level::Warn, None, super::off::AUDIO_OFF)
            });
        }
        self.start(sound, p, bus, from)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn play_on(&mut self, sound: u32, p: SoundParams, bus: AudioBus, effects: AudioEffects) -> u64 {
        self.play_from(sound, p, bus, effects, 0.0)
    }
    /// A video's soundtrack: kept as a silent sound.
    #[cfg(feature = "video")]
    pub fn soundtrack(&mut self, _bytes: std::sync::Arc<[u8]>, seconds: f32) -> Result<u32, String> {
        let id = self.make();
        self.lengths.insert(id, seconds);
        Ok(id)
    }
    #[cfg(feature = "video")]
    pub fn play_soundtrack(&mut self, sound: u32, bus: AudioBus, from: f64) -> u64 {
        self.start(sound, SoundParams::default(), bus, from)
    }
    /// Nothing is heard without the `audio` feature.
    #[cfg(feature = "video")]
    pub fn soundtrack_position(&self, _id: u64) -> Option<f64> {
        None
    }
    pub fn sync_buses(&mut self) {}
    pub fn effects(&mut self, _id: u64, _effects: AudioEffects) {}
    pub fn spatialize(&mut self, _id: u64, _volume: f32, _pan: f32, _speed: f32, _blend: f32) {}
    pub fn surround(&mut self, _id: u64, _hz: f32, _echo: f32) {}
    pub fn begin(&mut self, _id: u64) {}
    pub fn set_room(&mut self, _feedback: f32, _damping: f32) {}
    pub fn hold(&mut self, id: u64, held: bool) {
        if let Some(v) = self.playing.get_mut(&id) {
            v.held = held;
        }
    }
    /// The game is paused: the voices up to `newest` wait where they are,
    /// but those of `kept` and those on the bus `music`. Or it goes on,
    /// and they do.
    pub fn wait(&mut self, paused: bool, newest: u64, kept: &[Playing], music: Option<AudioBus>) {
        for (&id, v) in &mut self.playing {
            let goes_on = self.layers.contains(&id)
                || kept.contains(&Playing(id))
                || music.is_some_and(|music| self.buses.descends(v.bus, music));
            v.waits = paused && id <= newest && !goes_on;
        }
    }
    /// The last voice that was started.
    pub fn newest(&self) -> u64 {
        self.next
    }
    pub fn stop(&mut self, id: u64) {
        self.end(id, true);
    }
    pub fn set_loop(&mut self, _id: u32, _start: f64, _end: Option<f64>) {}
    pub fn set_pan(&mut self, _id: u64, _pan: f32, _seconds: f32) {}
    pub fn seek(&mut self, id: u64, seconds: f64) {
        if let Some(v) = self.playing.get_mut(&id) {
            v.left = v.sound.seconds() - seconds as f32;
        }
    }
    pub fn voice_position(&self, id: u64) -> Option<f64> {
        let v = self.playing.get(&id)?;
        let length = v.sound.seconds();
        // A looping one goes round and round.
        Some(f64::from(if length > 0.0 {
            (length - v.left).rem_euclid(length)
        } else {
            0.0
        }))
    }
    /// Moves the sounds along: each ends when it would have.
    pub fn update(&mut self, dt: f32) {
        let mut over = Vec::new();
        for (&id, v) in &mut self.playing {
            if v.held || v.waits || self.buses.paused(v.bus) {
                continue;
            }
            if let Some(left) = &mut v.fade_out {
                *left -= dt;
                if *left <= 0.0 {
                    over.push((id, true));
                    continue;
                }
            }
            v.left -= dt * v.params.speed.max(0.01) * v.rate;
            if v.left <= 0.0 && !v.params.looping {
                over.push((id, false));
            }
        }
        for (id, stopped) in over {
            self.end(id, stopped);
        }
    }
    pub fn set_volume(&mut self, _id: u64, _volume: f32, _seconds: f32) {}
    pub fn set_speed(&mut self, id: u64, speed: f32, _seconds: f32) {
        if let Some(v) = self.playing.get_mut(&id) {
            v.rate = speed;
        }
    }
    pub fn fade_out(&mut self, id: u64, seconds: f32) {
        if let Some(v) = self.playing.get_mut(&id) {
            // Asked for again, whichever ends sooner.
            v.fade_out = Some(v.fade_out.map_or(seconds, |left| left.min(seconds)));
        }
    }
    pub fn set_priority(&mut self, _id: u64, _priority: u8) {}
    pub fn is_virtual(&self, id: u64) -> Option<bool> {
        self.playing.contains_key(&id).then_some(false)
    }
    pub fn voice_count(&self) -> (u32, u32) {
        (0, 0)
    }
    pub fn set_voice_limit(&mut self, limit: u32) {
        self.voice_limit = Some(limit.min(256));
    }
    pub fn voice_limit(&self) -> u32 {
        self.voice_limit.unwrap_or(64)
    }
    #[allow(clippy::too_many_arguments)] // mirrors the kira backend
    pub fn music_play(
        &mut self,
        layers: &[(u32, f32)],
        _bpm: f32,
        _beats_per_bar: u32,
        _volume: f32,
        bus: AudioBus,
        fade: f32,
        at: super::Quantize,
    ) -> Vec<u64> {
        self.music_stop(fade, at);
        let looping = SoundParams::default().with_looping(true);
        self.layers = layers
            .iter()
            .map(|&(sound, _)| self.start(sound, looping, bus, 0.0))
            .collect();
        self.layers.clone()
    }
    pub fn music_stop(&mut self, fade: f32, _at: super::Quantize) {
        for id in std::mem::take(&mut self.layers) {
            self.fade_out(id, fade);
        }
    }
    pub fn music_layer(&mut self, _layer: usize, _volume: f32, _fade: f32, _at: super::Quantize) {}
    pub fn music_stinger(&mut self, sound: u32, bus: AudioBus, _at: super::Quantize) -> u64 {
        self.start(sound, SoundParams::default(), bus, 0.0)
    }
    pub fn music_speed(&mut self, _speed: f32, _fade: f32) {}
    pub fn output_devices(&mut self) -> Vec<super::AudioDevice> {
        Vec::new()
    }
    pub fn set_output_device(&mut self, device: Option<&str>) -> Result<(), String> {
        match device {
            Some(wanted) => Err(format!(
                "no audio output device \"{wanted}\" (built without the `audio` feature)"
            )),
            None => Ok(()),
        }
    }
    pub fn output_device(&self) -> Option<&super::AudioDevice> {
        None
    }
    pub fn device_events(&self) -> &[super::AudioDeviceEvent] {
        &[]
    }
    pub fn open_offline(&mut self, _sample_rate: u32) {}
    // Called only by the iOS and Android window loops.
    #[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
    pub fn hold_output(&mut self, _held: bool) {}
    /// Silence: nothing is mixed without the `audio` feature.
    pub fn render_offline(&mut self, seconds: f32, sample_rate: u32) -> Vec<[f32; 2]> {
        vec![[0.0; 2]; (seconds.max(0.0) * sample_rate as f32).round() as usize]
    }
}
