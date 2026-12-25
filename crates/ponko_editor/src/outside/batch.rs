//! Many changes as one: `editor.batch` does a list of requests one after
//! another, and what they change is one step of the history. If one of them
//! fails, none of them happened.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Does, Method, in_one_step, know_prefabs, method, near, params};
use crate::commands;
use crate::editor::Editor;

inventory::submit! {
    // It makes its own step, with its own name.
    Method::new(
        "editor.batch",
        Does::Acts,
        &["do", "name"],
        "Does a list of requests, `[{method, params, as?}]`, as one step to undo called `name`, or none of them if one \
         fails. With `\"as\": \"lamp\"` later ones say `\"$lamp\"` for the entity it answered, and `\"$lamp.entities.0\"` \
         for another part of its answer",
        |editor, params| {
            let list = params::needed(params, "do")?.as_array().ok_or("`do` must be a list of requests")?;
            let name = params::text(params, "name")?;
            run(editor, name, list)
        },
    )
}

/// Does all of `list` as one step called `name`.
pub fn run(editor: &mut Editor, name: Option<&str>, list: &[Value]) -> Result<Value, String> {
    let answers = in_one_step(editor, name, |editor| {
        let mut known = BTreeMap::new();
        let mut answers = Vec::with_capacity(list.len());
        for (i, one) in list.iter().enumerate() {
            let what = one["method"].as_str().unwrap_or("?");
            let done = one_of(editor, one, &mut known);
            answers.push(done.map_err(|error| {
                format!(
                    "number {} of {} (`{what}`): {error}. Nothing was changed",
                    i + 1,
                    list.len()
                )
            })?);
        }
        Ok(Value::Array(answers))
    })?;
    let mut said = json!({ "answers": answers });
    if let Some(said) = said.as_object_mut() {
        said.extend(super::history(editor));
    }
    Ok(said)
}

fn one_of(editor: &mut Editor, one: &Value, known: &mut BTreeMap<String, Value>) -> Result<Value, String> {
    let fields = one.as_object().ok_or("it must be `{ \"method\", \"params\" }`")?;
    if let Some(wrong) = fields
        .keys()
        .find(|key| !["method", "params", "as"].contains(&key.as_str()))
    {
        return Err(format!("it has `{wrong}`{}", near(wrong, &["method", "params", "as"])));
    }
    let name = params::needed_text(one, "method")?;
    let params = filled(&one["params"], known)?;
    let method = method(name, &params)?;
    let command = params["command"].as_str().and_then(commands::find);
    let part_of_step = match method.does {
        Does::Reads => name != super::assets::SCREENSHOT,
        Does::Changes => true,
        Does::Acts => {
            matches!(name, "editor.select") || (name == "editor.run" && command.is_some_and(commands::is_for_level))
        }
    };
    if !part_of_step {
        return Err("it can't be undone together with the others; ask for it by itself".into());
    }
    know_prefabs(editor);
    let answer = if name == "editor.run" {
        super::run_command(editor, &params)?
    } else {
        (method.run)(editor, &params)?
    };
    if let Some(name) = params::text(one, "as")? {
        known.insert(name.to_string(), answer.clone());
    }
    Ok(answer)
}

/// `value` with what `known` has for each `"$name"` in it. `"$$"` begins a
/// text with a dollar sign.
fn filled(value: &Value, known: &BTreeMap<String, Value>) -> Result<Value, String> {
    Ok(match value {
        Value::String(text) => match text.strip_prefix('$') {
            None => value.clone(),
            Some(rest) if rest.starts_with('$') => json!(rest),
            Some(way) => answered(way, known)?,
        },
        Value::Array(list) => list
            .iter()
            .map(|value| filled(value, known))
            .collect::<Result<_, _>>()?,
        Value::Object(map) => {
            let each = map.iter().map(|(key, value)| Ok((key.clone(), filled(value, known)?)));
            Value::Object(each.collect::<Result<_, String>>()?)
        }
        _ => value.clone(),
    })
}

fn answered(way: &str, known: &BTreeMap<String, Value>) -> Result<Value, String> {
    let (name, rest) = way
        .split_once('.')
        .map_or((way, None), |(name, rest)| (name, Some(rest)));
    let names: Vec<&str> = known.keys().map(String::as_str).collect();
    let answer = known.get(name).ok_or_else(|| {
        format!(
            "nothing before it has `\"as\": \"{name}\"`{} (`$$` begins a text with a dollar sign)",
            near(name, &names)
        )
    })?;
    let steps = rest.unwrap_or("entity").split('.');
    let part = steps.into_iter().try_fold(answer, |value, step| match value {
        Value::Array(list) => list.get(step.parse::<usize>().ok()?),
        value => value.get(step),
    });
    part.cloned()
        .ok_or_else(|| format!("the answer of `{name}` has no `{}`: {answer}", rest.unwrap_or("entity")))
}
