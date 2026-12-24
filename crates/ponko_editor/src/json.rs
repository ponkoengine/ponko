//! Level files as people like to read them in a diff: what fits on a line
//! stays on a line, and numbers keep the digits they were written with.

use serde_json::Value;

/// The longest line a value is kept on.
const WIDTH: usize = 100;

/// `value` as text, ending in a newline.
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    put(&mut out, value, 0, 0);
    out.push('\n');
    out
}

fn put(out: &mut String, value: &Value, indent: usize, used: usize) {
    if let Some(line) = one_line(value, WIDTH.saturating_sub(used)) {
        out.push_str(&line);
        return;
    }
    let pad = "  ".repeat(indent + 1);
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(&pad);
                put(out, item, indent + 1, pad.len());
            }
            out.push('\n');
            out.push_str(&pad[2..]);
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, item)) in ordered(map).into_iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(&pad);
                let key = Value::from(key.as_str()).to_string();
                out.push_str(&key);
                out.push_str(": ");
                put(out, item, indent + 1, pad.len() + key.len() + 2);
            }
            out.push('\n');
            out.push_str(&pad[2..]);
            out.push('}');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// The keys that say what a value is, before the rest.
fn ordered(map: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
    let rank = |key: &str| match key {
        "format" => 0,
        "version" => 1,
        "entity" => 2,
        "prefab" => 3,
        "entities" => 5,
        _ => 4,
    };
    let mut items: Vec<_> = map.iter().collect();
    items.sort_by_key(|(key, _)| rank(key)); // stable: alphabetical within a rank
    items
}

/// `value` on one line, if that takes no more than `room` characters.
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
        scalar => scalar.to_string(),
    };
    (line.len() <= room).then_some(line)
}

/// A number as JSON with the digits an `f32` really has: 0.3, not
/// 0.30000001192092896.
pub fn num(value: f32) -> Value {
    // With up to six digits there is only one shortest: thousands that are
    // moved needn't be written out for it.
    let one = match value.abs() {
        size if size < 1e3 => 1e3,
        size if size < 1e4 => 1e2,
        size if size < 1e5 => 1e1,
        _ => 1.0,
    };
    let round = (f64::from(value) * one).round() / one;
    let short = if round as f32 == value && round.abs() < 1e6 {
        round
    } else {
        value.to_string().parse::<f64>().unwrap_or(0.0)
    };
    serde_json::Number::from_f64(short).map_or(Value::from(0.0), Value::Number)
}

/// A list of numbers, as vectors are saved.
pub fn nums(values: &[f32]) -> Value {
    Value::Array(values.iter().copied().map(num).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn short_values_stay_on_their_line_and_long_ones_break() {
        let entity = |id: u32| {
            json!({ "entity": id, "components": {
                "EntityName": "A name long enough to need a line",
                "Transform2D": { "position": [1.5, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] } } })
        };
        let level = json!({ "entities": [entity(0), entity(1)], "format": "ponko-world", "version": 1 });
        let text = write(&level);
        assert!(text.starts_with("{\n  \"format\": \"ponko-world\",\n  \"version\": 1,\n  \"entities\": [\n"));
        assert!(text.contains(r#""Transform2D": { "position": [1.5, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] }"#));
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), level);
    }

    #[test]
    fn numbers_keep_the_digits_they_have() {
        assert_eq!(num(0.3).to_string(), "0.3");
        assert_eq!(nums(&[1.0, -2.25]).to_string(), "[1.0,-2.25]");
        for i in -4000..4000 {
            for by in [0.001_f32, 0.0137, 0.25, 7.3, 33.33, 1000.1] {
                let v = i as f32 * by;
                assert_eq!(num(v), Value::from(v.to_string().parse::<f64>().unwrap()), "{v}");
            }
        }
    }
}
