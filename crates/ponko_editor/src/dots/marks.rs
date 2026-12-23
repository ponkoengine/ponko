//! The forms of components that say themselves what an editor can drag:
//! `#[field(handle = "radius")]`, `"point"`, `"points"` and `"box"`.

use ponko::prelude::*;
use serde_json::Value;

use super::table::{Place, edges, path, point, radius, sized};
use super::{Form, Frame, Line, ball, closed, cuboid, number, open, vector};
use crate::document::words;

/// A marked field that is there.
struct Marked<'v> {
    kind: &'v str,
    field: String,
    name: String,
    value: &'v Value,
}

/// The marks of `schema` that `value` has something for.
fn walk<'v>(schema: &'v Value, value: &'v Value, field: &str, name: &str, out: &mut Vec<Marked<'v>>) {
    if value.is_null() {
        return;
    }
    if let Some(kind) = schema["x-ponko-handle"].as_str() {
        out.push(Marked {
            kind,
            field: field.to_string(),
            name: words(name),
            value,
        });
        return;
    }
    for choice in schema["anyOf"].as_array().into_iter().flatten() {
        let needed = choice["required"].as_array().into_iter().flatten();
        if needed.filter_map(Value::as_str).all(|key| value.get(key).is_some()) {
            walk(choice, value, field, name, out);
        }
    }
    for (key, inner) in schema["properties"].as_object().into_iter().flatten() {
        if let Some(value) = value.get(key) {
            walk(inner, value, &format!("{field}/{key}"), key, out);
        }
    }
    for (i, value) in value.as_array().into_iter().flatten().enumerate().take(64) {
        walk(&schema["items"], value, &format!("{field}/{i}"), name, out);
    }
}

pub fn forms(schema: &Value, value: &Value, place: Option<Place>, solid: bool) -> Vec<Form> {
    let mut marked = Vec::new();
    walk(schema, value, "", "", &mut marked);
    let Some(Place { frame, scale }) = place else {
        return Vec::new();
    };
    let forms = marked.iter().filter_map(|mark| form(mark, value, frame, scale, solid));
    forms.collect()
}

fn form(mark: &Marked, whole: &Value, frame: Frame, scale: Vec3, solid: bool) -> Option<Form> {
    let field = mark.field.as_str();
    let mut ring = false;
    let (lines, mut dots): (Vec<Line>, _) = match mark.kind {
        "radius" => {
            let now = number(whole, field)?;
            let by = scale.abs();
            let by = if solid { by.max_element() } else { by.x.max(by.y) };
            (
                ball(Vec3::ZERO, now * by, solid),
                radius(field, &mark.name, Vec3::ZERO, [by; 3], now, [0.0, f32::MAX], solid),
            )
        }
        "point" => {
            let at = vector(whole, field)? * scale;
            (
                vec![open(vec![Vec3::ZERO, at], true)],
                vec![point(field, &mark.name, at, scale, solid)],
            )
        }
        "points" => {
            let dots = path(whole, field, scale, solid);
            let points: Vec<Vec3> = dots.iter().map(|dot| dot.at).collect();
            // Points on a plane go around something.
            ring = mark.value.get(0)?.as_array()?.len() == 2;
            let line = if ring { closed(points) } else { open(points, false) };
            (vec![line], dots)
        }
        "box" => {
            let ends = [format!("{field}/min"), format!("{field}/max")].map(|end| vector(whole, &end));
            if let [Some(min), Some(max)] = ends {
                let lines = cuboid(min * scale, max * scale, solid);
                (lines, edges(field, [min, max], scale, solid))
            } else {
                let half = vector(whole, field)? * scale.abs() / 2.0;
                (
                    cuboid(-half, half, solid),
                    sized(whole, field, None, Vec3::ZERO, scale, solid),
                )
            }
        }
        _ => return None,
    };
    if matches!(mark.kind, "box" | "points") {
        // More than one of them in a component: say which.
        dots.iter_mut().for_each(|dot| dot.name.clone_from(&mark.name));
    }
    Some(Form {
        frame,
        lines,
        dots,
        ring,
    })
}
