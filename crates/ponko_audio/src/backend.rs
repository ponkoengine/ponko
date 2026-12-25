//! Playing sounds with Kira.

// Voice limits and virtual voices, the music clock, and the output
// device (choosing it, and opening it again when it goes away).
mod limits;
mod music_out;
mod output;
// A video's soundtrack (feature `video`).
#[cfg(feature = "video")]
mod soundtrack;

use super::bus::{finite, volume_db};
use super::loop_points::LoopPoints;
use super::tracks::{BusTracks, Manager};
use super::unlock::Gate;
use super::{AudioBus, AudioEffects, BusRegistry, Playing, Sound, SoundEnded, SoundParams, SoundState, Tune};
use kira::effect::{
    filter::{FilterBuilder, FilterHandle},
    reverb::{ReverbBuilder, ReverbHandle},
};
use kira::sound::{
    PlaybackState,
    static_sound::{StaticSoundData, StaticSoundHandle},
};
use music_out::Planned;
// Kira streams on a decoder thread, which the web doesn't have: there
// a stream is decoded a packet at a time as it plays (`chunked`), as is
// a video's soundtrack everywhere.
#[cfg(any(target_arch = "wasm32", feature = "video"))]
use super::chunked::{ChunkedData, ChunkedHandle};
#[cfg(not(target_arch = "wasm32"))]
use super::stream_decoder::StreamDecoder;
#[cfg(not(target_arch = "wasm32"))]
use kira::sound::streaming::{StreamingSoundData, StreamingSoundHandle};
use kira::track::{SendTrackBuilder, SendTrackHandle, TrackBuilder, TrackHandle};
use kira::{Frame, StartTime, Tween};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::{collections::HashMap, sync::Arc};

pub use limits::{Fade, MAX_VOICE_LIMIT};
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
pub use output::fake;
#[cfg(any(test, feature = "test-support"))]
pub use output::{DeviceIssue, Outputs};

enum Clip {
    Static(Box<StaticSoundData>),
    Stream(StreamFrom),
    /// A video's soundtrack: encoded bytes decoded a packet at a time
    /// as it plays, on the mixing thread. Kira's own streams need the
    /// track's length in samples, which a WebM file doesn't give.
    #[cfg(feature = "video")]
    Chunked(Arc<[u8]>),
    /// Freed: plays nothing, and its id is never reused.
    Freed,
}
/// What a sound is besides its samples: its length and loop points.
#[derive(Clone, Copy, Default)]
struct Meta {
    /// 0 for a stream whose header doesn't say.
    seconds: f64,
    /// The length its handle was given.
    made: f32,
    /// Samples a second.
    rate: f64,
    /// Where a looping playback goes back to, and where it turns
    /// around (`None`: the end), if the game set them.
    set: Option<(f64, Option<f64>)>,
    /// The ones the file carries, for when the game set none.
    file: Option<LoopPoints>,
    /// What is said of it.
    tune: Tune,
}
impl Tune {
    /// The volume and the speed of one playback, given where in the
    /// range each is (0 to 1).
    fn of_voice(&self, volume: f32, speed: f32) -> (f32, f32) {
        (
            self.volume.unwrap_or(1.0) * (1.0 - self.vary * volume),
            1.0 + self.vary * (2.0 * speed - 1.0),
        )
    }
    /// The part used of a file of `seconds` (0: not known); `None` for
    /// all of it.
    fn part(&self, seconds: f64) -> Option<(f64, f64)> {
        let (start, end) = self.trim?;
        let end = if seconds > 0.0 { end.min(seconds) } else { end };
        (start < end).then_some((start, end))
    }
}
impl Meta {
    /// The loop points asked for: the game's, or else those said of the
    /// file, or else the file's.
    fn points(&self) -> (f64, Option<f64>) {
        if let Some(set) = self.set {
            return set;
        }
        let of_file = match self.tune.loops {
            Some((start, end)) => Some((start, Some(end))),
            None => self.file.map(|points| points.seconds(self.rate)),
        };
        let (start, end) = of_file.unwrap_or_default();
        // They count from the start of the file.
        let cut = self.tune.part(0.0).map_or(0.0, |(start, _)| start);
        ((start - cut).max(0.0), end.map(|end| end - cut))
    }
    /// The loop points to play with: the ones asked for, or the whole sound
    /// if they make no loop (the end at or before the start, or the
    /// start past the end of the sound). Kira must never get such a
    /// pair: it would look for the turning point forever, on the
    /// thread that mixes every sound. An end past the sound's is its end.
    fn region(&self) -> (f64, Option<f64>) {
        let (start, end) = self.points();
        let end = end.filter(|&end| self.seconds <= 0.0 || end < self.seconds);
        let last = match end {
            Some(end) => end,
            None if self.seconds > 0.0 => self.seconds,
            None => return (start, None),
        };
        // In whole samples, as Kira counts.
        if (start * self.rate).round() < (last * self.rate).round() {
            (start, end)
        } else {
            (0.0, None)
        }
    }
    /// Says so if the loop points make no loop. `name` is the sound's
    /// file, for the ones it carries.
    fn check_loop(&self, name: &str) {
        let (start, end) = self.points();
        if start > 0.0 && self.region() == (0.0, None) || end.is_some_and(|end| end <= start) {
            if let (None, Some(LoopPoints { start, end })) = (self.set, self.file) {
                let end = end.map_or("the end".to_owned(), |end| end.to_string());
                let length = if self.seconds > 0.0 {
                    format!(" of {:.0} samples", self.seconds * self.rate)
                } else {
                    String::new()
                };
                return super::warn(&format!(
                    "the loop points in {name}, from sample {start} to {end}, make no loop in a sound{length}: the \
                     whole sound loops instead"
                ));
            }
            let end = end.map_or("the end".to_owned(), |end| format!("{end} s"));
            let length = if self.seconds > 0.0 {
                format!(" of {:.3} s", self.seconds)
            } else {
                String::new()
            };
            super::warn(&format!(
                "loop points from {start} s to {end} make no loop in a sound{length}: the whole sound loops \
                 instead (`Audio::set_loop`)"
            ));
        }
    }
}
enum Handle {
    Static(StaticSoundHandle),
    #[cfg(not(target_arch = "wasm32"))]
    Stream(StreamingSoundHandle<String>),
    #[cfg(any(target_arch = "wasm32", feature = "video"))]
    Chunked(ChunkedHandle),
}
/// A voice that is heard: its Kira sound and the track it plays on.
struct Real {
    handle: Handle,
    track: TrackHandle,
    filter: FilterHandle,
}
struct Voice {
    /// The sound it plays.
    sound: u32,
    /// `None` while virtual: not heard, its place kept in `position`.
    real: Option<Real>,
    bus: AudioBus,
    effects: AudioEffects,
    params: SoundParams,
    /// What its file's settings make of its volume and speed.
    tuned: (f32, f32),
    /// The last positional volume, pan and speed, and how much of the
    /// pan is the place's (the rest is its own).
    spatial: Option<[f32; 4]>,
    /// The reverb send's gain as last set.
    send_gain: f32,
    /// `set_volume` and `set_speed` (1: as played), moved each frame.
    gain: Fade,
    rate: Fade,
    /// `set_pan`, moved each frame.
    pan: Fade,
    priority: u8,
    /// Music: never virtual and not counted against the limits.
    exempt: bool,
    /// Seconds into the sound, as followed on the game side.
    position: f64,
    /// Stopping with a fade: it ends when Kira's fade does.
    stopping: bool,
    /// Held where it is, silent (its entity is disabled).
    held: bool,
    /// Held as well, by the game's pause.
    waits: bool,
    /// Not begun yet: what is between it and the ear is looked at first,
    /// at the end of the frame. How many frames it has waited.
    fresh: u8,
    /// What the walls between leave: the highest pitch, in Hz.
    walls_hz: f32,
    /// The room's echo, on top of its own reverb.
    echo: f32,
    /// Music: what the mixer was asked to do on the beat or over a
    /// time (come in, go out, move to its layer's new volume from the
    /// one given), kept until done so that a voice whose bus is
    /// rebuilt carries on with it.
    start: Option<Planned>,
    end: Option<Planned>,
    level: Option<(Planned, f32)>,
}
impl Voice {
    fn new(sound: u32, params: SoundParams, bus: AudioBus, effects: AudioEffects) -> Self {
        Self {
            sound,
            real: None,
            bus,
            effects,
            params,
            tuned: (1.0, 1.0),
            spatial: None,
            send_gain: 1.0,
            gain: Fade::new(1.0),
            rate: Fade::new(1.0),
            pan: Fade::new(finite(params.pan, 0.0).clamp(-1.0, 1.0)),
            priority: super::DEFAULT_PRIORITY,
            exempt: false,
            position: 0.0,
            stopping: false,
            held: false,
            waits: false,
            fresh: 0,
            walls_hz: super::OPEN_HZ,
            echo: 0.0,
            start: None,
            end: None,
            level: None,
        }
    }
    /// Takes over the fades that were under way in a playback that is
    /// gone: Kira can start a fade, but not in its middle.
    fn take_over_fades(&mut self) {
        if let Some(start) = self.start.take_if(|p| p.done > 0.0) {
            self.gain.value *= start.fraction_db(0.0, 1.0);
            self.gain.to(1.0, start.left());
        }
        if let Some(end) = self.end.take_if(|p| p.done > 0.0) {
            self.gain.value *= end.fraction_db(1.0, 0.0);
            self.gain.to(0.0, end.left());
        }
    }
    /// Asks the mixer for the rest of a layer's volume change.
    fn send_level(&mut self) {
        if let Some((plan, _)) = &self.level
            && let Some(real) = &mut self.real
        {
            real.handle
                .set_volume(self.params.volume * self.tuned.0 * self.gain.value, plan.rest());
        }
    }
    /// The cutoff of its filter: its own, or what comes through walls.
    fn cutoff(&self) -> f64 {
        f64::from(self.effects.low_pass_hz.min(self.walls_hz))
    }
    /// How much of it goes into the shared reverb, at its bus's `gain`.
    fn send(&self, gain: f32) -> kira::Decibels {
        volume_db((self.effects.reverb + self.echo) * gain)
    }
    /// Whether its playback came to its end.
    fn over(&self) -> bool {
        self.real
            .as_ref()
            .is_some_and(|r| r.handle.state() == PlaybackState::Stopped)
    }
    /// The volume, pan and speed to play at now.
    fn heard(&self) -> (f32, f32, f32) {
        let (gain, rate) = (self.gain.value * self.tuned.0, self.rate.value * self.tuned.1);
        if let Some([volume, pan, speed, blend]) = self.spatial {
            let pan = super::types::mix(self.pan.value, pan, blend);
            return (volume * gain, pan, speed * rate);
        }
        let volume = match &self.level {
            Some((plan, from)) => plan.fraction_db(*from, self.params.volume),
            None => self.params.volume,
        };
        (volume * gain, self.pan.value, finite(self.params.speed, 1.0) * rate)
    }
}
impl Handle {
    /// Seconds into the sound.
    fn position(&self) -> f64 {
        match self {
            Self::Static(h) => h.position(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.position(),
            #[cfg(any(target_arch = "wasm32", feature = "video"))]
            Self::Chunked(h) => h.position(),
        }
    }
    fn state(&self) -> PlaybackState {
        match self {
            Self::Static(h) => h.state(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.state(),
            #[cfg(any(target_arch = "wasm32", feature = "video"))]
            Self::Chunked(h) => h.state(),
        }
    }
    fn stop(&mut self, tween: Tween) {
        match self {
            Self::Static(h) => h.stop(tween),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.stop(tween),
            #[cfg(any(target_arch = "wasm32", feature = "video"))]
            Self::Chunked(h) => h.stop_with(tween),
        }
    }
    fn set_volume(&mut self, volume: f32, tween: Tween) {
        match self {
            Self::Static(h) => h.set_volume(volume_db(volume), tween),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.set_volume(volume_db(volume), tween),
            #[cfg(any(target_arch = "wasm32", feature = "video"))]
            Self::Chunked(h) => h.set_volume_with(volume, tween),
        }
    }
    fn set_speed(&mut self, speed: f32, tween: Tween) {
        let rate = f64::from(finite(speed, 1.0).max(0.01));
        match self {
            Self::Static(h) => h.set_playback_rate(rate, tween),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.set_playback_rate(rate, tween),
            #[cfg(any(target_arch = "wasm32", feature = "video"))]
            Self::Chunked(h) => h.set_playback_rate(rate),
        }
    }
    /// The error that ended a stream (its decoder failed or crashed).
    fn take_error(&mut self) -> Option<String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.pop_error(),
            _ => None,
        }
    }
    /// Volume, panning and speed, smoothed over Kira's default 10 ms.
    fn apply(&mut self, volume: f32, pan: f32, speed: f32) {
        self.set_volume(volume, Tween::default());
        self.set_speed(speed, Tween::default());
        match self {
            Self::Static(h) => h.set_panning(pan, Tween::default()),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Stream(h) => h.set_panning(pan, Tween::default()),
            #[cfg(any(target_arch = "wasm32", feature = "video"))]
            Self::Chunked(h) => h.set_panning(pan),
        }
    }
}
/// Where a streamed sound's encoded bytes are: each playback opens its
/// own decoder over them.
enum StreamFrom {
    /// A file, opened for each playback.
    #[cfg(not(target_arch = "wasm32"))]
    File(PathBuf),
    /// Encoded bytes an asset source handed over (on the web, every
    /// streamed file's fetched copy), kept (not decoded) in memory and
    /// shared by every playback.
    Memory(Arc<[u8]>),
    /// Tests: encoded bytes whose decoder panics at its first packet,
    /// as a reader bug would.
    #[cfg(test)]
    Crashing(Arc<[u8]>),
}
#[cfg(not(target_arch = "wasm32"))]
impl StreamFrom {
    /// A decoder over the sound, its header checked again (a file may
    /// have changed since it was first opened). Every call into it is
    /// guarded: a decoder panic while it plays ends the sound with an
    /// error instead of Kira's decoder thread (`stream_decoder`).
    fn open(&self) -> Result<StreamingSoundData<String>, String> {
        let decoder = match self {
            Self::File(path) => StreamDecoder::from_file(path)?,
            Self::Memory(bytes) => StreamDecoder::from_bytes(bytes)?,
            #[cfg(test)]
            Self::Crashing(bytes) => {
                let mut decoder = StreamDecoder::from_bytes(bytes)?;
                decoder.panic_next_decode = true;
                decoder
            }
        };
        Ok(StreamingSoundData::from_decoder(decoder))
    }
    /// The loop points in the file as it is now.
    fn loop_points(&self) -> Option<LoopPoints> {
        match self {
            Self::File(path) => LoopPoints::read(&mut std::io::BufReader::new(std::fs::File::open(path).ok()?)),
            Self::Memory(bytes) => LoopPoints::of(bytes),
            #[cfg(test)]
            Self::Crashing(_) => None,
        }
    }
}
#[derive(Default)]
pub struct Audio {
    manager: Option<Option<Manager>>,
    /// Sounds by slot; a freed sound's slot goes to the next one made,
    /// under a new id (`ids`).
    sounds: Vec<Clip>,
    /// Each slot's length and loop points.
    meta: Vec<Meta>,
    ids: ponko_base::slots::SlotIds,
    playing: HashMap<u64, Voice>,
    /// Where [`chance`](Self::chance) is.
    chances: u64,
    /// The voices that ended since the frame last sent their events.
    pub ended: Vec<SoundEnded>,
    /// No window: no device opens, and voices run as if heard.
    headless: bool,
    next: u64,
    pub buses: BusRegistry,
    /// One Kira track per bus that has played something.
    tracks: BusTracks,
    reverb: Option<(SendTrackHandle, ReverbHandle)>,
    /// The reverb's feedback and damping, as the room has them.
    room: Option<(f32, f32)>,
    /// Sounds that are asked for now begin with [`begin`](Self::begin).
    pub begins_later: bool,
    /// On the web: closed until the player's first gesture. Looping
    /// voices and music asked for before it wait, virtual, where they
    /// are in the sound.
    gate: Gate,
    /// How many voices are heard at once, and the frame's ranking.
    limits: limits::Limits,
    /// Voices that stopped being heard, still fading out: a Kira
    /// track ends its sounds the moment its handle drops, so each is
    /// kept, with the seconds left, until its fade is over.
    retiring: Vec<(Real, f32)>,
    /// The music player's clock and layers.
    music: music_out::MusicOut,
    /// The output device: which one, what happened to it.
    pub(crate) output: output::OutputState,
}
impl Audio {
    pub fn unlocked(&self) -> bool {
        let unlocked = !self.gate.is_locked();
        #[cfg(target_arch = "wasm32")]
        let unlocked = unlocked
            && self
                .manager
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(Manager::ready);
        unlocked
    }
    /// The web page was hidden (`true`: the sound stops where it is) or
    /// shown again.
    #[cfg(target_arch = "wasm32")]
    pub fn pause_page(&mut self, paused: bool) {
        if let Some(Some(manager)) = &self.manager {
            manager.pause(paused);
        }
    }
    /// A click, tap or key press: on the web the first one opens the
    /// output (browsers allow it now) and starts the voices that waited.
    /// Later ones start an output the browser paused again.
    pub fn user_gesture(&mut self) {
        if !self.gate.is_locked() {
            #[cfg(target_arch = "wasm32")]
            self.pause_page(false);
            return;
        }
        self.gate.open();
        // Opened here, inside the gesture, so the browser lets it play:
        // with the voices and the music that waited.
        if self.manager.is_none() {
            self.open_output();
        }
    }
    /// Whether what loops stands still for now: the browser hasn't
    /// allowed sound yet, or has paused it.
    pub fn waits(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(Some(manager)) = &self.manager
            && !manager.ready()
        {
            return true;
        }
        self.gate.is_locked()
    }
    /// No device opens from now on, and no browser is asked.
    pub fn set_headless(&mut self, headless: bool) {
        self.headless = headless;
        if headless {
            self.gate.open();
        }
    }
    /// Voice `id` is over, cut off if `stopped`: takes it out of the
    /// playing ones and notes it for the frame's events.
    fn end(&mut self, id: u64, stopped: bool) -> Option<Voice> {
        let voice = self.playing.remove(&id)?;
        self.note_end(id, voice.sound, stopped);
        Some(voice)
    }
    fn note_end(&mut self, id: u64, sound: u32, stopped: bool) {
        self.ended.push(SoundEnded {
            playing: Playing(id),
            sound: Sound::new(sound, self.meta(sound).made),
            stopped,
        });
    }
    /// For tools: whether the output device was opened (it opens on first use).
    pub fn device_state(&self) -> &'static str {
        match &self.manager {
            None => "not_opened",
            Some(None) => "failed",
            Some(Some(_)) => "open",
        }
    }
    fn manager(&mut self) -> Option<&mut Manager> {
        if self.manager.is_none() {
            if self.gate.is_locked() || self.headless {
                return None;
            }
            let opened = self.output.open_chosen();
            if opened.is_none() {
                self.output.keep_trying();
            }
            self.manager = Some(opened);
        }
        self.manager.as_mut()?.as_mut()
    }
    /// For tests: the backend playing into a buffer the test renders.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_buffer_output(sample_rate: u32) -> (Self, super::dsp::buffer::Output) {
        let (manager, output) = Manager::buffer(sample_rate).expect("the buffer backend opens");
        (
            Self {
                manager: Some(Some(manager)),
                ..Default::default()
            },
            output,
        )
    }
    pub fn load(&mut self, bytes: Vec<u8>) -> Result<(u32, f32), String> {
        Ok(self.load_decoded(decode_detached(bytes)?))
    }
    /// Sounds made and not freed, and the bytes they hold: decoded
    /// samples, or for a sound streamed from memory its encoded bytes
    /// (one streamed from a file is read as it plays: 0).
    pub fn inventory(&self) -> (usize, u64) {
        let live = self.sounds.iter().filter(|clip| !matches!(clip, Clip::Freed));
        (live.clone().count(), live.map(Self::clip_bytes).sum())
    }
    /// What sound `id` holds, as `inventory` counts it.
    pub fn sound_bytes(&self, id: u32) -> u64 {
        self.clip(id).map_or(0, Self::clip_bytes)
    }
    fn clip_bytes(clip: &Clip) -> u64 {
        match clip {
            Clip::Static(data) => (data.frames.len() * std::mem::size_of::<Frame>()) as u64,
            #[cfg(not(target_arch = "wasm32"))]
            Clip::Stream(StreamFrom::File(_)) => 0,
            Clip::Stream(StreamFrom::Memory(bytes)) => bytes.len() as u64,
            #[cfg(test)]
            Clip::Stream(StreamFrom::Crashing(bytes)) => bytes.len() as u64,
            #[cfg(feature = "video")]
            Clip::Chunked(bytes) => bytes.len() as u64,
            Clip::Freed => 0,
        }
    }
    /// Hot reload of file `name`, sound `id`: it plays `bytes` from now on.
    pub fn replace(&mut self, id: u32, bytes: Vec<u8>, name: &str) -> Result<(), String> {
        let decoded = decode_detached(bytes)?;
        let file = decoded.loop_points;
        let data = decoded.into_data();
        let (seconds, rate) = (data.duration().as_secs_f64(), f64::from(data.sample_rate));
        let slot = self.ids.slot(id);
        if let Some(clip) = self.clip_mut(id)
            && !matches!(clip, Clip::Freed)
        {
            *clip = Clip::Static(Box::new(data));
            if let Some(meta) = slot.and_then(|s| self.meta.get_mut(s)) {
                meta.seconds = seconds;
                meta.rate = rate;
                meta.file = file;
                let said = meta.tune;
                self.cut(id, said);
                // A shorter file may end before the loop does.
                self.check_loop(id, name);
            }
        }
        Ok(())
    }
    /// Has sound `id` be what is said of it from now on, also where it is
    /// playing. Its length then, in seconds.
    pub fn tune(&mut self, id: u32, tune: Tune) -> f32 {
        if tune == Tune::default() && self.meta(id).tune == tune {
            return self.meta(id).seconds as f32;
        }
        self.cut(id, tune);
        for voice in self.playing.values_mut().filter(|v| v.sound == id) {
            voice.tuned.0 = tune.volume.unwrap_or(1.0);
        }
        self.meta(id).seconds as f32
    }
    /// Notes what is said of sound `id`, and its length without the ends
    /// that are cut off.
    fn cut(&mut self, id: u32, tune: Tune) {
        let mut whole = self.whole(id);
        if let Some(Clip::Static(data)) = self.clip_mut(id) {
            data.slice = None;
            if let Some((start, end)) = tune.part(whole) {
                **data = data.slice(start..end);
            }
        }
        if let Some((start, end)) = tune.part(whole) {
            whole = end - start;
        }
        if let Some(meta) = self.ids.slot(id).and_then(|s| self.meta.get_mut(s)) {
            meta.tune = tune;
            meta.seconds = whole;
        }
    }
    /// The length of sound `id`'s file, in seconds; 0 if it isn't known.
    fn whole(&self, id: u32) -> f64 {
        match self.clip(id) {
            Some(Clip::Static(data)) => data.frames.len() as f64 / f64::from(data.sample_rate.max(1)),
            #[cfg(not(target_arch = "wasm32"))]
            Some(Clip::Stream(from)) => from.open().map_or(0.0, |data| stream_length(&data).0),
            #[cfg(target_arch = "wasm32")]
            Some(Clip::Stream(StreamFrom::Memory(bytes))) => {
                super::chunked::header(bytes).map_or(0.0, |header| header.seconds())
            }
            _ => self.meta(id).seconds,
        }
    }
    /// Drops sound `id`'s data and stops its voices.
    pub fn free(&mut self, id: u32) {
        let voices: Vec<u64> = self
            .playing
            .iter()
            .filter(|(_, v)| v.sound == id)
            .map(|(&v, _)| v)
            .collect();
        for voice in voices {
            self.stop(voice);
        }
        if let Some(clip) = self.clip_mut(id)
            && !matches!(clip, Clip::Freed)
        {
            *clip = Clip::Freed;
            self.ids.release(id);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn stream(&mut self, path: PathBuf) -> Result<(u32, f32), String> {
        if let Some(index) = self
            .sounds
            .iter()
            .position(|clip| matches!(clip, Clip::Stream(StreamFrom::File(p)) if *p == path))
        {
            let seconds = StreamFrom::File(path).open()?.duration().as_secs_f32();
            return Ok((self.ids.id_in(index), seconds));
        }
        self.add_stream(StreamFrom::File(path))
    }
    /// A sound streamed from encoded `bytes` held in memory (an asset
    /// source's): only the header is decoded now, the samples as it plays.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn stream_bytes(&mut self, bytes: Vec<u8>) -> Result<(u32, f32), String> {
        self.add_stream(StreamFrom::Memory(bytes.into()))
            .map_err(|e| format!("could not decode the sound: {e}"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn add_stream(&mut self, from: StreamFrom) -> Result<(u32, f32), String> {
        let (seconds, rate) = stream_length(&from.open()?);
        let file = from.loop_points();
        let id = self.push(Clip::Stream(from), seconds, rate);
        self.set_file_loop(id, file);
        Ok((id, seconds as f32))
    }
    /// On the web: only the header is decoded now, the samples a packet
    /// at a time as it plays (`chunked`).
    #[cfg(target_arch = "wasm32")]
    pub fn stream_bytes(&mut self, bytes: Vec<u8>) -> Result<(u32, f32), String> {
        let bytes: Arc<[u8]> = bytes.into();
        let header = super::chunked::header(&bytes).map_err(|e| format!("could not decode the sound: {e}"))?;
        let file = LoopPoints::of(&bytes);
        let id = self.push(
            Clip::Stream(StreamFrom::Memory(bytes)),
            header.seconds(),
            f64::from(header.sample_rate),
        );
        self.set_file_loop(id, file);
        Ok((id, header.seconds() as f32))
    }
    pub fn create(&mut self, sample_rate: u32, samples: &[f32]) -> (u32, f32) {
        let frames: Arc<[Frame]> = samples.iter().map(|&s| Frame::from_mono(s)).collect();
        self.add(StaticSoundData {
            sample_rate,
            frames,
            settings: Default::default(),
            slice: None,
        })
    }
    fn add(&mut self, data: StaticSoundData) -> (u32, f32) {
        let (seconds, rate) = (data.duration().as_secs_f64(), f64::from(data.sample_rate));
        (self.push(Clip::Static(Box::new(data)), seconds, rate), seconds as f32)
    }
    /// A sound [decoded](decode_detached) on another thread, added.
    pub fn load_decoded(&mut self, data: Decoded) -> (u32, f32) {
        let file = data.loop_points;
        let (id, seconds) = self.add(data.into_data());
        self.set_file_loop(id, file);
        (id, seconds)
    }
    /// Puts `clip` in a freed slot or a new one; returns its id.
    fn push(&mut self, clip: Clip, seconds: f64, rate: f64) -> u32 {
        let id = self.ids.make(self.sounds.len(), "sound");
        let slot = (id & ponko_base::slots::INDEX_MASK) as usize;
        let meta = Meta {
            seconds,
            made: seconds as f32,
            rate,
            set: None,
            file: None,
            tune: Tune::default(),
        };
        match self.sounds.get_mut(slot) {
            Some(s) => {
                *s = clip;
                self.meta[slot] = meta;
            }
            None => {
                self.sounds.push(clip);
                self.meta.push(meta);
            }
        }
        id
    }
    /// Slots in the sound table, live or freed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slots(&self) -> usize {
        self.sounds.len()
    }
    /// Sound `id`'s clip; `None` for an id whose slot went to a newer sound.
    fn clip(&self, id: u32) -> Option<&Clip> {
        self.sounds.get(self.ids.slot(id)?)
    }
    fn clip_mut(&mut self, id: u32) -> Option<&mut Clip> {
        self.sounds.get_mut(self.ids.slot(id)?)
    }
    fn meta(&self, id: u32) -> Meta {
        self.ids
            .slot(id)
            .and_then(|s| self.meta.get(s))
            .copied()
            .unwrap_or_default()
    }
    /// Where looping playbacks of sound `id` go back to and turn around.
    pub fn set_loop(&mut self, id: u32, start: f64, end: Option<f64>) {
        if let Some(meta) = self.ids.slot(id).and_then(|s| self.meta.get_mut(s)) {
            meta.set = Some((start, end));
            meta.check_loop("");
        }
    }
    fn set_file_loop(&mut self, id: u32, points: Option<LoopPoints>) {
        if let Some(meta) = self.ids.slot(id).and_then(|s| self.meta.get_mut(s)) {
            meta.file = points;
        }
    }
    /// Where looping playbacks of sound `id` go back to and turn
    /// around, in seconds, as its file says unless the game did.
    pub fn loop_points(&self, id: u32) -> (f64, Option<f64>) {
        self.meta(id).points()
    }
    /// Says so if the loop points in sound `id`'s file `name` make no loop.
    pub fn check_loop(&self, id: u32, name: &str) {
        self.meta(id).check_loop(name);
    }
    fn prepare(&mut self, bus: AudioBus) -> Option<()> {
        self.buses.ensure_default();
        self.buses.entries.get(bus.0)?;
        if self.reverb.is_none() {
            let mut reverb = ReverbBuilder::new().mix(1.0);
            if let Some((feedback, damping)) = self.room {
                reverb = reverb.feedback(f64::from(feedback)).damping(f64::from(damping));
            }
            let mut track = SendTrackBuilder::new();
            let handle = track.add_effect(reverb);
            self.reverb = Some((self.manager()?.add_send_track(track).ok()?, handle));
        }
        let manager = self.manager.as_mut()?.as_mut()?;
        self.tracks.ensure(manager, &self.buses, bus)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn play(&mut self, sound: u32, p: SoundParams) -> u64 {
        self.play_from(sound, p, AudioBus::default(), AudioEffects::default(), 0.0)
    }
    /// Plays sound `sound` on `bus`, `from` seconds into the sound (a
    /// looping one wraps into its loop): an ambient loop that comes
    /// into earshot carries on where it would be had it played all
    /// along. A start past 0 fades in, so it doesn't click.
    pub fn play_from(&mut self, sound: u32, p: SoundParams, bus: AudioBus, effects: AudioEffects, from: f64) -> u64 {
        self.next += 1;
        let id = self.next;
        // Before the first gesture a one-shot is dropped: a click or
        // footstep heard seconds late would be out of place.
        if p.looping || !self.gate.is_locked() {
            let mut voice = Voice::new(sound, p, bus, effects);
            let tune = self.meta(sound).tune;
            if tune != Tune::default() {
                voice.tuned = tune.of_voice(self.chance(), self.chance());
            }
            if from.is_finite() && from > 0.0 {
                voice.position = from;
            }
            voice.fresh = u8::from(self.begins_later);
            self.playing.insert(id, voice);
            if !self.begins_later {
                self.admit(id);
            }
        } else {
            self.note_end(id, sound, true);
        }
        id
    }
    /// A number from 0 to 1. The game's own are left alone: a sound is
    /// never part of what must come out the same.
    fn chance(&mut self) -> f32 {
        self.chances = self
            .chances
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        (self.chances >> 40) as f32 / (1u32 << 24) as f32
    }
    /// Makes voice `id` heard from where it is, now or when its plan
    /// says. Whether it is real afterwards.
    fn realize(&mut self, id: u64) -> bool {
        let Some(v) = self.playing.get_mut(&id) else {
            return false;
        };
        if v.real.is_some() {
            return true;
        }
        v.take_over_fades();
        let when = v.start.map_or(StartTime::Immediate, |p| p.at);
        let fade_in = v.start.filter(|p| p.seconds > 0.0).map(|p| p.rest());
        let (sound, bus, looping) = (v.sound, v.bus, v.params.looping);
        let (volume, pan, speed) = v.heard();
        let (position, ending) = (v.position, v.end.is_some());
        let meta = self.meta(sound);
        let from = wrap(position, meta, looping);
        // Heard again from the middle of the sound (it was virtual, or
        // stole a voice, or an ambient loop came into earshot): a short
        // fade in, as going virtual fades out, so neither clicks. A
        // sound from its start keeps its attack. A fade-out still to
        // come replaces a fade in, and would start from its silence.
        let fade_in = match fade_in {
            None if from > 0.0 && !ending => Some(Tween {
                duration: limits::VOICE_FADE,
                ..Tween::default()
            }),
            fade_in => fade_in,
        };
        if self.prepare(bus).is_none() {
            return false;
        }
        let send = self.reverb.as_ref().map(|(r, _)| r.id());
        let gain = self.buses.chain_gain(bus);
        let Some(v) = self.playing.get(&id) else {
            return false;
        };
        let (cutoff, sent) = (v.cutoff(), v.send(gain));
        let mut builder = TrackBuilder::new().sound_capacity(2).sub_track_capacity(1);
        if let Some(send) = send {
            builder = builder.with_send(send, sent);
        }
        let filter = builder.add_effect(FilterBuilder::new().cutoff(cutoff));
        let Some(Ok(mut track)) = self.tracks.track(bus).map(|t| t.add_sub_track(builder)) else {
            return false;
        };
        let volume_db = volume_db(volume);
        let rate = f64::from(finite(speed, 1.0).max(0.01));
        let (start, end) = meta.region();
        let Some(clip) = self.clip(sound) else {
            return false;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let mut now = None;
        let handle = match clip {
            Clip::Freed => return false,
            Clip::Static(data) => {
                let mut data = (**data)
                    .clone()
                    .volume(volume_db)
                    .playback_rate(rate)
                    .panning(pan)
                    .start_time(when)
                    .fade_in_tween(fade_in);
                if from > 0.0 {
                    data = data.start_position(from);
                }
                // Without a sample there is nothing to go round.
                if looping && !data.frames.is_empty() {
                    data = match end {
                        Some(end) => data.loop_region(start..end),
                        None => data.loop_region(start..),
                    };
                }
                track.play(data).ok().map(Handle::Static)
            }
            #[cfg(not(target_arch = "wasm32"))]
            Clip::Stream(stream) => {
                let Ok(data) = stream.open() else {
                    return false;
                };
                let whole = data.unsliced_duration().as_secs_f64();
                let data = match meta.tune.part(whole) {
                    Some((start, end)) => data.slice(start..end),
                    None => data,
                };
                let mut data = data
                    .volume(volume_db)
                    .playback_rate(rate)
                    .panning(pan)
                    .start_time(when)
                    .fade_in_tween(fade_in);
                if from > 0.0 {
                    data = data.start_position(from);
                }
                if looping && data.num_frames() > 0 {
                    // The file may have changed since it was first opened.
                    let (seconds, rate) = stream_length(&data);
                    let file = stream.loop_points();
                    let read = Meta {
                        seconds,
                        rate,
                        file,
                        ..meta
                    };
                    if (file, seconds) != (meta.file, meta.seconds) {
                        let name = match stream {
                            StreamFrom::File(path) => path.display().to_string(),
                            _ => String::new(),
                        };
                        now = Some((read, name));
                    }
                    let (start, end) = read.region();
                    data = match end {
                        Some(end) => data.loop_region(start..end),
                        None => data.loop_region(start..),
                    };
                }
                track.play(data).ok().map(Handle::Stream)
            }
            #[cfg(target_arch = "wasm32")]
            Clip::Stream(StreamFrom::Memory(bytes)) => track
                .play(
                    ChunkedData::new(bytes.clone(), volume, rate, looping)
                        .panning(pan)
                        .start_time(when)
                        .start_position(from)
                        .loop_points(start, end)
                        .part(meta.tune.part(0.0))
                        .fade_in(fade_in),
                )
                .ok()
                .map(Handle::Chunked),
            #[cfg(feature = "video")]
            Clip::Chunked(bytes) => track
                .play(
                    ChunkedData::new(bytes.clone(), volume, rate, looping)
                        .panning(pan)
                        .start_time(when)
                        .start_position(from)
                        .loop_points(start, end)
                        .fade_in(fade_in),
                )
                .ok()
                .map(Handle::Chunked),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((read, name)) = now {
            read.check_loop(&name);
            if let Some(meta) = self.ids.slot(sound).and_then(|s| self.meta.get_mut(s)) {
                *meta = read;
            }
        }
        let Some(mut handle) = handle else {
            return false;
        };
        let Some(v) = self.playing.get_mut(&id) else {
            handle.stop(Tween::default());
            return false;
        };
        v.send_gain = gain;
        v.position = from;
        if let Some(end) = &v.end {
            handle.stop(end.rest());
        }
        v.real = Some(Real { handle, track, filter });
        v.send_level();
        true
    }
    /// Stops voice `id` being heard and keeps its place: it goes on
    /// virtually and can be heard again from there.
    fn virtualize(&mut self, id: u64) {
        if let Some(v) = self.playing.get_mut(&id)
            && let Some(real) = v.real.take()
        {
            v.position = real.handle.position();
            self.retire(real, limits::VOICE_FADE);
        }
    }
    /// Stops `real` with a fade of `fade` and keeps its track until
    /// the fade is over, so it ends without a click.
    fn retire(&mut self, mut real: Real, fade: std::time::Duration) {
        real.handle.stop(Tween {
            duration: fade,
            ..Tween::default()
        });
        self.retiring.push((real, limits::RETIRE_SECONDS));
    }
    /// Brings the Kira tracks in line with the bus model: rebuilds
    /// buses whose parent or chain changed (their voices carry on from
    /// where they were), then sends volumes, effect settings, pauses,
    /// ducking and reverb sends that changed.
    pub fn sync_buses(&mut self) {
        if self.tracks.drop_stale(&self.buses) {
            let mut moved: Vec<u64> = self
                .playing
                .iter()
                .filter(|(_, v)| v.real.is_some() && !self.tracks.has_track(v.bus))
                .map(|(&id, _)| id)
                .collect();
            moved.sort_unstable();
            for id in moved {
                let ended = self.playing.get(&id).filter(|v| v.over()).map(|v| v.stopping);
                if let Some(stopped) = ended {
                    self.end(id, stopped);
                    continue;
                }
                self.virtualize(id);
                self.realize(id);
            }
        }
        self.tracks.push(&self.buses);
        if let Some((send, _)) = &self.reverb {
            for voice in self.playing.values_mut() {
                let gain = self.buses.chain_gain(voice.bus);
                let sent = voice.send(gain);
                if gain != voice.send_gain
                    && let Some(real) = &mut voice.real
                {
                    voice.send_gain = gain;
                    let _ = real.track.set_send(send.id(), sent, Tween::default());
                }
            }
        }
    }
    /// Moves voice `id` to `seconds` into its sound, wherever it is
    /// decoded from: a new playback from there takes over with a short
    /// fade. Not a music layer: it would leave the others and the beat.
    pub fn seek(&mut self, id: u64, seconds: f64) {
        let Some(v) = self.playing.get(&id) else {
            return;
        };
        if v.exempt && v.params.looping {
            return;
        }
        let meta = self.meta(v.sound);
        // Past the end of a one-shot: it is over.
        if !v.params.looping && meta.seconds > 0.0 && seconds >= meta.seconds {
            if let Some(real) = self.end(id, false).and_then(|v| v.real) {
                self.retire(real, limits::VOICE_FADE);
            }
            return;
        }
        let position = wrap(seconds, meta, v.params.looping);
        let heard = v.real.is_some();
        self.virtualize(id);
        if let Some(v) = self.playing.get_mut(&id) {
            v.position = position;
        }
        if heard {
            self.realize(id);
        }
    }
    /// Seconds into voice `id`; `None` once it ended.
    pub fn voice_position(&self, id: u64) -> Option<f64> {
        let v = self.playing.get(&id)?;
        Some(v.real.as_ref().map_or(v.position, |r| r.handle.position()))
    }
    pub fn effects(&mut self, id: u64, effects: AudioEffects) {
        if let Some(voice) = self.playing.get_mut(&id) {
            let effects = effects.validated();
            voice.effects = effects;
            self.send_effects(id);
        }
    }
    /// Sends voice `id`'s cutoff and reverb to the mixer.
    fn send_effects(&mut self, id: u64) {
        let Some(voice) = self.playing.get_mut(&id) else {
            return;
        };
        let gain = self.buses.chain_gain(voice.bus);
        let (cutoff, sent) = (voice.cutoff(), voice.send(gain));
        let Some(real) = &mut voice.real else {
            return;
        };
        real.filter.set_cutoff(cutoff, Tween::default());
        if let Some((send, _)) = &self.reverb {
            let _ = real.track.set_send(send.id(), sent, Tween::default());
        }
    }
    /// What walls leave of voice `id`, up to `hz`, and how much of the
    /// room's echo it has.
    pub fn surround(&mut self, id: u64, hz: f32, echo: f32) {
        let Some(voice) = self.playing.get_mut(&id) else {
            return;
        };
        // Nothing is sent for what nobody can hear.
        let same = (voice.walls_hz / hz - 1.0).abs() < 0.005 && (voice.echo - echo).abs() < 0.002;
        if !same {
            (voice.walls_hz, voice.echo) = (hz, echo);
            self.send_effects(id);
        }
    }
    /// Begins voice `id`, asked for with [`begins_later`](Self::begins_later).
    pub fn begin(&mut self, id: u64) {
        if let Some(voice) = self.playing.get_mut(&id).filter(|v| v.fresh > 0) {
            voice.fresh = 0;
            self.admit(id);
        }
    }
    /// Makes the shared reverb sound like a room.
    pub fn set_room(&mut self, feedback: f32, damping: f32) {
        let near = |a: f32, b: f32| (a - b).abs() < 5e-4;
        if self.room.is_some_and(|(f, d)| near(f, feedback) && near(d, damping)) {
            return;
        }
        self.room = Some((feedback, damping));
        if let Some((_, reverb)) = &mut self.reverb {
            reverb.set_feedback(f64::from(feedback), Tween::default());
            reverb.set_damping(f64::from(damping), Tween::default());
        }
    }
    pub fn spatialize(&mut self, id: u64, volume: f32, pan: f32, speed: f32, blend: f32) {
        if let Some(v) = self.playing.get_mut(&id) {
            v.spatial = Some([volume, pan, speed, blend]);
            let (volume, pan, speed) = v.heard();
            if let Some(real) = &mut v.real {
                real.handle.apply(volume, pan, speed);
            }
        }
    }
    /// Holds voice `id` where it is, silent, or lets it go on from there
    /// (with the next frame's ranking).
    pub fn hold(&mut self, id: u64, held: bool) {
        let Some(v) = self.playing.get_mut(&id).filter(|v| v.held != held) else {
            return;
        };
        v.held = held;
        if held {
            self.virtualize(id);
        }
    }
    /// The game is paused: the voices up to `newest` wait where they are,
    /// but those of `kept` and those on the bus `music`. Or it goes on,
    /// and they do.
    pub fn wait(&mut self, paused: bool, newest: u64, kept: &[Playing], music: Option<AudioBus>) {
        let mut held = Vec::new();
        for (&id, v) in &mut self.playing {
            let goes_on =
                v.exempt || kept.contains(&Playing(id)) || music.is_some_and(|music| self.buses.descends(v.bus, music));
            let waits = paused && id <= newest && !goes_on;
            if std::mem::replace(&mut v.waits, waits) != waits && waits {
                held.push(id);
            }
        }
        for id in held {
            self.virtualize(id);
        }
    }
    /// The last voice that was started.
    pub fn newest(&self) -> u64 {
        self.next
    }
    pub fn stop(&mut self, id: u64) {
        if let Some(v) = self.end(id, true)
            && let Some(real) = v.real
        {
            self.retire(real, limits::VOICE_FADE);
        }
    }
}
/// A stream's length in seconds and its samples a second.
#[cfg(not(target_arch = "wasm32"))]
fn stream_length(data: &StreamingSoundData<String>) -> (f64, f64) {
    let seconds = data.duration().as_secs_f64();
    let frames = data.num_frames() as f64;
    (seconds, if seconds > 0.0 { frames / seconds } else { 0.0 })
}
/// `position` brought inside the sound: a looping one back into its
/// loop, a finished one-shot to its end.
fn wrap(position: f64, meta: Meta, looping: bool) -> f64 {
    let position = position.max(0.0);
    if meta.seconds <= 0.0 {
        return 0.0;
    }
    if !looping {
        return position.min(meta.seconds);
    }
    let (start, end) = meta.region();
    let end = end.unwrap_or(meta.seconds).min(meta.seconds);
    let start = start.clamp(0.0, end);
    if position < end || end - start <= 1e-9 {
        return position.min(end);
    }
    start + (position - start) % (end - start)
}
/// Decodes a whole sound, refusing a header that claims a sample rate,
/// channels or length over the limits of [`sound_file`](super::sound_file)
/// and stopping at the length limit however short the header said it was.
/// On any thread, as `Audio::load_sound` does.
pub fn decode_detached(bytes: Vec<u8>) -> Result<Decoded, String> {
    let mut slices = crate::slices::SoundSlices::new(bytes)?;
    while !slices.step()? {}
    Ok(slices.finish())
}
/// A decoded sound, made on any thread (asset groups decode on workers).
#[derive(Debug)]
pub struct Decoded {
    pub sample_rate: u32,
    pub frames: Arc<[Frame]>,
    /// The ones its file carries.
    pub loop_points: Option<LoopPoints>,
}
impl Decoded {
    fn into_data(self) -> StaticSoundData {
        StaticSoundData {
            sample_rate: self.sample_rate,
            frames: self.frames,
            settings: Default::default(),
            slice: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Quantize;

    #[test]
    fn audio_stream_loads_headers_reuses_handle_and_never_opens_device() {
        let path = std::env::temp_dir().join(format!(
            "ponko-audio-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut wav = Vec::from(&b"RIFF"[..]);
        wav.extend_from_slice(&236u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&100u32.to_le_bytes());
        wav.extend_from_slice(&200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&200u32.to_le_bytes());
        wav.resize(244, 0);
        std::fs::write(&path, wav).unwrap();
        let mut audio = Audio::default();
        let first = audio.stream(path.clone());
        let second = audio.stream(path.clone());
        std::fs::remove_file(path).unwrap();
        assert_eq!(first.unwrap(), second.unwrap());
        assert_eq!(audio.sounds.len(), 1);
        assert!(audio.manager.is_none());
        assert!(matches!(&audio.sounds[0], Clip::Stream(_)));
    }

    #[test]
    fn a_decoder_panic_while_a_stream_plays_ends_that_sound_with_an_error_not_the_game() {
        use crate::test_files::{hostile_wav, wav};
        let (mut audio, out) = Audio::with_buffer_output(8000);
        let tone: Vec<i16> = (0..8000).map(|i| if i % 20 < 10 { 8000 } else { -8000 }).collect();
        let bytes = wav(8000, &tone);
        let crashing = audio.push(Clip::Stream(StreamFrom::Crashing(bytes.clone())), 1.0, 8000.0);
        let fine = audio.push(Clip::Stream(StreamFrom::Memory(bytes)), 1.0, 8000.0);
        let looping = SoundParams::default().with_looping(true);
        let crashed = audio.play(crashing, looping);
        let playing = audio.play(fine, looping);
        // Kira decodes on its own thread: mix until it has caught up.
        let rms = |frames: &[[f32; 2]]| (frames.iter().map(|f| f[0] * f[0]).sum::<f32>() / frames.len() as f32).sqrt();
        let mut loudness = 0.0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while (audio.playing.contains_key(&crashed) || loudness < 0.05) && std::time::Instant::now() < deadline {
            loudness = rms(&out.render(1.0 / 60.0));
            audio.update(1.0 / 60.0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!audio.playing.contains_key(&crashed), "the crashed stream ended");
        assert!(audio.playing.contains_key(&playing), "the other stream plays on");
        assert!(loudness > 0.05, "and is heard: {loudness}");
        // The known hostile header: refused when the stream opens.
        assert!(audio.stream_bytes(hostile_wav()).is_err());
    }

    /// The backend as on the web before the first click.
    fn locked() -> Audio {
        let mut audio = Audio::default();
        audio.gate.lock();
        audio
    }

    #[test]
    fn web_audio_before_the_first_gesture_never_opens_the_device() {
        let mut audio = locked();
        let (sound, _) = audio.create(100, &[0.1; 100]);
        let looping = SoundParams::default().with_looping(true);
        let music = audio.play(sound, looping);
        let click = audio.play(sound, SoundParams::default());
        audio.effects(music, AudioEffects::default());
        let song = audio.music_play(&[(sound, 1.0)], 120.0, 4, 1.0, AudioBus::default(), 0.0, Quantize::Now);
        let stinger = audio.music_stinger(sound, AudioBus::default(), Quantize::Now);
        let (stopped, freed) = (audio.play(sound, looping), audio.create(100, &[0.1; 100]).0);
        let freed_voice = audio.play(freed, looping);
        audio.stop(stopped);
        audio.free(freed);
        audio.update(0.5);
        assert!(!audio.unlocked());
        assert!(audio.manager.is_none());
        // Only what loops waits; one-shots are dropped.
        assert!(audio.playing.contains_key(&music) && audio.playing.contains_key(&song[0]));
        for gone in [click, stinger, stopped, freed_voice] {
            assert!(!audio.playing.contains_key(&gone));
        }
    }

    #[test]
    fn desktop_audio_is_unlocked_and_gestures_change_nothing() {
        let mut audio = Audio::default();
        assert!(audio.unlocked());
        audio.user_gesture();
        assert!(audio.manager.is_none(), "a gesture opens nothing on the desktop");
    }
}
