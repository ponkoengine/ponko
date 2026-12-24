//! Levels and prefabs as text people read and compare: what fits on a line
//! stays on one, so a component is a line and a small entity too, and the
//! keys always come in the same order.

use serde_json::{Map, Value};

/// The longest line a value is kept on.
const WIDTH: usize = 100;

/// `value` as text, ending in a newline.
pub(crate) fn write(value: &Value) -> String {
    let mut out = String::new();
    put(&mut out, value, 0, 0);
    out.push('\n');
    out
}

/// Writes `value` after `used` characters of a line indented by `indent`.
fn put(out: &mut String, value: &Value, indent: usize, used: usize) {
    if let Some(line) = one_line(value, WIDTH.saturating_sub(used)) {
        out.push_str(&line);
        return;
    }
    let pad = "  ".repeat(indent + 1);
    let (open, close) = if value.is_array() { ('[', ']') } else { ('{', '}') };
    out.push(open);
    let start = |out: &mut String, i: usize| {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        out.push_str(&pad);
    };
    match value {
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                start(out, i);
                put(out, item, indent + 1, pad.len());
            }
        }
        Value::Object(map) => {
            for (i, (key, item)) in ordered(map).into_iter().enumerate() {
                start(out, i);
                let key = Value::from(key.as_str()).to_string();
                out.push_str(&key);
                out.push_str(": ");
                put(out, item, indent + 1, pad.len() + key.len() + 2);
            }
        }
        _ => unreachable!("invariant: a scalar is always one line"),
    }
    out.push('\n');
    out.push_str(&pad[2..]);
    out.push(close);
}

/// The keys that say what a value is, then the rest by name.
fn ordered(map: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let rank = |key: &str| match key {
        "format" => 0,
        "version" => 1,
        "entity" => 2,
        "prefab" => 3,
        "entities" => 5,
        _ => 4,
    };
    let mut items: Vec<_> = map.iter().collect();
    items.sort_by(|(a, _), (b, _)| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    items
}

/// `value` on one line, if that takes no more than `room` characters. A
/// scalar always does: there is no other way to write it.
fn one_line(value: &Value, room: usize) -> Option<String> {
    let line = match value {
        Value::Array(items) if items.is_empty() => "[]".to_string(),
        Value::Object(map) if map.is_empty() => "{}".to_string(),
        Value::Array(items) => {
            let mut line = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    line.push_str(", ");
                }
                line.push_str(&one_line(item, room.checked_sub(line.len())?)?);
            }
            line.push(']');
            line
        }
        Value::Object(map) => {
            let mut line = String::from("{ ");
            for (i, (key, item)) in ordered(map).into_iter().enumerate() {
                if i > 0 {
                    line.push_str(", ");
                }
                line.push_str(&Value::from(key.as_str()).to_string());
                line.push_str(": ");
                line.push_str(&one_line(item, room.checked_sub(line.len())?)?);
            }
            line.push_str(" }");
            line
        }
        scalar => return Some(scalar.to_string()),
    };
    (line.len() <= room).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_component_is_a_line_and_the_keys_keep_their_order() {
        let level = json!({ "entities": [
            { "components": {
                "Transform2D": { "position": [1.5, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] },
                "EntityName": "A name long enough for a line of its own" }, "entity": 1 },
            { "entity": 2, "prefab": "crab.json", "parts": { "4": { "gone": true }, "3": { "gone": true } } } ],
            "version": 1, "format": "ponko-world" });
        assert_eq!(
            write(&level),
            r#"{
  "format": "ponko-world",
  "version": 1,
  "entities": [
    {
      "entity": 1,
      "components": {
        "EntityName": "A name long enough for a line of its own",
        "Transform2D": { "position": [1.5, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] }
      }
    },
    {
      "entity": 2,
      "prefab": "crab.json",
      "parts": { "3": { "gone": true }, "4": { "gone": true } }
    }
  ]
}
"#
        );
    }
}
