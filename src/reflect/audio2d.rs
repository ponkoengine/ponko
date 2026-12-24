//! Reflects a sound with a place in a 2D world,
//! [`d2::AudioSource`](AudioSource2D), as `"AudioSource2D"`: the sound by its
//! file name, and its settings. Where in the sound it is isn't saved: a
//! loaded one starts again.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::names::Names;
use super::parts::{Part, share};
use super::{ByFile, add_by_file};
use crate::audio::{AudioBus, AudioEffects, Sound, SoundParams};
use crate::d2::AudioSource;
use ponko_base::floats::{self, from_json};

/// The file names of the sounds loaded with `Audio::load_sound`.
pub(crate) type SoundNames = Names<Sound>;

::inventory::submit! { Part::Shared(share::<SoundNames>) }

/// The reflected name.
const NAME: &str = "AudioSource2D";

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
    /// Start somewhere in the sound, so that several don't play in step.
    random_start: bool,
    /// Up to here it is as loud as it gets.
    #[field(range = 0.0..=1000.0, unit = "px")]
    near: f32,
    /// From here on it isn't heard.
    #[field(range = 0.0..=4000.0, unit = "px")]
    far: f32,
    /// Takes away what is higher, as a wall does.
    #[field(range = 20.0..=20_000.0, unit = "Hz")]
    low_pass_hz: f32,
    /// How much of the bus's reverb it gets.
    #[field(range = 0.0..=1.0)]
    reverb: f32,
    /// How much walls and shut doors muffle it: 1 as they do, 0 never.
    #[field(range = 0.0..=1.0)]
    walls: f32,
    /// The higher one stays when too many sounds play at once.
    priority: u8,
}

impl Default for SourceJson {
    fn default() -> Self {
        Self::of(None, &AudioSource::new(UNSET))
    }
}

impl SourceJson {
    fn of(sound: Option<String>, source: &AudioSource) -> Self {
        Self {
            sound,
            volume: source.params.volume,
            speed: source.params.speed,
            looping: source.params.looping,
            random_start: source.random_start,
            near: source.near,
            far: source.far,
            low_pass_hz: source.effects.low_pass_hz,
            reverb: source.effects.reverb,
            walls: source.walls,
            priority: source.priority,
        }
    }
}

/// Stands for the sound of a source whose file isn't chosen yet: it is
/// silent, and saved without a file.
pub(super) const UNSET: Sound = Sound::new(u32::MAX, 0.0);

/// The file name to save `sound` by; `None` for one made in code, which no
/// file can hold.
pub(super) fn sound_name(world: &World, sound: Sound) -> Option<Option<String>> {
    if sound == UNSET {
        return Some(None);
    }
    world.get_resource::<SoundNames>()?.name(sound.id).map(Some)
}

/// The sound loaded from file `name`.
pub(super) fn sound_named(world: &World, name: Option<String>) -> Result<Sound, String> {
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return Ok(UNSET);
    };
    world
        .get_resource::<SoundNames>()
        .and_then(|names| names.get(&name))
        .ok_or_else(|| format!("sound \"{name}\" isn't loaded: ctx.audio.load_sound(\"{name}\") first"))
}

/// `None` for what no file can hold: a sound made in code, or one on a bus
/// of the game's own.
fn source_json(world: &World, source: &AudioSource) -> Option<Result<Value, String>> {
    if source.bus != AudioBus::default() {
        return None;
    }
    let name = sound_name(world, source.sound)?;
    Some(floats::to_json(&SourceJson::of(name, source)))
}

fn source_from_json(world: &World, value: Value) -> Result<AudioSource, String> {
    let json: SourceJson = from_json(value)?;
    let sound = sound_named(world, json.sound)?;
    let mut source = AudioSource::new(sound).range(json.near, json.far);
    source.params = SoundParams::default()
        .with_volume(json.volume)
        .with_speed(json.speed)
        .with_looping(json.looping);
    source.random_start = json.random_start;
    source.priority = json.priority;
    source.walls = json.walls;
    source.effects = AudioEffects {
        low_pass_hz: json.low_pass_hz,
        reverb: json.reverb,
    };
    Ok(source)
}

/// Reflects [`AudioSource2D`](AudioSource) as `"AudioSource2D"`.
pub(crate) fn reflect_audio_source2d(world: &mut World) {
    if world.get_resource::<SoundNames>().is_none() {
        world.insert_resource(SoundNames::default());
    }
    add_by_file(
        world,
        NAME,
        &ByFile::<_, SourceJson>::new(source_json, source_from_json),
    );
}
