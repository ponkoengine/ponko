//! What the derives write down of a type for tools: its help, where it is in
//! the code, and the `#[field(..)]` of each field.

use serde::Serialize;
use serde_json::Value;

use crate::schema::FieldNotes;

/// The notes of one type, made by `#[derive(Component)]` or
/// `#[derive(Describe)]`.
#[doc(hidden)]
pub struct TypeNotes {
    /// With its path; empty for a generic type.
    pub type_name: fn() -> &'static str,
    /// What serde calls it.
    pub name: &'static str,
    pub help: &'static str,
    /// The package it is in, its file there and the line.
    pub package: &'static str,
    pub file: &'static str,
    pub line: u32,
    /// The type's `Default` as JSON.
    pub default: fn() -> Option<Value>,
    /// The fields of a struct, in order.
    pub fields: &'static [FieldNote],
    /// The variants of an enum, in order.
    pub variants: &'static [VariantNote],
}

#[doc(hidden)]
#[derive(PartialEq)]
pub struct VariantNote {
    pub name: &'static str,
    pub help: &'static str,
    pub fields: &'static [FieldNote],
}

#[doc(hidden)]
#[derive(PartialEq)]
pub struct FieldNote {
    /// As it is saved; empty for the one part of a `struct Speed(f32)`.
    pub name: &'static str,
    pub help: &'static str,
    pub range: Option<(f64, f64)>,
    pub limit: Option<(f64, f64)>,
    pub unit: &'static str,
    pub angle: bool,
    pub asset: &'static str,
    pub handle: &'static str,
    pub layers: bool,
    pub read_only: bool,
    /// It has a `#[serde(default)]` of its own.
    pub optional: bool,
    pub not_saved: bool,
    pub flatten: bool,
}

impl FieldNote {
    /// Nothing but a name: the derives fill in what there is.
    pub const NONE: Self = Self {
        name: "",
        help: "",
        range: None,
        limit: None,
        unit: "",
        angle: false,
        asset: "",
        handle: "",
        layers: false,
        read_only: false,
        optional: false,
        not_saved: false,
        flatten: false,
    };

    pub(super) fn owned(&self) -> FieldNotes {
        FieldNotes {
            help: text(self.help),
            range: self.range,
            limit: self.limit,
            unit: text(self.unit),
            angle: self.angle,
            asset: text(self.asset),
            handle: text(self.handle),
            layers: self.layers,
            read_only: self.read_only,
            ..FieldNotes::default()
        }
    }
}

impl TypeNotes {
    /// What is said of the one part of a `struct Speed(f32)`: it is saved
    /// as that part, so this is about the whole.
    pub(super) fn whole(&self) -> FieldNotes {
        let part = self.fields.iter().find(|f| f.name.is_empty());
        let notes = part.map(FieldNote::owned).unwrap_or_default();
        FieldNotes {
            help: self.help().or(notes.help),
            ..notes
        }
    }

    pub(super) fn help(&self) -> Option<String> {
        text(self.help)
    }

    /// Where the type is in the code, as the schema file says it.
    pub(super) fn source(&self) -> Value {
        let mut source = serde_json::json!({ "package": self.package });
        // Not in release builds: a shipped game doesn't name its files.
        if !self.file.is_empty() {
            source["file"] = self.file.into();
            source["line"] = self.line.into();
        }
        source
    }
}

fn text(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

::inventory::collect!(TypeNotes);

/// The notes of the type with this path.
pub(super) fn notes_of_type(type_name: &str) -> Option<&'static TypeNotes> {
    ::inventory::iter::<TypeNotes>
        .into_iter()
        .find(|n| (n.type_name)() == type_name)
}

/// The notes of the type that serde calls `name` and that has these fields
/// or variants: how a type inside another one is known. `None` if two
/// types would do and don't say the same.
pub(super) fn notes_of_shape(name: &str, parts: &[&str]) -> Option<&'static TypeNotes> {
    let same = |n: &&TypeNotes| {
        n.name == name
            && if n.variants.is_empty() {
                let saved = n.fields.iter().filter(|f| !f.flatten);
                saved.map(|f| f.name).eq(parts.iter().copied())
            } else {
                // Serde lists a variant's old names too.
                n.variants.iter().all(|v| parts.contains(&v.name))
            }
    };
    let mut found = ::inventory::iter::<TypeNotes>.into_iter().filter(same);
    let first = found.next()?;
    let one = found.all(|n| (n.help, n.fields, n.variants) == (first.help, first.fields, first.variants));
    one.then_some(first)
}

/// How a derive learns whether a type has a `Default` that can be written:
/// `(&&DefaultOf::<T>::NEW).json()`, as `Probe` does for serde.
#[doc(hidden)]
pub struct DefaultOf<T>(std::marker::PhantomData<fn() -> T>);

impl<T> DefaultOf<T> {
    pub const NEW: Self = Self(std::marker::PhantomData);
}

#[doc(hidden)]
pub trait HasDefault {
    fn json(&self) -> Option<Value>;
}

impl<T: Default + Serialize> HasDefault for &DefaultOf<T> {
    fn json(&self) -> Option<Value> {
        super::to_json(&T::default()).ok()
    }
}

#[doc(hidden)]
pub trait NoDefault {
    fn json(&self) -> Option<Value>;
}

impl<T> NoDefault for DefaultOf<T> {
    fn json(&self) -> Option<Value> {
        None
    }
}
