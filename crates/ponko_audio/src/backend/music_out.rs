//! The music player on the audio thread: one Kira clock ticking the beats
//! of the song playing, and the song's layers as voices that are never
//! virtual. Changes on the beat are scheduled at clock times, so they land
//! on the same sample in every layer.

use super::{Audio, AudioBus, AudioEffects, SoundParams, StartTime, Tween, Voice, volume_db};
use crate::music::{Quantize, boundary};
use kira::clock::{ClockHandle, ClockSpeed, ClockTime};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct MusicOut {
    clock: Option<ClockHandle>,
    /// 0: not set (1).
    speed: f32,
    /// The song that plays, or the one that waits for its beat to take over.
    song: SongOut,
    /// While a change of the song waits: the one still heard.
    waiting: Option<Waiting>,
    clock_paused: bool,
}

/// A song on the mixer. The default is silence: no layers and no grid.
#[derive(Clone, Default)]
struct SongOut {
    /// The song's beat is the clock's ticks plus this.
    offset: f64,
    bpm: f32,
    beats_per_bar: u32,
    volume: f32,
    bus: AudioBus,
    /// Its layers, by voice id.
    layers: Vec<u64>,
}

/// A new song or a stop that waits for its beat.
struct Waiting {
    at: ClockTime,
    /// The song that plays until then.
    heard: SongOut,
    /// The music's speed was changed meanwhile, which took the place of the
    /// clock's planned change to the new song's tempo.
    tempo_due: bool,
}

impl MusicOut {
    fn speed(&self) -> f32 {
        if self.speed > 0.0 { self.speed } else { 1.0 }
    }
    fn ticks_per_minute(&self, song: &SongOut) -> ClockSpeed {
        ClockSpeed::TicksPerMinute(f64::from(song.bpm * self.speed()))
    }
    /// The song that is heard now.
    fn heard(&self) -> &SongOut {
        self.waiting.as_ref().map_or(&self.song, |w| &w.heard)
    }
    /// When `at` comes on the grid of the song that is heard: a clock time,
    /// or now.
    fn when(&self, at: Quantize) -> StartTime {
        let song = self.heard();
        let Some(clock) = &self.clock else {
            return StartTime::Immediate;
        };
        if at == Quantize::Now || song.bpm <= 0.0 {
            return StartTime::Immediate;
        }
        let t = clock.time();
        let beat = t.ticks as f64 + t.fraction + song.offset;
        let target = boundary(beat, at, song.beats_per_bar, song.bpm) - song.offset;
        StartTime::ClockTime(ClockTime::from_ticks_f64(clock.id(), target.max(0.0)))
    }
    /// Lets go of a change whose beat has come.
    fn settle(&mut self) {
        let now = self.clock.as_ref().map(ClockHandle::time);
        let come = |w: &Waiting| now.is_none_or(|now| now >= w.at);
        let Some(w) = self.waiting.take_if(|w| come(w)) else {
            return;
        };
        if w.tempo_due && self.song.bpm > 0.0 {
            let ticks = self.ticks_per_minute(&self.song);
            if let Some(clock) = &mut self.clock {
                clock.set_speed(ticks, tween(StartTime::Immediate, 0.0));
            }
        }
    }
}

/// Something the mixer was asked to do to a music voice, from a beat on and
/// over a time, followed on the game side.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Planned {
    pub at: StartTime,
    pub seconds: f32,
    /// Seconds of it that are over.
    pub done: f32,
}

impl Planned {
    fn new(at: StartTime, seconds: f32) -> Self {
        Self {
            at,
            seconds: seconds.max(0.0),
            done: 0.0,
        }
    }
    /// Whether its beat has come, `clock` being the music's time now.
    pub fn begun(&self, clock: Option<ClockTime>) -> bool {
        match (self.at, clock) {
            (StartTime::ClockTime(at), Some(now)) => now >= at,
            _ => true,
        }
    }
    /// One frame along. Whether it is over.
    pub fn advance(&mut self, dt: f32, clock: Option<ClockTime>) -> bool {
        if !self.begun(clock) {
            return false;
        }
        self.done += dt;
        self.done >= self.seconds
    }
    pub fn left(&self) -> f32 {
        (self.seconds - self.done).max(0.0)
    }
    /// What is left of it, for a new playback.
    pub fn rest(&self) -> Tween {
        tween(self.at, self.left())
    }
    /// Where a fade between two linear volumes is now: Kira's fades run
    /// evenly in decibels.
    pub fn fraction_db(&self, from: f32, to: f32) -> f32 {
        let (from, to) = (volume_db(from).0, volume_db(to).0);
        let t = if self.seconds > 0.0 {
            (self.done / self.seconds).min(1.0)
        } else {
            f32::from(self.done > 0.0)
        };
        kira::Decibels(from + (to - from) * t).as_amplitude()
    }
}

impl Voice {
    /// The music's clock is going away: what waited for it happens at once.
    pub(crate) fn forget_clock(&mut self) {
        let level = self.level.as_mut().map(|(plan, _)| plan);
        for plan in [self.start.as_mut(), self.end.as_mut(), level].into_iter().flatten() {
            plan.at = StartTime::Immediate;
        }
    }
}

fn tween(when: StartTime, seconds: f32) -> Tween {
    Tween {
        start_time: when,
        duration: Duration::from_secs_f32(seconds.max(0.0)),
        ..Default::default()
    }
}

impl Audio {
    /// Starts a song's layers (sound id and volume each) at `at`, fading
    /// out the old song's over `fade`. Returns the layers' voice ids.
    #[allow(clippy::too_many_arguments)] // the song's fields, passed apart
    pub fn music_play(
        &mut self,
        layers: &[(u32, f32)],
        bpm: f32,
        beats_per_bar: u32,
        volume: f32,
        bus: AudioBus,
        fade: f32,
        at: Quantize,
    ) -> Vec<u64> {
        self.call_off_change();
        let when = self.music.when(at);
        // The old grid's beats per second, to time the tempo change.
        let old_rate = f64::from(self.music.song.bpm * self.music.speed()) / 60.0;
        self.music_out(when, fade);
        // The new song's grid starts where it does.
        self.music.song = SongOut {
            offset: 0.0,
            bpm,
            beats_per_bar: beats_per_bar.max(1),
            volume,
            bus,
            layers: Vec::new(),
        };
        let mut start = when;
        let ticks = self.music.ticks_per_minute(&self.music.song);
        if bpm > 0.0 {
            if self.music.clock.is_none() {
                self.new_music_clock(0.0);
                start = self.music.clock.as_ref().map_or(StartTime::Immediate, |c| {
                    StartTime::ClockTime(ClockTime::from_ticks_u64(c, 0))
                });
            } else if let Some(clock) = &mut self.music.clock {
                let now = clock.time();
                let now = now.ticks as f64 + now.fraction;
                let at_tick = match when {
                    StartTime::ClockTime(t) => t.ticks as f64 + t.fraction,
                    _ => now,
                };
                // A clock can't wait for its own ticks (Kira gives it only
                // the others' times), so the change waits the same time on
                // the audio thread's sample count instead.
                let wait = if old_rate > 0.0 {
                    (at_tick - now).max(0.0) / old_rate
                } else {
                    0.0
                };
                let change = Tween {
                    start_time: StartTime::Delayed(Duration::from_secs_f64(wait)),
                    duration: Duration::ZERO,
                    ..Default::default()
                };
                clock.set_speed(ticks, change);
                self.music.song.offset = -at_tick;
            }
        }
        let speed = self.music.speed();
        let mut ids = Vec::with_capacity(layers.len());
        for &(sound, layer_volume) in layers {
            self.next += 1;
            let id = self.next;
            let mut voice = Voice::new(
                sound,
                SoundParams {
                    volume: layer_volume * volume,
                    speed,
                    looping: true,
                    ..SoundParams::default()
                },
                bus,
                AudioEffects::default(),
            );
            voice.exempt = true;
            voice.start = Some(Planned::new(start, fade));
            self.playing.insert(id, voice);
            self.realize(id);
            ids.push(id);
        }
        self.music.song.layers.clone_from(&ids);
        ids
    }

    /// Takes back a new song or a stop that waits for its beat: what was
    /// queued is never heard, and the song that is goes on as the playing one.
    fn call_off_change(&mut self) {
        self.music.settle();
        let Some(w) = self.music.waiting.take() else { return };
        let queued = std::mem::replace(&mut self.music.song, w.heard);
        self.fade_layers(&queued.layers, StartTime::Immediate, 0.0);
        if self.music.song.bpm > 0.0 {
            let ticks = self.music.ticks_per_minute(&self.music.song);
            if let Some(clock) = &mut self.music.clock {
                // In place of the change to the queued song's tempo.
                clock.set_speed(ticks, tween(StartTime::Immediate, 0.0));
            }
        }
    }

    /// Fades the playing song out from `when`, which leaves silence: until
    /// then its grid goes on.
    fn music_out(&mut self, when: StartTime, fade: f32) {
        let heard = std::mem::take(&mut self.music.song);
        self.fade_layers(&heard.layers, when, fade);
        if let StartTime::ClockTime(at) = when {
            self.music.waiting = Some(Waiting {
                at,
                heard,
                tempo_due: false,
            });
        }
    }

    /// Fades `layers` out from `when` and lets them go.
    fn fade_layers(&mut self, layers: &[u64], when: StartTime, fade: f32) {
        for &id in layers {
            let Some(v) = self.playing.get_mut(&id) else {
                continue;
            };
            match &mut v.real {
                Some(real) => {
                    // A short fade at least, so the cut doesn't click.
                    let end = Planned::new(when, fade.max(0.01));
                    real.handle.stop(end.rest());
                    v.end = Some(end);
                    v.stopping = true;
                }
                None => {
                    self.end(id, true);
                }
            }
        }
    }

    pub fn music_stop(&mut self, fade: f32, at: Quantize) {
        self.call_off_change();
        let when = self.music.when(at);
        self.music_out(when, fade);
    }

    pub fn music_layer(&mut self, layer: usize, volume: f32, fade: f32, at: Quantize) {
        self.music.settle();
        let when = self.music.when(at);
        // The song that is heard then.
        let queued = matches!((&self.music.waiting, when), (Some(w), StartTime::ClockTime(at)) if at >= w.at);
        let song = if queued { &self.music.song } else { self.music.heard() };
        let Some(&id) = song.layers.get(layer) else {
            return;
        };
        let song_volume = song.volume;
        if let Some(v) = self.playing.get_mut(&id) {
            let from = v
                .level
                .map_or(v.params.volume, |(p, from)| p.fraction_db(from, v.params.volume));
            v.params.volume = volume * song_volume;
            v.level = Some((Planned::new(when, fade), from));
            v.send_level();
        }
    }

    pub fn music_stinger(&mut self, sound: u32, bus: AudioBus, at: Quantize) -> u64 {
        self.music.settle();
        let when = self.music.when(at);
        self.next += 1;
        let id = self.next;
        if self.gate.is_locked() {
            // Dropped, as every one-shot before the first gesture.
            self.note_end(id, sound, true);
            return id;
        }
        let mut voice = Voice::new(sound, SoundParams::default(), bus, AudioEffects::default());
        voice.exempt = true;
        voice.start = Some(Planned::new(when, 0.0));
        self.playing.insert(id, voice);
        self.realize(id);
        id
    }

    pub fn music_speed(&mut self, speed: f32, fade: f32) {
        self.music.speed = speed;
        let t = tween(StartTime::Immediate, fade);
        self.music.settle();
        let heard = self.music.waiting.iter().flat_map(|w| &w.heard.layers);
        for id in self.music.song.layers.iter().chain(heard) {
            if let Some(v) = self.playing.get_mut(id) {
                v.params.speed = speed;
                if let Some(real) = &mut v.real {
                    real.handle.set_speed(speed, t);
                }
            }
        }
        if self.music.heard().bpm > 0.0 {
            let ticks = self.music.ticks_per_minute(self.music.heard());
            if let Some(clock) = &mut self.music.clock {
                clock.set_speed(ticks, t);
            }
            if let Some(w) = &mut self.music.waiting {
                w.tempo_due = true;
            }
        }
    }

    /// The music clock's time.
    pub(crate) fn music_now(&self) -> Option<ClockTime> {
        self.music.clock.as_ref().map(ClockHandle::time)
    }

    /// A clock for the music, started at `beat` of the song.
    fn new_music_clock(&mut self, beat: f64) {
        let speed = self.music.ticks_per_minute(&self.music.song);
        let Some(manager) = self.manager() else {
            return;
        };
        if let Ok(mut clock) = manager.add_clock(speed) {
            clock.start();
            self.music.clock = Some(clock);
            self.music.song.offset = beat;
            self.music.clock_paused = false;
        }
    }

    /// The output is going away: its clock goes with it.
    pub(crate) fn drop_music_clock(&mut self) {
        self.music.clock = None;
        // What waited for it happens at once (see `forget_clock`).
        self.music.waiting = None;
    }

    /// The output was opened again: a new clock, at the beat the first
    /// layer had reached.
    pub(crate) fn restart_music_clock(&mut self, position: f64) {
        self.music.clock = None;
        if self.music.song.bpm > 0.0 && !self.music.song.layers.is_empty() {
            self.new_music_clock(position * f64::from(self.music.song.bpm) / 60.0);
        }
    }

    /// The first layer's place in its sound, for opening the output again.
    pub(crate) fn music_position(&self) -> Option<f64> {
        let id = self.music.song.layers.first()?;
        let v = self.playing.get(id)?;
        Some(v.real.as_ref().map_or(v.position, |r| r.handle.position()))
    }

    /// Holds the clock while the music's bus is paused, so the grid stays
    /// on the music.
    pub(crate) fn update_music(&mut self) {
        self.music.settle();
        let paused = self.buses.paused(self.music.heard().bus);
        if let Some(clock) = &mut self.music.clock
            && paused != self.music.clock_paused
        {
            if paused {
                clock.pause();
            } else {
                clock.start();
            }
            self.music.clock_paused = paused;
        }
    }

    /// For tests: layer `i`'s voice id.
    #[cfg(any(test, feature = "test-support"))]
    pub fn music_layer_id(&self, i: usize) -> Option<u64> {
        self.music.song.layers.get(i).copied()
    }

    /// For tests: the clock's song beat.
    #[cfg(any(test, feature = "test-support"))]
    pub fn music_clock_beat(&self) -> Option<f64> {
        let t = self.music.clock.as_ref()?.time();
        Some(t.ticks as f64 + t.fraction + self.music.heard().offset)
    }
}
