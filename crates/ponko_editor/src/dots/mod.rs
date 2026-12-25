//! What of a component has a size, a point or an angle that can be dragged
//! in the view: a collider's sides, how far a light reaches, the points of
//! a path. A component becomes [`Form`]s, lines with dots on them, by the
//! table in `table.rs`; a game's own by what its `#[field(handle = "..")]`
//! says (`marks.rs`). A [`Dot`] knows which number of the component it
//! stands for, so nothing here draws or knows of the pointer: that is
//! `tools/dots.rs`.

mod marks;
pub mod path;
mod table;

use ponko::prelude::*;
use serde_json::Value;

use crate::document::{Document, Id};
use crate::json::{num, nums};
use crate::schema::Catalog;
use crate::tools::motion::round_to;
use crate::{components, transform};

pub use table::{AREA, camera_area};

/// Where a form is: turned, but never stretched, so that its lengths are
/// those of the world. What scale does to a component is for the form.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: Vec3,
    pub turn: Quat,
}

impl Frame {
    pub const WORLD: Self = Self {
        origin: Vec3::ZERO,
        turn: Quat::IDENTITY,
    };

    pub fn put(&self, at: Vec3) -> Vec3 {
        self.origin + self.turn * at
    }

    pub fn back(&self, at: Vec3) -> Vec3 {
        self.turn.inverse() * (at - self.origin)
    }

    /// Whether its axes are the world's.
    fn is_upright(&self) -> bool {
        self.turn.angle_between(Quat::IDENTITY) < 1e-4
    }
}

/// Lines and dots of one component, in its [`Frame`].
#[derive(Clone, Debug)]
pub struct Form {
    pub frame: Frame,
    pub lines: Vec<Line>,
    pub dots: Vec<Dot>,
    /// Its points go around: the last is joined to the first.
    pub ring: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub points: Vec<Vec3>,
    /// Less important than the others.
    pub faint: bool,
    /// Something goes along it, from the first point to the last.
    pub goes: bool,
}

/// How a dot goes with the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Along a line.
    Along(Vec3),
    /// On the plane with this normal.
    On(Vec3),
    /// Where the pointer goes, as far away as it is.
    Free,
}

#[derive(Clone, Debug)]
pub struct Dot {
    pub at: Vec3,
    /// What it is measured from: so near to it on the screen that it can't
    /// be told apart, a dot isn't drawn, or further out for the `main` one.
    pub from: Vec3,
    pub main: bool,
    pub way: Way,
    /// What it changes: "Width".
    pub name: String,
    pub does: Does,
}

/// What a dot does to its component. Fields are JSON pointers; `per` is how
/// long 1 of the number is in the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// The distance from `from` along the way.
    Reach {
        field: String,
        per: f32,
        least: f32,
        most: f32,
    },
    /// A side of a box around `from`. The opposite one stays where it is if
    /// the component has an offset, and moves along if not.
    Side {
        field: String,
        per: f32,
        least: f32,
        /// The other sizes, for all sides together.
        others: Vec<String>,
        offset: Option<(String, f32)>,
        axis: usize,
        sign: f32,
    },
    /// A side of a box that is kept as two corners.
    Edge {
        field: String,
        other: String,
        axis: usize,
        sign: f32,
        per: f32,
        least: f32,
    },
    /// A place: two or three numbers, each with its own scale.
    Point { field: String, scale: Vec3, count: usize },
    /// The line of a path at point `i`, which is at `own`: on `side` 0 where
    /// it comes from, on 1 where it goes to.
    Bend {
        i: usize,
        side: usize,
        own: Vec3,
        scale: Vec3,
    },
    /// The angle at `from`, from `zero` on towards `side`.
    Angle {
        field: String,
        /// What is written for one radian.
        per: f32,
        least: f32,
        most: f32,
        zero: Vec3,
        side: Vec3,
    },
    /// The way from `from`, one long.
    Toward { field: String },
    /// The number that `length` is divided by to get the distance.
    Zoom { field: String, length: f32 },
}

/// The steps a drag goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    pub length: f32,
    pub angle: f32,
    /// Sides and points end on the grid of the world.
    pub on_grid: bool,
}

/// Where a dot is pulled to.
#[derive(Clone, Debug, Default)]
pub struct Pull {
    /// In the form's frame.
    pub to: Vec3,
    /// Numbers typed instead.
    pub typed: Option<Vec<f32>>,
    /// All sides grow together.
    pub even: bool,
    /// The middle stays where it is.
    pub middle: bool,
    pub steps: Option<Steps>,
}

/// A thousandth is finer than a hand on the mouse.
fn neat(v: f32) -> f32 {
    if v.abs() < 1000.0 {
        (v * 1000.0).round() / 1000.0 + 0.0
    } else {
        v
    }
}

pub fn number(value: &Value, field: &str) -> Option<f32> {
    value.pointer(field)?.as_f64().map(|v| v as f32)
}

/// Writes `to` at `field`, which may not be there yet.
fn set(value: &mut Value, field: &str, to: Value) {
    let mut slot = value;
    for key in field.split('/').skip(1) {
        if slot.is_null() {
            *slot = Value::Object(serde_json::Map::new());
        }
        let next = match slot {
            Value::Object(map) => Some(map.entry(key).or_insert(Value::Null)),
            Value::Array(list) => key.parse::<usize>().ok().and_then(|i| list.get_mut(i)),
            _ => None,
        };
        let Some(next) = next else { return };
        slot = next;
    }
    *slot = to;
}

fn put(value: &mut Value, field: &str, to: f32) {
    set(value, field, num(neat(to)));
}

/// Two or three numbers of a list.
pub fn vector(value: &Value, field: &str) -> Option<Vec3> {
    let list = value.pointer(field)?.as_array()?;
    let at = |i: usize| list.get(i).and_then(Value::as_f64).map(|v| v as f32);
    Some(vec3(at(0)?, at(1)?, at(2).unwrap_or(0.0)))
}

/// `at` on the steps along `axis`: of the world's grid where that lies along
/// the frame, else of its own.
fn stepped(at: f32, axis: usize, frame: &Frame, steps: Option<Steps>) -> f32 {
    let Some(steps) = steps else { return at };
    if steps.on_grid && frame.is_upright() {
        round_to(at + frame.origin[axis], steps.length) - frame.origin[axis]
    } else {
        round_to(at, steps.length)
    }
}

impl Dot {
    /// What the component is once the dot is pulled, `start` being what it
    /// was when the drag began, and the amount in words.
    pub fn pull(&self, start: &Value, frame: &Frame, pull: &Pull, unit: &str) -> (Value, String) {
        let mut value = start.clone();
        let one = |v: f32| format!("{} {unit}", words(v));
        let typed = pull.typed.as_ref().and_then(|t| t.first().copied());
        let text = match &self.does {
            Does::Reach {
                field,
                per,
                least,
                most,
            } => {
                let Way::Along(way) = self.way else {
                    return (value, String::new());
                };
                let far = (pull.to - self.from).dot(way) / per;
                let far = pull.steps.map_or(far, |s| round_to(far, s.length));
                let to = typed.unwrap_or(far).clamp(*least, most.max(*least));
                put(&mut value, field, to);
                one(to)
            }
            Does::Side {
                field,
                per,
                least,
                others,
                offset,
                axis,
                sign,
            } => {
                let was = number(start, field).unwrap_or(0.0);
                let stays = self.from[*axis] - sign * was * per;
                let fixed = offset.is_none() || pull.middle;
                let edge = stepped(pull.to[*axis], *axis, frame, pull.steps);
                let half = if fixed {
                    sign * (edge - self.from[*axis])
                } else {
                    sign * (edge - stays) / 2.0
                };
                let mut to = typed.unwrap_or(half / per).max(*least);
                if pull.even && was > 0.0 {
                    for other in others {
                        let size = number(start, other).unwrap_or(0.0);
                        put(&mut value, other, (size * to / was).max(*least));
                    }
                }
                to = neat(to);
                put(&mut value, field, to);
                if let (Some((offset, scale)), false) = (offset, fixed) {
                    put(&mut value, offset, (stays + sign * to * per) / scale);
                }
                if pull.even && !others.is_empty() {
                    let all = std::iter::once(field).chain(others);
                    let mut all: Vec<_> = all.map(|f| (f, number(&value, f).unwrap_or(0.0))).collect();
                    all.sort_by(|a, b| a.0.cmp(b.0));
                    let all: Vec<String> = all.iter().map(|(_, v)| words(*v)).collect();
                    format!("{} {unit}", all.join(" × "))
                } else {
                    one(to)
                }
            }
            Does::Edge {
                field,
                other,
                axis,
                sign,
                per,
                least,
            } => {
                let was = (number(start, field).unwrap_or(0.0), number(start, other).unwrap_or(0.0));
                let far = |to: f32| {
                    let from = if pull.middle {
                        f32::midpoint(was.0, was.1)
                    } else {
                        was.1
                    };
                    if sign * (to - from) < *least {
                        from + sign * least
                    } else {
                        to
                    }
                };
                let to = far(typed.unwrap_or_else(|| stepped(pull.to[*axis], *axis, frame, pull.steps) / per));
                put(&mut value, field, to);
                if pull.middle {
                    put(&mut value, other, was.0 + was.1 - to);
                }
                one(to)
            }
            Does::Bend { i, side, own, scale } => {
                let to = Vec3::from_array(std::array::from_fn(|k| {
                    let to = stepped(pull.to[k], k, frame, pull.steps) - own[k];
                    to / nonzero(scale[k])
                }));
                path::bend(&mut value, *i, *side, to, pull.middle);
                one((to * *scale).length())
            }
            Does::Point { field, scale, .. } if pull.middle && path::bends(start) => {
                let to = (pull.to - self.at) / scale.map(nonzero);
                if let Some((_, i)) = self.corner() {
                    path::pull_out(&mut value, i, to);
                }
                one((to * *scale).length())
            }
            Does::Point { field, scale, count } => {
                // It may be counted from somewhere else than the entity.
                let zero = self.at - vector(start, field).unwrap_or_default() * *scale;
                let mut to: Vec<f32> = (0..*count)
                    .map(|i| (stepped(pull.to[i], i, frame, pull.steps) - zero[i]) / nonzero(scale[i]))
                    .collect();
                for (to, typed) in to.iter_mut().zip(pull.typed.iter().flatten()) {
                    *to = *typed;
                }
                let to: Vec<f32> = to.into_iter().map(neat).collect();
                // In 2D the third number of a point is left alone.
                let mut new = nums(&to);
                let old = start.pointer(field).and_then(Value::as_array);
                if let (Some(new), Some(old)) = (new.as_array_mut(), old) {
                    new.extend(old.iter().skip(*count).cloned());
                }
                set(&mut value, field, new);
                let to: Vec<String> = to.iter().map(|v| words(*v)).collect();
                format!("{} {unit}", to.join(", "))
            }
            Does::Angle {
                field,
                per,
                least,
                most,
                zero,
                side,
            } => {
                let to = pull.to - self.from;
                let angle = to.dot(*side).atan2(to.dot(*zero));
                let angle = pull.steps.map_or(angle, |s| round_to(angle, s.angle));
                // Degrees are what one types.
                let angle = typed.map_or(angle, f32::to_radians).clamp(*least, *most);
                set(&mut value, field, num((angle * per * 1e4).round() / 1e4));
                format!("{}°", words((angle.to_degrees() * 10.0).round() / 10.0))
            }
            Does::Toward { field } => {
                let to = (pull.to - self.from).normalize_or(Vec3::Y);
                let (mut turn, mut rise) = (to.x.atan2(to.z), to.y.clamp(-1.0, 1.0).asin());
                if let Some(steps) = pull.steps {
                    (turn, rise) = (round_to(turn, steps.angle), round_to(rise, steps.angle));
                }
                let to = vec3(turn.sin() * rise.cos(), rise.sin(), turn.cos() * rise.cos());
                set(&mut value, field, nums(&to.to_array().map(neat)));
                to.to_array().map(|v| words(neat(v))).join(", ")
            }
            Does::Zoom { field, length } => {
                let far = (pull.to - self.from).length().max(1e-3);
                let to = typed.unwrap_or(length / far).clamp(0.05, 20.0);
                put(&mut value, field, (to * 100.0).round() / 100.0);
                format!("{to:.2}x")
            }
        };
        (value, text)
    }

    /// The point of a list it is, if it can be taken out: the list and the
    /// place in it.
    pub fn corner(&self) -> Option<(&str, usize)> {
        let Does::Point { field, .. } = &self.does else {
            return None;
        };
        let (list, i) = field.rsplit_once('/')?;
        Some((list, i.parse().ok()?))
    }
}

fn nonzero(v: f32) -> f32 {
    if v.abs() < 1e-6 { 1.0 } else { v }
}

/// A number as short as it can be.
fn words(v: f32) -> String {
    let text = format!("{:.3}", v + 0.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

/// The points of the list at `field` of `value` that count.
fn points(value: &Value, field: &str) -> usize {
    let long = value.pointer(field).and_then(Value::as_array).map_or(0, Vec::len);
    counter(field)
        .and_then(|count| number(value, &count))
        .map_or(long, |count| (count as usize).min(long))
}

/// Where a polygon that has room for eight points says how many it has.
fn counter(field: &str) -> Option<String> {
    let (above, last) = field.rsplit_once('/')?;
    (last == "points").then(|| format!("{above}/count"))
}

/// `value` with one more point in the list at `field`, after point `after`,
/// half way to the next one. `None` when there is no room.
pub fn with_point(value: &Value, field: &str, after: usize, at: Vec3) -> Option<Value> {
    if let Some(value) = path::with_point(value, field, after, at) {
        return Some(value);
    }
    let count = points(value, field);
    let mut value = value.clone();
    let counted = counter(field).filter(|c| number(&value, c).is_some());
    let list = value.pointer_mut(field)?.as_array_mut()?;
    let long = list.first()?.as_array()?.len();
    let new = nums(&at.to_array().map(neat)[..long.min(3)]);
    if counted.is_some() {
        if count >= list.len() {
            return None;
        }
        // One of those that don't count makes room.
        list.pop();
    }
    list.insert(after + 1, new);
    if let Some(counter) = counted {
        *value.pointer_mut(&counter)? = (count + 1).into();
    }
    Some(value)
}

/// `value` without point `i` of the list at `field`; `None` if too few would
/// be left.
pub fn without_point(value: &Value, field: &str, i: usize) -> Option<Value> {
    if path::is_path(value, field) {
        return path::without_point(value, i);
    }
    let count = points(value, field);
    let mut value = value.clone();
    let counted = counter(field).filter(|c| number(&value, c).is_some());
    if i >= count || count <= if counted.is_some() { 3 } else { 1 } {
        return None;
    }
    let list = value.pointer_mut(field)?.as_array_mut()?;
    let mut gone = list.remove(i);
    if let Some(counter) = counted {
        gone.as_array_mut()?.iter_mut().for_each(|v| *v = num(0.0));
        list.push(gone);
        *value.pointer_mut(&counter)? = (count - 1).into();
    }
    Some(value)
}

/// What the lines of a drag belong to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    /// A component of an entity.
    Entity(Id, String),
    /// One of the level's resources.
    Level(String),
}

impl Of {
    /// Its value with every field.
    pub fn value(&self, catalog: &Catalog, doc: &Document) -> Option<Value> {
        match self {
            Self::Entity(id, name) => {
                let saved = transform::whole(doc, *id, name)?;
                Some(catalog.filled(name, &saved))
            }
            Self::Level(name) => {
                let saved = doc.resources().get(name)?;
                Some(
                    catalog
                        .resource(name)
                        .map_or_else(|| saved.clone(), |c| c.filled(saved)),
                )
            }
        }
    }
}

/// The forms of component `name` of `id`.
pub fn of(catalog: &Catalog, doc: &Document, id: Id, name: &str, solid: bool) -> Vec<Form> {
    let row = table::ROWS.iter().find(|row| row.0 == name);
    // Most have none, and are asked in every frame.
    if row.is_none() && !catalog.get(name).is_some_and(|c| c.handles) {
        return Vec::new();
    }
    let of = Of::Entity(id, name.to_string());
    let Some(value) = of.value(catalog, doc) else {
        return Vec::new();
    };
    if let Some((_, forms)) = row {
        let value = &value;
        return forms(&table::Asked { doc, id, value, solid }).unwrap_or_default();
    }
    let schema = catalog.get(name).and_then(|c| c.schema.as_ref());
    schema.map_or_else(Vec::new, |schema| {
        marks::forms(schema, &value, table::place(doc, id, solid), solid)
    })
}

/// The names of the components of `id` that may have forms.
pub fn names(doc: &Document, id: Id) -> Vec<String> {
    components::names(doc, id).map(str::to_string).collect()
}

/// Where the look of a level has the 3D camera start: the place, the turn,
/// and how much it sees from top to bottom in degrees.
pub fn start_3d(look: &Value) -> Option<(Vec3, Quat, f32)> {
    let at = vector(look, "/camera/position")?;
    let to = vector(look, "/camera/look_at").map(|to| to - at);
    let to = to.and_then(Vec3::try_normalize).unwrap_or(Vec3::NEG_Z);
    // First around, then up or down: it never leans.
    let turn = Quat::from_rotation_y((-to.x).atan2(-to.z)) * Quat::from_rotation_x(to.y.clamp(-1.0, 1.0).asin());
    Some((at, turn, number(look, "/camera/view").unwrap_or(60.0)))
}

/// The same for the 2D camera: the middle of its picture, and its zoom.
pub fn start_2d(look: &Value, window: Vec2) -> Option<(Vec2, f32)> {
    let center = vector(look, "/camera_2d/center").map(Vec3::truncate);
    let zoom = number(look, "/camera_2d/zoom");
    if center.is_none() && zoom.is_none() {
        return None;
    }
    let zoom = zoom.unwrap_or(1.0).max(0.01);
    Some((center.unwrap_or(window / 2.0), zoom))
}

pub use table::{Place, camera, place};

/// A closed line through `points`.
fn closed(mut points: Vec<Vec3>) -> Line {
    points.extend(points.first().copied());
    open(points, false)
}

fn open(points: Vec<Vec3>, faint: bool) -> Line {
    Line {
        points,
        faint,
        goes: false,
    }
}

/// Parts of a circle.
const ROUND: usize = 48;

/// From angle `from` to `to` around `middle`, `x` being at 0.
fn arc(middle: Vec3, x: Vec3, y: Vec3, [from, to]: [f32; 2]) -> Vec<Vec3> {
    let parts = ((to - from).abs() / std::f32::consts::TAU * ROUND as f32)
        .ceil()
        .max(1.0) as usize;
    let at = |i: usize| {
        let (sin, cos) = (from + (to - from) * i as f32 / parts as f32).sin_cos();
        middle + x * cos + y * sin
    };
    (0..=parts).map(at).collect()
}

fn circle(middle: Vec3, x: Vec3, y: Vec3) -> Line {
    open(arc(middle, x, y, [0.0, std::f32::consts::TAU]), false)
}

/// A circle, or a ball of three.
fn ball(middle: Vec3, radius: f32, solid: bool) -> Vec<Line> {
    let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * radius);
    if solid {
        vec![circle(middle, x, y), circle(middle, x, z), circle(middle, z, y)]
    } else {
        vec![circle(middle, x, y)]
    }
}

/// The lines of a box from corner `min` to `max`, or of a rectangle.
fn cuboid(min: Vec3, max: Vec3, solid: bool) -> Vec<Line> {
    let ring = |z: f32| {
        closed(vec![
            vec3(min.x, min.y, z),
            vec3(max.x, min.y, z),
            vec3(max.x, max.y, z),
            vec3(min.x, max.y, z),
        ])
    };
    if !solid {
        return vec![ring(0.0)];
    }
    let post = |x: f32, y: f32| open(vec![vec3(x, y, min.z), vec3(x, y, max.z)], false);
    vec![
        ring(min.z),
        ring(max.z),
        post(min.x, min.y),
        post(max.x, min.y),
        post(max.x, max.y),
        post(min.x, max.y),
    ]
}

/// The axes there are, each with its both directions.
fn sides(solid: bool) -> impl Iterator<Item = (usize, f32)> {
    (0..if solid { 3 } else { 2 }).flat_map(|axis| [(axis, 1.0), (axis, -1.0)])
}

fn unit(axis: usize) -> Vec3 {
    let mut unit = Vec3::ZERO;
    unit[axis] = 1.0;
    unit
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(origin: Vec3) -> Frame {
        Frame {
            origin,
            turn: Quat::IDENTITY,
        }
    }

    /// The dot of a form with this name that lies furthest along `way`.
    fn dot(forms: &[Form], name: &str, way: Vec3) -> (Frame, Dot) {
        let dots = forms
            .iter()
            .flat_map(|f| f.dots.iter().map(move |d| (f.frame, d.clone())));
        dots.filter(|(_, d)| d.name == name)
            .max_by(|a, b| a.1.at.dot(way).total_cmp(&b.1.at.dot(way)))
            .unwrap()
    }

    fn collider(shape: Value, scale: Vec3) -> (Value, Vec<Form>) {
        let value = json!({ "shape": shape, "offset": [0.0, 0.0] });
        let forms = table::collider(&value, at(vec3(3.0, 0.0, 0.0)), scale, false).unwrap();
        (value, forms)
    }

    #[test]
    fn a_side_of_a_scaled_box_goes_to_the_grid_and_the_other_side_stays() {
        let (value, forms) = collider(json!({ "Rect": { "size": [10.0, 4.0] } }), vec3(2.0, 1.0, 1.0));
        let (frame, right) = dot(&forms, "Width", Vec3::X);
        assert_eq!(right.at, vec3(10.0, 0.0, 0.0));
        let steps = Some(Steps {
            length: 8.0,
            angle: 0.1,
            on_grid: true,
        });
        let pull = |to: f32, middle: bool, even: bool| {
            let to = vec3(to, 1.0, 0.0);
            let pull = Pull {
                to,
                middle,
                even,
                steps,
                ..Pull::default()
            };
            right.pull(&value, &frame, &pull, "px").0
        };
        // The world's 16 is 13 from here: 23 wide, 11.5 of the component's.
        let wider = pull(12.0, false, false);
        assert_eq!(wider["shape"], json!({ "Rect": { "size": [11.5, 4.0] } }));
        assert_eq!(wider["offset"], json!([0.75, 0.0]));
        let both = pull(12.0, true, false);
        assert_eq!(both["shape"]["Rect"]["size"][0], json!(13.0));
        assert_eq!(both["offset"], json!([0.0, 0.0]));
        assert_eq!(pull(12.0, false, true)["shape"]["Rect"]["size"], json!([11.5, 4.6]));
        let through = pull(-500.0, false, false);
        assert!(
            number(&through, "/shape/Rect/size/0").unwrap() > 0.0,
            "never through zero"
        );
    }

    #[test]
    fn a_cylinder_may_be_wider_than_high() {
        let value = json!({ "shape": { "Cylinder": { "height": 1.0, "radius": 0.5 } }, "offset": [0.0, 0.0, 0.0] });
        let forms = table::collider(&value, at(Vec3::ZERO), vec3(1.0, 2.0, 1.0), true).unwrap();
        let pull = |name: &str, way: Vec3, to: f32| {
            let (frame, dot) = dot(&forms, name, way);
            assert!(dot.at.dot(way) > 0.0, "{name}");
            let pull = Pull {
                to: way * to,
                ..Pull::default()
            };
            dot.pull(&value, &frame, &pull, "m").0
        };
        let wide = pull("Radius", Vec3::X, 4.0);
        assert_eq!(wide["shape"], json!({ "Cylinder": { "height": 1.0, "radius": 4.0 } }));
        // The top goes to 2 m, the bottom stays at -1: 3 m, half of it before the scale.
        let high = pull("Height", Vec3::Y, 2.0);
        assert_eq!(high["shape"], json!({ "Cylinder": { "height": 1.5, "radius": 0.5 } }));
        assert_eq!(high["offset"][1], json!(0.25));
    }

    #[test]
    fn a_typed_number_is_exactly_that_of_the_component() {
        let (value, forms) = collider(json!({ "Circle": { "radius": 5.0 } }), Vec3::splat(3.0));
        let (frame, dot) = dot(&forms, "Radius", Vec3::X);
        assert_eq!(dot.at.x, 15.0);
        let pull = Pull {
            typed: Some(vec![7.0]),
            ..Pull::default()
        };
        let (to, text) = dot.pull(&value, &frame, &pull, "px");
        assert_eq!((to["shape"]["Circle"]["radius"].clone(), &*text), (json!(7.0), "7 px"));
    }

    #[test]
    fn points_of_a_polygon_come_and_go_but_three_stay() {
        let corners = json!([
            [0.0, 0.0],
            [8.0, 0.0],
            [8.0, 8.0],
            [0.0, 0.0],
            [0.0, 0.0],
            [0.0, 0.0],
            [0.0, 0.0],
            [0.0, 0.0]
        ]);
        let value = json!({ "points": corners, "count": 3 });
        let more = with_point(&value, "/points", 1, vec3(9.0, 4.0, 0.0)).unwrap();
        assert_eq!(more["count"], 4);
        assert_eq!(more["points"][2], json!([9.0, 4.0]));
        assert_eq!(more["points"].as_array().unwrap().len(), 8);
        assert_eq!(without_point(&more, "/points", 2), Some(value.clone()));
        assert_eq!(without_point(&value, "/points", 0), None);
        let path = json!({ "way": [[0.0, 0.0], [5.0, 5.0]] });
        assert_eq!(
            with_point(&path, "/way", 1, Vec3::ONE).unwrap()["way"][2],
            json!([1.0, 1.0])
        );
        assert_eq!(without_point(&path, "/way", 1), Some(json!({ "way": [[0.0, 0.0]] })));
    }

    #[test]
    fn another_shape_than_the_usual_one_stays_alone() {
        let mut catalog = Catalog::default();
        catalog.add(&crate::stage::components(), false);
        let circle = json!({ "shape": { "Circle": { "radius": 5.0 } } });
        let filled = catalog.filled("Collider", &circle);
        assert_eq!(filled["shape"], circle["shape"]);
        assert_eq!(filled["density"], json!(1.0));
    }

    #[test]
    fn what_a_game_marks_gets_dots() {
        let schema = json!({ "type": "object", "properties": {
            "sight": { "type": "number", "x-ponko-handle": "radius" },
            "door": { "type": "array", "items": { "type": "number" }, "x-ponko-handle": "point" },
            "room": { "type": "array", "items": { "type": "number" }, "x-ponko-handle": "box" },
            "walk": { "type": "array", "x-ponko-handle": "points" },
            "zone": { "anyOf": [{ "type": "object" }, { "type": "null" }], "x-ponko-handle": "box" },
            "other": { "type": "number" }
        } });
        let value = json!({
            "sight": 40.0, "door": [5.0, 6.0], "room": [20.0, 10.0], "walk": [[0.0, 0.0], [9.0, 0.0]],
            "zone": { "min": [0.0, 0.0], "max": [50.0, 40.0] }, "other": 3.0
        });
        let place = table::Place {
            frame: at(vec3(100.0, 0.0, 0.0)),
            scale: Vec3::ONE,
        };
        let forms = marks::forms(&schema, &value, Some(place), false);
        let dots: usize = forms.iter().map(|f| f.dots.len()).sum();
        assert_eq!(dots, 4 + 1 + 4 + 2 + 4);
        let pulled = |name: &str, way: Vec3, to: Vec3| {
            let (frame, dot) = dot(&forms, name, way);
            let to = Pull { to, ..Pull::default() };
            dot.pull(&value, &frame, &to, "px").0
        };
        assert_eq!(pulled("Sight", Vec3::X, vec3(50.0, 3.0, 0.0))["sight"], json!(50.0));
        assert_eq!(pulled("Door", Vec3::X, vec3(7.0, 8.0, 0.0))["door"], json!([7.0, 8.0]));
        assert_eq!(
            pulled("Room", Vec3::X, vec3(20.0, 0.0, 0.0))["room"],
            json!([40.0, 10.0])
        );
        assert_eq!(
            pulled("Walk", Vec3::X, vec3(9.0, 9.0, 0.0))["walk"][1],
            json!([9.0, 9.0])
        );
        let zone = pulled("Zone", Vec3::Y, vec3(0.0, 60.0, 0.0));
        assert_eq!(zone["zone"], json!({ "min": [0.0, 0.0], "max": [50.0, 60.0] }));
    }
}
