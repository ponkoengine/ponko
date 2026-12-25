//! Timelines: anything in the world animated by keys, made in the editor and
//! kept in a file. A door that swings open with a creak, a lift, a lamp that
//! flickers, a cutscene with cameras and captions.
//!
//! **Maturity: experimental**, from the guide chapter `timelines.md`. Game: none. Tests:
//! `tests/timelines.rs`. Platforms: Linux, macOS and Windows, headless (the workspace tests in the
//! list of checks). Graphics: not covered by an image test of its own.
//!
//! An entity has its [`Timelines`]: names for files. Playing one is a line:
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn open(ctx: &mut Ctx, door: Entity) {
//!     ctx.world.play_timeline(door, "open");
//! }
//! ```
//!
//! or none at all, if the level says that it plays at the start or when the
//! door is touched ([`PlayWhen`]).
//!
//! A [`Timeline`] has [`Track`]s, each for one thing of one part: the turn
//! of the hinge, the brightness of the lamp, the sounds. Parts are found by
//! their [`EntityName`](crate::hierarchy::EntityName) below the entity it
//! plays on, so one file serves every door of the game. The entity itself
//! moves from where it stands.
//!
//! What is animated by code is a [tween](crate::tween); what waits for the
//! player or asks the game something is a [sequence](crate::sequence), which
//! can [play a timeline](crate::sequence::Sequence::timeline).
//!
//! Timelines run in the simulation, before the tweens and the physics: they
//! stop in a pause, are slow in slow motion, and give the same positions in
//! a replay. On an entity with [`RealTime`](crate::time::RealTime) they run
//! with the frames instead.
//!
//! See [Timelines](https://ponko.dev/guide/timelines.html) in the guide.

#![deny(missing_docs)]

mod camera;
mod play;
mod values;

pub use camera::CameraShot;
pub(crate) use camera::{Laid, ShotNow, lay_over, take_off};
#[cfg(feature = "3d")]
pub(crate) use play::shift_origin;
pub use play::{CommandsTimelines, PlayWhen, TimelineDone, TimelineEntry, TimelineEvent, Timelines, WorldTimelines};
pub(crate) use play::{PlayingTimelines, advance_frame, advance_tick, finish, hold, load, plays_to_its_end};
pub use values::{Curve, Key, KeyValue, Property};

use serde::{Deserialize, Serialize};

use crate::error::{Error, ErrorKind};
use crate::reflect::parts::Part;
use crate::reflect::{Describe, Form, schema_item};
use crate::tween::Ease;

::inventory::submit! { Part::File(|| schema_item("ponko-timeline", None, Some(Form::of::<Timeline>()))) }

/// One animation of an entity and what belongs to it: a file made in the
/// editor.
///
/// ```
/// use ponko::timeline::Timeline;
///
/// let open = Timeline::from_json(r#"{
///     "format": "ponko-timeline",
///     "seconds": 1.2,
///     "tracks": [
///         { "part": "Hinge", "value": "rotation", "keys": [{ "at": 0.0, "is": 0.0 }, { "at": 0.8, "is": 1.6 }] },
///         { "part": "Lamp", "value": "PointLight2D.intensity",
///           "keys": [{ "at": 0.6, "is": 0.0 }, { "at": 1.2, "is": 2.0, "curve": "out" }] },
///         { "sounds": [{ "at": 0.1, "file": "creak.ogg" }] },
///         { "events": [{ "at": 0.8, "name": "opened" }] }
///     ]
/// }"#).unwrap();
/// assert_eq!(open.tracks.len(), 4);
/// ```
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    format: Format,
    /// How long it is.
    pub seconds: f32,
    /// Whether it starts again at its end.
    #[serde(default, rename = "loop", skip_serializing_if = "std::ops::Not::not")]
    pub looping: bool,
    /// What it changes.
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Format {
    #[serde(rename = "ponko-timeline")]
    Timeline,
}

impl Default for Timeline {
    /// One second with nothing in it.
    fn default() -> Self {
        Self {
            format: Format::Timeline,
            seconds: 1.0,
            looping: false,
            tracks: Vec::new(),
        }
    }
}

impl Timeline {
    /// The timeline a file says.
    ///
    /// # Errors
    /// If the text isn't one, with the line.
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let mut timeline: Self = serde_json::from_str(text).map_err(|e| crate::error::json_syntax(text, &e))?;
        if !(timeline.seconds.is_finite() && timeline.seconds >= 0.0) {
            return Err(Error::new(ErrorKind::Invalid, "`seconds` must be 0 or more"));
        }
        timeline.tracks.iter_mut().for_each(Track::sort);
        Ok(timeline)
    }

    /// The files of its sounds.
    pub(crate) fn sounds(&self) -> impl Iterator<Item = &str> {
        let cues = self.tracks.iter().filter_map(|track| match &track.kind {
            TrackKind::Sounds(cues) => Some(cues),
            _ => None,
        });
        cues.flatten().map(|cue| cue.file.as_str())
    }

    /// Where in it is what `time` seconds are after its start: a looping one
    /// begins again.
    pub(crate) fn place(&self, time: f64) -> f32 {
        let length = f64::from(self.seconds);
        if self.looping && length > 0.0 {
            return time.rem_euclid(length) as f32;
        }
        time.clamp(0.0, length) as f32
    }
}

/// One row of a [`Timeline`]: something of one part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct Track {
    /// Whom it is about: the names below the entity that the timeline plays
    /// on, `Frame/Hinge`. Empty is that entity itself, and `/Hero` the one
    /// with that name anywhere in the world.
    pub part: String,
    /// Left out when it plays, to try the others alone.
    pub muted: bool,
    /// What happens.
    pub kind: TrackKind,
}

/// What a [`Track`] has.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackKind {
    /// A value goes from key to key.
    Value {
        /// Which one.
        value: Property,
        /// Its keys, in the order of their time.
        keys: Vec<Key>,
    },
    /// Sounds begin.
    Sounds(Vec<SoundCue>),
    /// The part plays clips of its own: of a character, a sprite or a 2D
    /// skeleton.
    Clips(Vec<ClipCue>),
    /// The camera goes from one place to another.
    Shots(Vec<Shot>),
    /// The game is told.
    Events(Vec<EventCue>),
    /// Something is said.
    Captions(Vec<CaptionCue>),
    /// The part plays timelines of its own.
    Timelines(Vec<TimelineCue>),
}

/// A sound of a [`Track`].
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundCue {
    /// When it begins, in seconds.
    pub at: f32,
    /// The file in `assets/`.
    #[field(asset = "sound")]
    pub file: String,
    /// How loud: 1 is as recorded.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volume: f32,
    /// How far from the part it can be heard. Without it, it is heard
    /// everywhere the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f32>,
}

/// A clip of a [`Track`].
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipCue {
    /// When it begins, in seconds.
    pub at: f32,
    /// Its name in the part's model or sprite sheet.
    pub clip: String,
    /// Whether it plays once, and not until the next one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
}

/// A place of the camera in a [`Track`].
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    /// When the camera goes there, in seconds.
    pub at: f32,
    /// The entity the camera stands at, called as a [`Track::part`] is: one
    /// with a [`CameraShot`], or any with a `Transform`. Move it with a
    /// track of its own for a camera that travels. Without one it is the
    /// game's own camera, wherever that is by then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Seconds it takes to get there; 0 is a cut.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blend: f32,
    /// How it moves there.
    #[serde(default = "in_out", skip_serializing_if = "is_in_out")]
    pub ease: Ease,
}

/// An event of a [`Track`]: the game reads it as a [`TimelineEvent`].
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventCue {
    /// When, in seconds.
    pub at: f32,
    /// What the game knows it by.
    pub name: String,
    /// Whether it is left out when the player skips the scene. Others are
    /// still sent then: the door is shut and the game saved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_when_seen: bool,
}

/// A caption of a [`Track`], with or without a sound.
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionCue {
    /// When it comes up, in seconds.
    pub at: f32,
    /// How long it stays.
    pub seconds: f32,
    /// What is said: a text, or the key of a translated one.
    pub text: String,
    /// Who says it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
    /// Shown also to a player who has captions off: a line nobody speaks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
}

/// A timeline that a [`Track`] begins on its part.
#[derive(Debug, Clone, PartialEq, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineCue {
    /// When it begins, in seconds.
    pub at: f32,
    /// Its name in the part's [`Timelines`], or a file.
    pub play: String,
}

fn one() -> f32 {
    1.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn in_out() -> Ease {
    Ease::IN_OUT
}

fn is_in_out(ease: &Ease) -> bool {
    *ease == Ease::IN_OUT
}

/// A track as a file has it: what it does is the name of its list.
#[derive(Default, Describe, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Written {
    #[serde(skip_serializing_if = "String::is_empty")]
    part: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    muted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Property>,
    #[serde(skip_serializing_if = "Option::is_none")]
    keys: Option<Vec<Key>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sounds: Option<Vec<SoundCue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clips: Option<Vec<ClipCue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shots: Option<Vec<Shot>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<Vec<EventCue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    captions: Option<Vec<CaptionCue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timelines: Option<Vec<TimelineCue>>,
}

impl TryFrom<Written> for Track {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let mut kinds = Vec::with_capacity(1);
        match (written.value, written.keys) {
            (Some(value), keys) => kinds.push(TrackKind::Value {
                value,
                keys: keys.unwrap_or_default(),
            }),
            (None, Some(_)) => return Err("a track with `keys` needs the `value` they are for".into()),
            (None, None) => {}
        }
        kinds.extend(written.sounds.map(TrackKind::Sounds));
        kinds.extend(written.clips.map(TrackKind::Clips));
        kinds.extend(written.shots.map(TrackKind::Shots));
        kinds.extend(written.events.map(TrackKind::Events));
        kinds.extend(written.captions.map(TrackKind::Captions));
        kinds.extend(written.timelines.map(TrackKind::Timelines));
        let one = "one of `value` with `keys`, `sounds`, `clips`, `shots`, `events`, `captions` and `timelines`";
        match (kinds.pop(), kinds.is_empty()) {
            (Some(kind), true) => Ok(Self {
                part: written.part,
                muted: written.muted,
                kind,
            }),
            (Some(_), false) => Err(format!("a track has only {one}")),
            (None, _) => Err(format!("a track needs {one}")),
        }
    }
}

impl From<Track> for Written {
    fn from(track: Track) -> Self {
        let mut written = Self {
            part: track.part,
            muted: track.muted,
            ..Self::default()
        };
        match track.kind {
            TrackKind::Value { value, keys } => {
                written.value = Some(value);
                written.keys = Some(keys);
            }
            TrackKind::Sounds(list) => written.sounds = Some(list),
            TrackKind::Clips(list) => written.clips = Some(list),
            TrackKind::Shots(list) => written.shots = Some(list),
            TrackKind::Events(list) => written.events = Some(list),
            TrackKind::Captions(list) => written.captions = Some(list),
            TrackKind::Timelines(list) => written.timelines = Some(list),
        }
        written
    }
}

/// Runs `$body` on the list of cues that `$kind` has, whatever they are.
macro_rules! cues {
    ($kind:expr, $list:ident => $body:expr) => {
        match $kind {
            TrackKind::Value { keys: $list, .. } => $body,
            TrackKind::Sounds($list) => $body,
            TrackKind::Clips($list) => $body,
            TrackKind::Shots($list) => $body,
            TrackKind::Events($list) => $body,
            TrackKind::Captions($list) => $body,
            TrackKind::Timelines($list) => $body,
        }
    };
}

impl Track {
    /// One for `part` that isn't muted.
    #[must_use]
    pub fn new(part: impl Into<String>, kind: TrackKind) -> Self {
        Self {
            part: part.into(),
            muted: false,
            kind,
        }
    }

    /// When something is on it: the times of its keys or of what begins, in
    /// their order.
    pub fn times(&self) -> Vec<f32> {
        cues!(&self.kind, list => list.iter().map(|cue| cue.at).collect())
    }

    /// Puts what is on it in the order of its time.
    pub fn sort(&mut self) {
        cues!(&mut self.kind, list => list.sort_by(|a, b| a.at.total_cmp(&b.at)));
    }
}
