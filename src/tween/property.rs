//! What a tween can change: reading and writing the values.

use std::borrow::Cow;

use glam::{Quat, Vec2, Vec3, Vec4};
use ponko_ecs::{Entity, World};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::{Change, Step};
use crate::attach::Attached;
use crate::color::Color;
use crate::d2;
use crate::gfx::Graphics;
use crate::reflect::WorldReflect;

/// A number, a vector, a rotation or a colour: what a
/// [`Tween`](super::Tween) moves. Made with `into()` from an `f32`,
/// [`Vec2`], [`Vec3`], [`Vec4`], [`Quat`] or [`Color`].
///
/// In files it is a number or a list of two to four.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TweenValue {
    parts: [f32; 4],
    len: u8,
}

impl TweenValue {
    pub(crate) fn of(list: &[f32]) -> Self {
        let mut parts = [0.0; 4];
        parts[..list.len()].copy_from_slice(list);
        Self {
            parts,
            len: list.len() as u8,
        }
    }

    /// Its one to four numbers; of a rotation `x`, `y`, `z` and `w`.
    #[must_use]
    pub fn numbers(&self) -> &[f32] {
        &self.parts[..usize::from(self.len)]
    }

    /// The same rotation, by the four numbers that are nearer to those of
    /// `to`: a quaternion and its opposite are one turn.
    pub(crate) fn nearest(self, to: Self) -> Self {
        if Vec4::from_array(self.parts).dot(Vec4::from_array(to.parts)) >= 0.0 {
            return self;
        }
        Self {
            parts: self.parts.map(|v| -v),
            ..self
        }
    }

    /// Four numbers as the rotation they are about.
    pub(crate) fn as_rotation(self) -> Self {
        self.quat().into()
    }

    /// Part `i` of a goal with this value; one number is for every part.
    fn part(&self, i: usize) -> Option<f32> {
        if self.len == 1 {
            return Some(self.parts[0]);
        }
        self.numbers().get(i).copied()
    }

    /// As a turn in 3D: a number is one about the up axis, three are an axis
    /// as long as the angle.
    fn axis(&self) -> Vec3 {
        match self.len {
            1 => Vec3::Y * self.parts[0],
            _ => Vec3::new(self.parts[0], self.parts[1], self.parts[2]),
        }
    }

    pub(crate) fn quat(&self) -> Quat {
        if self.len == 4 {
            let q = Quat::from_array(self.parts);
            return if q.length_squared() > 1e-12 {
                q.normalize()
            } else {
                Quat::IDENTITY
            };
        }
        Quat::from_scaled_axis(self.axis())
    }
}

mod sealed {
    pub trait Sealed {}
}

/// What [`Tween::value`](super::Tween::value) and
/// [`Tween::run`](super::Tween::run) give to your closure: `f32`, [`Vec2`],
/// [`Vec3`], [`Vec4`] or [`Color`].
pub trait Tweened: Into<TweenValue> + Copy + sealed::Sealed + 'static {
    #[doc(hidden)]
    fn from_value(value: TweenValue) -> Self;
}

macro_rules! values {
    ($($t:ty: $to:expr, $from:expr;)*) => {$(
        impl From<$t> for TweenValue {
            fn from(v: $t) -> Self {
                Self::of(&$to(v))
            }
        }
        impl sealed::Sealed for $t {}
        impl Tweened for $t {
            fn from_value(value: TweenValue) -> Self {
                $from(value.parts)
            }
        }
    )*};
}

values! {
    f32: |v| [v], |p: [f32; 4]| p[0];
    Vec2: |v: Vec2| v.to_array(), |p: [f32; 4]| Vec2::new(p[0], p[1]);
    Vec3: |v: Vec3| v.to_array(), |p: [f32; 4]| Vec3::new(p[0], p[1], p[2]);
    Vec4: |v: Vec4| v.to_array(), Vec4::from_array;
    Color: |c: Color| [c.r, c.g, c.b, c.a], |p: [f32; 4]| Color::rgba(p[0], p[1], p[2], p[3]);
}

impl From<Quat> for TweenValue {
    fn from(q: Quat) -> Self {
        Self::of(&q.to_array())
    }
}

impl Serialize for TweenValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.numbers() {
            [one] => one.serialize(serializer),
            many => many.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for TweenValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "expected a number or a list of two to four")]
        enum Written {
            One(f32),
            Many(Vec<f32>),
        }
        match Written::deserialize(deserializer)? {
            Written::One(v) => Ok(v.into()),
            Written::Many(list) if (1..=4).contains(&list.len()) => Ok(Self::of(&list)),
            Written::Many(list) => Err(serde::de::Error::invalid_length(
                list.len(),
                &"a list of two to four numbers",
            )),
        }
    }
}

/// Writes a step whose closure can't be saved as a wait: it keeps its time.
pub(super) fn without_closures<S: Serializer>(change: &Change, serializer: S) -> Result<S::Ok, S::Error> {
    match change {
        Change::Call(_) => Change::Wait.serialize(serializer),
        other => other.serialize(serializer),
    }
}

/// `start` after `k` of `step`.
pub(super) fn between(step: &Step, start: TweenValue, k: f32) -> TweenValue {
    if step.change == Change::Rotation && start.len == 4 {
        let from = start.quat();
        let now = match (&step.to, &step.by) {
            (Some(to), _) if k >= 1.0 && to.len == 4 => to.quat(),
            (Some(to), _) => from.slerp(to.quat(), k),
            (None, Some(by)) => Quat::from_scaled_axis(by.axis() * k) * from,
            (None, None) => from,
        };
        return now.normalize().into();
    }
    let mut now = start;
    for (i, part) in now.parts[..usize::from(start.len)].iter_mut().enumerate() {
        let end = match (&step.to, &step.by) {
            (Some(to), _) => to.part(i),
            (None, Some(by)) => by.part(i).map(|by| *part + by),
            (None, None) => None,
        };
        if let Some(end) = end {
            // Exactly there at the end, whatever the rounding.
            *part = if k == 1.0 { end } else { *part + (end - *part) * k };
        }
    }
    now
}

/// `k` of the way from `from` to `to`; `turns`: they are rotations, and go
/// the short way if one has four numbers.
pub(crate) fn mix(from: TweenValue, to: TweenValue, k: f32, turns: bool) -> TweenValue {
    if turns && from.len.max(to.len) == 4 {
        return from.quat().slerp(to.quat(), k).normalize().into();
    }
    let mut now = from;
    for (i, part) in now.parts[..usize::from(from.len)].iter_mut().enumerate() {
        if let Some(end) = to.part(i) {
            *part += (end - *part) * k;
        }
    }
    now
}

/// Runs `$body` with `$c` as the colour of what `$e` shows, if it has one.
macro_rules! color_of {
    ($world:expr, $e:expr, |$c:ident| $body:expr) => {
        color_of!($world, $e, |$c| $body;
            crate::d2::Sprite, crate::d2::Text, crate::skeleton2d::Skeleton, crate::tilemap::TileMap,
            crate::d2::PointLight, crate::d2::SpotLight, crate::d2::DirectionalLight;
            crate::render::Model, crate::d3::PointLight, crate::d3::SpotLight,
            crate::d3::Text, crate::d3::Line, crate::d3::Decal)
    };
    ($world:expr, $e:expr, |$c:ident| $body:expr; $($two:ty),*; $($three:ty),*) => {{
        $(if let Some(it) = $world.get_mut::<$two>($e) {
            let $c = &mut it.color;
            return $body;
        })*
        $(#[cfg(feature = "3d")]
        if let Some(it) = $world.get_mut::<$three>($e) {
            let $c = &mut it.color;
            return $body;
        })*
    }};
}

/// What `change` is about on `e` right now; why not, if it can't be read.
pub(super) fn read(world: &mut World, gfx: &Graphics, e: Entity, change: &Change) -> Result<TweenValue, String> {
    let _ = gfx;
    match change {
        Change::Wait | Change::Call(_) => Ok(0.0.into()),
        Change::Position | Change::Rotation | Change::Scale => {
            read_transform(world, e, change).ok_or_else(|| "it has no Transform".into())
        }
        Change::Color | Change::Alpha => {
            let whole = *change == Change::Color;
            let read = |c: Color| {
                if whole {
                    Vec3::new(c.r, c.g, c.b).into()
                } else {
                    c.a.into()
                }
            };
            read_color(world, e)
                .map(read)
                .ok_or_else(|| "it has nothing with a color".into())
        }
        Change::Field(path) => {
            let (component, fields) = split(path)?;
            let (_, json) = component_json(world, e, component)?;
            let place = json
                .pointer(&fields)
                .ok_or_else(|| format!("{component} has no {path}"))?;
            numbers(place).ok_or_else(|| format!("{path} is neither a number, a vector nor a color"))
        }
        #[cfg(feature = "3d")]
        Change::Material(field) => {
            let (_, mut desc) = worn(world, gfx, e)?;
            material_field(&mut desc, field, None)
        }
    }
}

/// Makes what `change` is about on `e` `value`. A material waits for `gfx`.
pub(crate) fn write(
    world: &mut World,
    gfx: Option<&mut Graphics>,
    e: Entity,
    change: &Change,
    value: TweenValue,
) -> Result<(), String> {
    let _ = &gfx;
    match change {
        Change::Wait | Change::Call(_) => {}
        Change::Position | Change::Rotation | Change::Scale => write_transform(world, e, change, value),
        Change::Color => write_color(world, e, |c| [c.r, c.g, c.b] = Vec3::from_value(value).to_array()),
        Change::Alpha => write_color(world, e, |c| c.a = value.parts[0]),
        Change::Field(path) => {
            let (component, fields) = split(path)?;
            let (name, mut json) = component_json(world, e, component)?;
            if let Some(place) = json.pointer_mut(&fields) {
                put_numbers(place, value);
            }
            world.set_json(e, &name, json).map_err(|e| e.to_string())?;
        }
        #[cfg(feature = "3d")]
        Change::Material(field) => {
            let Some(gfx) = gfx else { return Ok(()) };
            let (material, mut desc) = worn(world, gfx, e)?;
            material_field(&mut desc, field, Some(value))?;
            gfx.try_update_material(material, desc).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub(crate) fn read_transform(world: &World, e: Entity, change: &Change) -> Option<TweenValue> {
    #[cfg(feature = "3d")]
    {
        let own = world.get::<crate::d3::Transform>(e);
        let attached = world.get::<crate::attach::Attached3D>(e).map(|a| &a.offset);
        if let Some(t) = attached.or(own) {
            return Some(match change {
                Change::Position => t.position.into(),
                Change::Rotation => t.rotation.into(),
                _ => t.scale.into(),
            });
        }
    }
    let t = world.get::<d2::Transform>(e)?;
    let attached = world.get::<Attached>(e);
    Some(match change {
        Change::Position => attached.map_or(t.position, |a| a.offset).into(),
        Change::Rotation => attached.map_or(t.rotation, |a| a.rotation).into(),
        _ => t.scale.into(),
    })
}

fn write_transform(world: &mut World, e: Entity, change: &Change, value: TweenValue) {
    #[cfg(feature = "3d")]
    {
        let put = |t: &mut crate::d3::Transform| match change {
            Change::Position => t.position = Vec3::from_value(value),
            Change::Rotation => t.rotation = value.quat(),
            _ => t.scale = Vec3::from_value(value),
        };
        if let Some(a) = world.get_mut::<crate::attach::Attached3D>(e) {
            return put(&mut a.offset);
        }
        if let Some(t) = world.get_mut::<crate::d3::Transform>(e) {
            return put(t);
        }
    }
    if *change != Change::Scale
        && let Some(a) = world.get_mut::<Attached>(e)
    {
        match change {
            Change::Position => a.offset = Vec2::from_value(value),
            _ => a.rotation = value.parts[0],
        }
        return;
    }
    if let Some(t) = world.get_mut::<d2::Transform>(e) {
        match change {
            Change::Position => t.position = Vec2::from_value(value),
            Change::Rotation => t.rotation = value.parts[0],
            _ => t.scale = Vec2::from_value(value),
        }
    }
}

fn read_color(world: &mut World, e: Entity) -> Option<Color> {
    color_of!(world, e, |c| Some(*c));
    None
}

fn write_color(world: &mut World, e: Entity, put: impl FnOnce(&mut Color)) {
    color_of!(world, e, |c| put(c));
}

/// `Component.field.of.it` as the component and a JSON pointer in it.
pub(crate) fn split(path: &str) -> Result<(&str, String), String> {
    let (component, field) = path
        .split_once('.')
        .ok_or_else(|| format!("`{path}` isn't a component and its field (`PointLight.intensity`)"))?;
    Ok((component, format!("/{}", field.replace('.', "/"))))
}

/// Component `name` of `e` with its full name: `PointLight` is
/// `PointLight2D` or `PointLight3D`, as `d2::PointLight` and
/// `d3::PointLight` are called in files.
pub(crate) fn component_json<'a>(world: &World, e: Entity, name: &'a str) -> Result<(Cow<'a, str>, Value), String> {
    match world.get_json(e, name) {
        Ok(json) => Ok((name.into(), json)),
        Err(why) => ["3D", "2D"]
            .into_iter()
            .map(|kind| format!("{name}{kind}"))
            .find_map(|full| world.get_json(e, &full).ok().map(|json| (full.into(), json)))
            .ok_or_else(|| why.to_string()),
    }
}

/// The keys of an object that is one value, in the order of a [`TweenValue`].
fn keys(object: &serde_json::Map<String, Value>) -> Option<&'static [&'static str]> {
    [
        &["r", "g", "b", "a"] as &[&str],
        &["r", "g", "b"],
        &["x", "y", "z", "w"],
        &["x", "y", "z"],
        &["x", "y"],
    ]
    .into_iter()
    .find(|keys| keys.len() == object.len() && keys.iter().all(|k| object.contains_key(*k)))
}

pub(crate) fn numbers(json: &Value) -> Option<TweenValue> {
    let number = crate::reflect::json_f32;
    let list: Vec<f32> = match json {
        Value::Array(list) => list.iter().map(number).collect::<Option<_>>()?,
        Value::Object(o) => match keys(o) {
            Some(keys) => keys.iter().map(|k| number(&o[*k])).collect::<Option<_>>()?,
            None => vec![number(json)?],
        },
        one => vec![number(one)?],
    };
    (1..=4).contains(&list.len()).then(|| TweenValue::of(&list))
}

pub(crate) fn put_numbers(json: &mut Value, value: TweenValue) {
    let put = |place: &mut Value, v: f32| {
        // A whole number stays one.
        *place = if place.is_i64() || place.is_u64() {
            Value::from(v.round() as i64)
        } else {
            crate::reflect::f32_json(v)
        };
    };
    match json {
        Value::Array(list) => list
            .iter_mut()
            .zip(value.numbers())
            .for_each(|(place, &v)| put(place, v)),
        Value::Object(o) if keys(o).is_some() => {
            let keys = keys(o).unwrap_or_default();
            for (key, &v) in keys.iter().zip(value.numbers()) {
                put(&mut o[*key], v);
            }
        }
        one => put(one, value.parts[0]),
    }
}

/// The material `e` wears.
#[cfg(feature = "3d")]
fn worn(
    world: &World,
    gfx: &Graphics,
    e: Entity,
) -> Result<(crate::render::Material, crate::render::MaterialDesc), String> {
    let material = world
        .get::<crate::render::ModelMaterial>(e)
        .ok_or("it has no ModelMaterial")?
        .0;
    let desc = gfx.material_desc(material).ok_or("its ModelMaterial is freed")?;
    Ok((material, desc))
}

/// Field `name` of `desc`, after writing `value` to it.
#[cfg(feature = "3d")]
fn material_field(
    desc: &mut crate::render::MaterialDesc,
    name: &str,
    value: Option<TweenValue>,
) -> Result<TweenValue, String> {
    fn at<T: Tweened>(field: &mut T, value: Option<TweenValue>) -> TweenValue {
        if let Some(value) = value {
            *field = T::from_value(value);
        }
        (*field).into()
    }
    Ok(match name {
        "roughness" => at(&mut desc.roughness, value),
        "metallic" => at(&mut desc.metallic, value),
        "normal_strength" => at(&mut desc.normal_strength, value),
        "color" => at(&mut desc.color, value),
        "emissive" => at(&mut desc.emissive, value),
        "custom0" => at(&mut desc.custom[0], value),
        "custom1" => at(&mut desc.custom[1], value),
        "custom2" => at(&mut desc.custom[2], value),
        "custom3" => at(&mut desc.custom[3], value),
        _ => {
            return Err(format!(
                "a material has no `{name}` to tween (roughness, metallic, normal_strength, color, emissive, custom0 \
                 to custom3)"
            ));
        }
    })
}
