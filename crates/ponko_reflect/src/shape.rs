//! The shape a type has in files, asked of the type itself: its
//! `Deserialize` runs against a deserializer that has no data and writes
//! down what is asked for. So a field's name, a skipped field and the
//! variants of an enum come from the same code that reads a saved file.
//!
//! One run looks at one place in the type and stops there with an error;
//! runs repeat until every place was seen. A place before the one looked at
//! (the first number of a pair, the key of a map) gets a plain value. The runs
//! are in `ponko_base::reading`, with the reader of the files themselves.

use std::any::type_name;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use ponko_base::notes::{FieldNote, TypeNotes};
use ponko_base::reading::{self, Fields, Leaf, Node};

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

/// The shape of `T`, with the notes on it and on the types inside it.
#[doc(hidden)]
pub fn shape_of<T: DeserializeOwned>() -> ValueSchema {
    let notes = notes_of_type(type_name::<T>());
    let mut root = Node::New;
    for _ in 0..RUNS {
        if root.done() {
            break;
        }
        reading::look::<T>(&mut root, notes);
    }
    node_schema(root, notes)
}

/// The notes of a type with one part that is saved as that part.
fn notes_of_newtype(name: &'static str) -> Option<&'static TypeNotes> {
    notes_of_shape(name, &[""])
}

/// Without the types around it that nothing is said about.
fn unwrapped(mut node: Node) -> Node {
    loop {
        match node {
            Node::Newtype(name, inner) if notes_of_newtype(name).is_none() => node = *inner,
            node => return node,
        }
    }
}

fn node_schema(node: Node, notes: Option<&'static TypeNotes>) -> ValueSchema {
    match node {
        Node::New => ValueSchema::Opaque,
        Node::Leaf(leaf) => match leaf {
            Leaf::Bool => ValueSchema::Bool,
            Leaf::Integer => ValueSchema::Integer,
            Leaf::Unsigned => ValueSchema::Unsigned,
            Leaf::Number => ValueSchema::Number,
            Leaf::String => ValueSchema::String,
            Leaf::Null => ValueSchema::Null,
            Leaf::Bytes => ValueSchema::array(ValueSchema::Unsigned),
            Leaf::Opaque => ValueSchema::Opaque,
            Leaf::Entity => ValueSchema::Entity,
            Leaf::ColorCode => ValueSchema::ColorCode,
            Leaf::CollisionLayer => ValueSchema::CollisionLayer,
        },
        Node::Unit => ValueSchema::Null,
        Node::Optional(inner) => ValueSchema::optional(node_schema(*inner, None)),
        Node::List(inner) => ValueSchema::array(node_schema(*inner, None)),
        Node::Map(inner) => ValueSchema::map(node_schema(*inner, None)),
        Node::Newtype(name, inner) => match notes_of_newtype(name) {
            Some(own) => node_schema(*inner, None).with(notes::whole(own)),
            None => node_schema(*inner, notes),
        },
        Node::Tuple(name, items) => {
            let items: Vec<_> = items.into_iter().map(|n| node_schema(n, None)).collect();
            let numbers = items.iter().all(|i| *i == ValueSchema::Number);
            match (name, items.len()) {
                ("Vec2", 2) if numbers => ValueSchema::Vec2,
                ("Vec3" | "Vec3A", 3) if numbers => ValueSchema::Vec3,
                _ => ValueSchema::Tuple(items),
            }
        }
        Node::Struct(f) => struct_schema(f, notes),
        Node::Enum(name, names, variants) => {
            let notes = notes.or_else(|| notes_of_shape(name, names));
            enum_schema(variants, notes)
        }
    }
}

fn struct_schema(of: Fields, notes: Option<&'static TypeNotes>) -> ValueSchema {
    let names: Vec<_> = of.list.iter().map(|(n, _)| *n).collect();
    if of.name == "Color" && names == ["r", "g", "b", "a"] {
        return ValueSchema::Color;
    }
    // A type that reads itself through another one (`Brain`) is what it
    // says, with the fields of the other.
    let saved = notes_of_shape(of.name, &names);
    let help = notes.and_then(notes::help);
    let whole = FieldNotes {
        help: help.or_else(|| saved.and_then(notes::help)),
        open: of.open,
        ..FieldNotes::default()
    };
    object(of, saved.or(notes).map_or(&[], |n| n.fields)).with(whole)
}

/// An object of the fields, each with its note.
fn object(of: Fields, notes: &'static [FieldNote]) -> ValueSchema {
    let (required, unsure) = (of.required, of.unsure);
    let fields = of.list.into_iter().filter_map(|(name, node)| {
        let note = notes.iter().find(|n| n.name == name);
        if note.is_some_and(|n| n.not_saved) {
            return None;
        }
        let notes = FieldNotes {
            optional: !required.contains(&name) && !(unsure && note.is_some_and(|n| !n.optional)),
            ..note.map(notes::field).unwrap_or_default()
        };
        Some((name, node_schema(node, None).with(notes)))
    });
    if of.strict == Some(true) {
        ValueSchema::strict_object(fields)
    } else {
        ValueSchema::object(fields)
    }
}

fn enum_schema(variants: Vec<(&'static str, Node)>, notes: Option<&'static TypeNotes>) -> ValueSchema {
    let note = |name: &str| notes.and_then(|n| n.variants.iter().find(|v| v.name == name));
    let (mut plain, mut helps, mut options) = (Vec::new(), Vec::new(), Vec::new());
    for (name, node) in variants {
        let node = unwrapped(node);
        let help = note(name).map_or("", |v| v.help);
        if matches!(node, Node::Unit) {
            plain.push(name);
            helps.push(help.to_string());
            continue;
        }
        let shape = match node {
            Node::Struct(f) => object(f, note(name).map_or(&[], |v| v.fields)),
            node => node_schema(node, None),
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
