//! Reads what the derives wrote down of a type for tools
//! ([`ponko_base::notes`]).

use ponko_base::notes::{FieldNote, TypeNotes};
use serde_json::Value;

use crate::schema::FieldNotes;

/// What a schema says of the field.
#[doc(hidden)]
pub fn field(note: &FieldNote) -> FieldNotes {
    FieldNotes {
        help: text(note.help),
        range: note.range,
        limit: note.limit,
        unit: text(note.unit),
        angle: note.angle,
        asset: text(note.asset),
        handle: text(note.handle),
        layers: note.layers,
        read_only: note.read_only,
        ..FieldNotes::default()
    }
}

/// What is said of the one part of a `struct Speed(f32)`: it is saved
/// as that part, so this is about the whole.
#[doc(hidden)]
pub fn whole(notes: &TypeNotes) -> FieldNotes {
    let part = notes.fields.iter().find(|f| f.name.is_empty());
    let of_part = part.map(field).unwrap_or_default();
    FieldNotes {
        help: help(notes).or(of_part.help),
        ..of_part
    }
}

#[doc(hidden)]
pub fn help(notes: &TypeNotes) -> Option<String> {
    text(notes.help)
}

/// Where the type is in the code, as the schema file says it.
#[doc(hidden)]
pub fn source(notes: &TypeNotes) -> Value {
    let mut source = serde_json::json!({ "package": notes.package });
    // Not in release builds: a shipped game doesn't name its files.
    if !notes.file.is_empty() {
        source["file"] = notes.file.into();
        source["line"] = notes.line.into();
    }
    source
}

fn text(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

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
