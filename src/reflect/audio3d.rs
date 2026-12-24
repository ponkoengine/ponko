//! Reflects a sound with a place, [`AudioSource3D`], as `"AudioSource3D"`:
//! the sound by its file name, and its settings. Where in the sound it is
//! isn't saved: a loaded one starts again.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::names::Names;
use super::parts::{Part, share};
use super::{ByFile, add_by_file};
use crate::audio::{AudioBus, AudioEffects, AudioRolloff, Sound, SoundParams};
use crate::d3::{AudioSettings, AudioSource};
use ponko_base::floats::{self, from_json};

/// The reflected name.
pub(crate) const NAME: &str = "AudioSource3D";

/// The file names of the sounds loaded with `Audio::load_sound`.
pub(crate) type SoundNames = Names<Sound>;

::inventory::submit! { Part::Shared(share::<SoundNames>) }

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum RolloffJson {
    /// Half as loud at twice the distance, as sounds are.
    Logarithmic,
    /// Evenly down to nothing at the far distance.
    Linear,
}

/// A sound that comes from where the entity is.
#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct SourceJson {
    /// The sound file.
    #[field(asset = "sound")]
    sound: Option<String>,
    /// How loud: 1 is as recorded.
    #[field(range = 0.0..=2.0)]
    volume: f32,
    /// How fast, and with that how high: 1 is as recorded.
    #[field(range = 0.1..=4.0)]
    speed: f32,
    /// Start again at its end, forever.
    looping: bool,
    /// Up to here it is as loud as it gets.
    #[field(range = 0.0..=100.0, unit = "m")]
    min_distance: f32,
    /// From here on it isn't heard.
    #[field(range = 0.0..=1000.0, unit = "m")]
    max_distance: f32,
    /// How it gets quieter on the way.
    rolloff: RolloffJson,
    /// How much its pitch bends as it flies past: 1 is real, 0 never.
    #[field(range = 0.0..=2.0)]
    doppler: f32,
    /// 1 comes from its place, 0 is the same everywhere.
    #[field(range = 0.0..=1.0)]
    spatial_blend: f32,
    /// Takes away what is higher, as a wall does; 0 is off.
    #[field(range = 0.0..=20_000.0, unit = "Hz")]
    low_pass_hz: f32,
    /// How much of the bus's reverb it gets.
    #[field(range = 0.0..=1.0)]
    reverb: f32,
    /// The higher one stays when too many sounds play at once.
    priority: u8,
}

impl Default for SourceJson {
    fn default() -> Self {
        let settings = AudioSettings::default();
        Self {
            sound: None,
            volume: settings.sound.volume,
            speed: settings.sound.speed,
            looping: settings.sound.looping,
            min_distance: settings.min_distance,
            max_distance: settings.max_distance,
            rolloff: RolloffJson::Logarithmic,
            doppler: settings.doppler,
            spatial_blend: settings.spatial_blend,
            low_pass_hz: settings.effects.low_pass_hz,
            reverb: settings.effects.reverb,
            priority: crate::audio::DEFAULT_PRIORITY,
        }
    }
}

/// `None` for what no file can hold: a sound made in code, one on a bus of
/// the game's own, a curve of its own.
fn source_json(world: &World, source: &AudioSource) -> Option<Result<Value, String>> {
    let settings = &source.settings;
    let rolloff = match settings.rolloff {
        AudioRolloff::Logarithmic => RolloffJson::Logarithmic,
        AudioRolloff::Linear => RolloffJson::Linear,
        AudioRolloff::Keyed(_) => return None,
    };
    if settings.bus != AudioBus::default() {
        return None;
    }
    let json = SourceJson {
        sound: Some(world.get_resource::<SoundNames>()?.name(source.sound.id)?),
        volume: settings.sound.volume,
        speed: settings.sound.speed,
        looping: settings.sound.looping,
        min_distance: settings.min_distance,
        max_distance: settings.max_distance,
        rolloff,
        doppler: settings.doppler,
        spatial_blend: settings.spatial_blend,
        low_pass_hz: settings.effects.low_pass_hz,
        reverb: settings.effects.reverb,
        priority: source.priority,
    };
    Some(floats::to_json(&json))
}

fn source_from_json(world: &World, value: Value) -> Result<AudioSource, String> {
    let json: SourceJson = from_json(value)?;
    let name = json
        .sound
        .ok_or("a sound source needs \"sound\": a file in assets/, like \"wind.ogg\"")?;
    let sound = world
        .get_resource::<SoundNames>()
        .and_then(|names| names.get(&name))
        .ok_or_else(|| format!("sound \"{name}\" isn't loaded: ctx.audio.load_sound(\"{name}\") first"))?;
    let params = SoundParams::default()
        .with_volume(json.volume)
        .with_speed(json.speed)
        .with_looping(json.looping);
    let settings = AudioSettings {
        sound: params,
        bus: AudioBus::default(),
        effects: AudioEffects {
            low_pass_hz: json.low_pass_hz,
            reverb: json.reverb,
        },
        min_distance: json.min_distance,
        max_distance: json.max_distance,
        rolloff: match json.rolloff {
            RolloffJson::Logarithmic => AudioRolloff::Logarithmic,
            RolloffJson::Linear => AudioRolloff::Linear,
        },
        doppler: json.doppler,
        spatial_blend: json.spatial_blend,
    };
    Ok(AudioSource::new(sound, settings).with_priority(json.priority))
}

/// Reflects [`AudioSource3D`](AudioSource) as `"AudioSource3D"`.
pub(crate) fn reflect_audio_source3d(world: &mut World) {
    if world.get_resource::<SoundNames>().is_none() {
        world.insert_resource(SoundNames::default());
    }
    let how = ByFile::<_, SourceJson>::new(source_json, source_from_json);
    add_by_file(world, NAME, &how);
}
