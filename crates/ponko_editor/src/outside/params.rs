//! Reading what a request says: each says what is wrong in words that help
//! to ask again.

use serde_json::Value;

use super::{NO_LEVEL, near};
use crate::document::{Document, Id};
use crate::editor::Editor;

/// `params[name]`, unless it isn't there or null.
pub fn said<'p>(params: &'p Value, name: &str) -> Option<&'p Value> {
    params.get(name).filter(|value| !value.is_null())
}

pub fn needed<'p>(params: &'p Value, name: &str) -> Result<&'p Value, String> {
    said(params, name).ok_or_else(|| format!("missing param `{name}`"))
}

pub fn text<'p>(params: &'p Value, name: &str) -> Result<Option<&'p str>, String> {
    let value = said(params, name);
    value
        .map(|value| value.as_str().ok_or_else(|| format!("`{name}` must be a text")))
        .transpose()
}

pub fn needed_text<'p>(params: &'p Value, name: &str) -> Result<&'p str, String> {
    needed(params, name)?;
    Ok(text(params, name)?.unwrap_or_default())
}

pub fn yes(params: &Value, name: &str) -> Result<bool, String> {
    let value = said(params, name);
    let value = value.map(|value| value.as_bool().ok_or_else(|| format!("`{name}` must be true or false")));
    Ok(value.transpose()?.unwrap_or(false))
}

/// So many numbers as there are in `N`.
pub fn floats<const N: usize>(params: &Value, name: &str) -> Result<Option<[f32; N]>, String> {
    let Some(value) = said(params, name) else {
        return Ok(None);
    };
    let bad = || format!("`{name}` must be a list of {N} numbers (got {value})");
    let list = value.as_array().filter(|list| list.len() == N).ok_or_else(bad)?;
    let mut out = [0.0; N];
    for (out, value) in out.iter_mut().zip(list) {
        *out = value.as_f64().ok_or_else(bad)? as f32;
        if !out.is_finite() {
            return Err(format!("`{name}` has a number that is too large ({value})"));
        }
    }
    Ok(Some(out))
}

/// Whether there is an entity `value` in `doc`: its id, or its name if no
/// other has the same.
pub fn entity_in(doc: &Document, value: &Value, name: &str) -> Result<Id, String> {
    if let Some(id) = value.as_u64() {
        return doc.entity(id).map(|_| id).ok_or_else(|| {
            format!("the level has no entity {id} (`entities.list` lists them; a running game has ids of its own)")
        });
    }
    let Some(called) = value.as_str() else {
        return Err(format!("`{name}` must be an entity's id or name (got {value})"));
    };
    let mut found = doc.ids().iter().filter(|&&id| doc.label(id) == called);
    match (found.next(), found.count()) {
        (Some(&id), 0) => Ok(id),
        (Some(_), more) => Err(format!(
            "{} entities are called `{called}`: say which by its id",
            more + 1
        )),
        (None, _) => {
            let mut all: Vec<String> = doc.ids().iter().map(|&id| doc.label(id)).collect();
            all.sort();
            all.dedup();
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            Err(format!("no entity is called `{called}`{}", near(called, &all)))
        }
    }
}

pub fn entity(editor: &Editor, params: &Value, name: &str) -> Result<Id, String> {
    let level = editor.level().ok_or(NO_LEVEL)?;
    entity_in(&level.doc, needed(params, name)?, name)
}

/// A list of entities, each once.
pub fn entities(editor: &Editor, params: &Value, name: &str, may_be_none: bool) -> Result<Option<Vec<Id>>, String> {
    let Some(value) = said(params, name) else {
        return Ok(None);
    };
    let level = editor.level().ok_or(NO_LEVEL)?;
    let list = value
        .as_array()
        .ok_or_else(|| format!("`{name}` must be a list of entities"))?;
    if list.is_empty() && !may_be_none {
        return Err(format!("`{name}` is empty"));
    }
    let mut seen = std::collections::HashSet::new();
    let ids = list.iter().map(|value| entity_in(&level.doc, value, name));
    let ids = ids.filter(|id| id.as_ref().map_or(true, |id| seen.insert(*id)));
    ids.collect::<Result<_, _>>().map(Some)
}

pub fn needed_entities(editor: &Editor, params: &Value) -> Result<Vec<Id>, String> {
    needed(params, "entities")?;
    Ok(entities(editor, params, "entities", false)?.unwrap_or_default())
}
