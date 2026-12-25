//! The mixer's buses.

use super::{BusEffect, Ducking, MixerSnapshot};
use ponko_base::error::{Error, ErrorKind};

/// Named mixer bus, created once with `Audio::bus`. Handles belong to
/// their creating context. The default handle selects the `sfx` bus.
/// ```
/// use ponko::prelude::AudioBus;
/// let bus = AudioBus::default();
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(transparent)] // the C API mirrors it as a `size_t`
pub struct AudioBus(#[doc(hidden)] pub usize);

/// Per-voice Kira low-pass and shared reverb send settings. Invalid values
/// become defaults; cutoff is clamped to 20–20,000 Hz and send to 0–1.
/// ```
/// use ponko::audio::AudioEffects;
/// let underwater = ponko::audio::AudioEffects { low_pass_hz: 800.0, reverb: 0.3 };
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioEffects {
    /// Low-pass cutoff in Hz. Default 20,000.
    /// ```
    /// # use ponko::audio::AudioEffects;
    /// assert_eq!(ponko::audio::AudioEffects::default().low_pass_hz, 20_000.0);
    /// ```
    pub low_pass_hz: f32,
    /// Linear send gain to a shared, fully wet Kira reverb. Default zero.
    /// ```
    /// # use ponko::audio::AudioEffects;
    /// assert_eq!(ponko::audio::AudioEffects::default().reverb, 0.0);
    /// ```
    pub reverb: f32,
}
impl Default for AudioEffects {
    fn default() -> Self {
        Self {
            low_pass_hz: 20_000.0,
            reverb: 0.0,
        }
    }
}
impl AudioEffects {
    #[doc(hidden)]
    pub fn validated(self) -> Self {
        Self {
            low_pass_hz: finite(self.low_pass_hz, 20_000.0).clamp(20.0, 20_000.0),
            reverb: finite(self.reverb, 0.0).clamp(0.0, 1.0),
        }
    }
}
pub fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}
#[cfg(feature = "audio")]
pub fn volume_db(value: f32) -> kira::Decibels {
    let value = finite(value, 0.0).max(0.0);
    if value <= 0.001 {
        kira::Decibels::SILENCE
    } else {
        kira::Decibels(20.0 * value.log10())
    }
}
pub struct BusState {
    pub name: String,
    /// The volume set, before snapshots.
    pub volume: f32,
    pub muted: bool,
    /// `None`: straight to the output.
    pub parent: Option<AudioBus>,
    /// The chain set, validated, before snapshots.
    pub effects: Vec<BusEffect>,
    pub ducking: Vec<Ducking>,
    /// What is heard now: `volume` with the active snapshots blended in.
    pub heard_volume: f32,
    /// `effects` with the active snapshots blended in (same kinds, same order).
    pub heard_effects: Vec<BusEffect>,
    /// Changes when the parent or the effects' kinds change, which needs
    /// the bus's tracks built again.
    pub shape: u32,
    /// Paused by `Audio::pause_bus`.
    pub paused: bool,
    /// Game states on the stack that pause it (`Game::pause_audio_in`).
    pub state_pauses: u32,
    /// At most this many real voices play on it at once (`Audio::set_bus_voice_limit`).
    pub voice_limit: Option<u32>,
    /// How loud the player wants it, on top of the game's mix.
    pub player: f32,
}
impl BusState {
    /// Its own gain as heard: zero while muted.
    pub fn gain(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.heard_volume * self.player
        }
    }
    /// Paused by the game or by a game state (not counting its parents).
    pub fn own_pause(&self) -> bool {
        self.paused || self.state_pauses > 0
    }
}
#[derive(Default)]
pub struct BusRegistry {
    pub entries: Vec<BusState>,
    /// Snapshots by name, in the order they were added.
    pub snapshots: Vec<(String, MixerSnapshot)>,
    /// Started snapshots, in the order they were started (later ones win).
    pub active: Vec<ActiveSnapshot>,
    /// The player's volumes by bus name, also of buses that don't exist yet,
    /// and that of everything.
    pub player: Vec<(String, f32)>,
    pub player_master: Option<f32>,
}
impl BusRegistry {
    /// Gives each bus the player's volume for it; the ones at the end of the
    /// chain take that of everything too.
    pub fn follow_player(&mut self) {
        for bus in &mut self.entries {
            let own = self.player.iter().find(|(name, _)| *name == bus.name);
            let master = self.player_master.filter(|_| bus.parent.is_none());
            bus.player = own.map_or(1.0, |(_, volume)| *volume) * master.unwrap_or(1.0);
        }
    }
    pub fn ensure_default(&mut self) {
        if self.entries.is_empty() {
            self.insert("sfx");
        }
    }
    fn insert(&mut self, name: &str) -> AudioBus {
        let id = AudioBus(self.entries.len());
        self.entries.push(BusState {
            name: name.into(),
            volume: 1.0,
            muted: false,
            parent: None,
            effects: Vec::new(),
            ducking: Vec::new(),
            heard_volume: 1.0,
            heard_effects: Vec::new(),
            shape: 0,
            paused: false,
            state_pauses: 0,
            voice_limit: None,
            player: 1.0,
        });
        self.follow_player();
        id
    }
    pub fn named(&mut self, name: &str) -> AudioBus {
        self.ensure_default();
        if let Some(bus) = self.find(name) {
            bus
        } else {
            self.insert(name)
        }
    }
    pub fn find(&self, name: &str) -> Option<AudioBus> {
        self.entries.iter().position(|bus| bus.name == name).map(AudioBus)
    }
    pub fn get(&self, bus: AudioBus) -> Option<&BusState> {
        self.entries.get(bus.0)
    }
    /// Whether `ancestor` is `bus` or one of its parents.
    pub fn descends(&self, bus: AudioBus, ancestor: AudioBus) -> bool {
        let mut at = Some(bus);
        // A tree never repeats a bus, so this ends within `len` steps.
        for _ in 0..=self.entries.len() {
            match at {
                Some(b) if b == ancestor => return true,
                Some(b) => at = self.entries.get(b.0).and_then(|s| s.parent),
                None => return false,
            }
        }
        false
    }
    /// The gain `bus` is heard at: its own times every parent's.
    pub fn chain_gain(&self, bus: AudioBus) -> f32 {
        let mut gain = 1.0;
        let mut at = Some(bus);
        for _ in 0..=self.entries.len() {
            let Some(state) = at.and_then(|b| self.entries.get(b.0)) else {
                break;
            };
            gain *= state.gain();
            at = state.parent;
        }
        gain
    }
    /// Whether `bus` or one of its parents is paused.
    pub fn paused(&self, bus: AudioBus) -> bool {
        let mut at = Some(bus);
        for _ in 0..=self.entries.len() {
            let Some(state) = at.and_then(|b| self.entries.get(b.0)) else {
                break;
            };
            if state.own_pause() {
                return true;
            }
            at = state.parent;
        }
        false
    }
    pub fn set_parent(&mut self, bus: AudioBus, parent: Option<AudioBus>) -> Result<(), Error> {
        self.ensure_default();
        if self.get(bus).is_none() || parent.is_some_and(|p| self.get(p).is_none()) {
            return Err(Error::new(ErrorKind::BadHandle, "no such audio bus"));
        }
        if let Some(p) = parent
            && self.descends(p, bus)
        {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "bus \"{}\" can't go under \"{}\": that would make a loop",
                    self.entries[bus.0].name, self.entries[p.0].name
                ),
            ));
        }
        let state = &mut self.entries[bus.0];
        if state.parent != parent {
            state.parent = parent;
            state.shape = state.shape.wrapping_add(1);
            self.follow_player();
        }
        Ok(())
    }
    pub fn set_effects(&mut self, bus: AudioBus, effects: &[BusEffect]) {
        self.ensure_default();
        let Some(state) = self.entries.get_mut(bus.0) else {
            return;
        };
        let shape_changed = state.effects.len() != effects.len()
            || state
                .effects
                .iter()
                .zip(effects)
                .any(|(a, b)| a.shape() != b.validated().shape());
        state.effects.clear();
        state.effects.extend(effects.iter().map(|e| e.validated()));
        if shape_changed {
            state.shape = state.shape.wrapping_add(1);
        }
        self.blend();
    }
    pub fn set_ducking(&mut self, bus: AudioBus, ducking: &[Ducking]) -> Result<(), Error> {
        self.ensure_default();
        if self.get(bus).is_none() || ducking.iter().any(|d| self.get(d.key).is_none()) {
            return Err(Error::new(ErrorKind::BadHandle, "no such audio bus"));
        }
        if ducking.len() > Ducking::MAX_KEYS {
            return Err(Error::new(
                ErrorKind::Limit,
                format!("a bus can be ducked by at most {} buses", Ducking::MAX_KEYS),
            ));
        }
        if ducking.iter().any(|d| d.key == bus) {
            return Err(Error::new(ErrorKind::Invalid, "a bus can't duck itself"));
        }
        let state = &mut self.entries[bus.0];
        state.ducking.clear();
        state.ducking.extend(ducking.iter().map(|d| d.validated()));
        Ok(())
    }

    /// Sets what is heard: each bus's own values, with the started
    /// snapshots blended over them in the order they started.
    pub fn blend(&mut self) {
        for state in &mut self.entries {
            state.heard_volume = state.volume;
            state.heard_effects.clone_from(&state.effects);
        }
        for active in &self.active {
            let snapshot = &self.snapshots[active.index].1;
            let w = active.weight;
            for over in &snapshot.buses {
                let Some(state) = self.entries.get_mut(over.bus.0) else {
                    continue;
                };
                if let Some(volume) = over.volume {
                    let volume = finite(volume, state.heard_volume).max(0.0);
                    state.heard_volume = super::bus_effects::lerp(state.heard_volume, volume, w);
                }
                for e in &over.effects {
                    if let Some(heard) = state.heard_effects.get_mut(e.index)
                        && heard.same_kind(&e.effect)
                    {
                        *heard = heard.lerp(&e.effect.validated(), w);
                    }
                }
            }
        }
    }

    /// Moves started and stopped snapshots `dt` seconds along their fades.
    /// Whether anything heard changed.
    pub fn advance(&mut self, dt: f32) -> bool {
        let dt = finite(dt, 0.0).max(0.0);
        let mut moved = false;
        for active in &mut self.active {
            if active.weight != active.target {
                let step = if active.rate.is_finite() { active.rate * dt } else { 1.0 };
                active.weight = if active.weight < active.target {
                    (active.weight + step).min(active.target)
                } else {
                    (active.weight - step).max(active.target)
                };
                moved = true;
            }
        }
        if moved {
            self.active.retain(|a| a.target > 0.0 || a.weight > 0.0);
            self.blend();
        }
        moved
    }
}

/// A started snapshot and where its fade is.
#[derive(Clone, Copy, Debug)]
pub struct ActiveSnapshot {
    pub index: usize,
    /// How much of it is heard, 0–1.
    pub weight: f32,
    /// Where `weight` is going: 1 started, 0 stopping.
    pub target: f32,
    /// Weight per second; infinite for an instant change.
    pub rate: f32,
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "audio")]
    #[test]
    fn audio_volume_mapping_is_linear_gain_to_decibels() {
        use super::volume_db;
        assert_eq!(volume_db(1.0), kira::Decibels(0.0));
        assert!((volume_db(0.5).0 + 6.0206).abs() < 0.001);
        assert_eq!(volume_db(f32::NAN), kira::Decibels::SILENCE);
    }
}
