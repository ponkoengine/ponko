//! Reflects a sound with a place, [`AudioSource3D`], as `"AudioSource3D"`:
//! the sound by its file name, and its settings. Where in the sound it is
//! isn't saved: a loaded one starts again.

use std::sync::Arc;

use ponko_ecs::World;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::floats::{self, from_json};
use super::{Names, Reflected, Registry, SchemaSource, check, remove};
use crate::audio::{AudioBus, AudioEffects, AudioRolloff, Sound, SoundParams};
use crate::d3::{AudioSettings, AudioSource};
use crate::schema::ValueSchema;

/// The reflected name.
pub(crate) const NAME: &str = "AudioSource3D";

/// The file names of the sounds loaded with `Audio::load_sound`.
pub(crate) type SoundNames = Names<Sound>;

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum RolloffJson {
    Logarithmic,
    Linear,
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SourceJson {
    sound: Option<String>,
    volume: f32,
    speed: f32,
    looping: bool,
    min_distance: f32,
    max_distance: f32,
    rolloff: RolloffJson,
    doppler: f32,
    spatial_blend: f32,
    low_pass_hz: f32,
    reverb: f32,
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

fn schema() -> ValueSchema {
    use ValueSchema::{Bool, Number, String, Unsigned};
    ValueSchema::strict_object([
        ("sound", String),
        ("volume", Number),
        ("speed", Number),
        ("looping", Bool),
        ("min_distance", Number),
        ("max_distance", Number),
        ("rolloff", ValueSchema::enum_of(["logarithmic", "linear"])),
        ("doppler", Number),
        ("spatial_blend", Number),
        ("low_pass_hz", Number),
        ("reverb", Number),
        ("priority", Unsigned),
    ])
}

/// Reflects [`AudioSource3D`](AudioSource) as `"AudioSource3D"`.
pub(crate) fn reflect_audio_source3d(world: &mut World) {
    if world.get_resource::<SoundNames>().is_none() {
        world.insert_resource(SoundNames::default());
    }
    if world.get_resource::<Registry>().is_none() {
        world.insert_resource(Registry::default());
    }
    let reg = world.resource_mut::<Registry>();
    if reg.by_name.contains_key(NAME) {
        return;
    }
    reg.schemas.insert(NAME.into(), (schema(), SchemaSource::Described));
    reg.by_name.insert(NAME.into(), reg.list.len());
    reg.list.push(Reflected {
        name: NAME.into(),
        type_name: std::any::type_name::<AudioSource>().into(),
        get: Arc::new(|w: &World, e| w.get::<AudioSource>(e).and_then(|s| source_json(w, s))),
        set: Arc::new(|w: &mut World, e, v| {
            let source = source_from_json(w, v)?;
            w.insert(e, source);
            Ok(())
        }),
        spawn: Arc::new(|w: &mut World, v| {
            let source = source_from_json(w, v)?;
            Ok(w.spawn((source,)))
        }),
        spawn_at: Arc::new(|w: &mut World, e, v| {
            let source = source_from_json(w, v)?;
            Ok(w.spawn_at(e, (source,)))
        }),
        check: Arc::new(check::<SourceJson>),
        remove: Arc::new(remove::<AudioSource>),
    });
}
