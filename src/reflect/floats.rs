//! Values as JSON and back with infinity and NaN kept. JSON has no word for
//! them and serde_json writes `null`, which no float reads back: here one is
//! `{"$float": "inf"}`, `"-inf"` or `"nan"`. A NaN with other bits than Rust's
//! has them in hex (`"nan:ffc00000"`), so a loaded world still hashes the same.

use serde::de::value::{SeqDeserializer, StringDeserializer};
use serde::de::{
    DeserializeOwned, DeserializeSeed, EnumAccess, IgnoredAny, IntoDeserializer, MapAccess, VariantAccess, Visitor,
};
use serde::ser::{self, Serialize, Serializer};
use serde::{Deserialize, Deserializer, forward_to_deserialize_any};
use serde_json::{Error, Map, Value};

/// The only key of a float JSON can't hold.
const KEY: &str = "$float";

/// `value` as JSON, or why it can't be written.
pub(crate) fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<Value, String> {
    value
        .serialize(Floats(serde_json::value::Serializer))
        .map_err(|err| err.to_string())
}

/// The value `json` holds, from [`to_json`] or a file made by hand.
pub(crate) fn from_json<T: DeserializeOwned>(json: Value) -> Result<T, String> {
    read_json(&json)
}

/// [`from_json`] from a value to keep. The error starts with the field that
/// doesn't fit, if one can be told.
pub(crate) fn read_json<T: DeserializeOwned>(json: &Value) -> Result<T, String> {
    read(json).map_err(|why| match misfit::<T>(json, &why) {
        Some(field) => format!("`{field}`: {why}"),
        None => why,
    })
}

fn read<T: DeserializeOwned>(json: &Value) -> Result<T, String> {
    let read = if has_special(json) {
        T::deserialize(Reader(json.clone()))
    } else {
        T::deserialize(json)
    };
    read.map_err(|err| err.to_string())
}

/// The field (`one_way`, `shape.radius`) that makes `json` fail with `why`.
/// Serde doesn't say, but without that field the error is another one. Not
/// looked for among very many fields: each costs a read of the whole.
fn misfit<T: DeserializeOwned>(json: &Value, why: &str) -> Option<String> {
    let (mut at, mut names) = (String::new(), Vec::new());
    while let Some(Value::Object(fields)) = json.pointer(&at) {
        let mut found = None;
        if fields.len() > 100 {
            break;
        }
        for name in fields.keys() {
            let mut without = json.clone();
            if let Some(Value::Object(fields)) = without.pointer_mut(&at) {
                fields.remove(name);
            }
            let now = read::<T>(&without).err();
            // Required fields: which one is missing says nothing about this one.
            let missing = |why: &str| why.starts_with("missing field");
            if now.as_deref() == Some(why) || missing(why) && now.as_deref().is_some_and(missing) {
                continue;
            }
            // Two: one of them is the tag that says how to read the others.
            if found.replace(name).is_some() {
                found = None;
                break;
            }
        }
        let Some(name) = found else { break };
        at = format!("{at}/{}", name.replace('~', "~0").replace('/', "~1"));
        names.push(name.as_str());
    }
    // An unknown field's name is in the error already.
    let named = names.last().is_some_and(|name| why.contains(&format!("`{name}`")));
    (!named && !names.is_empty()).then(|| names.join("."))
}

pub(crate) fn f32_json(v: f32) -> Value {
    special_f32(v).map_or_else(|| short(v).map_or_else(|| v.into(), Value::from), marked)
}

thread_local! {
    /// Whether [`with_short_floats`] runs on this thread.
    static SHORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with 32-bit floats written with the digits they need: `0.1`, not
/// `0.10000000149011612`. For files people read; both read back the same.
pub(crate) fn with_short_floats<R>(f: impl FnOnce() -> R) -> R {
    /// Puts the old setting back, also when `f` panics.
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            SHORT.set(self.0);
        }
    }
    let _back = Back(SHORT.replace(true));
    f()
}

/// The double with `v`'s own digits, in [`with_short_floats`].
fn short(v: f32) -> Option<f64> {
    SHORT.get().then(|| v.to_string().parse().ok()).flatten()
}

pub(crate) fn f64_json(v: f64) -> Value {
    special_f64(v).map_or_else(|| v.into(), marked)
}

/// The number `json` is, infinity and NaN included.
pub(crate) fn json_f64(json: &Value) -> Option<f64> {
    json.as_f64().or_else(|| special(json).map(Special::wide))
}

/// [`json_f64`] for a 32-bit float, whose NaN bits are its own.
pub(crate) fn json_f32(json: &Value) -> Option<f32> {
    json.as_f64()
        .map(|v| v as f32)
        .or_else(|| special(json).map(Special::narrow))
}

fn marked(text: String) -> Value {
    Value::Object(Map::from_iter([(KEY.to_owned(), Value::String(text))]))
}

fn special_f32(v: f32) -> Option<String> {
    if v.is_nan() && v.to_bits() != f32::NAN.to_bits() {
        return Some(format!("nan:{:08x}", v.to_bits()));
    }
    special_f64(v.into())
}

fn special_f64(v: f64) -> Option<String> {
    if v.is_finite() {
        None
    } else if v.is_infinite() {
        Some(if v > 0.0 { "inf" } else { "-inf" }.to_owned())
    } else if v.to_bits() == f64::NAN.to_bits() {
        Some("nan".to_owned())
    } else {
        Some(format!("nan:{:016x}", v.to_bits()))
    }
}

/// A float JSON can't hold, as wide as it was written.
#[derive(Clone, Copy)]
enum Special {
    F32(f32),
    F64(f64),
}

impl Special {
    fn wide(self) -> f64 {
        match self {
            Self::F32(v) => v.into(),
            Self::F64(v) => v,
        }
    }

    fn narrow(self) -> f32 {
        match self {
            Self::F32(v) => v,
            Self::F64(v) => v as f32,
        }
    }
}

fn special(json: &Value) -> Option<Special> {
    let map = json.as_object().filter(|m| m.len() == 1)?;
    let found = match map.get(KEY)?.as_str()? {
        "inf" => Special::F64(f64::INFINITY),
        "-inf" => Special::F64(f64::NEG_INFINITY),
        "nan" => Special::F64(f64::NAN),
        text => {
            let bits = text.strip_prefix("nan:")?;
            match bits.len() {
                8 => Special::F32(f32::from_bits(u32::from_str_radix(bits, 16).ok()?)),
                16 => Special::F64(f64::from_bits(u64::from_str_radix(bits, 16).ok()?)),
                _ => return None,
            }
        }
    };
    (!found.wide().is_finite()).then_some(found)
}

fn has_special(json: &Value) -> bool {
    match json {
        Value::Array(list) => list.iter().any(has_special),
        Value::Object(map) => special(json).is_some() || map.values().any(has_special),
        _ => false,
    }
}

// ---- Writing ---------------------------------------------------------------

/// A serializer (or a part of one) that writes every float below it so that
/// it can be read back.
struct Floats<S>(S);

/// A value written through [`Floats`].
struct Kept<'a, T: ?Sized>(&'a T);

impl<T: Serialize + ?Sized> Serialize for Kept<'_, T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(Floats(s))
    }
}

fn write_special<S: Serializer>(s: S, text: &str) -> Result<S::Ok, S::Error> {
    use ser::SerializeMap;
    let mut map = s.serialize_map(Some(1))?;
    map.serialize_entry(KEY, text)?;
    map.end()
}

macro_rules! forward {
    ($($name:ident($ty:ty)),* $(,)?) => {
        $(fn $name(self, v: $ty) -> Result<S::Ok, S::Error> { self.0.$name(v) })*
    };
}

impl<S: Serializer> Serializer for Floats<S> {
    type Ok = S::Ok;
    type Error = S::Error;
    type SerializeSeq = Floats<S::SerializeSeq>;
    type SerializeTuple = Floats<S::SerializeTuple>;
    type SerializeTupleStruct = Floats<S::SerializeTupleStruct>;
    type SerializeTupleVariant = Floats<S::SerializeTupleVariant>;
    type SerializeMap = Floats<S::SerializeMap>;
    type SerializeStruct = Floats<S::SerializeStruct>;
    type SerializeStructVariant = Floats<S::SerializeStructVariant>;

    forward! {
        serialize_bool(bool), serialize_i8(i8), serialize_i16(i16), serialize_i32(i32), serialize_i64(i64),
        serialize_i128(i128), serialize_u8(u8), serialize_u16(u16), serialize_u32(u32), serialize_u64(u64),
        serialize_u128(u128), serialize_char(char), serialize_str(&str), serialize_bytes(&[u8]),
        serialize_unit_struct(&'static str),
    }

    fn serialize_f32(self, v: f32) -> Result<S::Ok, S::Error> {
        match special_f32(v) {
            Some(text) => write_special(self.0, &text),
            None => match short(v) {
                Some(v) => self.0.serialize_f64(v),
                None => self.0.serialize_f32(v),
            },
        }
    }
    fn serialize_f64(self, v: f64) -> Result<S::Ok, S::Error> {
        match special_f64(v) {
            Some(text) => write_special(self.0, &text),
            None => self.0.serialize_f64(v),
        }
    }
    fn serialize_none(self) -> Result<S::Ok, S::Error> {
        self.0.serialize_none()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<S::Ok, S::Error> {
        self.0.serialize_some(&Kept(v))
    }
    fn serialize_unit(self) -> Result<S::Ok, S::Error> {
        self.0.serialize_unit()
    }
    fn serialize_unit_variant(self, name: &'static str, i: u32, variant: &'static str) -> Result<S::Ok, S::Error> {
        self.0.serialize_unit_variant(name, i, variant)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, name: &'static str, v: &T) -> Result<S::Ok, S::Error> {
        self.0.serialize_newtype_struct(name, &Kept(v))
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        i: u32,
        variant: &'static str,
        v: &T,
    ) -> Result<S::Ok, S::Error> {
        self.0.serialize_newtype_variant(name, i, variant, &Kept(v))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, S::Error> {
        self.0.serialize_seq(len).map(Floats)
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, S::Error> {
        self.0.serialize_tuple(len).map(Floats)
    }
    fn serialize_tuple_struct(self, name: &'static str, len: usize) -> Result<Self::SerializeTupleStruct, S::Error> {
        self.0.serialize_tuple_struct(name, len).map(Floats)
    }
    fn serialize_tuple_variant(
        self,
        name: &'static str,
        i: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, S::Error> {
        self.0.serialize_tuple_variant(name, i, variant, len).map(Floats)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, S::Error> {
        self.0.serialize_map(len).map(Floats)
    }
    fn serialize_struct(self, name: &'static str, len: usize) -> Result<Self::SerializeStruct, S::Error> {
        self.0.serialize_struct(name, len).map(Floats)
    }
    fn serialize_struct_variant(
        self,
        name: &'static str,
        i: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, S::Error> {
        self.0.serialize_struct_variant(name, i, variant, len).map(Floats)
    }
    fn collect_str<T: std::fmt::Display + ?Sized>(self, v: &T) -> Result<S::Ok, S::Error> {
        self.0.collect_str(v)
    }
    fn is_human_readable(&self) -> bool {
        self.0.is_human_readable()
    }
}

macro_rules! parts {
    ($($part:ident :: $put:ident),* $(,)?) => {
        $(impl<S: ser::$part> ser::$part for Floats<S> {
            type Ok = S::Ok;
            type Error = S::Error;
            fn $put<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), S::Error> {
                self.0.$put(&Kept(v))
            }
            fn end(self) -> Result<S::Ok, S::Error> {
                self.0.end()
            }
        })*
    };
}

parts! {
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field,
    SerializeTupleVariant::serialize_field,
}

macro_rules! named_parts {
    ($($part:ident),*) => {
        $(impl<S: ser::$part> ser::$part for Floats<S> {
            type Ok = S::Ok;
            type Error = S::Error;
            fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, v: &T) -> Result<(), S::Error> {
                self.0.serialize_field(name, &Kept(v))
            }
            fn skip_field(&mut self, name: &'static str) -> Result<(), S::Error> {
                self.0.skip_field(name)
            }
            fn end(self) -> Result<S::Ok, S::Error> {
                self.0.end()
            }
        })*
    };
}

named_parts!(SerializeStruct, SerializeStructVariant);

impl<S: ser::SerializeMap> ser::SerializeMap for Floats<S> {
    type Ok = S::Ok;
    type Error = S::Error;
    /// Keys stay as they are: they become text.
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), S::Error> {
        self.0.serialize_key(key)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), S::Error> {
        self.0.serialize_value(&Kept(v))
    }
    fn end(self) -> Result<S::Ok, S::Error> {
        self.0.end()
    }
}

// ---- Reading ---------------------------------------------------------------

/// Reads JSON as serde_json does, and the marked floats as floats, also
/// where a type looks at the value before it knows what it is (`flatten`,
/// untagged and tagged enums).
struct Reader(Value);

impl Reader {
    fn map<'de, V: Visitor<'de>>(map: Map<String, Value>, visitor: V) -> Result<V::Value, Error> {
        let mut entries = Entries {
            rest: map.into_iter(),
            value: Value::Null,
        };
        let out = visitor.visit_map(&mut entries)?;
        match entries.rest.len() {
            0 => Ok(out),
            n => Err(serde::de::Error::invalid_length(n, &"fewer elements in map")),
        }
    }
}

impl<'de> Deserializer<'de> for Reader {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match special(&self.0) {
            Some(Special::F32(v)) => return visitor.visit_f32(v),
            Some(Special::F64(v)) => return visitor.visit_f64(v),
            None => {}
        }
        match self.0 {
            Value::Object(map) => Self::map(map, visitor),
            Value::Array(list) => {
                let mut list = SeqDeserializer::new(list.into_iter().map(Reader));
                let out = visitor.visit_seq(&mut list)?;
                list.end()?;
                Ok(out)
            }
            leaf => leaf.deserialize_any(visitor),
        }
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match special(&self.0) {
            Some(v) => visitor.visit_f32(v.narrow()),
            None => self.deserialize_any(visitor),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        match self.0 {
            Value::Object(map) if map.len() == 1 => {
                let (variant, value) = map.into_iter().next().unwrap_or_default();
                visitor.visit_enum(Variant { variant, value })
            }
            other => other.deserialize_enum(name, variants, visitor),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f64 char str string bytes byte_buf
        unit unit_struct seq tuple tuple_struct map struct identifier
    }
}

impl<'de> IntoDeserializer<'de, Error> for Reader {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}

struct Entries {
    rest: serde_json::map::IntoIter,
    value: Value,
}

impl<'de> MapAccess<'de> for Entries {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        let Some((key, value)) = self.rest.next() else {
            return Ok(None);
        };
        self.value = value;
        // serde_json reads a key that is a number, a bool or an enum from
        // its text, but only in a map of its own.
        Value::Object(Map::from_iter([(key, Value::Null)])).deserialize_map(OnlyKey(seed))
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(Reader(self.value.take()))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.rest.len())
    }
}

/// The key of a map with one entry.
struct OnlyKey<K>(K);

impl<'de, K: DeserializeSeed<'de>> Visitor<'de> for OnlyKey<K> {
    type Value = Option<K::Value>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a map with one entry")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let key = map.next_key_seed(self.0)?;
        map.next_value::<IgnoredAny>()?;
        Ok(key)
    }
}

struct Variant {
    variant: String,
    value: Value,
}

impl<'de> EnumAccess<'de> for Variant {
    type Error = Error;
    type Variant = Reader;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Reader), Error> {
        let name: StringDeserializer<Error> = self.variant.into_deserializer();
        Ok((seed.deserialize(name)?, Reader(self.value)))
    }
}

impl<'de> VariantAccess<'de> for Reader {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        <()>::deserialize(self)
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_any(visitor)
    }
    fn struct_variant<V: Visitor<'de>>(self, _: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        self.deserialize_any(visitor)
    }
}
