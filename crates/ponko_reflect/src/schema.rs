//! What reflected types look like, for tools: the shape of a component's,
//! resource's or event's JSON, and notes on its fields (help, range, unit).
//!
//! The shape is asked of the type's own `Deserialize` (`reflect::shape`),
//! the notes come from its derive. A game says something by hand only where
//! neither can know it.

use std::ops::{Bound, RangeBounds};

use serde_json::{Value, json};

use crate::{Field, FieldType};

/// The JSON shape of a reflected value, described by the game.
///
/// [`to_json_schema`](Self::to_json_schema) turns it into a JSON Schema
/// fragment, which is what tools receive.
///
/// This type itself serializes using Serde's externally tagged enum encoding,
/// shared with the C/C++ description APIs: `"Number"`,
/// `{"Optional":"String"}`, or `{"Object":[["hp","Number"]]}`.
/// This metadata encoding is distinct from the JSON Schema returned by discovery.
///
/// Each variant has a constructor of the same name: [`object`](Self::object),
/// [`strict_object`](Self::strict_object), [`enum_of`](Self::enum_of),
/// [`any_of`](Self::any_of), [`array`](Self::array) and
/// [`optional`](Self::optional).
///
/// ```
/// use ponko::prelude::*;
///
/// let health = ponko::reflect::ValueSchema::object([
///     ("current", ponko::reflect::ValueSchema::Number),
///     ("max", ponko::reflect::ValueSchema::Number),
/// ]);
/// assert_eq!(health.to_json_schema()["properties"]["max"]["type"], "number");
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum ValueSchema {
    /// Shape not known; any JSON may appear here.
    Opaque,
    /// JSON null (including unit marker components).
    Null,
    /// A fixed-length sequence of possibly different shapes.
    Tuple(Vec<ValueSchema>),
    /// Any one of these shapes (JSON Schema's `anyOf`), like the variants
    /// of an enum that carry data.
    AnyOf(Vec<ValueSchema>),
    /// `true` or `false`.
    Bool,
    /// A whole number.
    Integer,
    /// A whole number, 0 or more.
    Unsigned,
    /// Any number.
    Number,
    /// A string.
    String,
    /// An entity id (a non-negative integer).
    Entity,
    /// The name of a collision layer, or the groups themselves, like
    /// `CollisionLayer`.
    CollisionLayer,
    /// `[x, y]`, like `Vec2`.
    Vec2,
    /// `[x, y, z]`, like `Vec3`.
    Vec3,
    /// `{ "r", "g", "b", "a" }`, like `Color`.
    Color,
    /// A colour as text, `"#rrggbb"` or `"#rrggbbaa"`, as files write it.
    ColorCode,
    /// One of these strings (a fieldless enum, or the fieldless variants of
    /// one).
    Enum(Vec<String>),
    /// A list of values of one shape.
    Array(Box<ValueSchema>),
    /// The value, or `null`.
    Optional(Box<ValueSchema>),
    /// An object with these fields, in order. Every field that isn't
    /// [`Optional`](Self::Optional) or noted as such is `required` in the
    /// JSON Schema.
    Object(Vec<(String, ValueSchema)>),
    /// An [`Object`](Self::Object) whose type refuses fields it doesn't
    /// have (`#[serde(deny_unknown_fields)]`, or the one-key object of an
    /// enum variant): its JSON Schema has `"additionalProperties": false`.
    StrictObject(Vec<(String, ValueSchema)>),
    /// An object with any keys and values of one shape, like a `HashMap`.
    Map(Box<ValueSchema>),
    /// A shape with what tools should know beside it. Made by
    /// [`with`](Self::with).
    Noted(Box<ValueSchema>, FieldNotes),
}

/// What tools should know of a field beside its shape. The derives write it
/// down from the doc comment and `#[field(..)]`; it is made by hand for a
/// component described with
/// [`reflect_fields`](crate::WorldReflect::reflect_fields).
///
/// Nothing here limits what a game's code writes.
///
/// ```
/// use ponko::reflect::{Field, FieldNotes, FieldType};
///
/// let speed = Field::new("speed", FieldType::F32, 0)
///     .notes(FieldNotes::new().help("Steps per second.").range(0.0..=10.0).unit("m/s"));
/// assert_eq!(speed.notes.unit.as_deref(), Some("m/s"));
/// ```
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct FieldNotes {
    /// One or two sentences for the person who sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// What a slider goes over; infinite for an open end. On a vector or a
    /// list it is for each number.
    #[serde(skip_serializing_if = "Option::is_none", with = "open_ends")]
    pub range: Option<(f64, f64)>,
    /// A [`range`](Self::range) that tools don't let anyone leave.
    #[serde(skip_serializing_if = "Option::is_none", with = "open_ends")]
    pub limit: Option<(f64, f64)>,
    /// What is counted: `"m/s"`, `"kg"`, `"px"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Whether it is an angle: saved in radians, shown in degrees.
    #[serde(skip_serializing_if = "is_false")]
    pub angle: bool,
    /// The kind of file it names: `"image"`, `"model"`, `"sound"`,
    /// `"prefab"`, `"level"`, `"material"`, `"look"`, `"terrain"`, `"scatter"`, `"skeleton"`, `"font"`, `"shader"`,
    /// `"text"`, `"tilemap"` or `"graph"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// What an editor draws in the level to drag it by: `"radius"`,
    /// `"point"`, `"points"` or `"box"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    /// Whether each bit of the number is a layer or group that is on or
    /// off: shown as a set of 32 switches.
    #[serde(skip_serializing_if = "is_false")]
    pub layers: bool,
    /// Whether the game works it out, so that setting it does nothing.
    #[serde(skip_serializing_if = "is_false")]
    pub read_only: bool,
    /// Whether a file may leave it out.
    #[serde(skip_serializing_if = "is_false")]
    pub optional: bool,
    /// Whether the object may hold more than the fields listed.
    #[serde(skip_serializing_if = "is_false")]
    pub open: bool,
    /// Help for each choice of an [`Enum`](ValueSchema::Enum), in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

fn is_false(b: &bool) -> bool {
    !b
}

impl FieldNotes {
    /// Notes that say nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`help`](Self::help).
    #[must_use]
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into()).filter(|h| !h.is_empty());
        self
    }

    /// Sets [`range`](Self::range): `0.0..=10.0`, or `0.0..` without an end.
    #[must_use]
    pub fn range(mut self, range: impl RangeBounds<f64>) -> Self {
        self.range = Some(ends(range));
        self
    }

    /// Sets [`limit`](Self::limit): `0.0..=1.0`, or `0.0..` without an end.
    #[must_use]
    pub fn limit(mut self, limit: impl RangeBounds<f64>) -> Self {
        self.limit = Some(ends(limit));
        self
    }

    /// Sets [`unit`](Self::unit).
    #[must_use]
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Says it is an [`angle`](Self::angle).
    #[must_use]
    pub fn angle(mut self) -> Self {
        self.angle = true;
        self
    }

    /// Sets [`asset`](Self::asset).
    #[must_use]
    pub fn asset(mut self, kind: impl Into<String>) -> Self {
        self.asset = Some(kind.into());
        self
    }

    /// Sets [`handle`](Self::handle).
    #[must_use]
    pub fn handle(mut self, handle: impl Into<String>) -> Self {
        self.handle = Some(handle.into());
        self
    }

    /// Says its bits are [`layers`](Self::layers).
    #[must_use]
    pub fn layers(mut self) -> Self {
        self.layers = true;
        self
    }

    /// Says it is [`read_only`](Self::read_only).
    #[must_use]
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// `other`'s notes, and these where it has none.
    fn under(self, other: Self) -> Self {
        Self {
            help: other.help.or(self.help),
            range: other.range.or(self.range),
            limit: other.limit.or(self.limit),
            unit: other.unit.or(self.unit),
            angle: other.angle || self.angle,
            asset: other.asset.or(self.asset),
            handle: other.handle.or(self.handle),
            layers: other.layers || self.layers,
            read_only: other.read_only || self.read_only,
            optional: other.optional || self.optional,
            open: other.open || self.open,
            choices: if other.choices.is_empty() {
                self.choices
            } else {
                other.choices
            },
        }
    }

    /// Writes them into the JSON Schema of a shape: standard keys where
    /// there are some, `x-ponko-` ones else.
    fn write_to(&self, schema: &mut Value) {
        if let Some(help) = &self.help {
            schema["description"] = json!(help);
        }
        if let Some(range) = self.range.or(self.limit) {
            schema["x-ponko-range"] = json!([finite(range.0), finite(range.1)]);
        }
        if let Some(limit) = self.limit {
            write_limit(schema, limit);
        }
        if let Some(unit) = &self.unit {
            schema["x-ponko-unit"] = json!(unit);
        }
        if self.angle {
            schema["x-ponko-angle"] = json!(true);
        }
        if let Some(asset) = &self.asset {
            schema["x-ponko-asset"] = json!(asset);
        }
        if let Some(handle) = &self.handle {
            schema["x-ponko-handle"] = json!(handle);
        }
        if self.layers {
            schema["x-ponko-layers"] = json!(true);
        }
        if self.read_only {
            schema["readOnly"] = json!(true);
        }
        if self.open {
            schema["x-ponko-opaque"] = json!(true);
        }
        if !self.choices.is_empty() {
            schema["enumDescriptions"] = json!(self.choices);
        }
    }
}

fn ends(range: impl RangeBounds<f64>) -> (f64, f64) {
    let end = |bound: Bound<&f64>, open: f64| match bound {
        Bound::Included(v) | Bound::Excluded(v) => *v,
        Bound::Unbounded => open,
    };
    (
        end(range.start_bound(), f64::NEG_INFINITY),
        end(range.end_bound(), f64::INFINITY),
    )
}

/// JSON has no infinity: an open end is `null`.
fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

/// A range as JSON: `[0.0, null]` without an end.
mod open_ends {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    type Ends = Option<(Option<f64>, Option<f64>)>;

    #[expect(clippy::ref_option, reason = "how serde calls it")]
    #[doc(hidden)]
    pub fn serialize<S: Serializer>(range: &Option<(f64, f64)>, s: S) -> Result<S::Ok, S::Error> {
        range.map(|(a, b)| (super::finite(a), super::finite(b))).serialize(s)
    }

    #[doc(hidden)]
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<(f64, f64)>, D::Error> {
        let ends = Ends::deserialize(d)?;
        Ok(ends.map(|(a, b)| (a.unwrap_or(f64::NEG_INFINITY), b.unwrap_or(f64::INFINITY))))
    }
}

/// A limit goes on the numbers themselves: those of an optional field, a
/// vector or a list.
fn write_limit(schema: &mut Value, limit: (f64, f64)) {
    if let Some(Value::Array(options)) = schema.get_mut("anyOf") {
        return options.iter_mut().for_each(|o| write_limit(o, limit));
    }
    match schema["type"].as_str() {
        Some("array") => {
            if let Some(items) = schema.get_mut("items") {
                write_limit(items, limit);
            }
            if let Some(Value::Array(items)) = schema.get_mut("prefixItems") {
                items.iter_mut().for_each(|item| write_limit(item, limit));
            }
        }
        Some(kind @ ("number" | "integer")) => {
            let whole = kind == "integer";
            let number = |v: f64| if whole { json!(v as i64) } else { json!(v) };
            if limit.0.is_finite() {
                schema["minimum"] = number(limit.0);
            }
            if limit.1.is_finite() {
                schema["maximum"] = number(limit.1);
            }
        }
        _ => {}
    }
}

/// The path of `name` in what is `at`.
fn inside(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_string()
    } else {
        format!("{at}.{name}")
    }
}

fn no_field(name: &str, at: &str, known: &[&str]) -> String {
    let near = ponko_base::suggest::suggestions(name, known);
    let near = near.first().map(|near| format!("; did you mean `{near}`?"));
    let whole = if at.is_empty() {
        "it".to_string()
    } else {
        format!("`{at}`")
    };
    format!(
        "{whole} has no field `{name}`{} (it has: {})",
        near.unwrap_or_default(),
        if known.is_empty() {
            "none".to_string()
        } else {
            known.join(", ")
        }
    )
}

impl ValueSchema {
    /// An object with these fields.
    pub fn object<N: Into<String>>(fields: impl IntoIterator<Item = (N, ValueSchema)>) -> Self {
        Self::Object(fields.into_iter().map(|(n, s)| (n.into(), s)).collect())
    }

    /// A [`StrictObject`](Self::StrictObject) with these fields.
    pub fn strict_object<N: Into<String>>(fields: impl IntoIterator<Item = (N, ValueSchema)>) -> Self {
        Self::StrictObject(fields.into_iter().map(|(n, s)| (n.into(), s)).collect())
    }

    /// One of these strings: an [`Enum`](Self::Enum).
    pub fn enum_of<N: Into<String>>(names: impl IntoIterator<Item = N>) -> Self {
        Self::Enum(names.into_iter().map(Into::into).collect())
    }

    /// Any one of these shapes: an [`AnyOf`](Self::AnyOf).
    #[must_use]
    pub fn any_of(schemas: impl IntoIterator<Item = ValueSchema>) -> Self {
        Self::AnyOf(schemas.into_iter().collect())
    }

    /// An object of `value`s by any key: a [`Map`](Self::Map).
    #[must_use]
    pub fn map(value: ValueSchema) -> Self {
        Self::Map(Box::new(value))
    }

    /// This shape with `notes` for tools. Notes given later win.
    ///
    /// ```
    /// use ponko::reflect::{FieldNotes, ValueSchema};
    ///
    /// let speed = ValueSchema::Number.with(FieldNotes::new().limit(0.0..=10.0).unit("m/s"));
    /// assert_eq!(speed.to_json_schema()["maximum"], 10.0);
    /// ```
    #[must_use]
    pub fn with(self, notes: FieldNotes) -> Self {
        if notes == FieldNotes::default() {
            return self;
        }
        match self {
            Self::Noted(shape, known) => Self::Noted(shape, known.under(notes)),
            shape => Self::Noted(Box::new(shape), notes),
        }
    }

    /// The shape itself, without notes.
    #[doc(hidden)]
    pub fn shape(&self) -> &Self {
        match self {
            Self::Noted(shape, _) => shape.shape(),
            shape => shape,
        }
    }

    /// The shape of `field` of an object, or of the variant with that name.
    #[doc(hidden)]
    pub fn field_mut(&mut self, field: &str) -> Option<&mut Self> {
        match self {
            Self::Noted(shape, _) => shape.field_mut(field),
            Self::Object(fields) | Self::StrictObject(fields) => {
                fields.iter_mut().find(|(n, _)| n == field).map(|(_, shape)| shape)
            }
            Self::AnyOf(options) => options.iter_mut().find_map(|o| o.field_mut(field)),
            _ => None,
        }
    }

    /// Notes `field` of an object; whether it has one.
    pub(crate) fn note_field(&mut self, field: &str, notes: FieldNotes) -> bool {
        let Some(shape) = self.field_mut(field) else {
            return false;
        };
        *shape = std::mem::replace(shape, Self::Opaque).with(notes);
        true
    }

    /// Whether every number in `value` that has a
    /// [`limit`](FieldNotes::limit) is inside it. `Err` says which isn't.
    #[doc(hidden)]
    pub fn check_limits(&self, value: &Value) -> Result<(), String> {
        self.check_limits_at(value, "", None)
    }

    fn check_limits_at(&self, value: &Value, at: &str, limit: Option<(f64, f64)>) -> Result<(), String> {
        match (self, value) {
            (Self::Noted(shape, notes), _) => shape.check_limits_at(value, at, notes.limit.or(limit)),
            (Self::Optional(shape), _) if !value.is_null() => shape.check_limits_at(value, at, limit),
            (Self::Object(fields) | Self::StrictObject(fields), Value::Object(values)) => fields
                .iter()
                .filter_map(|(name, shape)| Some((name, shape, values.get(name)?)))
                .try_for_each(|(name, shape, value)| shape.check_limits_at(value, &inside(at, name), None)),
            (Self::Map(shape), Value::Object(values)) => values
                .iter()
                .try_for_each(|(name, value)| shape.check_limits_at(value, &inside(at, name), limit)),
            (Self::Array(shape), Value::Array(values)) => {
                values.iter().try_for_each(|v| shape.check_limits_at(v, at, limit))
            }
            (Self::Tuple(shapes), Value::Array(values)) => shapes
                .iter()
                .zip(values)
                .try_for_each(|(shape, v)| shape.check_limits_at(v, at, limit)),
            // One of them fits: the variant whose fields these are.
            (Self::AnyOf(options), _) => options
                .iter()
                .filter(|o| o.names_the_keys_of(value))
                .try_for_each(|o| o.check_limits_at(value, at, limit)),
            (Self::Vec2 | Self::Vec3, Value::Array(values)) => values
                .iter()
                .try_for_each(|v| Self::Number.check_limits_at(v, at, limit)),
            (Self::Number | Self::Integer | Self::Unsigned, Value::Number(n)) => {
                let (Some((min, max)), Some(v)) = (limit, n.as_f64()) else {
                    return Ok(());
                };
                if (min..=max).contains(&v) {
                    return Ok(());
                }
                let what = if at.is_empty() { "it" } else { &format!("`{at}`") };
                Err(match (min.is_finite(), max.is_finite()) {
                    (true, true) => format!("{what} must be from {min} to {max}, not {n}"),
                    (true, false) => format!("{what} must be at least {min}, not {n}"),
                    _ => format!("{what} must be at most {max}, not {n}"),
                })
            }
            _ => Ok(()),
        }
    }

    /// Whether every key in the objects of `value` is a field this shape
    /// has. `Err` names the first that isn't, and those there are.
    #[doc(hidden)]
    pub fn check_fields(&self, value: &Value) -> Result<(), String> {
        self.check_fields_at(value, "", false)
    }

    /// `open`: the object may hold more than its fields.
    fn check_fields_at(&self, value: &Value, at: &str, open: bool) -> Result<(), String> {
        const COLOR: [&str; 4] = ["r", "g", "b", "a"];
        let all_of = |known: &[&str], values: &serde_json::Map<String, Value>| {
            let stranger = values.keys().find(|k| !known.contains(&k.as_str()));
            stranger
                .filter(|_| !open)
                .map_or(Ok(()), |k| Err(no_field(k, at, known)))
        };
        match (self, value) {
            (Self::Noted(shape, notes), _) => shape.check_fields_at(value, at, open || notes.open),
            (Self::Optional(shape), _) => shape.check_fields_at(value, at, open),
            (Self::Object(fields) | Self::StrictObject(fields), Value::Object(values)) => {
                all_of(
                    &fields.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
                    values,
                )?;
                fields
                    .iter()
                    .filter_map(|(name, shape)| Some((name, shape, values.get(name)?)))
                    .try_for_each(|(name, shape, value)| shape.check_fields_at(value, &inside(at, name), false))
            }
            (Self::Color, Value::Object(values)) => all_of(&COLOR, values),
            (Self::Map(shape), Value::Object(values)) => values
                .iter()
                .try_for_each(|(name, value)| shape.check_fields_at(value, &inside(at, name), false)),
            (Self::Array(shape), Value::Array(values)) => values
                .iter()
                .enumerate()
                .try_for_each(|(i, v)| shape.check_fields_at(v, &inside(at, &i.to_string()), false)),
            (Self::Tuple(shapes), Value::Array(values)) => shapes
                .iter()
                .zip(values)
                .enumerate()
                .try_for_each(|(i, (shape, v))| shape.check_fields_at(v, &inside(at, &i.to_string()), false)),
            // Right if it is right for one of them; else what the one says
            // that has the most of the keys.
            (Self::AnyOf(options), Value::Object(_) | Value::Array(_)) => {
                let mut nearest: Option<(usize, String)> = None;
                for option in options.iter().filter(|o| o.can_be(value)) {
                    let Err(why) = option.check_fields_at(value, at, open) else {
                        return Ok(());
                    };
                    let known = option.count_keys_of(value);
                    if nearest.as_ref().is_none_or(|(most, _)| known > *most) {
                        nearest = Some((known, why));
                    }
                }
                nearest.map_or(Ok(()), |(_, why)| Err(why))
            }
            _ => Ok(()),
        }
    }

    /// Whether a list or an object could be of this shape at all.
    fn can_be(&self, value: &Value) -> bool {
        match self.shape() {
            Self::Opaque | Self::AnyOf(_) => true,
            Self::Optional(shape) => shape.can_be(value),
            Self::Object(_) | Self::StrictObject(_) | Self::Map(_) | Self::Color | Self::CollisionLayer => {
                value.is_object()
            }
            Self::Array(_) | Self::Tuple(_) | Self::Vec2 | Self::Vec3 => value.is_array(),
            _ => false,
        }
    }

    fn count_keys_of(&self, value: &Value) -> usize {
        match (self.shape(), value) {
            (Self::Object(fields) | Self::StrictObject(fields), Value::Object(values)) => {
                fields.iter().filter(|(name, _)| values.contains_key(name)).count()
            }
            _ => 0,
        }
    }

    /// Whether there can be something at `path` in a value of this shape.
    #[doc(hidden)]
    pub fn check_path(&self, path: &[String]) -> Result<(), String> {
        let (mut shape, mut open) = (self, false);
        for (i, step) in path.iter().enumerate() {
            loop {
                shape = match shape {
                    Self::Noted(inner, notes) => {
                        open |= notes.open;
                        inner
                    }
                    Self::Optional(inner) => inner,
                    _ => break,
                };
            }
            shape = match shape {
                Self::Object(fields) | Self::StrictObject(fields) => {
                    match fields.iter().find(|(name, _)| name == step) {
                        Some((_, inner)) => inner,
                        None if open => return Ok(()),
                        None => {
                            let known: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
                            return Err(no_field(step, &path[..i].join("."), &known));
                        }
                    }
                }
                Self::Array(inner) | Self::Map(inner) => inner,
                _ => return Ok(()),
            };
            open = false;
        }
        Ok(())
    }

    fn names_the_keys_of(&self, value: &Value) -> bool {
        match (self.shape(), value) {
            (Self::Object(fields) | Self::StrictObject(fields), Value::Object(values)) => {
                values.keys().all(|k| fields.iter().any(|(name, _)| name == k))
            }
            (_, Value::Object(_)) => false,
            _ => true,
        }
    }

    /// Whether a file may leave a field of this shape out.
    fn is_optional(&self) -> bool {
        match self {
            Self::Optional(_) => true,
            Self::Noted(shape, notes) => notes.optional || shape.is_optional(),
            _ => false,
        }
    }

    /// A list of `item`.
    #[must_use]
    pub fn array(item: ValueSchema) -> Self {
        Self::Array(Box::new(item))
    }

    /// `inner`, or `null`.
    #[must_use]
    pub fn optional(inner: ValueSchema) -> Self {
        Self::Optional(Box::new(inner))
    }

    /// A JSON Schema fragment for this shape. [`Opaque`](Self::Opaque)
    /// parts become `{}` (anything) marked `"x-ponko-opaque": true`.
    #[must_use]
    pub fn to_json_schema(&self) -> Value {
        let numbers =
            |n: usize| json!({ "type": "array", "items": { "type": "number" }, "minItems": n, "maxItems": n });
        match self {
            Self::Null => json!({"type": "null"}),
            Self::Tuple(items) => {
                // Two numbers with a meaning each, such as from and to, are
                // told apart from a point.
                let pair = matches!(
                    items[..],
                    [Self::Number, Self::Number] | [Self::Unsigned, Self::Unsigned]
                );
                if let Some(first) = items.first().filter(|_| !pair)
                    && items.iter().all(|i| i == first)
                {
                    let n = items.len();
                    return json!({ "type": "array", "items": first.to_json_schema(), "minItems": n, "maxItems": n });
                }
                json!({"type": "array", "prefixItems": items.iter().map(Self::to_json_schema).collect::<Vec<_>>(), "minItems": items.len(), "maxItems": items.len()})
            }
            Self::AnyOf(items) => json!({"anyOf": items.iter().map(Self::to_json_schema).collect::<Vec<_>>()}),
            Self::Opaque => json!({ "x-ponko-opaque": true }),
            Self::Bool => json!({ "type": "boolean" }),
            Self::Integer => json!({ "type": "integer" }),
            Self::Unsigned => json!({ "type": "integer", "minimum": 0 }),
            Self::Number => json!({ "type": "number" }),
            Self::String => json!({ "type": "string" }),
            Self::Entity => json!({ "type": "integer", "minimum": 0, "format": "entity" }),
            Self::CollisionLayer => {
                let bits = Self::Unsigned.with(FieldNotes::new().layers());
                let mut groups =
                    Self::strict_object([("memberships", bits.clone()), ("filter", bits)]).to_json_schema();
                groups["title"] = json!("Groups by hand");
                json!({ "anyOf": [{ "type": "string", "format": COLLISION_LAYER }, groups] })
            }
            Self::Vec2 => numbers(2),
            Self::Vec3 => numbers(3),
            Self::Color => Self::object(["r", "g", "b", "a"].map(|c| (c, Self::Number))).to_json_schema(),
            Self::ColorCode => json!({ "type": "string", "format": "color" }),
            Self::Enum(names) => json!({ "type": "string", "enum": names }),
            Self::Array(item) => json!({ "type": "array", "items": item.to_json_schema() }),
            Self::Optional(inner) => json!({ "anyOf": [inner.to_json_schema(), { "type": "null" }] }),
            Self::Object(fields) => Self::object_schema(fields),
            Self::StrictObject(fields) => {
                let mut schema = Self::object_schema(fields);
                schema["additionalProperties"] = json!(false);
                schema
            }
            Self::Map(value) => json!({ "type": "object", "additionalProperties": value.to_json_schema() }),
            Self::Noted(shape, notes) => {
                let mut schema = shape.to_json_schema();
                notes.write_to(&mut schema);
                schema
            }
        }
    }

    /// An object's JSON Schema: its properties, and the ones that aren't
    /// optional as `required` (which also tells the one-key objects of
    /// enum variants apart).
    fn object_schema(fields: &[(String, ValueSchema)]) -> Value {
        let props: serde_json::Map<String, Value> =
            fields.iter().map(|(n, s)| (n.clone(), s.to_json_schema())).collect();
        let required: Vec<&str> = fields
            .iter()
            .filter(|(_, s)| !s.is_optional())
            .map(|(n, _)| n.as_str())
            .collect();
        let mut schema = json!({ "type": "object", "properties": props, "required": required });
        // An object in JSON has no order of its own: a tool that shows the
        // fields as the code has them reads it here.
        if !fields.iter().map(|(n, _)| n).is_sorted() {
            schema["x-ponko-order"] = fields.iter().map(|(n, _)| n.as_str()).collect();
        }
        schema
    }

    /// The schema of a component or resource described by `fields`.
    pub(crate) fn from_fields(fields: &[Field]) -> Self {
        Self::Object(
            fields
                .iter()
                .map(|f| {
                    let s = match f.ty {
                        FieldType::F32 | FieldType::F64 => Self::Number,
                        FieldType::I8 | FieldType::I16 | FieldType::I32 | FieldType::I64 => Self::Integer,
                        FieldType::U8 | FieldType::U16 | FieldType::U32 | FieldType::U64 => Self::Unsigned,
                        FieldType::Bool => Self::Bool,
                        FieldType::Vec2 => Self::Vec2,
                        FieldType::Color => Self::Color,
                        FieldType::Entity => Self::Entity,
                        FieldType::Text(_) => Self::String,
                    };
                    (f.name.clone(), s.with(f.notes.clone()))
                })
                .collect(),
        )
    }
}

/// The name serde has for the type of a field that names a collision layer.
pub(crate) const LAYER_TYPE: &str = "CollisionLayer";
/// The `format` of the name of a collision layer in a JSON Schema.
const COLLISION_LAYER: &str = "collision-layer";

/// Lists `names` as the choices of every collision layer in the JSON Schema
/// `schema`, so an editor offers the game's own.
pub(crate) fn fill_in_layers(schema: &mut Value, names: &[&str]) {
    match schema {
        Value::Object(map) => {
            if map.get("format").is_some_and(|f| f == COLLISION_LAYER) {
                map.insert("enum".into(), json!(names));
            }
            map.values_mut().for_each(|v| fill_in_layers(v, names));
        }
        Value::Array(items) => items.iter_mut().for_each(|v| fill_in_layers(v, names)),
        _ => {}
    }
}

/// Where a reflected type's schema came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SchemaSource {
    /// `describe_component` / `describe_resource`.
    Described,
    /// Derived from `reflect_fields` / `reflect_resource_fields`.
    Fields,
    /// The type itself.
    Type,
}

/// The `schema` entry tools get for one reflected type: the JSON Schema
/// when it is known, else an explicit `"opaque"` status and why.
pub(crate) fn schema_json(schema: &ValueSchema, source: SchemaSource) -> Value {
    match schema.shape() {
        shape if *shape != ValueSchema::Opaque => json!({
            "status": "described",
            "source": match source {
                SchemaSource::Described => "described",
                SchemaSource::Fields => "fields",
                SchemaSource::Type => "type",
            },
            "json_schema": schema.to_json_schema(),
        }),
        _ => json!({
            "status": "opaque",
            "reason": "its Deserialize reads any JSON and sees what fits, so its shape isn't known (describe it with describe_component / describe_resource)",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_schemas_become_json_schema() {
        let s = ValueSchema::object([
            ("tags", ValueSchema::array(ValueSchema::String)),
            ("target", ValueSchema::optional(ValueSchema::Entity)),
            ("team", ValueSchema::enum_of(["Red", "Blue"])),
            ("extra", ValueSchema::Opaque),
        ]);
        let j = s.to_json_schema();
        assert_eq!(j["properties"]["tags"]["items"]["type"], "string");
        assert_eq!(j["properties"]["target"]["anyOf"][1]["type"], "null");
        assert_eq!(j["properties"]["team"]["enum"], json!(["Red", "Blue"]));
        assert_eq!(j["properties"]["extra"]["x-ponko-opaque"], true);
    }

    #[test]
    fn a_field_the_shape_does_not_have_is_named_with_the_nearest() {
        type S = ValueSchema;
        let shape = S::object([
            ("hp", S::Number),
            ("tint", S::optional(S::Color)),
            ("parts", S::array(S::object([("size", S::Vec2)]))),
            ("by_name", S::map(S::strict_object([("on", S::Bool)]))),
            (
                "kind",
                S::any_of([
                    S::enum_of(["None"]),
                    S::strict_object([("Ball", S::strict_object([("radius", S::Number)]))]),
                    S::strict_object([("Box", S::strict_object([("size", S::Vec3)]))]),
                ]),
            ),
            (
                "rest",
                S::object([("a", S::Number)]).with(FieldNotes {
                    open: true,
                    ..FieldNotes::new()
                }),
            ),
            ("any", S::Opaque),
        ]);
        let good = json!({
            "hp": 1, "tint": { "r": 1, "g": 1, "b": 1, "a": 1 }, "parts": [{ "size": [1, 2] }],
            "by_name": { "x": { "on": true } }, "kind": { "Box": { "size": [1, 2, 3] } },
            "rest": { "a": 1, "b": 2 }, "any": { "what": "ever" },
        });
        shape.check_fields(&good).unwrap();
        shape
            .check_fields(&json!({ "kind": "None", "tint": null, "hp": "wrong type" }))
            .unwrap();
        for (bad, says) in [
            (
                json!({ "ph": 1 }),
                "it has no field `ph`; did you mean `hp`? (it has: hp, tint, ",
            ),
            (json!({ "tint": { "red": 1 } }), "`tint` has no field `red`"),
            (
                json!({ "parts": [{}, { "sise": 1 }] }),
                "`parts.1` has no field `sise`; did you mean `size`?",
            ),
            (
                json!({ "by_name": { "x": { "onn": 1 } } }),
                "`by_name.x` has no field `onn`",
            ),
            (
                json!({ "kind": { "Ball": { "radios": 1 } } }),
                "`kind.Ball` has no field `radios`; did you mean `radius`?",
            ),
        ] {
            let why = shape.check_fields(&bad).expect_err(&bad.to_string());
            assert!(why.contains(says), "{bad}: {why}");
        }
        let path = |text: &str| shape.check_path(&text.split('.').map(str::to_string).collect::<Vec<_>>());
        for good in [
            "hp",
            "parts.0.size.1",
            "by_name.x.on",
            "rest.b",
            "any.what",
            "kind.Ball",
        ] {
            path(good).unwrap();
        }
        assert!(
            path("parts.0.sise")
                .unwrap_err()
                .contains("`parts.0` has no field `sise`")
        );
    }

    #[test]
    fn objects_list_their_required_fields_and_strict_ones_refuse_others() {
        let open = ValueSchema::object([
            ("hp", ValueSchema::Number),
            ("label", ValueSchema::optional(ValueSchema::String)),
        ]);
        let j = open.to_json_schema();
        assert_eq!(j["required"], json!(["hp"]), "optional fields may be left out");
        assert!(j.get("additionalProperties").is_none(), "{j}");
        let strict = ValueSchema::strict_object([("hp", ValueSchema::Number)]).to_json_schema();
        assert_eq!(strict["required"], json!(["hp"]));
        assert_eq!(strict["additionalProperties"], false);
    }

    #[test]
    fn variants_of_an_enum_with_data_are_told_apart_by_their_required_key() {
        let shape = ValueSchema::any_of([
            ValueSchema::strict_object([("Circle", ValueSchema::object([("radius", ValueSchema::Number)]))]),
            ValueSchema::strict_object([("Rect", ValueSchema::object([("size", ValueSchema::Vec2)]))]),
        ]);
        let j = shape.to_json_schema();
        let options = j["anyOf"].as_array().unwrap();
        assert_eq!(options[0]["required"], json!(["Circle"]));
        assert_eq!(options[1]["required"], json!(["Rect"]));
        assert!(options.iter().all(|o| o["additionalProperties"] == false));
    }

    #[test]
    fn notes_stand_beside_the_shape() {
        let s = ValueSchema::object([
            (
                "speed",
                ValueSchema::Number.with(FieldNotes::new().help("Fast.").range(0.0..=10.0).unit("m/s")),
            ),
            (
                "part",
                ValueSchema::optional(ValueSchema::Number).with(FieldNotes::new().limit(0.0..=1.0)),
            ),
            ("lives", ValueSchema::Unsigned.with(FieldNotes::new().limit(1.0..))),
            (
                "size",
                ValueSchema::Vec2.with(FieldNotes::new().limit(0.0..).handle("box")),
            ),
            (
                "name",
                ValueSchema::String.with(FieldNotes {
                    optional: true,
                    ..FieldNotes::default()
                }),
            ),
        ]);
        let j = s.to_json_schema();
        assert_eq!(
            j["properties"]["speed"],
            json!({ "type": "number", "description": "Fast.", "x-ponko-range": [0.0, 10.0], "x-ponko-unit": "m/s" })
        );
        assert_eq!(j["properties"]["part"]["anyOf"][0]["maximum"], 1.0);
        assert_eq!(j["properties"]["lives"]["minimum"], 1, "a whole number stays one");
        assert_eq!(j["properties"]["lives"]["x-ponko-range"], json!([1.0, null]));
        assert_eq!(j["properties"]["size"]["items"]["minimum"], 0.0);
        assert_eq!(j["required"], json!(["speed", "lives", "size"]));
        let text = serde_json::to_string(&ValueSchema::Number.with(FieldNotes::new().unit("m"))).unwrap();
        assert_eq!(text, r#"{"Noted":["Number",{"unit":"m"}]}"#, "as C and C++ write it");
        let open = r#"{"Noted":["Number",{"limit":[0.0,null]}]}"#;
        let open: ValueSchema = serde_json::from_str(open).unwrap();
        assert_eq!(open, ValueSchema::Number.with(FieldNotes::new().limit(0.0..)));
    }

    #[test]
    fn a_value_outside_a_limit_is_refused_by_name() {
        let part = ValueSchema::Number.with(FieldNotes::new().limit(0.0..=1.0));
        let shape = ValueSchema::object([
            ("part", ValueSchema::optional(part.clone())),
            (
                "wheels",
                ValueSchema::array(ValueSchema::object([("grip", part.clone())])),
            ),
            (
                "shape",
                ValueSchema::any_of([
                    ValueSchema::strict_object([("Ball", part.clone())]),
                    ValueSchema::strict_object([("Box", ValueSchema::Vec2.with(FieldNotes::new().limit(0.0..)))]),
                ]),
            ),
            ("speed", ValueSchema::Number.with(FieldNotes::new().range(0.0..=1.0))),
        ]);
        let check = |value| shape.check_limits(&value).err();
        assert_eq!(
            check(json!({ "part": 1.0, "speed": 7.0, "shape": { "Box": [2, 3] } })),
            None
        );
        assert_eq!(check(json!({ "part": null, "wheels": [] })), None);
        assert_eq!(
            check(json!({ "part": 1.5 })).unwrap(),
            "`part` must be from 0 to 1, not 1.5"
        );
        let wheel = check(json!({ "wheels": [{ "grip": 0.5 }, { "grip": -1 }] })).unwrap();
        assert!(wheel.starts_with("`wheels.grip` must be"), "{wheel}");
        let side = check(json!({ "shape": { "Box": [2, -3] } })).unwrap();
        assert_eq!(side, "`shape.Box` must be at least 0, not -3");
    }

    #[test]
    fn constructors_build_the_variant_of_their_name() {
        assert_eq!(
            ValueSchema::enum_of(["A", "B"]),
            ValueSchema::Enum(vec!["A".into(), "B".into()])
        );
        assert_eq!(
            ValueSchema::any_of([ValueSchema::Null, ValueSchema::Bool]),
            ValueSchema::AnyOf(vec![ValueSchema::Null, ValueSchema::Bool])
        );
        assert_eq!(
            ValueSchema::strict_object([("a", ValueSchema::Bool)]),
            ValueSchema::StrictObject(vec![("a".into(), ValueSchema::Bool)])
        );
        // The encoding C and C++ describe types with uses the variant names.
        let encoded: ValueSchema = serde_json::from_str(r#"{"AnyOf":["Null",{"Enum":["A"]}]}"#).unwrap();
        assert_eq!(
            encoded,
            ValueSchema::any_of([ValueSchema::Null, ValueSchema::enum_of(["A"])])
        );
    }

    #[test]
    fn field_types_map_to_json_types() {
        let s = ValueSchema::from_fields(&[
            Field::new("hp", FieldType::F32, 0),
            Field::new("count", FieldType::U32, 4),
            Field::new("delta", FieldType::I16, 8),
            Field::new("alive", FieldType::Bool, 10),
            Field::new("at", FieldType::Vec2, 12),
        ]);
        let p = &s.to_json_schema()["properties"];
        assert_eq!(p["hp"]["type"], "number");
        assert_eq!(
            (p["count"]["type"].clone(), p["count"]["minimum"].clone()),
            (json!("integer"), json!(0))
        );
        assert_eq!(p["delta"]["type"], "integer");
        assert_eq!(p["alive"]["type"], "boolean");
        assert_eq!(p["at"]["maxItems"], 2);
    }
}
