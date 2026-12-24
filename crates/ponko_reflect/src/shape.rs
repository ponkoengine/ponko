//! The shape a type has in files, asked of the type itself: its
//! `Deserialize` runs against a deserializer that has no data and writes
//! down what is asked for. So a field's name, a skipped field and the
//! variants of an enum come from the same code that reads a saved file.
//!
//! One run looks at one place in the type and stops there with an error;
//! runs repeat until every place was seen. A place before the one looked at
//! (the first number of a pair, the key of a map) gets a plain value.

use std::any::type_name;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use serde::de::{self, DeserializeOwned, DeserializeSeed, Deserializer, IntoDeserializer, Visitor};

use serde::Serialize;
use serde_json::{Value, json};

use ponko_base::notes::{FieldNote, TypeNotes};

use super::notes::{self, notes_of_shape, notes_of_type};
use crate::schema::{FieldNotes, ValueSchema};

/// What tools are told of a reflected type, asked of it when somebody wants
/// to know.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Form {
    type_name: fn() -> &'static str,
    /// Of what is written: another type for a component that holds handles.
    json_name: fn() -> &'static str,
    shape: fn() -> ValueSchema,
    default: fn() -> Option<Value>,
}

impl Form {
    #[doc(hidden)]
    pub fn of<T: Serialize + DeserializeOwned>() -> Self {
        Self {
            type_name: type_name::<T>,
            json_name: type_name::<T>,
            shape: shape_of::<T>,
            default: from_nothing::<T>,
        }
    }

    /// The form of another type that is written as this one.
    #[doc(hidden)]
    pub fn named(mut self, type_name: fn() -> &'static str) -> Self {
        self.type_name = type_name;
        self
    }

    /// With a shape made by hand.
    #[doc(hidden)]
    pub fn shaped(mut self, shape: fn() -> ValueSchema) -> Self {
        self.shape = shape;
        self
    }

    /// The shape. A type is asked once; the answer is kept.
    #[doc(hidden)]
    pub fn shape(self) -> ValueSchema {
        static KNOWN: Mutex<BTreeMap<&str, ValueSchema>> = Mutex::new(BTreeMap::new());
        let name = (self.type_name)();
        let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shape) = known().get(name) {
            return shape.clone();
        }
        let mut shape = (self.shape)();
        if let Some(notes) = notes_of_type(name) {
            // The fields of a component written as another type go by the
            // same names there.
            for field in notes.fields.iter().filter(|f| !f.name.is_empty()) {
                shape.note_field(field.name, notes::field(field));
            }
            shape = shape.with(notes::whole(notes));
        }
        known().insert(name, shape.clone());
        shape
    }

    /// Its `Default`, else what it is when a file says nothing of it.
    #[doc(hidden)]
    pub fn default(self) -> Option<Value> {
        // Tools write it into files: 1.8, not 1.7999999523162842.
        super::with_short_floats(|| {
            let own = notes_of_type((self.json_name)()).and_then(|n| (n.default)());
            own.or_else(self.default)
        })
    }

    #[doc(hidden)]
    pub fn source(self) -> Option<Value> {
        notes_of_type((self.type_name)()).map(notes::source)
    }
}

fn from_nothing<T: Serialize + DeserializeOwned>() -> Option<Value> {
    let value = [json!({}), Value::Null]
        .into_iter()
        .find_map(|v| super::from_json::<T>(v).ok())?;
    super::to_json(&value).ok()
}

/// Runs before what is left is called opaque. A type of a hundred fields
/// takes a few hundred.
const RUNS: usize = 20_000;
/// How deep plain values nest, for a type that holds itself.
const DEEP: usize = 32;

/// The shape of `T`, with the notes on it and on the types inside it.
#[doc(hidden)]
pub fn shape_of<T: DeserializeOwned>() -> ValueSchema {
    let notes = notes_of_type(type_name::<T>());
    let mut root = Node::New;
    for _ in 0..RUNS {
        if root.done() {
            break;
        }
        let look = Look {
            node: Some(&mut root),
            inside: &Inside::default(),
            is_field_name: None,
            notes,
        };
        let _ = T::deserialize(look);
        root.settle();
    }
    root.into_schema(notes)
}

/// Why a run ended: there is never a value.
#[derive(Debug)]
enum Stop {
    Seen,
    /// The struct got this field twice.
    Twice(&'static str),
    /// The struct has no such field and refuses it.
    Unknown,
    /// The struct can't do without this field.
    Missing(&'static str),
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("only the shape was asked for")
    }
}

impl std::error::Error for Stop {}

impl de::Error for Stop {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self::Seen
    }
    fn duplicate_field(field: &'static str) -> Self {
        Self::Twice(field)
    }
    fn missing_field(field: &'static str) -> Self {
        Self::Missing(field)
    }
    fn unknown_field(_: &str, _: &'static [&'static str]) -> Self {
        Self::Unknown
    }
}

type Names = &'static [&'static str];

/// What is known of one place in the type.
enum Node {
    New,
    Leaf(ValueSchema),
    /// A variant with nothing in it.
    Unit,
    Optional(Box<Node>),
    List(Box<Node>),
    Map(Box<Node>),
    Tuple(&'static str, Vec<Node>),
    Struct(Fields),
    /// A type with one part, which is saved as that part, and something
    /// said about it.
    Whole(&'static TypeNotes, Box<Node>),
    Enum(&'static str, Names, Vec<(&'static str, Node)>),
}

struct Fields {
    name: &'static str,
    list: Vec<(&'static str, Node)>,
    /// The first field not yet compared with the next one: serde lists a
    /// field's old names (`alias`) beside it.
    compared: usize,
    /// Whether the file may hold more (`#[serde(flatten)]`).
    open: bool,
    /// Whether it refuses what it doesn't know (`deny_unknown_fields`);
    /// `None` until it was tried.
    strict: Option<bool>,
    /// The fields a file must have, found one by one: a run without them
    /// ends at the first one missing.
    required: Vec<&'static str>,
    all_required: bool,
    /// Whether the search ended early, at a required field nobody can make
    /// up a value for: the derive's notes have to say the rest.
    unsure: bool,
}

impl Node {
    fn done(&self) -> bool {
        match self {
            Self::New => false,
            Self::Leaf(_) | Self::Unit => true,
            Self::Optional(inner) | Self::List(inner) | Self::Map(inner) | Self::Whole(_, inner) => inner.done(),
            Self::Tuple(_, items) => items.iter().all(Self::done),
            Self::Struct(f) => {
                f.strict.is_some()
                    && f.compared + 1 >= f.list.len()
                    && f.all_required
                    && f.list.iter().all(|(_, n)| n.done())
            }
            Self::Enum(_, _, variants) => variants.iter().all(|(_, n)| n.done()),
        }
    }

    /// Calls a place opaque that a run went to and learned nothing about,
    /// so that the next run goes on.
    fn settle(&mut self) {
        if matches!(self, Self::New) {
            *self = Self::Leaf(ValueSchema::Opaque);
        }
    }

    fn into_schema(self, notes: Option<&'static TypeNotes>) -> ValueSchema {
        match self {
            Self::New => ValueSchema::Opaque,
            Self::Leaf(shape) => shape,
            Self::Unit => ValueSchema::Null,
            Self::Optional(inner) => ValueSchema::optional(inner.into_schema(None)),
            Self::List(inner) => ValueSchema::array(inner.into_schema(None)),
            Self::Map(inner) => ValueSchema::map(inner.into_schema(None)),
            Self::Whole(notes, inner) => inner.into_schema(None).with(notes::whole(notes)),
            Self::Tuple(name, items) => {
                let items: Vec<_> = items.into_iter().map(|n| n.into_schema(None)).collect();
                let numbers = items.iter().all(|i| *i == ValueSchema::Number);
                match (name, items.len()) {
                    ("Vec2", 2) if numbers => ValueSchema::Vec2,
                    ("Vec3" | "Vec3A", 3) if numbers => ValueSchema::Vec3,
                    _ => ValueSchema::Tuple(items),
                }
            }
            Self::Struct(f) => f.into_schema(notes),
            Self::Enum(name, names, variants) => {
                let notes = notes.or_else(|| notes_of_shape(name, names));
                enum_schema(variants, notes)
            }
        }
    }
}

impl Fields {
    fn into_schema(self, notes: Option<&'static TypeNotes>) -> ValueSchema {
        let names: Vec<_> = self.list.iter().map(|(n, _)| *n).collect();
        if self.name == "Color" && names == ["r", "g", "b", "a"] {
            return ValueSchema::Color;
        }
        // A type that reads itself through another one (`Brain`) is what it
        // says, with the fields of the other.
        let saved = notes_of_shape(self.name, &names);
        let help = notes.and_then(notes::help);
        let whole = FieldNotes {
            help: help.or_else(|| saved.and_then(notes::help)),
            open: self.open,
            ..FieldNotes::default()
        };
        self.object(saved.or(notes).map_or(&[], |n| n.fields)).with(whole)
    }

    /// An object of the fields, each with its note.
    fn object(self, notes: &'static [FieldNote]) -> ValueSchema {
        let (required, unsure) = (self.required, self.unsure);
        let fields = self.list.into_iter().filter_map(|(name, node)| {
            let note = notes.iter().find(|n| n.name == name);
            if note.is_some_and(|n| n.not_saved) {
                return None;
            }
            let notes = FieldNotes {
                optional: !required.contains(&name) && !(unsure && note.is_some_and(|n| !n.optional)),
                ..note.map(notes::field).unwrap_or_default()
            };
            Some((name, node.into_schema(None).with(notes)))
        });
        if self.strict == Some(true) {
            ValueSchema::strict_object(fields)
        } else {
            ValueSchema::object(fields)
        }
    }
}

fn enum_schema(variants: Vec<(&'static str, Node)>, notes: Option<&'static TypeNotes>) -> ValueSchema {
    let note = |name: &str| notes.and_then(|n| n.variants.iter().find(|v| v.name == name));
    let (mut plain, mut helps, mut options) = (Vec::new(), Vec::new(), Vec::new());
    for (name, node) in variants {
        let help = note(name).map_or("", |v| v.help);
        if matches!(node, Node::Unit) {
            plain.push(name);
            helps.push(help.to_string());
            continue;
        }
        let shape = match node {
            Node::Struct(f) => f.object(note(name).map_or(&[], |v| v.fields)),
            node => node.into_schema(None),
        };
        let option = ValueSchema::strict_object([(name, shape)]);
        options.push(option.with(FieldNotes::default().help(help)));
    }
    let mut choices = ValueSchema::enum_of(plain.iter().copied());
    if helps.iter().any(|h| !h.is_empty()) {
        choices = choices.with(FieldNotes {
            choices: helps,
            ..FieldNotes::default()
        });
    }
    let shape = if options.is_empty() {
        choices
    } else {
        if !plain.is_empty() {
            options.insert(0, choices);
        }
        ValueSchema::any_of(options)
    };
    shape.with(FieldNotes {
        help: notes.and_then(notes::help),
        ..FieldNotes::default()
    })
}

/// The types around a place, for one that holds itself.
#[derive(Default)]
struct Inside<'a> {
    of: Option<(&'static str, &'a Inside<'a>)>,
    depth: usize,
}

impl Inside<'_> {
    fn has(&self, name: &str) -> bool {
        let mut at = self;
        while let Some((this, outer)) = at.of {
            if this == name {
                return true;
            }
            at = outer;
        }
        false
    }

    fn enter<'a>(&'a self, name: &'static str) -> Inside<'a> {
        Inside {
            of: Some((name, self)),
            depth: self.depth + 1,
        }
    }
}

/// The deserializer: writes to `node`, or gives plain values if there is
/// none.
struct Look<'a> {
    node: Option<&'a mut Node>,
    inside: &'a Inside<'a>,
    /// Set if what is read here is the name of a struct's field.
    is_field_name: Option<&'a Cell<bool>>,
    /// The notes of the type read here, if it is the outermost.
    notes: Option<&'static TypeNotes>,
}

impl<'a> Look<'a> {
    fn at(node: Option<&'a mut Node>, inside: &'a Inside<'a>) -> Self {
        Self {
            node,
            inside,
            is_field_name: None,
            notes: None,
        }
    }

    fn leaf<T>(self, shape: ValueSchema, plain: impl FnOnce() -> Result<T, Stop>) -> Result<T, Stop> {
        match self.node {
            Some(node) => {
                *node = Node::Leaf(shape);
                Err(Stop::Seen)
            }
            None => plain(),
        }
    }

    /// Looks into the fields of a struct, or of an enum's variant.
    fn fields<'de, V: Visitor<'de>>(
        node: &mut Node,
        name: &'static str,
        fields: &[&'static str],
        open: bool,
        inside: &Inside<'_>,
        visitor: V,
    ) -> Result<V::Value, Stop> {
        if matches!(node, Node::New) {
            *node = Node::Struct(Fields {
                name,
                list: fields.iter().map(|f| (*f, Node::New)).collect(),
                compared: 0,
                open,
                strict: None,
                required: Vec::new(),
                all_required: false,
                unsure: false,
            });
        }
        let Node::Struct(f) = node else { return Err(Stop::Seen) };
        if f.strict.is_none() {
            let stranger = Pairs {
                names: &["no field has this name"],
                at: 0,
                last: None,
                node: None,
                inside,
            };
            f.strict = Some(matches!(visitor.visit_map(stranger), Err(Stop::Unknown)));
            return Err(Stop::Seen);
        }
        if f.compared + 1 < f.list.len() {
            let (first, second) = (f.list[f.compared].0, f.list[f.compared + 1].0);
            let names = [first, second];
            let asked = Cell::new(false);
            let pair = Pairs {
                names: &names,
                at: 0,
                last: Some(&asked),
                node: None,
                inside,
            };
            match visitor.visit_map(pair) {
                Err(Stop::Twice(name)) if !asked.get() => {
                    let old = if first == name { f.compared + 1 } else { f.compared };
                    f.list.remove(old);
                }
                _ => f.compared += 1,
            }
            return Err(Stop::Seen);
        }
        if !f.all_required {
            let without = Pairs {
                names: &f.required,
                at: 0,
                last: None,
                node: None,
                inside,
            };
            match visitor.visit_map(without) {
                Err(Stop::Missing(name)) if !f.required.contains(&name) => f.required.push(name),
                result => {
                    f.all_required = true;
                    // Without a value it read nothing, so nothing is needed.
                    f.unsure = result.is_err() && !f.required.is_empty();
                }
            }
            return Err(Stop::Seen);
        }
        let Some((name, node)) = f.list.iter_mut().find(|(_, n)| !n.done()) else {
            return Err(Stop::Seen);
        };
        let result = visitor.visit_map(Pairs {
            names: &[*name],
            at: 0,
            last: None,
            node: Some(&mut *node),
            inside,
        });
        node.settle();
        result
    }

    fn items<'de, V: Visitor<'de>>(
        node: Option<&mut Node>,
        name: &'static str,
        len: usize,
        inside: &Inside<'_>,
        visitor: V,
    ) -> Result<V::Value, Stop> {
        let Some(node) = node else {
            return visitor.visit_seq(Items {
                before: len,
                node: None,
                inside,
            });
        };
        if matches!(node, Node::New) {
            *node = Node::Tuple(name, (0..len).map(|_| Node::New).collect());
        }
        let Node::Tuple(_, items) = node else {
            return Err(Stop::Seen);
        };
        let Some(before) = items.iter().position(|n| !n.done()) else {
            return Err(Stop::Seen);
        };
        let node = &mut items[before];
        let result = visitor.visit_seq(Items {
            before,
            node: Some(&mut *node),
            inside,
        });
        node.settle();
        result
    }
}

macro_rules! leaves {
    ($($method:ident => $shape:ident, $visit:ident($($value:expr)?);)*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
            self.leaf(ValueSchema::$shape, || visitor.$visit($($value)?))
        })*
    };
}

impl<'de> Deserializer<'de> for Look<'_> {
    type Error = Stop;

    leaves! {
        deserialize_bool => Bool, visit_bool(false);
        deserialize_i8 => Integer, visit_i8(0);
        deserialize_i16 => Integer, visit_i16(0);
        deserialize_i32 => Integer, visit_i32(0);
        deserialize_i64 => Integer, visit_i64(0);
        deserialize_i128 => Integer, visit_i128(0);
        deserialize_u8 => Unsigned, visit_u8(0);
        deserialize_u16 => Unsigned, visit_u16(0);
        deserialize_u32 => Unsigned, visit_u32(0);
        deserialize_u64 => Unsigned, visit_u64(0);
        deserialize_u128 => Unsigned, visit_u128(0);
        deserialize_f32 => Number, visit_f32(0.0);
        deserialize_f64 => Number, visit_f64(0.0);
        deserialize_char => String, visit_char('a');
        deserialize_str => String, visit_str("");
        deserialize_string => String, visit_string(String::new());
        deserialize_unit => Null, visit_unit();
        deserialize_ignored_any => Opaque, visit_unit();
    }

    /// The type wants to see the data first (an untagged enum, a value of
    /// any kind): nobody can say what fits.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        self.leaf(ValueSchema::Opaque, || visitor.visit_unit())
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        if let Some(flag) = self.is_field_name {
            flag.set(true);
            return Err(Stop::Seen);
        }
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        self.leaf(ValueSchema::array(ValueSchema::Unsigned), || visitor.visit_bytes(&[]))
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Stop> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        let Some(node) = self.node else {
            return visitor.visit_none();
        };
        if matches!(node, Node::New) {
            *node = Node::Optional(Box::new(Node::New));
        }
        let Node::Optional(inner) = node else {
            return Err(Stop::Seen);
        };
        let result = visitor.visit_some(Look::at(Some(&mut **inner), self.inside));
        inner.settle();
        result
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Stop> {
        if name == "Color" {
            // It also reads text, and is saved as its four parts.
            return self.deserialize_struct(name, &["r", "g", "b", "a"], visitor);
        }
        if self.node.is_some() {
            if name == "Entity" {
                return self.leaf(ValueSchema::Entity, || Err(Stop::Seen));
            }
            if name == "ColorCode" {
                return self.leaf(ValueSchema::ColorCode, || Err(Stop::Seen));
            }
            if name == crate::schema::LAYER_TYPE {
                return self.leaf(ValueSchema::CollisionLayer, || Err(Stop::Seen));
            }
            if self.inside.has(name) {
                return self.leaf(ValueSchema::Opaque, || Err(Stop::Seen));
            }
        }
        let inside = self.inside.enter(name);
        let Some(node) = self.node else {
            return visitor.visit_newtype_struct(Look::at(None, &inside));
        };
        // Of the outermost type, whoever asked knows the notes.
        if matches!(node, Node::New)
            && self.inside.of.is_some()
            && let Some(notes) = notes_of_shape(name, &[""])
        {
            *node = Node::Whole(notes, Box::new(Node::New));
        }
        let node = if let Node::Whole(_, inner) = node {
            &mut **inner
        } else {
            node
        };
        let result = visitor.visit_newtype_struct(Look::at(Some(&mut *node), &inside));
        node.settle();
        result
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        let Some(node) = self.node else {
            return visitor.visit_seq(Items {
                before: 0,
                node: None,
                inside: self.inside,
            });
        };
        if matches!(node, Node::New) {
            *node = Node::List(Box::new(Node::New));
        }
        let Node::List(inner) = node else {
            return Err(Stop::Seen);
        };
        let result = visitor.visit_seq(Items {
            before: 0,
            node: Some(&mut **inner),
            inside: self.inside,
        });
        inner.settle();
        result
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Stop> {
        Self::items(self.node, "", len, self.inside, visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Stop> {
        Self::items(self.node, name, len, self.inside, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Stop> {
        let Some(node) = self.node else {
            return visitor.visit_map(Pairs {
                names: &[],
                at: 0,
                last: None,
                node: None,
                inside: self.inside,
            });
        };
        if matches!(node, Node::New) {
            *node = Node::Map(Box::new(Node::New));
        }
        // A struct with `#[serde(flatten)]` reads itself as a map; the names
        // of its own fields are in the notes its derive made.
        if let (Node::Struct(_), Some(notes)) = (&*node, self.notes) {
            let names: Vec<_> = notes.fields.iter().map(|f| f.name).collect();
            return Self::fields(node, notes.name, &names, true, self.inside, visitor);
        }
        let Node::Map(inner) = node else { return Err(Stop::Seen) };
        let is_struct = Cell::new(false);
        let result = visitor.visit_map(Entry {
            key: Some(&is_struct),
            value: inner,
            inside: self.inside,
        });
        inner.settle();
        if is_struct.get() {
            *node = match self.notes {
                Some(notes) => Node::Struct(Fields {
                    name: notes.name,
                    list: notes
                        .fields
                        .iter()
                        .filter(|f| !f.flatten)
                        .map(|f| (f.name, Node::New))
                        .collect(),
                    // The derive says what the names are.
                    compared: notes.fields.len(),
                    open: true,
                    strict: Some(false),
                    required: Vec::new(),
                    all_required: false,
                    unsure: false,
                }),
                None => Node::Leaf(ValueSchema::Opaque),
            };
        }
        result
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: Names,
        visitor: V,
    ) -> Result<V::Value, Stop> {
        let inside = self.inside.enter(name);
        match self.node {
            None if inside.depth > DEEP => Err(Stop::Seen),
            None => visitor.visit_map(Pairs {
                names: fields,
                at: 0,
                last: None,
                node: None,
                inside: &inside,
            }),
            Some(node) if matches!(node, Node::New) && self.inside.has(name) => {
                *node = Node::Leaf(ValueSchema::Opaque);
                Err(Stop::Seen)
            }
            Some(node) => Self::fields(node, name, fields, false, &inside, visitor),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: Names,
        visitor: V,
    ) -> Result<V::Value, Stop> {
        let inside = self.inside.enter(name);
        let Some(node) = self.node else {
            return match variants.first() {
                Some(variant) if inside.depth <= DEEP => visitor.visit_enum(Variant {
                    name: variant,
                    node: None,
                    inside: &inside,
                }),
                _ => Err(Stop::Seen),
            };
        };
        if matches!(node, Node::New) {
            if self.inside.has(name) {
                *node = Node::Leaf(ValueSchema::Opaque);
                return Err(Stop::Seen);
            }
            *node = Node::Enum(name, variants, variants.iter().map(|v| (*v, Node::New)).collect());
        }
        let Node::Enum(_, _, list) = node else {
            return Err(Stop::Seen);
        };
        let Some((variant, node)) = list.iter_mut().find(|(_, n)| !n.done()) else {
            return Err(Stop::Seen);
        };
        let result = visitor.visit_enum(Variant {
            name: variant,
            node: Some(&mut *node),
            inside: &inside,
        });
        node.settle();
        result
    }
}

/// A list: `before` plain values, then the one that `node` is for.
struct Items<'a> {
    before: usize,
    node: Option<&'a mut Node>,
    inside: &'a Inside<'a>,
}

impl<'de> de::SeqAccess<'de> for Items<'_> {
    type Error = Stop;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Stop> {
        if self.before > 0 {
            self.before -= 1;
            return seed.deserialize(Look::at(None, self.inside)).map(Some);
        }
        match self.node.take() {
            Some(node) => seed.deserialize(Look::at(Some(node), self.inside)).map(Some),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.before + usize::from(self.node.is_some()))
    }
}

/// Fields by name: plain values, or the one that `node` is for.
struct Pairs<'a> {
    names: &'a [&'static str],
    at: usize,
    /// Set, and the run ended, when the last one's value is asked for.
    last: Option<&'a Cell<bool>>,
    node: Option<&'a mut Node>,
    inside: &'a Inside<'a>,
}

impl<'de> de::MapAccess<'de> for Pairs<'_> {
    type Error = Stop;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Stop> {
        let Some(name) = self.names.get(self.at) else {
            return Ok(None);
        };
        self.at += 1;
        let name: de::value::StrDeserializer<'_, Stop> = (*name).into_deserializer();
        seed.deserialize(name).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Stop> {
        if let Some(asked) = self.last
            && self.at == self.names.len()
        {
            asked.set(true);
            return Err(Stop::Seen);
        }
        seed.deserialize(Look::at(self.node.as_deref_mut(), self.inside))
    }
}

/// One entry of a map with a plain key.
struct Entry<'a> {
    key: Option<&'a Cell<bool>>,
    value: &'a mut Node,
    inside: &'a Inside<'a>,
}

impl<'de> de::MapAccess<'de> for Entry<'_> {
    type Error = Stop;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Stop> {
        let Some(flag) = self.key.take() else { return Ok(None) };
        let look = Look {
            is_field_name: Some(flag),
            ..Look::at(None, self.inside)
        };
        seed.deserialize(look).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Stop> {
        seed.deserialize(Look::at(Some(&mut *self.value), self.inside))
    }
}

/// One variant of an enum.
struct Variant<'a> {
    name: &'static str,
    node: Option<&'a mut Node>,
    inside: &'a Inside<'a>,
}

impl<'de> de::EnumAccess<'de> for Variant<'_> {
    type Error = Stop;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Stop> {
        let name: de::value::StrDeserializer<'_, Stop> = self.name.into_deserializer();
        Ok((seed.deserialize(name)?, self))
    }
}

impl<'de> de::VariantAccess<'de> for Variant<'_> {
    type Error = Stop;

    fn unit_variant(self) -> Result<(), Stop> {
        let Some(node) = self.node else { return Ok(()) };
        *node = Node::Unit;
        Err(Stop::Seen)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Stop> {
        seed.deserialize(Look::at(self.node, self.inside))
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Stop> {
        Look::items(self.node, "", len, self.inside, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(self, fields: Names, visitor: V) -> Result<V::Value, Stop> {
        match self.node {
            Some(node) => Look::fields(node, "", fields, false, self.inside, visitor),
            None => visitor.visit_map(Pairs {
                names: fields,
                at: 0,
                last: None,
                node: None,
                inside: self.inside,
            }),
        }
    }
}
