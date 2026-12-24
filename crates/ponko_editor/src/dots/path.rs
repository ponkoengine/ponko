//! The [`Path`] of the engine: its line, its points, and the handles that
//! bend it.

use ponko::prelude::*;
use serde_json::{Value, json};

use super::table::{Asked, place, point};
use super::{Does, Dot, Form, nums, open, set, vector};

/// Where a path keeps its points, and the handles of each.
pub const POINTS: &str = "/points";
const HANDLES: &str = "/handles";

/// The path that `value` is.
pub fn read(value: &Value) -> Option<Path> {
    serde_json::from_value(value.clone()).ok()
}

/// Whether its points have handles.
pub fn bends(value: &Value) -> bool {
    value["curve"] == "Handles"
}

/// Whether the list at `field` of `value` is that of a path's points.
pub fn is_path(value: &Value, field: &str) -> bool {
    field == POINTS && value.pointer(HANDLES).is_some()
}

pub fn forms(a: &Asked) -> Option<Vec<Form>> {
    let place = place(a.doc, a.id, a.solid)?;
    let path = read(a.value)?;
    let scale = place.scale;
    let flat = |at: Vec3| if a.solid { at } else { at.with_z(0.0) };
    let mut lines = vec![open(line(&path, scale, a.solid), false)];
    lines[0].goes = true;
    let mut dots = super::table::path(a.value, POINTS, scale, a.solid);
    if bends(a.value) {
        for (i, own) in path.points().iter().enumerate() {
            let own = flat(*own * scale);
            for (side, by) in path.handles(i).into_iter().enumerate() {
                let by = flat(by * scale);
                let last = side == 1 && i + 1 == path.points().len();
                let unused = !path.is_closed() && (last || side == 0 && i == 0);
                if by == Vec3::ZERO || unused {
                    continue;
                }
                lines.push(open(vec![own, own + by], true));
                dots.push(Dot {
                    name: "Handle".into(),
                    does: Does::Bend { i, side, own, scale },
                    ..point("", "", own + by, scale, a.solid)
                });
            }
        }
    }
    let ring = path.is_closed();
    let frame = place.frame;
    Some(vec![Form {
        frame,
        lines,
        dots,
        ring,
    }])
}

/// Has every point its own handles, as they are now.
fn write_all(value: &mut Value) {
    let Some(path) = read(value) else { return };
    let all: Vec<Value> = (0..path.points().len())
        .map(|i| path.handles(i).iter().map(|h| nums(&h.to_array())).collect())
        .collect();
    set(value, HANDLES, all.into());
}

/// Bends the line at point `i`: its handle on `side` goes to `to`. The
/// other one stays opposite, `alone` not.
pub fn bend(value: &mut Value, i: usize, side: usize, to: Vec3, alone: bool) {
    write_all(value);
    let at = |side: usize| format!("{HANDLES}/{i}/{side}");
    let to = Vec3::from_array(to.to_array().map(super::neat));
    set(value, &at(side), nums(&to.to_array()));
    let other = vector(value, &at(1 - side)).unwrap_or_default();
    if !alone && other != Vec3::ZERO {
        let other = -to.normalize_or_zero() * other.length();
        set(value, &at(1 - side), nums(&other.to_array().map(super::neat)));
    }
}

/// Pulls both handles out of point `i`, the second one to `to`; with none,
/// it is a corner.
pub fn pull_out(value: &mut Value, i: usize, to: Vec3) {
    write_all(value);
    let to = to.to_array().map(super::neat);
    let both = json!([nums(&to.map(|v| 0.0 - v)), nums(&to)]);
    set(value, &format!("{HANDLES}/{i}"), both);
}

/// One more point after point `after`, at `at`; `None` if `value` isn't a
/// path. A line with handles keeps its shape.
pub fn with_point(value: &Value, field: &str, after: usize, at: Vec3) -> Option<Value> {
    if !is_path(value, field) {
        return None;
    }
    let mut value = value.clone();
    let path = read(&value)?;
    let own = path.points();
    let next = (after + 1) % own.len();
    let mut new = nums(&at.to_array().map(super::neat));
    if bends(&value) && (after + 1 < own.len() || path.is_closed()) {
        let (a, d) = (own[after], own[next]);
        let (b, c) = (a + path.handles(after)[1], d + path.handles(next)[0]);
        // Where on the curve that is, near enough.
        let on = |t: f32| {
            let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            (ab, ab.lerp(bc, t), bc.lerp(cd, t), cd)
        };
        let far = |t: f32| {
            let (_, p, q, _) = on(t);
            p.lerp(q, t).distance_squared(at)
        };
        let ts = (1..200).map(|i| i as f32 / 200.0);
        let t = ts.min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
        let (ab, p, q, cd) = on(t);
        let mid = p.lerp(q, t);
        new = nums(&mid.to_array().map(super::neat));
        if (b, c) != (a, d) {
            write_all(&mut value);
            set(&mut value, &format!("{HANDLES}/{after}/1"), nums(&(ab - a).to_array()));
            set(&mut value, &format!("{HANDLES}/{next}/0"), nums(&(cd - d).to_array()));
            let own = [p - mid, q - mid].map(|h| nums(&h.to_array()));
            insert(&mut value, HANDLES, after + 1, json!(own));
        } else {
            insert(&mut value, HANDLES, after + 1, corner());
        }
    } else {
        // Those it had once don't fit any more.
        set(&mut value, HANDLES, json!([]));
    }
    insert(&mut value, POINTS, after + 1, new);
    Some(value)
}

/// The handles of a point that has none.
fn corner() -> Value {
    json!([[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]])
}

/// Into a list that reaches that far.
fn insert(value: &mut Value, field: &str, i: usize, new: Value) {
    if let Some(list) = value.pointer_mut(field).and_then(Value::as_array_mut)
        && i <= list.len()
    {
        list.insert(i, new);
    }
}

/// Without point `i`; `None` if it would be no path any more.
pub fn without_point(value: &Value, i: usize) -> Option<Value> {
    let mut value = value.clone();
    for (field, least) in [(POINTS, 3), (HANDLES, 0)] {
        let list = value.pointer_mut(field)?.as_array_mut()?;
        if list.len() < least {
            return None;
        }
        if i < list.len() {
            list.remove(i);
        }
    }
    Some(value)
}

/// The line of `path`, stretched by `scale`; closed ones end where they
/// begin.
pub fn line(path: &Path, scale: Vec3, solid: bool) -> Vec<Vec3> {
    let mut line = path.line();
    if path.is_closed() {
        line.extend(line.first().copied());
    }
    let put = |p: Vec3| if solid { p * scale } else { (p * scale).with_z(0.0) };
    line.into_iter().map(put).collect()
}

/// One more point at the end, a corner where points have handles.
pub fn push(value: &mut Value, at: Vec3) {
    if bends(value) {
        write_all(value);
        let end = value["handles"].as_array().map_or(0, Vec::len);
        insert(value, HANDLES, end, corner());
    } else {
        set(value, HANDLES, json!([]));
    }
    let end = value["points"].as_array().map_or(0, Vec::len);
    insert(value, POINTS, end, nums(&at.to_array().map(super::neat)));
}

/// Without its last point.
pub fn pop(value: &mut Value) {
    if bends(value) {
        write_all(value);
        value["handles"].as_array_mut().map(Vec::pop);
    }
    value["points"].as_array_mut().map(Vec::pop);
}

/// Point `i` somewhere else.
pub fn put(value: &mut Value, i: usize, at: Vec3) {
    set(value, &format!("{POINTS}/{i}"), nums(&at.to_array().map(super::neat)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(curve: &str, points: Value) -> Value {
        json!({ "points": points, "curve": curve, "handles": [], "closed": false })
    }

    #[test]
    fn a_point_on_a_bent_line_leaves_it_as_it_was() {
        let mut value = path(
            "Handles",
            json!([[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [200.0, 0.0, 0.0]]),
        );
        bend(&mut value, 1, 1, vec3(30.0, 60.0, 0.0), false);
        let before = read(&value).unwrap();
        let on = before.at(before.length() * 0.7).position;
        let after = with_point(&value, POINTS, 1, on).unwrap();
        let after = read(&after).unwrap();
        assert_eq!(after.points().len(), 4);
        assert!(after.points()[2].distance(on) < 0.6, "{:?}", after.points());
        for i in 0..20 {
            let at = before.at(before.length() * i as f32 / 19.0).position;
            assert!(after.nearest(at).position.distance(at) < 0.2, "{i}");
        }
    }

    #[test]
    fn the_other_handle_stays_opposite_unless_one_is_bent_alone() {
        let mut value = path("Handles", json!([[0.0, 0.0, 0.0], [90.0, 0.0, 0.0], [180.0, 0.0, 0.0]]));
        bend(&mut value, 1, 1, vec3(0.0, 12.0, 0.0), false);
        assert_eq!(
            read(&value).unwrap().handles(1),
            [vec3(0.0, -30.0, 0.0), vec3(0.0, 12.0, 0.0)]
        );
        bend(&mut value, 1, 0, vec3(-5.0, 0.0, 0.0), true);
        assert_eq!(
            read(&value).unwrap().handles(1),
            [vec3(-5.0, 0.0, 0.0), vec3(0.0, 12.0, 0.0)]
        );
        // Straight at that point again.
        pull_out(&mut value, 1, Vec3::ZERO);
        assert_eq!(read(&value).unwrap().handles(1), [Vec3::ZERO; 2]);
        // Its handles go with it, and two points stay.
        let less = without_point(&value, 1).unwrap();
        assert_eq!(less["handles"].as_array().unwrap().len(), 2);
        assert_eq!(without_point(&less, 0), None);
    }

    #[test]
    fn points_come_and_go_at_the_end() {
        let mut value = path("Smooth", json!([[0.0, 0.0, 0.0]]));
        push(&mut value, vec3(5.0, 6.0, 7.0));
        put(&mut value, 1, vec3(5.0, 6.0, 8.0));
        assert_eq!(read(&value).unwrap().points()[1], vec3(5.0, 6.0, 8.0));
        value["curve"] = "Handles".into();
        push(&mut value, vec3(9.0, 0.0, 0.0));
        assert_eq!(read(&value).unwrap().handles(2), [Vec3::ZERO; 2]);
        pop(&mut value);
        pop(&mut value);
        assert_eq!(
            (
                value["points"].as_array().unwrap().len(),
                value["handles"].as_array().unwrap().len()
            ),
            (1, 1)
        );
    }
}
