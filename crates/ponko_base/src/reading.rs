//! Reads a [`Value`] into any type, and finds out what a type would read.
//!
//! Both are one deserializer, [`Reader`], on purpose: the compiler makes the
//! code that reads a type again for each deserializer that the type meets, and
//! a game has hundreds of types that are read from files. With one each for
//! borrowed JSON, owned JSON, JSON with infinities and the search for a type's
//! shape, a small web game was 1.1 MB (7%) bigger.
//!
//! For the same reason each generic function here is as short as it can be,
//! and what doesn't depend on the type is in functions that aren't generic.

use std::cell::Cell;
use std::fmt;

use serde::de::{
    self, DeserializeOwned, DeserializeSeed, EnumAccess, Error as _, MapAccess, SeqAccess, Unexpected, VariantAccess,
    Visitor,
};
use serde::{Deserialize, Deserializer, forward_to_deserialize_any};
use serde_json::{Error, Value};

use crate::floats::{Special, special};
use crate::notes::TypeNotes;

/// The value `json` holds. Use this rather than `serde_json::from_value`,
/// which has the type's reading code made again.
///
/// It reads as serde_json does, and the floats JSON has no word for as
/// [`to_json`](crate::floats::to_json) writes them, also where a type looks at
/// the value before it knows what it is (`flatten`, untagged and tagged enums).
///
/// # Errors
///
/// What doesn't fit, in serde_json's words.
pub fn read<T: DeserializeOwned>(json: &Value) -> Result<T, Error> {
    T::deserialize(Reader::Json(json)).map_err(|wrong| wrong.0.said.unwrap_or_else(|| Error::custom("")))
}

/// One run of the search for the shape of `T`, which goes to one place in the
/// type and writes to `root` what was asked for there. Runs repeat until
/// [`Node::done`]; `notes` are those of `T`.
#[doc(hidden)]
pub fn look<T: DeserializeOwned>(root: &mut Node, notes: Option<&'static TypeNotes>) {
    let _ = T::deserialize(Reader::Look(Look {
        node: Some(&mut *root),
        inside: &Inside::default(),
        notes,
    }));
    root.settle();
}

// ---- Errors ----------------------------------------------------------------

/// Why a type wasn't read. In a box, so that results stay small.
#[derive(Debug)]
struct Wrong(Box<Why>);

#[derive(Debug)]
struct Why {
    /// `None` at the end of a look.
    said: Option<Error>,
    field: Field,
}

/// What an error says about a field of a struct.
#[derive(Clone, Copy, Debug)]
enum Field {
    Nothing,
    /// The struct got this one twice.
    Twice(&'static str),
    /// The struct has no such field and refuses it.
    Unknown,
    /// The struct can't do without this one.
    Missing(&'static str),
}

impl Wrong {
    fn new(said: Error, field: Field) -> Self {
        Self(Box::new(Why {
            said: Some(said),
            field,
        }))
    }

    /// The end of a look: there is never a value.
    #[inline(never)]
    fn seen() -> Self {
        Self(Box::new(Why {
            said: None,
            field: Field::Nothing,
        }))
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0.said {
            Some(said) => said.fmt(f),
            None => f.write_str("only the shape was asked for"),
        }
    }
}

impl std::error::Error for Wrong {}

impl de::Error for Wrong {
    fn custom<T: fmt::Display>(why: T) -> Self {
        Self::new(Error::custom(why), Field::Nothing)
    }
    fn invalid_type(found: Unexpected<'_>, wanted: &dyn de::Expected) -> Self {
        Self::new(Error::invalid_type(found, wanted), Field::Nothing)
    }
    fn invalid_value(found: Unexpected<'_>, wanted: &dyn de::Expected) -> Self {
        Self::new(Error::invalid_value(found, wanted), Field::Nothing)
    }
    fn duplicate_field(field: &'static str) -> Self {
        Self::new(Error::duplicate_field(field), Field::Twice(field))
    }
    fn missing_field(field: &'static str) -> Self {
        Self::new(Error::missing_field(field), Field::Missing(field))
    }
    fn unknown_field(field: &str, known: &'static [&'static str]) -> Self {
        Self::new(Error::unknown_field(field, known), Field::Unknown)
    }
}

/// What `json` is, for an error.
fn unexpected(json: &Value) -> Unexpected<'_> {
    match json {
        Value::Null => Unexpected::Unit,
        Value::Bool(v) => Unexpected::Bool(*v),
        Value::Number(v) => match (v.as_u64(), v.as_i64()) {
            (Some(v), _) => Unexpected::Unsigned(v),
            (_, Some(v)) => Unexpected::Signed(v),
            _ => Unexpected::Float(v.as_f64().unwrap_or_default()),
        },
        Value::String(v) => Unexpected::Str(v),
        Value::Array(_) => Unexpected::Seq,
        Value::Object(_) => Unexpected::Map,
    }
}

// ---- What a look finds -----------------------------------------------------

type Names = &'static [&'static str];

/// What is known of one place in a type.
#[doc(hidden)]
pub enum Node {
    New,
    Leaf(Leaf),
    /// A variant with nothing in it.
    Unit,
    Optional(Box<Node>),
    List(Box<Node>),
    Map(Box<Node>),
    Tuple(&'static str, Vec<Node>),
    Struct(Fields),
    /// A type with one part, which is saved as that part. Not the outermost
    /// type.
    Newtype(&'static str, Box<Node>),
    Enum(&'static str, Names, Vec<(&'static str, Node)>),
}

/// A value without parts.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Leaf {
    Bool,
    Integer,
    Unsigned,
    Number,
    String,
    Null,
    Bytes,
    /// Nobody can say what fits.
    Opaque,
    Entity,
    ColorCode,
    CollisionLayer,
}

/// The name serde has for the type of a field that names a collision layer.
const LAYER_TYPE: &str = "CollisionLayer";

/// The fields of a struct.
#[doc(hidden)]
pub struct Fields {
    pub name: &'static str,
    pub list: Vec<(&'static str, Node)>,
    /// The first field not yet compared with the next one: serde lists a
    /// field's old names (`alias`) beside it.
    compared: usize,
    /// Whether the file may hold more (`#[serde(flatten)]`).
    pub open: bool,
    /// Whether it refuses what it doesn't know (`deny_unknown_fields`);
    /// `None` until it was tried.
    pub strict: Option<bool>,
    /// The fields a file must have, found one by one: a run without them
    /// ends at the first one missing.
    pub required: Vec<&'static str>,
    all_required: bool,
    /// Whether the search ended early, at a required field nobody can make
    /// up a value for: the derive's notes have to say the rest.
    pub unsure: bool,
}

impl Node {
    /// Whether every place in it was seen.
    pub fn done(&self) -> bool {
        match self {
            Self::New => false,
            Self::Leaf(_) | Self::Unit => true,
            Self::Optional(inner) | Self::List(inner) | Self::Map(inner) | Self::Newtype(_, inner) => inner.done(),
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
            *self = Self::Leaf(Leaf::Opaque);
        }
    }

    /// Writes down what is here, if nothing is yet.
    fn become_now(&mut self, what: impl FnOnce() -> Self) {
        if matches!(self, Self::New) {
            *self = what();
        }
    }

    /// What is in the option here.
    #[inline(never)]
    fn optional(&mut self) -> Result<&mut Self, Wrong> {
        self.become_now(|| Self::Optional(Box::new(Self::New)));
        match self {
            Self::Optional(inner) => Ok(inner),
            _ => Err(Wrong::seen()),
        }
    }

    /// An item of the list here.
    #[inline(never)]
    fn list(&mut self) -> Result<&mut Self, Wrong> {
        self.become_now(|| Self::List(Box::new(Self::New)));
        match self {
            Self::List(inner) => Ok(inner),
            _ => Err(Wrong::seen()),
        }
    }

    /// A value of the map here.
    #[inline(never)]
    fn map(&mut self) -> Result<&mut Self, Wrong> {
        self.become_now(|| Self::Map(Box::new(Self::New)));
        match self {
            Self::Map(inner) => Ok(inner),
            _ => Err(Wrong::seen()),
        }
    }

    /// After a run in the map here, which `is_struct` if it asked for the
    /// name of a field; `notes` are those of the outermost type.
    #[inline(never)]
    fn map_seen(&mut self, is_struct: bool, notes: Option<&'static TypeNotes>) {
        if !is_struct {
            if let Self::Map(inner) = self {
                inner.settle();
            }
            return;
        }
        *self = notes.map_or(Self::Leaf(Leaf::Opaque), |notes| {
            let own = notes.fields.iter().filter(|f| !f.flatten);
            let names: Vec<_> = own.map(|f| f.name).collect();
            Self::Struct(Fields {
                // The derive says what the names are.
                compared: notes.fields.len(),
                strict: Some(false),
                ..Fields::new(notes.name, &names, true)
            })
        });
    }

    /// The item of the tuple here to look at, and how many are before it.
    #[inline(never)]
    fn item(&mut self, name: &'static str, len: usize) -> Result<(usize, Option<&mut Self>), Wrong> {
        self.become_now(|| Self::Tuple(name, (0..len).map(|_| Self::New).collect()));
        let Self::Tuple(_, items) = self else {
            return Err(Wrong::seen());
        };
        let next = items.iter_mut().enumerate().find(|(_, n)| !n.done());
        next.map(|(before, node)| (before, Some(node))).ok_or_else(Wrong::seen)
    }

    /// The part of the type `name` with one part.
    #[inline(never)]
    fn newtype(&mut self, name: &'static str, inside: &Inside<'_>) -> Result<&mut Self, Wrong> {
        let leaf = match name {
            "Entity" => Some(Leaf::Entity),
            "ColorCode" => Some(Leaf::ColorCode),
            LAYER_TYPE => Some(Leaf::CollisionLayer),
            _ => inside.has(name).then_some(Leaf::Opaque),
        };
        if let Some(leaf) = leaf {
            *self = Self::Leaf(leaf);
            return Err(Wrong::seen());
        }
        // Of the outermost type, whoever asked knows the notes.
        if inside.of.is_some() {
            self.become_now(|| Self::Newtype(name, Box::new(Self::New)));
        }
        Ok(match self {
            Self::Newtype(_, inner) => inner,
            node => node,
        })
    }

    /// The variant of the enum here to look at.
    #[inline(never)]
    fn variant(&mut self, name: &'static str, names: Names) -> Result<(&'static str, Option<&mut Self>), Wrong> {
        self.become_now(|| Self::Enum(name, names, names.iter().map(|v| (*v, Self::New)).collect()));
        let Self::Enum(_, _, variants) = self else {
            return Err(Wrong::seen());
        };
        let next = variants.iter_mut().find(|(_, n)| !n.done());
        next.map(|(variant, node)| (*variant, Some(node)))
            .ok_or_else(Wrong::seen)
    }
}

/// What the next run asks a struct.
enum Question {
    /// Whether it refuses a field it doesn't have.
    Strict,
    /// Whether two names are one field.
    Alias,
    /// Which field it can't do without.
    Required,
    /// What is in this field.
    Field(usize),
}

impl Fields {
    fn new(name: &'static str, names: &[&'static str], open: bool) -> Self {
        Self {
            name,
            list: names.iter().map(|f| (*f, Node::New)).collect(),
            compared: 0,
            open,
            strict: None,
            required: Vec::new(),
            all_required: false,
            unsure: false,
        }
    }

    /// The next question, and the fields to give the struct for it.
    fn question(&self) -> Option<(Question, Vec<&'static str>)> {
        if self.strict.is_none() {
            return Some((Question::Strict, vec!["no field has this name"]));
        }
        if self.compared + 1 < self.list.len() {
            let pair = &self.list[self.compared..self.compared + 2];
            return Some((Question::Alias, pair.iter().map(|f| f.0).collect()));
        }
        if !self.all_required {
            return Some((Question::Required, self.required.clone()));
        }
        let next = self.list.iter().position(|(_, n)| !n.done())?;
        Some((Question::Field(next), vec![self.list[next].0]))
    }
}

/// A run that asks a struct one question.
struct Ask<'a> {
    fields: &'a mut Fields,
    question: Question,
    names: Vec<&'static str>,
    /// Whether the struct asked for the value of the last field.
    asked: Cell<bool>,
}

impl<'a> Ask<'a> {
    #[inline(never)]
    fn of(node: &'a mut Node, name: &'static str, names: Names) -> Result<Self, Wrong> {
        node.become_now(|| Node::Struct(Fields::new(name, names, false)));
        let Node::Struct(fields) = node else {
            return Err(Wrong::seen());
        };
        let (question, names) = fields.question().ok_or_else(Wrong::seen)?;
        Ok(Self {
            fields,
            question,
            names,
            asked: Cell::new(false),
        })
    }

    /// The fields that the struct is given.
    fn entries<'b>(&'b mut self, inside: &'b Inside<'b>) -> Entries<'b> {
        Entries::Pairs(Pairs {
            names: &self.names,
            at: 0,
            last: matches!(self.question, Question::Alias).then_some(&self.asked),
            node: match self.question {
                Question::Field(at) => Some(&mut self.fields.list[at].1),
                _ => None,
            },
            inside,
        })
    }

    /// Takes the answer, which is how the run ended. An error ends this run
    /// as well: it was only for the answer.
    #[inline(never)]
    fn answered(self, end: Option<&Wrong>) -> Result<(), Wrong> {
        let end = end.map(|wrong| wrong.0.field);
        let fields = self.fields;
        match self.question {
            Question::Strict => fields.strict = Some(matches!(end, Some(Field::Unknown))),
            Question::Alias => match end {
                Some(Field::Twice(name)) if !self.asked.get() => {
                    let first = fields.list[fields.compared].0 == name;
                    fields.list.remove(fields.compared + usize::from(first));
                }
                _ => fields.compared += 1,
            },
            Question::Required => match end {
                Some(Field::Missing(name)) if !fields.required.contains(&name) => fields.required.push(name),
                end => {
                    fields.all_required = true;
                    // Without a value it read nothing, so nothing is needed.
                    fields.unsure = end.is_some() && !fields.required.is_empty();
                }
            },
            Question::Field(at) => {
                fields.list[at].1.settle();
                return Ok(());
            }
        }
        Err(Wrong::seen())
    }
}

/// The types around a place, for one that holds itself.
#[derive(Default)]
struct Inside<'a> {
    of: Option<(&'static str, &'a Inside<'a>)>,
    depth: usize,
}

/// How deep plain values nest, for a type that holds itself.
const DEEP: usize = 32;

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

/// A place that has no data: what is asked for is written to `node`, or a
/// plain value is given if there is none.
struct Look<'a> {
    node: Option<&'a mut Node>,
    inside: &'a Inside<'a>,
    /// The notes of the type read here, if it is the outermost.
    notes: Option<&'static TypeNotes>,
}

impl<'a> Look<'a> {
    /// Ends the run at a value without parts; `Ok` if a plain one is wanted.
    #[inline(never)]
    fn leaf(self, leaf: Leaf) -> Result<(), Wrong> {
        let Some(node) = self.node else { return Ok(()) };
        *node = Node::Leaf(leaf);
        Err(Wrong::seen())
    }

    /// Looks into the fields of a struct, or of an enum's variant.
    fn fields<'de, V: Visitor<'de>>(
        node: &mut Node,
        inside: &Inside<'_>,
        visitor: V,
        (name, names): (&'static str, Names),
    ) -> Result<V::Value, Wrong> {
        let mut ask = Ask::of(node, name, names)?;
        let result = visitor.visit_map(&mut ask.entries(inside));
        ask.answered(result.as_ref().err())?;
        result
    }

    fn items<'de, V: Visitor<'de>>(self, name: &'static str, len: usize, visitor: V) -> Result<V::Value, Wrong> {
        let (before, mut place) = match self.node {
            Some(node) => node.item(name, len)?,
            None => (len, None),
        };
        let result = visitor.visit_seq(&mut Items::Look {
            before,
            node: place.as_deref_mut(),
            inside: self.inside,
        });
        settle(place);
        result
    }

    /// Plain values for all `names`.
    fn plain<'de, V: Visitor<'de>>(names: Names, inside: &Inside<'_>, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_map(&mut Entries::Pairs(Pairs {
            names,
            at: 0,
            last: None,
            node: None,
            inside,
        }))
    }

    fn option<'de, V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        let Some(node) = self.node else {
            return visitor.visit_none();
        };
        let inner = node.optional()?;
        let result = visitor.visit_some(Reader::place(Some(&mut *inner), self.inside));
        inner.settle();
        result
    }

    fn newtype<'de, V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Wrong> {
        if name == "Color" {
            // It also reads text, and is saved as its four parts.
            return self.of_struct(name, &["r", "g", "b", "a"], visitor);
        }
        let inside = self.inside.enter(name);
        let mut place = match self.node {
            Some(node) => Some(node.newtype(name, self.inside)?),
            None => None,
        };
        let result = visitor.visit_newtype_struct(Reader::place(place.as_deref_mut(), &inside));
        settle(place);
        result
    }

    fn seq<'de, V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        let mut place = match self.node {
            Some(node) => Some(node.list()?),
            None => None,
        };
        let result = visitor.visit_seq(&mut Items::Look {
            before: 0,
            node: place.as_deref_mut(),
            inside: self.inside,
        });
        settle(place);
        result
    }

    fn map<'de, V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        let Some(node) = self.node else {
            return Self::plain(&[], self.inside, visitor);
        };
        // A struct with `#[serde(flatten)]` reads itself as a map; the names
        // of its own fields are in the notes its derive made.
        if let (Node::Struct(_), Some(_)) = (&*node, self.notes) {
            return Self::fields(node, self.inside, visitor, ("", &[]));
        }
        let is_struct = Cell::new(false);
        let result = visitor.visit_map(&mut Entries::One {
            key: Some(&is_struct),
            value: node.map()?,
            inside: self.inside,
        });
        node.map_seen(is_struct.get(), self.notes);
        result
    }

    fn of_struct<'de, V: Visitor<'de>>(
        mut self,
        name: &'static str,
        fields: Names,
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        let inside = self.enter(name)?;
        match self.node {
            None => Self::plain(fields, &inside, visitor),
            Some(node) => Self::fields(node, &inside, visitor, (name, fields)),
        }
    }

    fn of_enum<'de, V: Visitor<'de>>(
        mut self,
        name: &'static str,
        variants: Names,
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        let inside = self.enter(name)?;
        let (variant, mut place) = match self.node {
            Some(node) => node.variant(name, variants)?,
            None => (*variants.first().ok_or_else(Wrong::seen)?, None),
        };
        let result = visitor.visit_enum(Variant {
            name: variant,
            held: Held::Look(Look {
                node: place.as_deref_mut(),
                inside: &inside,
                notes: None,
            }),
        });
        settle(place);
        result
    }

    /// Goes into the struct or enum `name`, unless it is inside itself.
    #[inline(never)]
    fn enter(&mut self, name: &'static str) -> Result<Inside<'a>, Wrong> {
        let inside = self.inside.enter(name);
        match &mut self.node {
            None if inside.depth > DEEP => Err(Wrong::seen()),
            Some(node) if matches!(node, Node::New) && self.inside.has(name) => {
                **node = Node::Leaf(Leaf::Opaque);
                Err(Wrong::seen())
            }
            _ => Ok(inside),
        }
    }
}

#[inline(never)]
fn settle(place: Option<&mut Node>) {
    if let Some(node) = place {
        node.settle();
    }
}

// ---- The deserializer ------------------------------------------------------

/// Reads a value, or looks at what is asked for where there is none.
enum Reader<'a> {
    Json(&'a Value),
    Look(Look<'a>),
}

impl<'a> Reader<'a> {
    /// A place without data inside others.
    fn place(node: Option<&'a mut Node>, inside: &'a Inside<'a>) -> Self {
        Self::Look(Look {
            node,
            inside,
            notes: None,
        })
    }
}

/// `json` is not what `wanted` reads.
#[inline(never)]
fn misfit(json: &Value, wanted: &dyn de::Expected) -> Wrong {
    match special(json) {
        Some(special) => Wrong::invalid_type(Unexpected::Float(special.wide()), wanted),
        None => Wrong::invalid_type(unexpected(json), wanted),
    }
}

fn read_list<'de, V: Visitor<'de>>(list: &[Value], visitor: V) -> Result<V::Value, Wrong> {
    let mut items = Items::Json(list.iter());
    let out = visitor.visit_seq(&mut items)?;
    items.at_end(list.len())?;
    Ok(out)
}

fn read_map<'de, V: Visitor<'de>>(map: &serde_json::Map<String, Value>, visitor: V) -> Result<V::Value, Wrong> {
    let mut entries = Entries::Json(map.iter(), &Value::Null);
    let out = visitor.visit_map(&mut entries)?;
    entries.at_end(map.len())?;
    Ok(out)
}

/// A number for a visitor that takes any.
fn read_number<'de, V: Visitor<'de>>(json: &Value, visitor: V) -> Result<V::Value, Wrong> {
    match unexpected(json) {
        Unexpected::Unsigned(v) => visitor.visit_u64(v),
        Unexpected::Signed(v) => visitor.visit_i64(v),
        Unexpected::Float(v) => visitor.visit_f64(v),
        _ => match special(json) {
            Some(Special::F32(v)) => visitor.visit_f32(v),
            Some(Special::F64(v)) => visitor.visit_f64(v),
            None => Err(misfit(json, &visitor)),
        },
    }
}

/// How a type is read from JSON that takes only some kinds of values.
macro_rules! kinds {
    ($($name:ident($($kind:ident($value:ident) => $read:expr),*);)*) => {
        $(fn $name<'de, V: Visitor<'de>>(json: &Value, visitor: V) -> Result<V::Value, Wrong> {
            match json {
                $(Value::$kind($value) => $read(visitor),)*
                other => Err(misfit(other, &visitor)),
            }
        })*
    };
}

kinds! {
    read_bool(Bool(v) => |visitor: V| visitor.visit_bool(*v));
    read_text(String(v) => |visitor: V| visitor.visit_str(v));
    read_bytes(String(v) => |visitor: V| visitor.visit_str(v), Array(v) => |visitor: V| read_list(v, visitor));
    read_items(Array(v) => |visitor: V| read_list(v, visitor));
    read_entries(Object(v) => |visitor: V| read_map(v, visitor));
    read_struct(Object(v) => |visitor: V| read_map(v, visitor), Array(v) => |visitor: V| read_list(v, visitor));
}

fn read_nothing<'de, V: Visitor<'de>>(json: &Value, visitor: V) -> Result<V::Value, Wrong> {
    match json {
        Value::Null => visitor.visit_unit(),
        other => Err(misfit(other, &visitor)),
    }
}

/// For a type that takes what is there.
fn read_any<'de, V: Visitor<'de>>(json: &Value, visitor: V) -> Result<V::Value, Wrong> {
    match json {
        Value::Null => visitor.visit_unit(),
        Value::Bool(v) => visitor.visit_bool(*v),
        Value::Number(_) => read_number(json, visitor),
        Value::String(v) => visitor.visit_str(v),
        Value::Array(list) => read_list(list, visitor),
        Value::Object(_) if special(json).is_some() => read_number(json, visitor),
        Value::Object(map) => read_map(map, visitor),
    }
}

macro_rules! leaves {
    ($($method:ident => $read:ident, $leaf:ident, $visit:ident($($value:expr)?);)*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
            match self {
                Self::Json(json) => $read(json, visitor),
                Self::Look(look) => {
                    look.leaf(Leaf::$leaf)?;
                    visitor.$visit($($value)?)
                }
            }
        })*
    };
}

macro_rules! parts {
    ($($method:ident($($name:ident: $ty:ty),*) => $read:ident, $look:ident($($arg:expr),*);)*) => {
        $(fn $method<V: Visitor<'de>>(self, $($name: $ty,)* visitor: V) -> Result<V::Value, Wrong> {
            match self {
                Self::Json(json) => $read(json, visitor),
                Self::Look(look) => look.$look($($arg,)* visitor),
            }
        })*
    };
}

impl<'de> Deserializer<'de> for Reader<'_> {
    type Error = Wrong;

    leaves! {
        // The type wants to see the data first (an untagged enum, a value of
        // any kind): nobody can say what fits.
        deserialize_any => read_any, Opaque, visit_unit();
        deserialize_bool => read_bool, Bool, visit_bool(false);
        deserialize_i8 => read_number, Integer, visit_i8(0);
        deserialize_i16 => read_number, Integer, visit_i16(0);
        deserialize_i32 => read_number, Integer, visit_i32(0);
        deserialize_i64 => read_number, Integer, visit_i64(0);
        deserialize_i128 => read_number, Integer, visit_i128(0);
        deserialize_u8 => read_number, Unsigned, visit_u8(0);
        deserialize_u16 => read_number, Unsigned, visit_u16(0);
        deserialize_u32 => read_number, Unsigned, visit_u32(0);
        deserialize_u64 => read_number, Unsigned, visit_u64(0);
        deserialize_u128 => read_number, Unsigned, visit_u128(0);
        deserialize_f64 => read_number, Number, visit_f64(0.0);
        deserialize_char => read_text, String, visit_char('a');
        deserialize_str => read_text, String, visit_str("");
        deserialize_string => read_text, String, visit_str("");
        deserialize_bytes => read_bytes, Bytes, visit_bytes(&[]);
        deserialize_byte_buf => read_bytes, Bytes, visit_bytes(&[]);
        deserialize_unit => read_nothing, Null, visit_unit();
    }

    parts! {
        deserialize_seq() => read_items, seq();
        deserialize_tuple(len: usize) => read_items, items("", len);
        deserialize_tuple_struct(name: &'static str, len: usize) => read_items, items(name, len);
        deserialize_map() => read_entries, map();
        deserialize_struct(name: &'static str, fields: Names) => read_struct, of_struct(name, fields);
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json(json) => match special(json) {
                Some(v) => visitor.visit_f32(v.narrow()),
                None => read_number(json, visitor),
            },
            Self::Look(look) => {
                look.leaf(Leaf::Number)?;
                visitor.visit_f32(0.0)
            }
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Wrong> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json(Value::Null) => visitor.visit_none(),
            Self::Json(_) => visitor.visit_some(self),
            Self::Look(look) => look.option(visitor),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json(_) => visitor.visit_newtype_struct(self),
            Self::Look(look) => look.newtype(name, visitor),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: Names,
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        let (name, held) = match self {
            Self::Json(Value::String(name)) => (name, None),
            Self::Json(Value::Object(map)) => match map.iter().next() {
                Some((name, value)) if map.len() == 1 => (name, Some(value)),
                _ => return Err(Wrong::invalid_value(Unexpected::Map, &"map with a single key")),
            },
            Self::Json(other) => return Err(Wrong::invalid_type(unexpected(other), &"string or map")),
            Self::Look(look) => return look.of_enum(name, variants, visitor),
        };
        visitor.visit_enum(Variant {
            name,
            held: Held::Json(held),
        })
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.deserialize_str(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        if let Self::Look(look) = self {
            look.leaf(Leaf::Opaque)?;
        }
        visitor.visit_unit()
    }
}

/// The items of a list.
enum Items<'a> {
    Json(std::slice::Iter<'a, Value>),
    /// `before` plain values, then the one that `node` is for.
    Look {
        before: usize,
        node: Option<&'a mut Node>,
        inside: &'a Inside<'a>,
    },
}

impl Items<'_> {
    #[inline(never)]
    fn next(&mut self) -> Option<Reader<'_>> {
        match self {
            Self::Json(items) => items.next().map(Reader::Json),
            Self::Look { before, inside, .. } if *before > 0 => {
                *before -= 1;
                Some(Reader::place(None, inside))
            }
            Self::Look { node, inside, .. } => node.take().map(|node| Reader::place(Some(node), inside)),
        }
    }

    /// Fails if the type left some of the `all` items.
    #[inline(never)]
    fn at_end(&self, all: usize) -> Result<(), Wrong> {
        match self.size_hint() {
            Some(0) => Ok(()),
            _ => Err(Wrong::invalid_length(all, &"fewer elements in array")),
        }
    }
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = Wrong;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Wrong> {
        match self.next() {
            Some(item) => seed.deserialize(item).map(Some),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(match self {
            Self::Json(items) => items.len(),
            Self::Look { before, node, .. } => *before + usize::from(node.is_some()),
        })
    }
}

/// The entries of a map or the fields of a struct.
enum Entries<'a> {
    /// What is left, and the value of the key that was read last.
    Json(serde_json::map::Iter<'a>, &'a Value),
    Pairs(Pairs<'a>),
    /// One entry with a plain key.
    One {
        /// Set if what is read as the key is the name of a struct's field.
        key: Option<&'a Cell<bool>>,
        value: &'a mut Node,
        inside: &'a Inside<'a>,
    },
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

impl Entries<'_> {
    #[inline(never)]
    fn key(&mut self) -> Option<Key<'_>> {
        match self {
            Self::Json(rest, value) => rest.next().map(|(key, of)| {
                *value = of;
                Key::Json(key)
            }),
            Self::Pairs(pairs) => {
                let name = pairs.names.get(pairs.at);
                pairs.at += 1;
                name.map(|name| Key::Json(name))
            }
            Self::One { key, .. } => key.take().map(Key::Look),
        }
    }

    /// The value of the key that was read last.
    #[inline(never)]
    fn value(&mut self) -> Result<Reader<'_>, Wrong> {
        Ok(match self {
            Self::Json(_, value) => Reader::Json(value),
            Self::Pairs(pairs) => {
                if let Some(asked) = pairs.last
                    && pairs.at == pairs.names.len()
                {
                    asked.set(true);
                    return Err(Wrong::seen());
                }
                Reader::place(pairs.node.as_deref_mut(), pairs.inside)
            }
            Self::One { value, inside, .. } => Reader::place(Some(value), inside),
        })
    }

    /// Fails if the type left some of the `all` entries.
    #[inline(never)]
    fn at_end(&self, all: usize) -> Result<(), Wrong> {
        match self.size_hint() {
            Some(0) => Ok(()),
            _ => Err(Wrong::invalid_length(all, &"fewer elements in map")),
        }
    }
}

impl<'de> MapAccess<'de> for Entries<'_> {
    type Error = Wrong;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Wrong> {
        match self.key() {
            Some(key) => seed.deserialize(key).map(Some),
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Wrong> {
        seed.deserialize(self.value()?)
    }

    fn size_hint(&self) -> Option<usize> {
        match self {
            Self::Json(rest, _) => Some(rest.len()),
            _ => None,
        }
    }
}

/// The key of an entry: text, or a number, a bool or an enum written as text.
enum Key<'a> {
    Json(&'a str),
    /// Any key; the flag is set if a struct asks for the name of a field.
    Look(&'a Cell<bool>),
}

impl<'a> Key<'a> {
    fn text(&self) -> &'a str {
        match self {
            Self::Json(text) => text,
            Self::Look(_) => "",
        }
    }

    #[inline(never)]
    fn number(&self) -> Result<Value, Wrong> {
        let Self::Json(text) = self else {
            return Ok(Value::from(0));
        };
        let number = serde_json::from_str(text).ok().filter(Value::is_number);
        number.ok_or_else(|| Wrong::invalid_value(Unexpected::Str(text), &"a number as the key"))
    }
}

macro_rules! number_keys {
    ($($name:ident)*) => {
        $(fn $name<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
            read_number(&self.number()?, visitor)
        })*
    };
}

impl<'de> Deserializer<'de> for Key<'_> {
    type Error = Wrong;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_str(self.text())
    }

    number_keys! {
        deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_u128
        deserialize_f32 deserialize_f64
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        if let Self::Look(asked) = self {
            asked.set(true);
            return Err(Wrong::seen());
        }
        visitor.visit_str(self.text())
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json("true") => visitor.visit_bool(true),
            Self::Json("false") | Self::Look(_) => visitor.visit_bool(false),
            Self::Json(other) => visitor.visit_str(other),
        }
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json(text) => visitor.visit_str(text),
            Self::Look(_) => visitor.visit_char('a'),
        }
    }

    /// A key is always there.
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: Names,
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        let name = match self {
            Self::Json(name) => name,
            Self::Look(_) => variants.first().ok_or_else(Wrong::seen)?,
        };
        visitor.visit_enum(Variant {
            name,
            held: Held::Json(None),
        })
    }

    forward_to_deserialize_any! {
        str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct ignored_any
    }
}

/// A variant of an enum by name.
struct Variant<'a> {
    name: &'a str,
    held: Held<'a>,
}

/// What a variant holds.
enum Held<'a> {
    /// `None` if it was written as its name alone.
    Json(Option<&'a Value>),
    Look(Look<'a>),
}

impl<'de, 'a> EnumAccess<'de> for Variant<'a> {
    type Error = Wrong;
    type Variant = Held<'a>;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Held<'a>), Wrong> {
        Ok((seed.deserialize(Key::Json(self.name))?, self.held))
    }
}

/// What a variant holds that `holds` something.
fn held<'a>(value: Option<&'a Value>, holds: &'static str) -> Result<&'a Value, Wrong> {
    value.ok_or_else(|| Wrong::invalid_type(Unexpected::UnitVariant, &holds))
}

impl<'de> VariantAccess<'de> for Held<'_> {
    type Error = Wrong;

    fn unit_variant(self) -> Result<(), Wrong> {
        match self {
            Self::Json(value) => value.map_or(Ok(()), |value| <()>::deserialize(Reader::Json(value))),
            Self::Look(Look { node: None, .. }) => Ok(()),
            Self::Look(Look { node: Some(node), .. }) => {
                *node = Node::Unit;
                Err(Wrong::seen())
            }
        }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Wrong> {
        seed.deserialize(match self {
            Self::Json(value) => Reader::Json(held(value, "newtype variant")?),
            Self::Look(look) => Reader::Look(look),
        })
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json(value) => match held(value, "tuple variant")? {
                Value::Array(list) => read_list(list, visitor),
                other => Err(Wrong::invalid_type(unexpected(other), &"tuple variant")),
            },
            Self::Look(look) => look.items("", len, visitor),
        }
    }

    fn struct_variant<V: Visitor<'de>>(self, fields: Names, visitor: V) -> Result<V::Value, Wrong> {
        match self {
            Self::Json(value) => match held(value, "struct variant")? {
                Value::Object(map) => read_map(map, visitor),
                other => Err(Wrong::invalid_type(unexpected(other), &"struct variant")),
            },
            Self::Look(Look {
                node: Some(node),
                inside,
                ..
            }) => Look::fields(node, inside, visitor, ("", fields)),
            Self::Look(look) => Look::plain(fields, look.inside, visitor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::floats::{from_json, to_json};
    use serde_json::json;
    use std::collections::{BTreeMap, HashMap};

    #[derive(Deserialize, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    enum Which {
        One,
        Held(u8),
        Pair(i32, String),
        Named { at: Option<i64>, name: String },
    }

    #[derive(Deserialize, Debug)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code, reason = "compared as text")]
    struct Plain {
        a: u8,
        #[serde(default)]
        b: Option<Vec<f32>>,
        #[serde(default)]
        c: (bool, char),
    }

    #[derive(Deserialize, Debug)]
    #[allow(dead_code, reason = "compared as text")]
    struct Flat {
        #[serde(flatten)]
        plain: Loose,
        #[serde(flatten)]
        rest: BTreeMap<String, Value>,
    }

    #[derive(Deserialize, Debug)]
    #[allow(dead_code, reason = "compared as text")]
    struct Loose {
        a: Option<f64>,
    }

    #[derive(Deserialize, Debug)]
    #[serde(untagged)]
    #[allow(dead_code, reason = "compared as text")]
    enum Either {
        Number(f64),
        Text(String),
        Which(Which),
        Many(Vec<Either>),
    }

    #[derive(Deserialize, Debug)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    #[allow(dead_code, reason = "compared as text")]
    enum Tagged {
        Ball { size: f32 },
        Box(Loose),
    }

    #[derive(Deserialize, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    struct Id(u32);

    fn same<T: DeserializeOwned + std::fmt::Debug>(values: &[Value]) {
        for json in values {
            let ours = format!("{:?}", read::<T>(json).map_err(|e| e.to_string()));
            let theirs = format!("{:?}", T::deserialize(json).map_err(|e| e.to_string()));
            assert_eq!(ours, theirs, "{} from {json}", std::any::type_name::<T>());
        }
    }

    /// What fits, what doesn't and what is said about it.
    #[test]
    fn json_is_read_as_serde_json_reads_it() {
        let values = [
            json!(null),
            json!(true),
            json!(0),
            json!(7),
            json!(-7),
            json!(300),
            json!(u64::MAX),
            json!(1.5),
            json!("x"),
            json!("One"),
            json!("Held"),
            json!(""),
            json!([]),
            json!([1, 2]),
            json!([true, "x"]),
            json!([1, "two", [3]]),
            json!([1, "two"]),
            json!({}),
            json!({ "a": 1 }),
            json!({ "a": 1, "b": [1, 2.5], "c": [true, "x"] }),
            json!({ "a": 1, "b": null }),
            json!({ "a": 1, "b": ["x"] }),
            json!({ "a": 1, "z": 1 }),
            json!({ "a": -1 }),
            json!({ "a": 1, "c": [true] }),
            json!({ "a": 1, "c": [true, "x", 3] }),
            json!({ "One": null }),
            json!({ "One": 1 }),
            json!({ "Held": 3 }),
            json!({ "Held": 300 }),
            json!({ "Pair": [1, "x"] }),
            json!({ "Pair": [1] }),
            json!({ "Pair": [1, "x", 2] }),
            json!({ "Pair": 1 }),
            json!({ "Named": { "at": 4, "name": "n" } }),
            json!({ "Named": { "at": 4 } }),
            json!({ "Named": 1 }),
            json!({ "Named": 1, "One": 2 }),
            json!({ "None": 1 }),
            json!({ "1": "a", "20": "b" }),
            json!({ "true": "a" }),
            json!({ "kind": "ball", "size": 2 }),
            json!({ "kind": "box", "a": 2 }),
            json!({ "kind": "cone" }),
            json!({ "size": 2 }),
        ];
        same::<Which>(&values);
        same::<Plain>(&values);
        same::<Flat>(&values);
        same::<Either>(&values);
        same::<Tagged>(&values);
        same::<Id>(&values);
        same::<Value>(&values);
        same::<()>(&values);
        same::<bool>(&values);
        same::<i8>(&values);
        same::<u64>(&values);
        same::<f32>(&values);
        same::<f64>(&values);
        same::<char>(&values);
        same::<String>(&values);
        same::<Option<u8>>(&values);
        same::<[u8; 2]>(&values);
        same::<(i32, String)>(&values);
        same::<Vec<Value>>(&values);
        same::<BTreeMap<String, Value>>(&values);
        same::<HashMap<bool, String>>(&values);
        // The keys: a number, a type around one, an enum.
        let keyed = [json!({ "1": "a", "20": "b" }), json!({ "One": "c" })];
        same::<BTreeMap<u32, String>>(&keyed[..1]);
        same::<BTreeMap<Id, String>>(&keyed[..1]);
        same::<BTreeMap<i64, String>>(&keyed[..1]);
        same::<BTreeMap<Which, String>>(&keyed[1..]);
        assert!(from_json::<BTreeMap<u32, String>>(json!({ "x": "a" })).is_err());
    }

    #[test]
    fn floats_json_has_no_word_for_come_back_anywhere() {
        let odd = f32::from_bits(0xffc0_0001);
        let of = [1.5, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, odd];
        let back: Vec<f32> = from_json(to_json(&of).unwrap()).unwrap();
        assert_eq!(
            of.map(f32::to_bits),
            back.iter().map(|v| v.to_bits()).collect::<Vec<_>>()[..]
        );
        let json = json!({ "a": { "$float": "-inf" }, "b": [{ "$float": "inf" }] });
        let flat: Flat = from_json(json).unwrap();
        assert_eq!(flat.plain.a, Some(f64::NEG_INFINITY));
        assert!(matches!(from_json(json!({ "$float": "inf" })), Ok(Either::Number(v)) if v == f64::INFINITY));
    }
}
