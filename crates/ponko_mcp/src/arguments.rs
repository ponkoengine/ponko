//! Checks what an agent sends a tool against the tool's own schema: a name
//! it guessed wrong or a value of the wrong type is an error, never dropped.

use serde_json::{Map, Value, json};

/// The JSON Schema of an object that takes `properties` and nothing else.
pub fn schema(properties: &Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

/// `args` as the tool with this `schema` takes them. A `null` where the
/// schema has none is the same as leaving it out.
///
/// # Errors
/// Names what is unknown, missing or of the wrong type, and what is valid.
pub fn checked(tool: &str, schema: &Value, args: &Value) -> Result<Value, String> {
    let known = schema["properties"].as_object().cloned().unwrap_or_default();
    let mut args = match args {
        Value::Null => Map::new(),
        Value::Object(args) => args.clone(),
        other => {
            return Err(format!(
                "the arguments of `{tool}` must be an object, not {}",
                kind(other)
            ));
        }
    };
    let unknown: Vec<String> = args
        .keys()
        .filter(|name| !known.contains_key(*name))
        .map(|name| format!("`{name}`"))
        .collect();
    if !unknown.is_empty() {
        let valid: Vec<String> = known.keys().map(|name| format!("`{name}`")).collect();
        return Err(format!(
            "`{tool}` has no argument {}; it takes {}",
            unknown.join(" or "),
            if valid.is_empty() {
                "none".to_string()
            } else {
                valid.join(", ")
            }
        ));
    }
    args.retain(|name, value| !value.is_null() || known[name].get("type").is_none() || takes(&known[name], "null"));
    for name in schema["required"].as_array().into_iter().flatten() {
        let name = name.as_str().unwrap_or_default();
        if !args.contains_key(name) {
            return Err(format!("`{tool}` needs the argument `{name}`"));
        }
    }
    for (name, value) in &args {
        fits(&known[name], value).map_err(|why| format!("`{name}` {why}"))?;
    }
    Ok(Value::Object(args))
}

fn types(schema: &Value) -> Vec<&str> {
    match &schema["type"] {
        Value::String(one) => vec![one],
        Value::Array(some) => some.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn takes(schema: &Value, name: &str) -> bool {
    types(schema).contains(&name)
}

/// What a value is, in words.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Whether `value` is what `schema` asks for; `Err` says what it must be.
fn fits(schema: &Value, value: &Value) -> Result<(), String> {
    let types = types(schema);
    let is = |name: &&str| match *name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => true,
    };
    if !types.is_empty() && !types.iter().any(is) {
        let words = types.iter().map(|name| match *name {
            "boolean" => "true or false",
            "integer" => "a whole number",
            "number" => "a number",
            "string" => "a string",
            "array" => "a list",
            "object" => "an object",
            other => other,
        });
        let got = match value {
            Value::Number(n) => n.to_string(),
            Value::String(s) if s.len() < 40 => format!("the string {value}"),
            other => kind(other).to_string(),
        };
        return Err(format!("must be {}, not {got}", words.collect::<Vec<_>>().join(" or ")));
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        let choices: Vec<String> = choices.iter().map(Value::to_string).collect();
        return Err(format!("must be one of {}, not {value}", choices.join(", ")));
    }
    if let Some(number) = value.as_f64() {
        let out = |limit: &str, wrong: &dyn Fn(f64) -> bool| schema[limit].as_f64().filter(|l| wrong(*l));
        if let Some(least) = out("minimum", &|l| number < l) {
            return Err(format!("must be at least {least}, not {value}"));
        }
        if let Some(most) = out("maximum", &|l| number > l) {
            return Err(format!("must be at most {most}, not {value}"));
        }
        if let Some(above) = out("exclusiveMinimum", &|l| number <= l) {
            return Err(format!("must be more than {above}, not {value}"));
        }
    }
    if let Some(list) = value.as_array() {
        let (least, most) = (schema["minItems"].as_u64(), schema["maxItems"].as_u64());
        let count = list.len() as u64;
        if least.is_some_and(|n| count < n) || most.is_some_and(|n| count > n) {
            let wanted = match (least, most) {
                (Some(a), Some(b)) if a == b => format!("{a}"),
                (Some(a), Some(b)) => format!("{a} to {b}"),
                (Some(a), None) => format!("at least {a}"),
                (_, b) => format!("at most {}", b.unwrap_or_default()),
            };
            return Err(format!("must have {wanted} items, not {count}"));
        }
        if let Some(items) = schema.get("items") {
            for (i, item) in list.iter().enumerate() {
                fits(items, item).map_err(|why| format!("item {i} {why}"))?;
            }
        }
    }
    if let (Some(values), Some(of)) = (value.as_object(), schema.get("additionalProperties")) {
        for (name, item) in values {
            fits(of, item).map_err(|why| format!("entry `{name}` {why}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(args: Value) -> Result<Value, String> {
        let properties = json!({
            "with": { "type": "array", "items": { "type": "string" } },
            "limit": { "type": "integer", "minimum": 0 },
            "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 },
            "parent": { "type": ["integer", "null"] },
            "space": { "type": "string", "enum": ["world", "local"] },
            "value": {},
            "views": { "type": "object", "additionalProperties": { "type": "boolean" } },
        });
        checked("list", &schema(&properties, &["value"]), &args)
    }

    #[test]
    fn what_a_tool_does_not_take_is_an_error_that_says_what_it_takes() {
        let says = |args: Value, what: &str| {
            let why = check(args.clone()).expect_err(&args.to_string());
            assert!(why.contains(what), "{args}: {why}");
        };
        says(
            json!({ "value": 1, "limits": 2 }),
            "`list` has no argument `limits`; it takes `at`, `limit`, ",
        );
        says(json!({}), "`list` needs the argument `value`");
        says(json!([1]), "must be an object, not a list");
        says(
            json!({ "value": 1, "limit": "2" }),
            "`limit` must be a whole number, not the string \"2\"",
        );
        says(
            json!({ "value": 1, "limit": 2.5 }),
            "`limit` must be a whole number, not 2.5",
        );
        says(json!({ "value": 1, "limit": -1 }), "`limit` must be at least 0, not -1");
        says(
            json!({ "value": 1, "with": "Unit" }),
            "`with` must be a list, not the string \"Unit\"",
        );
        says(
            json!({ "value": 1, "with": ["Unit", 3] }),
            "`with` item 1 must be a string, not 3",
        );
        says(json!({ "value": 1, "at": [1.0] }), "`at` must have 2 to 3 items, not 1");
        says(
            json!({ "value": 1, "parent": true }),
            "`parent` must be a whole number or null, not true or false",
        );
        says(
            json!({ "value": 1, "space": "word" }),
            "`space` must be one of \"world\", \"local\", not \"word\"",
        );
        says(
            json!({ "value": 1, "views": { "bounds": 1 } }),
            "`views` entry `bounds` must be true or false, not 1",
        );
    }

    #[test]
    fn what_fits_goes_through_and_null_leaves_an_argument_out() {
        let all = json!({ "with": ["Unit"], "limit": 0, "at": [1, 2.5], "parent": null, "space": "local",
            "value": null, "views": { "bounds": true } });
        assert_eq!(check(all.clone()).unwrap(), all);
        assert_eq!(
            check(json!({ "value": "x", "limit": null })).unwrap(),
            json!({ "value": "x" })
        );
    }
}
