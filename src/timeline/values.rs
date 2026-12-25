//! Values between their keys.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::{Track, TrackKind};
use crate::tween::{Change, Ease, TweenValue};

/// Which value of its part a [`Track`] changes.
///
/// In a file, and for [`parse`](str::parse), it is a word, or a component
/// and its field: `PointLight3D.intensity`.
///
/// ```
/// use ponko::timeline::Property;
///
/// assert_eq!("rotation".parse(), Ok(Property::Rotation));
/// assert_eq!("Health.shield".parse(), Ok(Property::Field("Health.shield".into())));
/// assert!("rotatoin".parse::<Property>().unwrap_err().contains("did you mean `rotation`"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Property {
    /// `position`: where it is, in the space of its parent. The entity that
    /// the timeline plays on goes this far from where it stands.
    Position,
    /// `rotation`: an angle in 2D. In 3D four numbers, a quaternion; or an
    /// axis as long as the angle, which can go round several times.
    Rotation,
    /// `scale`.
    Scale,
    /// `color`: red, green and blue of what it shows.
    Color,
    /// `alpha`: how solid it is.
    Alpha,
    /// `shown`: `false` hides it with everything below it.
    Shown,
    /// `on`: `false` switches it off with everything below it.
    On,
    /// `material.roughness` and the like: a value of the material it wears,
    /// for all that wear it. With the `3d` feature.
    Material(String),
    /// `Component.field`: any field of a component that a file can hold.
    Field(String),
}

/// Those that are one word.
const WORDS: [(&str, Property); 7] = [
    ("position", Property::Position),
    ("rotation", Property::Rotation),
    ("scale", Property::Scale),
    ("color", Property::Color),
    ("alpha", Property::Alpha),
    ("shown", Property::Shown),
    ("on", Property::On),
];

impl std::str::FromStr for Property {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if let Some((_, word)) = WORDS.iter().find(|(word, _)| *word == text) {
            return Ok(word.clone());
        }
        if let Some(field) = text.strip_prefix("material.") {
            return Ok(Self::Material(field.to_string()));
        }
        if text
            .split_once('.')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
        {
            return Ok(Self::Field(text.to_string()));
        }
        let words = WORDS.map(|(word, _)| word);
        let near = ponko_base::suggest::suggestions(text, &words);
        let near = near.first().map(|near| format!("; did you mean `{near}`?"));
        Err(format!(
            "`{text}` is no value: a track changes `{}` or a field, `PointLight3D.intensity`{}",
            words.join("`, `"),
            near.unwrap_or_default()
        ))
    }
}

impl std::fmt::Display for Property {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Material(field) => write!(f, "material.{field}"),
            Self::Field(path) => f.write_str(path),
            word => {
                let found = WORDS.iter().find(|(_, w)| w == word);
                f.write_str(found.map_or("", |(text, _)| text))
            }
        }
    }
}

impl Serialize for Property {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Property {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl Property {
    /// What a tween calls it; not the ones that are only on or off.
    pub(super) fn change(&self) -> Option<Change> {
        Some(match self {
            Self::Position => Change::Position,
            Self::Rotation => Change::Rotation,
            Self::Scale => Change::Scale,
            Self::Color => Change::Color,
            Self::Alpha => Change::Alpha,
            Self::Shown | Self::On => return None,
            #[cfg(feature = "3d")]
            Self::Material(field) => Change::Material(field.clone()),
            #[cfg(not(feature = "3d"))]
            Self::Material(_) => return None,
            Self::Field(path) => Change::Field(path.clone()),
        })
    }

    /// Whether it says where the part is.
    pub(super) fn places(&self) -> bool {
        matches!(self, Self::Position | Self::Rotation | Self::Scale)
    }
}

/// What a value is at a [`Key`]: numbers, which go smoothly to those of the
/// next one, or anything else, which stays until then.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum KeyValue {
    /// A number, a vector, a rotation or a colour.
    Numbers(TweenValue),
    /// A text, yes or no, the name of an entity.
    Other(Value),
}

impl<'de> Deserialize<'de> for KeyValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Value::deserialize(deserializer)?.into())
    }
}

impl From<Value> for KeyValue {
    /// Numbers if it is one, a list of up to four of them, or an object that
    /// is a vector or a colour.
    fn from(json: Value) -> Self {
        let could = matches!(json, Value::Number(_) | Value::Array(_) | Value::Object(_));
        match crate::tween::numbers(&json).filter(|_| could) {
            Some(numbers) => Self::Numbers(numbers),
            None => Self::Other(json),
        }
    }
}

impl KeyValue {
    /// Puts it in the place of `json`, in the form that has there: a whole
    /// number stays one, and a colour with names keeps them.
    ///
    /// ```
    /// use ponko::timeline::KeyValue;
    ///
    /// let mut color = serde_json::json!({ "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 });
    /// KeyValue::from(serde_json::json!([0.5, 0, 0, 1])).put_in(&mut color);
    /// assert_eq!(color["r"], 0.5);
    /// ```
    pub fn put_in(&self, json: &mut Value) {
        match self {
            Self::Numbers(numbers) => crate::tween::put_numbers(json, *numbers),
            Self::Other(other) => json.clone_from(other),
        }
    }
}

impl<T: Into<TweenValue>> From<T> for KeyValue {
    fn from(value: T) -> Self {
        Self::Numbers(value.into())
    }
}

/// A moment of a [`Track`] at which its value is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// When, in seconds.
    pub at: f32,
    /// What it is then.
    pub is: KeyValue,
    /// How it goes on from here to the next key.
    #[serde(default, skip_serializing_if = "Curve::is_smooth")]
    pub curve: Curve,
}

impl Key {
    /// `is` at `at` seconds, and on from there smoothly.
    pub fn new(at: f32, is: impl Into<KeyValue>) -> Self {
        Self {
            at,
            is: is.into(),
            curve: Curve::Smooth,
        }
    }
}

/// How a value goes from one [`Key`] to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Curve {
    /// `smooth`: through the keys without a stop or a jerk, gently at the
    /// first and the last, and never further than they say.
    #[default]
    Smooth,
    /// `hold`: not at all until the next key is there.
    Hold,
    /// Any [`Ease`], by its name or as four numbers.
    Ease(Ease),
}

impl Curve {
    fn is_smooth(&self) -> bool {
        *self == Self::Smooth
    }
}

impl From<Ease> for Curve {
    fn from(ease: Ease) -> Self {
        Self::Ease(ease)
    }
}

impl Serialize for Curve {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Smooth => serializer.serialize_str("smooth"),
            Self::Hold => serializer.serialize_str("hold"),
            Self::Ease(ease) => ease.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Curve {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(name) if name == "smooth" => Ok(Self::Smooth),
            Value::String(name) if name == "hold" => Ok(Self::Hold),
            ease => Ease::deserialize(ease)
                .map(Self::Ease)
                .map_err(serde::de::Error::custom),
        }
    }
}

impl Track {
    /// What the value of the track is at `time`: that of the first key before
    /// it, and of the last after it. `None` without keys, and for a track of
    /// something else.
    ///
    /// ```
    /// use ponko::timeline::{Curve, Key, KeyValue, Property, Track, TrackKind};
    ///
    /// let keys = vec![Key { curve: Curve::Hold, ..Key::new(0.0, 1.0) }, Key::new(1.0, 3.0), Key::new(2.0, 5.0)];
    /// let track = Track::new("Lamp", TrackKind::Value { value: Property::Alpha, keys });
    /// let at = |time| track.value_at(time).unwrap();
    /// assert_eq!(at(0.9), KeyValue::from(1.0));
    /// assert_eq!(at(1.5), KeyValue::from(4.0));
    /// assert_eq!(at(9.0), KeyValue::from(5.0));
    /// ```
    #[must_use]
    pub fn value_at(&self, time: f32) -> Option<KeyValue> {
        let TrackKind::Value { value, keys } = &self.kind else {
            return None;
        };
        at(keys, time, *value == Property::Rotation)
    }
}

/// The value of `keys` at `time`; `turns`: four numbers are a rotation.
pub(super) fn at(keys: &[Key], time: f32, turns: bool) -> Option<KeyValue> {
    let next = keys.partition_point(|key| key.at <= time);
    let Some(i) = next.checked_sub(1) else {
        return keys.first().map(|key| key.is.clone());
    };
    let key = &keys[i];
    let Some(end) = keys.get(next) else {
        return Some(key.is.clone());
    };
    let (KeyValue::Numbers(from), KeyValue::Numbers(to)) = (&key.is, &end.is) else {
        return Some(key.is.clone());
    };
    let k = (time - key.at) / (end.at - key.at);
    let now = match key.curve {
        Curve::Hold => *from,
        Curve::Ease(ease) => crate::tween::mix(*from, *to, ease.at(k), turns),
        Curve::Smooth => smooth(keys, i, k, turns),
    };
    Some(KeyValue::Numbers(now))
}

/// `k` of the way from key `i` to the next, by a cubic whose slope at each
/// key is that of its neighbours (Fritsch and Carlson): no jerk at a key, no
/// overshoot between two.
fn smooth(keys: &[Key], i: usize, k: f32, turns: bool) -> TweenValue {
    let number = |at: usize| match &keys.get(at)?.is {
        KeyValue::Numbers(numbers) => Some(*numbers),
        KeyValue::Other(_) => None,
    };
    let (Some(from), Some(to)) = (number(i), number(i + 1)) else {
        return 0.0.into(); // the caller has seen both
    };
    // Those beside them count as far as the movement goes on through them.
    let through = |at: usize| keys.get(at).is_some_and(|key| key.curve == Curve::Smooth);
    let before = i.checked_sub(1).filter(|&at| through(at)).and_then(number);
    let after = through(i + 1).then_some(i + 2).and_then(number);
    let turns = turns && from.numbers().len() == 4;
    // A quaternion and its opposite are the same turn: the near one of both.
    let near = |numbers: TweenValue, to: TweenValue| if turns { numbers.nearest(to) } else { numbers };
    let to = near(to, from);
    let (before, after) = (before.map(|v| near(v, from)), after.map(|v| near(v, to)));
    let length = |a: usize, b: usize| (keys[b].at - keys[a].at).max(1e-6);
    let whole = length(i, i + 1);
    let mix = |part: usize| {
        let of = |value: TweenValue| value.numbers().get(part).copied();
        let (a, b) = (of(from)?, of(to).or_else(|| of(from))?);
        let slope = (b - a) / whole;
        let at_a = before.and_then(of).map_or(0.0, |v| {
            let h = length(i - 1, i);
            meet((a - v) / h, slope, h, whole)
        });
        let at_b = after.and_then(of).map_or(0.0, |v| {
            let h = length(i + 1, i + 2);
            meet(slope, (v - b) / h, whole, h)
        });
        let (k2, k3) = (k * k, k * k * k);
        Some(
            a * (2.0 * k3 - 3.0 * k2 + 1.0)
                + at_a * whole * (k3 - 2.0 * k2 + k)
                + b * (3.0 * k2 - 2.0 * k3)
                + at_b * whole * (k3 - k2),
        )
    };
    let numbers: smallvec::SmallVec<[f32; 4]> = (0..from.numbers().len()).map_while(mix).collect();
    let now = TweenValue::of(&numbers);
    if turns { now.as_rotation() } else { now }
}

/// The slope at a key between one of `a` over `h` seconds and one of `b`
/// over `g`: none where the value turns back.
fn meet(a: f32, b: f32, h: f32, g: f32) -> f32 {
    if a * b <= 0.0 {
        return 0.0;
    }
    let (w1, w2) = (2.0 * g + h, g + 2.0 * h);
    (w1 + w2) / (w1 / a + w2 / b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Quat, Vec3};

    fn number(keys: &[Key], time: f32) -> f32 {
        match at(keys, time, false) {
            Some(KeyValue::Numbers(v)) => v.numbers()[0],
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_smooth_value_goes_through_its_keys_without_a_stop_and_never_past_them() {
        let keys: Vec<Key> = [(0.0, 0.0), (1.0, 1.0), (2.0, 4.0), (3.0, 4.0), (4.0, 1.0)]
            .map(|(at, is)| Key::new(at, is))
            .to_vec();
        for key in &keys {
            assert!((number(&keys, key.at) - number(&keys, key.at + 1e-4)).abs() < 1e-2);
        }
        // On its way through the second key it moves as fast before as after.
        let speed = |t: f32| (number(&keys, t + 0.005) - number(&keys, t - 0.005)) / 0.01;
        assert!(speed(1.0) > 1.0 && (speed(0.99) - speed(1.01)).abs() < 0.2);
        assert!(speed(0.006) < 0.1, "it starts gently");
        let all: Vec<f32> = (0..=400).map(|i| number(&keys, i as f32 / 100.0)).collect();
        assert!(all.iter().all(|v| (0.0..=4.0).contains(v)));
        assert!(
            all[200..=300].iter().all(|v| (v - 4.0).abs() < 1e-5),
            "level between two that are the same"
        );
    }

    #[test]
    fn a_rotation_takes_the_short_way_and_an_axis_the_long_one() {
        let about = |angle: f32| Quat::from_rotation_y(angle);
        let keys = [Key::new(0.0, about(0.2)), Key::new(1.0, -about(-0.2))];
        let Some(KeyValue::Numbers(half)) = at(&keys, 0.5, true) else {
            panic!()
        };
        assert!(half.nearest(Quat::IDENTITY.into()).numbers()[3] > 0.999, "{half:?}");
        let round = std::f32::consts::TAU * 3.0;
        let keys = [Key::new(0.0, Vec3::ZERO), Key::new(1.0, Vec3::Y * round)];
        let Some(KeyValue::Numbers(half)) = at(&keys, 0.5, true) else {
            panic!()
        };
        assert!((half.numbers()[1] - round / 2.0).abs() < 1e-3);
    }

    #[test]
    fn what_is_no_number_stays_until_the_next_key() {
        let keys = [
            Key::new(0.0, KeyValue::Other("sad".into())),
            Key::new(1.0, KeyValue::Other("glad".into())),
        ];
        assert_eq!(at(&keys, 0.99, false), Some(KeyValue::Other("sad".into())));
        assert_eq!(at(&keys, 1.0, false), Some(KeyValue::Other("glad".into())));
        assert_eq!(at(&[], 1.0, false), None);
    }
}
