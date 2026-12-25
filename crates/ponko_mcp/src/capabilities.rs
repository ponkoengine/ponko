//! What `instance_capabilities` answers: the whole report of a game is too
//! long to read for one question, so a short account comes first, and the
//! rest by name.

use serde_json::{Map, Value, json};

/// What parts of a report are asked for by.
const PARTS: [&str; 8] = [
    "features",
    "subsystems",
    "methods",
    "tools",
    "components",
    "resources",
    "events",
    "project",
];

/// The list a part of `report` is, or null.
fn part<'a>(report: &'a Value, name: &str) -> &'a Value {
    match name {
        "tools" => &report["mcp"]["tools"],
        "components" | "resources" | "events" => &report["reflection"][name],
        _ => &report[name],
    }
}

fn named<'a>(report: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    part(report, name).as_array().into_iter().flatten()
}

fn names(report: &Value, name: &str) -> Vec<Value> {
    named(report, name).map(|x| x["name"].clone()).collect()
}

/// The report in short: what is there by name, what isn't with the reason,
/// and how to ask for the rest.
pub fn summary(report: &Value) -> Value {
    let mut out = Map::new();
    for key in [
        "name",
        "format",
        "version",
        "supported",
        "reason",
        "engine_version",
        "mode",
    ] {
        if let Some(value) = report.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    if let Some(features) = report["features"].as_object() {
        let on: Vec<&String> = features.iter().filter(|(_, on)| **on == true).map(|(f, _)| f).collect();
        out.insert("features".into(), json!(on));
    }
    if let Some(subsystems) = report["subsystems"].as_object() {
        let mut subsystems = subsystems.clone();
        if let Some(renderer) = subsystems.get_mut("renderer").and_then(Value::as_object_mut) {
            renderer.remove("gpu");
        }
        out.insert("subsystems".into(), json!(subsystems));
    }
    // The tools that don't work here, together where the reason is one.
    let (mut works, mut unavailable, mut limited) = (0, Map::new(), Map::new());
    for tool in named(report, "tools") {
        if tool["available"] == true {
            works += 1;
        } else if let Some(names) = unavailable
            .entry(tool["reason"].as_str().unwrap_or("unknown"))
            .or_insert_with(|| json!([]))
            .as_array_mut()
        {
            names.push(tool["name"].clone());
        }
        if let (Some(name), Some(note)) = (tool["name"].as_str(), tool.get("limited")) {
            limited.insert(name.into(), note.clone());
        }
    }
    out.insert(
        "tools".into(),
        json!({
            "read_only": report["mcp"]["read_only"],
            "available": works,
            "unavailable": unavailable,
            "limited": limited,
        }),
    );
    let added: Vec<Value> = named(report, "methods")
        .filter(|m| m["added"] == true)
        .cloned()
        .collect();
    out.insert("added_methods".into(), json!(added));
    for kind in ["components", "resources", "events"] {
        if part(report, kind).is_array() {
            out.insert(kind.into(), json!(names(report, kind)));
        }
    }
    for key in ["plugins", "project"] {
        if let Some(value) = report.get(key).filter(|v| !v.is_null() && **v != json!([])) {
            out.insert(key.into(), value.clone());
        }
    }
    out.insert(
        "more".into(),
        json!(format!(
            "`about` gives the rest: the name of a tool, method, feature, subsystem, component, resource or event, or a whole part ({}), or \"everything\"",
            PARTS.join(", ")
        )),
    );
    Value::Object(out)
}

/// What `report` says of `about`: a part of it, or all that has that name.
///
/// # Errors
/// Nothing has it; says what has a name like it.
pub fn about(report: &Value, about: &str) -> Result<Value, String> {
    if about == "everything" {
        return Ok(report.clone());
    }
    if PARTS.contains(&about) {
        return Ok(json!({ about: part(report, about) }));
    }
    let mut found = Map::new();
    let mut alike = Vec::new();
    let like = about.to_lowercase();
    let mut near = |name: &str| {
        let name_low = name.to_lowercase();
        if !like.is_empty() && (name_low.contains(&like) || like.contains(&name_low)) {
            alike.push(format!("`{name}`"));
        }
    };
    for (kind, one) in [
        ("tools", "tool"),
        ("methods", "method"),
        ("components", "component"),
        ("resources", "resource"),
        ("events", "event"),
    ] {
        for thing in named(report, kind) {
            let name = thing["name"].as_str().unwrap_or_default();
            if name == about {
                found.insert(one.into(), thing.clone());
            } else {
                near(name);
            }
        }
    }
    for (kind, one) in [("features", "feature"), ("subsystems", "subsystem")] {
        for (name, value) in part(report, kind).as_object().into_iter().flatten() {
            if name != about {
                near(name);
            } else if kind == "features" {
                found.insert(one.into(), json!({ "name": name, "compiled": value }));
            } else {
                found.insert(one.into(), value.clone());
            }
        }
    }
    if !found.is_empty() {
        return Ok(Value::Object(found));
    }
    alike.truncate(12);
    Err(format!(
        "this game has no tool, method, feature, subsystem, component, resource or event `{about}`{}; whole parts: {}, everything",
        if alike.is_empty() {
            String::new()
        } else {
            format!("; it has {}", alike.join(", "))
        },
        PARTS.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Value {
        json!({
            "format": "ponko-capabilities", "version": 1, "engine_version": "0.0.0", "mode": "headless", "name": "town",
            "features": { "3d": true, "audio": false },
            "subsystems": {
                "renderer": { "active": true, "adapter": "a GPU", "gpu": { "limits": [1, 2, 3] } },
                "audio": { "active": false, "reason": "built without it" },
            },
            "methods": [
                { "name": "info", "about": "status", "available": true },
                { "name": "weather.set", "about": "makes it rain", "available": true, "added": true },
            ],
            "plugins": [], "project": null,
            "reflection": {
                "components": [{ "name": "Health", "schema": { "status": "described" } }, { "name": "HealthBar", "schema": {} }],
                "resources": [{ "name": "Weather", "schema": {} }],
                "events": [],
            },
            "mcp": { "read_only": false, "tools": [
                { "name": "instance_info", "available": true },
                { "name": "perf_hud", "available": true, "limited": "draws nothing" },
                { "name": "screenshot", "available": false, "reason": "no window" },
                { "name": "record_trace", "available": false, "reason": "no window" },
            ] },
        })
    }

    #[test]
    fn the_summary_names_what_is_there_and_why_the_rest_isnt() {
        let short = summary(&report());
        assert_eq!(short["features"], json!(["3d"]));
        assert_eq!(
            short["subsystems"]["renderer"],
            json!({ "active": true, "adapter": "a GPU" })
        );
        assert_eq!(short["subsystems"]["audio"]["reason"], "built without it");
        assert_eq!(
            short["tools"],
            json!({
                "read_only": false, "available": 2,
                "unavailable": { "no window": ["screenshot", "record_trace"] },
                "limited": { "perf_hud": "draws nothing" },
            })
        );
        assert_eq!(short["added_methods"][0]["name"], "weather.set");
        assert_eq!(short["added_methods"].as_array().unwrap().len(), 1);
        assert_eq!(short["components"], json!(["Health", "HealthBar"]));
        assert_eq!(short.get("project"), None);
    }

    #[test]
    fn one_name_or_part_gives_its_details() {
        let report = report();
        assert_eq!(
            about(&report, "Health").unwrap(),
            json!({ "component": { "name": "Health", "schema": { "status": "described" } } })
        );
        assert_eq!(about(&report, "screenshot").unwrap()["tool"]["reason"], "no window");
        assert_eq!(
            about(&report, "audio").unwrap(),
            json!({ "feature": { "name": "audio", "compiled": false }, "subsystem": { "active": false, "reason": "built without it" } })
        );
        assert_eq!(about(&report, "renderer").unwrap()["subsystem"]["gpu"]["limits"][2], 3);
        assert_eq!(about(&report, "tools").unwrap()["tools"].as_array().unwrap().len(), 4);
        assert_eq!(about(&report, "everything").unwrap(), report);
        let wrong = about(&report, "health").unwrap_err();
        assert!(wrong.contains("it has `Health`, `HealthBar`"), "{wrong}");
        assert!(about(&report, "Mana").unwrap_err().contains("whole parts: features"));
    }
}
