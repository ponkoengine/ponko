//! What the derives write down of a type for tools: its help, where it is in
//! the code, and the `#[field(..)]` of each field. The list is here and not in
//! `ponko`, so that the types of every crate below the engine are on it too;
//! the engine reads it. Not part of the API.

use serde::Serialize;
use serde_json::Value;

pub use inventory::submit;

/// The notes of one type, made by `#[derive(Component)]` or
/// `#[derive(Describe)]`.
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

#[derive(PartialEq)]
pub struct VariantNote {
    pub name: &'static str,
    pub help: &'static str,
    pub fields: &'static [FieldNote],
}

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
}

inventory::collect!(TypeNotes);

/// How a derive learns whether a type has a `Default` that can be written:
/// `(&&DefaultOf::<T>::NEW).json()`, as `Probe` does for serde.
pub struct DefaultOf<T>(std::marker::PhantomData<fn() -> T>);

impl<T> DefaultOf<T> {
    pub const NEW: Self = Self(std::marker::PhantomData);
}

pub trait HasDefault {
    fn json(&self) -> Option<Value>;
}

impl<T: Default + Serialize> HasDefault for &DefaultOf<T> {
    fn json(&self) -> Option<Value> {
        crate::floats::to_json(&T::default()).ok()
    }
}

pub trait NoDefault {
    fn json(&self) -> Option<Value>;
}

impl<T> NoDefault for DefaultOf<T> {
    fn json(&self) -> Option<Value> {
        None
    }
}
