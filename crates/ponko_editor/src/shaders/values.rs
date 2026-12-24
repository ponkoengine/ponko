//! The values a shader declares, as fields: on its own page a slider writes
//! what its materials begin with into the code, on a material's page into
//! the material.

use ponko::assets::ParamValue;
use ponko::render::{ShaderValue, ValueKind};
use serde_json::{Value, json};

/// The schema of a value, for the field that shows it.
pub fn schema(value: &ShaderValue) -> Value {
    let number = json!({ "type": "number" });
    let list = |n: usize| json!({ "type": "array", "items": number, "minItems": n, "maxItems": n });
    let mut out = match value.kind {
        ValueKind::Whole => json!({ "type": "integer" }),
        ValueKind::Switch => json!({ "type": "boolean" }),
        ValueKind::Two => list(2),
        ValueKind::Three => list(3),
        ValueKind::Four => list(4),
        ValueKind::Color | ValueKind::ColorAlpha => json!({ "type": "string", "format": "color" }),
        _ => number,
    };
    if !value.help.is_empty() {
        out["description"] = value.help.clone().into();
    }
    if let Some((from, to)) = value.range {
        out["x-ponko-range"] = json!([from, to]);
    }
    out
}

/// What a value is unless a material says it, as a material file has it.
pub fn usual(value: &ShaderValue) -> Value {
    json_of(value.default_value())
}

fn json_of(value: ParamValue) -> Value {
    let mut json = serde_json::to_value(value).unwrap_or_default();
    // 0.3, not the 0.30000001192092896 of a single float.
    let tidy = |n: &mut Value| {
        if let Some(short) = n.as_f64().and_then(|x| (x as f32).to_string().parse::<f64>().ok()) {
            *n = short.into();
        }
    };
    match &mut json {
        Value::Array(all) => all.iter_mut().for_each(tidy),
        n @ Value::Number(_) => tidy(n),
        _ => {}
    }
    json
}

/// `source` where `value` begins with `new`; as it was if that can't be.
pub fn with_default(source: &str, value: &ShaderValue, new: &Value) -> String {
    let start: usize = source
        .split_inclusive('\n')
        .take(value.line as usize - 1)
        .map(str::len)
        .sum();
    let line = source[start..].lines().next().unwrap_or("");
    let code = line.split("//").next().unwrap_or("");
    let (Some(from), Some(to)) = (code.find('=').map(|i| i + 1), code.rfind(';')) else {
        return source.to_string();
    };
    if from > to {
        return source.to_string();
    }
    let old = code[from..to].trim();
    let Some(text) = written(value.kind, old, new) else {
        return source.to_string();
    };
    format!("{} {text}{}", &source[..start + from], &source[start + to..])
}

/// `new` in WGSL; a vector by the name `old` is written with.
fn written(kind: ValueKind, old: &str, new: &Value) -> Option<String> {
    let number = |n: f64| {
        let text = (((n * 1e4).round() / 1e4) as f32).to_string();
        if text.contains(['.', 'e']) { text } else { text + ".0" }
    };
    let list = |all: &[f64]| {
        let head = old.split('(').next().unwrap_or("vec3f").trim();
        let all: Vec<String> = all.iter().map(|n| number(*n)).collect();
        format!("{head}({})", all.join(", "))
    };
    Some(match kind {
        ValueKind::Switch => new.as_bool()?.to_string(),
        ValueKind::Whole => (new.as_f64()?.round() as i64).to_string(),
        ValueKind::Color | ValueKind::ColorAlpha => {
            let color = crate::fields::color::parse(new.as_str()?)?;
            let parts = color.map(|c| (f64::from(c) * 1e3).round() / 1e3);
            list(&parts[..kind.size()])
        }
        ValueKind::Two | ValueKind::Three | ValueKind::Four => {
            let all: Vec<f64> = new.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
            list(&all)
        }
        _ => number(new.as_f64()?),
    })
}

/// `source` with the defaults taken out: two that are the same then differ
/// in nothing that has to be compiled.
pub fn without_defaults(source: &str, values: &[ShaderValue]) -> String {
    let mut out = String::with_capacity(source.len());
    for (n, line) in source.split_inclusive('\n').enumerate() {
        let is_value = values.iter().any(|v| v.line as usize == n + 1);
        match line.split_once('=').filter(|_| is_value) {
            Some((before, _)) => out.push_str(before),
            None => out.push_str(line),
        }
    }
    out
}

/// Where a new value goes: below the last one there is, or above the first
/// function; and `source` with it there.
pub fn with_new(source: &str, last: Option<u32>, declaration: &str) -> (String, u32) {
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let at = last.map_or_else(
        || {
            // Not between a function and its comment.
            let first = lines.iter().position(|l| l.starts_with("fn ")).unwrap_or(lines.len());
            let comment = lines[..first]
                .iter()
                .rev()
                .take_while(|l| l.trim_start().starts_with("//"))
                .count();
            first - comment
        },
        |line| (line as usize).min(lines.len()),
    );
    let before: String = lines[..at].concat();
    let gap = if last.is_none() && at < lines.len() { "\n" } else { "" };
    let end = if before.is_empty() || before.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let text = format!("{before}{end}{declaration}{gap}{}", lines[at..].concat());
    (text, at as u32 + 2)
}

/// A name for a new value that `source` doesn't have yet.
pub fn fresh(source: &str, stem: &str) -> String {
    let taken = |name: &str| {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        source.split(|c| !word(c)).any(|w| w == name)
    };
    let names = std::iter::once(stem.to_string()).chain((2..).map(|n| format!("{stem}{n}")));
    names.into_iter().find(|name| !taken(name)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::render::ShaderValues;

    const FOAM: &str = "// Foam.\n/// How wide.\nvar<private> width: f32 = 0.3; // value 0 to 1\nvar<private> tint: vec3<f32> = vec3<f32>(1.0, 0.5, 0.0); // value color\nfn surface(s: Surface) -> Surface { return s; }\n";

    #[test]
    fn a_slider_writes_the_default_and_nothing_else() {
        let values = ShaderValues::read(FOAM).unwrap().values;
        let wider = with_default(FOAM, &values[0], &json!(0.75));
        assert_eq!(wider, FOAM.replace("0.3;", "0.75;"));
        let white = with_default(&wider, &values[1], &json!("#ffffff"));
        assert!(
            white.contains("vec3<f32> = vec3<f32>(1.0, 1.0, 1.0); // value color"),
            "{white}"
        );
        let now = ShaderValues::read(&white).unwrap().values;
        assert_eq!((usual(&now[0]), usual(&now[1])), (json!(0.75), json!("#ffffff")));
        assert_eq!(without_defaults(FOAM, &values), without_defaults(&white, &now));
    }

    #[test]
    fn a_new_value_goes_below_the_others_or_above_the_code() {
        let (text, line) = with_new(FOAM, Some(4), "/// New.\nvar<private> a: f32 = 0.5; // value\n");
        assert_eq!(
            text.lines().nth(line as usize - 1),
            Some("var<private> a: f32 = 0.5; // value")
        );
        let plain = "// Head.\n\n// Draws.\nfn surface(s: Surface) -> Surface { return s; }\n";
        let (text, line) = with_new(plain, None, "/// New.\nvar<private> a: f32 = 0.5; // value\n");
        assert_eq!(
            text.lines().nth(line as usize - 1),
            Some("var<private> a: f32 = 0.5; // value")
        );
        assert!(
            text.ends_with("\n\n// Draws.\nfn surface(s: Surface) -> Surface { return s; }\n"),
            "{text}"
        );
        assert_eq!(fresh("let value = 1; let value2 = 2;", "value"), "value3");
    }
}
