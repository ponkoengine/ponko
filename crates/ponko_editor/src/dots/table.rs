//! Which numbers of the engine's components are dragged by which dots. A
//! new component is a row in [`ROWS`]; one whose marks say enough needs
//! none.

use serde_json::Value;

use super::{
    Does, Dot, Form, Frame, Line, Vec3, Way, arc, ball, circle, closed, cuboid, number, open, sides, unit, vector,
};
use crate::document::{Document, Id};
use crate::tools::motion::Pose;
use ponko::prelude::*;

/// A component that is asked for its forms.
pub struct Asked<'a> {
    pub doc: &'a Document,
    pub id: Id,
    /// With every field.
    pub value: &'a Value,
    /// Whether the level is seen in 3D.
    pub solid: bool,
}

/// Where an entity is, its scale apart.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub frame: Frame,
    pub scale: Vec3,
}

pub fn place(doc: &Document, id: Id, solid: bool) -> Option<Place> {
    Some(match Pose::of(doc, id, solid)? {
        Pose::Flat(at) => Place {
            frame: Frame {
                origin: at.position.extend(0.0),
                turn: Quat::from_rotation_z(at.rotation),
            },
            scale: at.scale.extend(1.0),
        },
        Pose::Solid(at) => Place {
            frame: Frame {
                origin: at.position,
                turn: at.rotation,
            },
            scale: at.scale,
        },
    })
}

/// A room for the camera.
pub const AREA: &str = "CameraArea2D";

type Row = (&'static str, fn(&Asked) -> Option<Vec<Form>>);

/// Components whose marks don't say it all, and those that are as large
/// whatever the scale of their entity is.
pub const ROWS: [Row; 23] = [
    ("Collider", |a| {
        let place = a.place()?;
        collider(a.value, place.frame, place.scale, false).filter(|_| !a.solid)
    }),
    ("Collider3D", |a| {
        let place = a.place()?;
        collider(a.value, place.frame, place.scale, true).filter(|_| a.solid)
    }),
    ("Character3D", character),
    (AREA, |a| {
        let place = a.place().filter(|_| !a.solid)?;
        camera_area(a.value, place).map(|form| vec![form])
    }),
    ("PointLight2D", |a| a.around(&[("/range", "Range")])),
    ("PointLight3D", |a| a.around(&[("/range", "Range")])),
    ("Usable", |a| a.around(&[("/within", "Within")])),
    ("ColliderFocus", |a| a.around(&[("/radius", "Radius")])),
    ("AudioSource2D", |a| {
        a.around(&[("/near", "Full volume"), ("/far", "Silence")])
    }),
    ("AudioSource3D", |a| {
        a.around(&[("/min_distance", "Full volume"), ("/max_distance", "Silence")])
    }),
    ("SpotLight2D", spot_2d),
    ("SpotLight3D", spot_3d),
    ("ParticleEmitter2D", emitter),
    ("ParticleEmitter3D", emitter),
    ("Decal3D", decal),
    ("ReflectionProbe3D", probe),
    ("Water", water),
    ("Joint2D", joint),
    ("Joint3D", joint),
    ("Vehicle3D", vehicle),
    ("MovingPlatform", platform),
    ("Path", super::path::forms),
    // Where it is belongs to the move tool.
    ("AttachToJoint", |_| None),
];

const SIZES: [&str; 3] = ["Width", "Height", "Depth"];
/// The thinnest a box gets, in pixels and in meters.
const THIN: [f32; 2] = [1.0, 0.01];

fn thin(solid: bool) -> f32 {
    THIN[usize::from(solid)]
}

impl Asked<'_> {
    fn place(&self) -> Option<Place> {
        place(self.doc, self.id, self.solid)
    }

    /// Balls around the entity, the second one around the first.
    fn around(&self, fields: &[(&str, &str)]) -> Option<Vec<Form>> {
        let frame = Frame {
            turn: Quat::IDENTITY,
            ..self.place()?.frame
        };
        let radii: Vec<f32> = fields
            .iter()
            .map(|(field, _)| number(self.value, field).unwrap_or(0.0))
            .collect();
        let form = |i: usize| {
            let (field, name) = fields[i];
            let least = if i > 0 { radii[i - 1] } else { 0.0 };
            let most = radii.get(i + 1).copied().unwrap_or(f32::MAX);
            Form {
                frame,
                lines: ball(Vec3::ZERO, radii[i], self.solid),
                dots: radius(field, name, Vec3::ZERO, [1.0; 3], radii[i], [least, most], self.solid),
                ring: false,
            }
        };
        Some((0..fields.len()).map(form).collect())
    }
}

/// Dots all around for one radius; `per` is how long 1 of it is along each
/// axis.
pub fn radius(
    field: &str,
    name: &str,
    middle: Vec3,
    per: [f32; 3],
    radius: f32,
    [least, most]: [f32; 2],
    solid: bool,
) -> Vec<Dot> {
    let dot = |(axis, sign): (usize, f32)| Dot {
        at: middle + unit(axis) * sign * radius * per[axis],
        from: middle,
        main: (axis, sign) == (0, 1.0),
        way: Way::Along(unit(axis) * sign),
        name: name.to_string(),
        does: Does::Reach {
            field: field.to_string(),
            per: per[axis].max(1e-6),
            least,
            most,
        },
    };
    sides(solid).map(dot).collect()
}

/// Dots on the sides of a box with its full size at `size`.
pub fn sized(value: &Value, size: &str, offset: Option<&str>, middle: Vec3, scale: Vec3, solid: bool) -> Vec<Dot> {
    let field = |axis: usize| format!("{size}/{axis}");
    let axes = if solid { 3 } else { 2 };
    let dot = |(axis, sign): (usize, f32)| {
        let per = scale[axis].abs().max(1e-6) / 2.0;
        let half = number(value, &field(axis)).unwrap_or(0.0) * per;
        Dot {
            at: middle + unit(axis) * sign * half,
            from: middle,
            main: sign > 0.0,
            way: Way::Along(unit(axis)),
            name: SIZES[axis].to_string(),
            does: Does::Side {
                field: field(axis),
                per,
                least: thin(solid),
                others: (0..axes).filter(|&i| i != axis).map(field).collect(),
                offset: offset.map(|offset| (format!("{offset}/{axis}"), signed(scale[axis]))),
                axis,
                sign,
            },
        }
    };
    sides(solid).map(dot).collect()
}

/// A room for the camera, upright however its entity is turned.
pub fn camera_area(value: &Value, place: Place) -> Option<Form> {
    let middle = vector(value, "/offset").unwrap_or_default() * place.scale;
    let size = value.get("size").is_none().then_some(vec3(640.0, 360.0, 0.0));
    let half = size.or_else(|| vector(value, "/size"))? * place.scale.abs() / 2.0;
    Some(Form {
        frame: Frame {
            turn: Quat::IDENTITY,
            ..place.frame
        },
        lines: cuboid(middle - half, middle + half, false),
        dots: sized(value, "/size", Some("/offset"), middle, place.scale, false),
        ring: false,
    })
}

fn signed(scale: f32) -> f32 {
    if scale == 0.0 { 1.0 } else { scale }
}

pub fn point(field: &str, name: &str, at: Vec3, scale: Vec3, solid: bool) -> Dot {
    Dot {
        at,
        from: at,
        main: true,
        way: if solid { Way::Free } else { Way::On(Vec3::Z) },
        name: name.to_string(),
        does: Does::Point {
            field: field.to_string(),
            scale,
            count: if solid { 3 } else { 2 },
        },
    }
}

/// An angle that opens from `zero` to `side`, with a dot `far` away there.
fn angle(field: &str, name: &str, [zero, side]: [Vec3; 2], [least, most]: [f32; 2], far: f32, now: f32) -> Dot {
    Dot {
        at: (zero * now.cos() + side * now.sin()) * far,
        from: Vec3::ZERO,
        main: true,
        way: Way::On(zero.cross(side)),
        name: name.to_string(),
        does: Does::Angle {
            field: field.to_string(),
            per: 1.0,
            least,
            most,
            zero,
            side,
        },
    }
}

pub fn collider(value: &Value, frame: Frame, scale: Vec3, solid: bool) -> Option<Vec<Form>> {
    let middle = vector(value, "/offset").unwrap_or_default() * scale;
    let by = scale.abs();
    let (shape, _) = value.get("shape")?.as_object()?.iter().next()?;
    let at = |field: &str| format!("/shape/{shape}/{field}");
    let largest = if solid { by.max_element() } else { by.x.max(by.y) };
    let mut ring = false;
    let (lines, mut dots) = match shape.as_str() {
        "Circle" | "Sphere" => {
            let now = number(value, &at("radius"))?;
            let least = thin(solid) / largest.max(1e-6);
            (
                ball(middle, now * largest, solid),
                radius(
                    &at("radius"),
                    "Radius",
                    middle,
                    [largest; 3],
                    now,
                    [least, f32::MAX],
                    solid,
                ),
            )
        }
        "Rect" | "Cuboid" => {
            let half = vector(value, &at("size"))? * by / 2.0;
            (
                cuboid(middle - half, middle + half, solid),
                sized(value, &at("size"), Some("/offset"), middle, scale, solid),
            )
        }
        "Capsule" | "Cylinder" => {
            let flat = shape == "Cylinder";
            let (high, wide) = (number(value, &at("height"))?, number(value, &at("radius"))?);
            let across = if solid { by.x.max(by.z) } else { by.x };
            let round = wide * across;
            // A capsule is at least as high as its round ends.
            let least = if flat { thin(solid) } else { round };
            let half = (high * by.y / 2.0).max(least);
            let per = by.y.max(1e-6) / 2.0;
            let end = |sign: f32| Dot {
                at: middle + Vec3::Y * sign * half,
                from: middle,
                main: sign > 0.0,
                way: Way::Along(Vec3::Y),
                name: "Height".into(),
                does: Does::Side {
                    field: at("height"),
                    per,
                    least: least / per,
                    others: Vec::new(),
                    offset: Some(("/offset/1".into(), signed(scale.y))),
                    axis: 1,
                    sign,
                },
            };
            let most = if flat { f32::MAX } else { half / across.max(1e-6) };
            let limits = [thin(solid) / across.max(1e-6), most];
            let per = [across, 0.0, across];
            let sideways = radius(&at("radius"), "Radius", middle, per, wide, limits, solid);
            let sideways = sideways.into_iter().filter(|dot| dot.way != Way::Along(Vec3::Y));
            let sideways = sideways.filter(|dot| dot.way != Way::Along(Vec3::NEG_Y));
            let lines = if flat {
                cylinder(middle, half, round)
            } else {
                capsule(middle, half, round, solid)
            };
            (lines, [end(1.0), end(-1.0)].into_iter().chain(sideways).collect())
        }
        "Polygon" => {
            let field = at("points");
            let points: Vec<Vec3> = (0..super::points(value, &field))
                .filter_map(|i| vector(value, &format!("{field}/{i}")))
                .map(|p| p * scale)
                .collect();
            ring = true;
            // What counts is the hull around them all.
            let hull = crate::fit::hull(&points.iter().map(|p| p.truncate()).collect::<Vec<_>>());
            let line = hull.into_iter().map(|p| middle + p.extend(0.0)).collect();
            let dot = |(i, p): (usize, &Vec3)| {
                let mut dot = point(&format!("{field}/{i}"), "Point", middle + *p, scale, solid);
                // It is counted from the middle, wherever that is.
                dot.from = middle;
                dot
            };
            (vec![closed(line)], points.iter().enumerate().map(dot).collect())
        }
        // A mesh has the size of its file.
        _ => (Vec::new(), Vec::new()),
    };
    dots.push(point("/offset", "Offset", middle, scale, solid));
    Some(vec![Form {
        frame,
        lines,
        dots,
        ring,
    }])
}

fn cylinder(middle: Vec3, half: f32, round: f32) -> Vec<Line> {
    let up = Vec3::Y * half;
    let [x, z] = [Vec3::X * round, Vec3::Z * round];
    let mut lines = vec![circle(middle + up, x, z), circle(middle - up, x, z)];
    let side = |side: Vec3| open(vec![middle + side - up, middle + side + up], false);
    lines.extend([x, -x, z, -z].map(side));
    lines
}

fn capsule(middle: Vec3, half: f32, round: f32, solid: bool) -> Vec<Line> {
    use std::f32::consts::PI;
    let up = Vec3::Y * (half - round);
    let around = |side: Vec3| {
        let mut points = arc(middle + up, side * round, Vec3::Y * round, [0.0, PI]);
        points.extend(arc(middle - up, side * round, Vec3::Y * round, [PI, 2.0 * PI]));
        closed(points)
    };
    if !solid {
        return vec![around(Vec3::X)];
    }
    let [x, z] = [Vec3::X * round, Vec3::Z * round];
    vec![
        around(Vec3::X),
        around(Vec3::Z),
        circle(middle + up, x, z),
        circle(middle - up, x, z),
    ]
}

/// A capsule that stands on the entity's position.
fn character(a: &Asked) -> Option<Vec<Form>> {
    let place = a.place().filter(|_| a.solid)?;
    let by = place.scale.abs().max(Vec3::splat(1e-6));
    let across = by.x.max(by.z);
    let (high, wide) = (number(a.value, "/height")?, number(a.value, "/radius")?);
    let round = wide * across;
    let half = (high * by.y / 2.0).max(round);
    let middle = Vec3::Y * half;
    let limits = [0.01 / across, half / across];
    let mut dots = radius("/radius", "Radius", middle, [across; 3], wide, limits, true);
    dots.retain(|dot| !matches!(dot.way, Way::Along(way) if way.y != 0.0));
    dots.push(Dot {
        at: middle * 2.0,
        from: Vec3::ZERO,
        main: true,
        way: Way::Along(Vec3::Y),
        name: "Height".into(),
        does: Does::Reach {
            field: "/height".into(),
            per: by.y,
            least: 2.0 * round / by.y,
            most: f32::MAX,
        },
    });
    Some(vec![Form {
        frame: place.frame,
        lines: capsule(middle, half, round, true),
        dots,
        ring: false,
    }])
}

fn spot_2d(a: &Asked) -> Option<Vec<Form>> {
    let frame = a.place()?.frame;
    let (far, wide) = (number(a.value, "/range")?, number(a.value, "/outer_angle")?);
    let mut edge = arc(Vec3::ZERO, Vec3::X * far, Vec3::Y * far, [-wide, wide]);
    if wide < std::f32::consts::PI - 1e-3 {
        edge.insert(0, Vec3::ZERO);
    }
    let mut dots = radius("/range", "Range", Vec3::ZERO, [1.0; 3], far, [0.0, f32::MAX], false);
    dots.truncate(1);
    for side in [Vec3::Y, Vec3::NEG_Y] {
        let limits = [0.01, std::f32::consts::PI];
        dots.push(angle("/outer_angle", "Cone", [Vec3::X, side], limits, far, wide));
    }
    Some(vec![Form {
        frame,
        lines: vec![closed(edge)],
        dots,
        ring: false,
    }])
}

/// A cone from the middle along `way`, `wide` open to each side: its lines.
fn cone(way: Vec3, across: [Vec3; 2], far: f32, wide: f32, faint: bool) -> Vec<Line> {
    let [x, y] = across.map(|v| v * far * wide.sin());
    let middle = way * far * wide.cos();
    let mut lines = vec![circle(middle, x, y)];
    lines.extend([x, -x, y, -y].map(|to| open(vec![Vec3::ZERO, middle + to], faint)));
    lines[0].faint = faint;
    lines
}

fn spot_3d(a: &Asked) -> Option<Vec<Form>> {
    let frame = a.place()?.frame;
    let of = |field: &str| number(a.value, field);
    let (far, inner, outer) = (of("/range")?, of("/inner_angle")?, of("/outer_angle")?);
    let across = [Vec3::X, Vec3::Y];
    let mut lines = cone(Vec3::NEG_Z, across, far, outer, false);
    lines.push(Line {
        faint: true,
        ..cone(Vec3::NEG_Z, across, far, inner, true).swap_remove(0)
    });
    lines.push(open(vec![Vec3::ZERO, Vec3::NEG_Z * far], true));
    let mut dots = vec![Dot {
        at: Vec3::NEG_Z * far,
        from: Vec3::ZERO,
        main: true,
        way: Way::Along(Vec3::NEG_Z),
        name: "Range".into(),
        does: Does::Reach {
            field: "/range".into(),
            per: 1.0,
            least: 0.0,
            most: f32::MAX,
        },
    }];
    for (side, turned) in [(Vec3::X, Vec3::Y), (Vec3::NEG_X, Vec3::NEG_Y)] {
        let ways = [Vec3::NEG_Z, side];
        dots.push(angle("/outer_angle", "Outer cone", ways, [inner, 1.5], far, outer));
        let ways = [Vec3::NEG_Z, turned];
        dots.push(angle("/inner_angle", "Inner cone", ways, [0.0, outer], far, inner));
    }
    Some(vec![Form {
        frame,
        lines,
        dots,
        ring: false,
    }])
}

/// How far particles get, about: where the dots of their way are.
fn travel(value: &Value, solid: bool) -> f32 {
    let middle = |field: &str| {
        let ends = [format!("{field}/0"), format!("{field}/1")].map(|f| number(value, &f).unwrap_or(0.0));
        f32::midpoint(ends[0], ends[1])
    };
    let far = middle("/speed") * middle("/lifetime");
    if solid {
        far.clamp(0.6, 6.0)
    } else {
        far.clamp(32.0, 400.0)
    }
}

fn emitter(a: &Asked) -> Option<Vec<Form>> {
    let place = a.place()?;
    let solid = a.solid;
    let far = travel(a.value, solid);
    let up = if solid { Vec3::Y } else { Vec3::NEG_Y };
    let shape = a.value.get("shape")?;
    let kind = shape
        .as_object()
        .and_then(|s| s.keys().next())
        .map_or("point", String::as_str);
    let at = |field: &str| format!("/shape/{kind}/{field}");
    let by = place.scale.abs().max(Vec3::splat(1e-6));
    let mut upwards = true;
    let (mut lines, mut dots) = match kind {
        "circle" | "sphere" => {
            upwards = false;
            let now = number(a.value, &at("radius"))?;
            let mut lines = ball(Vec3::ZERO, now, solid);
            for line in &mut lines {
                line.points.iter_mut().for_each(|p| *p *= by);
            }
            let dots = radius(
                &at("radius"),
                "Radius",
                Vec3::ZERO,
                by.into(),
                now,
                [0.0, f32::MAX],
                solid,
            );
            (lines, dots)
        }
        "rect" | "box" => {
            let half = vector(a.value, &at("size"))? * by / 2.0;
            let dots = sized(a.value, &at("size"), None, Vec3::ZERO, place.scale, solid);
            (cuboid(-half, half, solid), dots)
        }
        "cone" => {
            let wide = number(a.value, &at("angle"))?;
            let limits = [0.0, std::f32::consts::PI];
            let dot = |side: Vec3| angle(&at("angle"), "Cone", [up, side], limits, far, wide);
            let lines = if solid {
                cone(up, [Vec3::X, Vec3::Z], far, wide, false)
            } else {
                let mut edge = arc(Vec3::ZERO, up * far, Vec3::X * far, [-wide, wide]);
                edge.insert(0, Vec3::ZERO);
                vec![closed(edge)]
            };
            (lines, vec![dot(Vec3::X), dot(Vec3::NEG_X)])
        }
        _ => (Vec::new(), Vec::new()),
    };
    // Which way they go, where one way is said.
    let direction = a.value.get("direction");
    let axis = vector(a.value, "/direction/axis").and_then(Vec3::try_normalize);
    if let Some(axis) = axis {
        lines.push(arrow(axis * far));
        dots.push(Dot {
            at: axis * far,
            from: Vec3::ZERO,
            main: true,
            way: Way::Free,
            name: "Direction".into(),
            does: Does::Toward {
                field: "/direction/axis".into(),
            },
        });
    } else if upwards && kind != "cone" && direction.is_none_or(|d| d == "shape") {
        lines.push(arrow(up * far));
    }
    Some(vec![Form {
        frame: place.frame,
        lines,
        dots,
        ring: false,
    }])
}

/// A line from the middle to `to`, with a head.
fn arrow(to: Vec3) -> Line {
    let side = to.any_orthogonal_vector().normalize_or_zero() * to.length() * 0.06;
    let side = if to.z == 0.0 {
        Vec3::Z.cross(to).normalize_or_zero() * side.length()
    } else {
        side
    };
    let neck = to * 0.88;
    open(vec![Vec3::ZERO, to, neck + side, to, neck - side], true)
}

fn decal(a: &Asked) -> Option<Vec<Form>> {
    let place = a.place().filter(|_| a.solid)?;
    let half = vector(a.value, "/size")? * place.scale.abs() / 2.0;
    let mut lines = cuboid(-half, half, true);
    // It is printed this way.
    lines.push(arrow(Vec3::NEG_Z * half.z));
    Some(vec![Form {
        frame: place.frame,
        lines,
        dots: sized(a.value, "/size", None, Vec3::ZERO, place.scale, true),
        ring: false,
    }])
}

/// A box that is never turned or scaled.
fn probe(a: &Asked) -> Option<Vec<Form>> {
    let place = a.place().filter(|_| a.solid)?;
    let half = vector(a.value, "/size")? / 2.0;
    Some(vec![Form {
        frame: Frame {
            turn: Quat::IDENTITY,
            ..place.frame
        },
        lines: cuboid(-half, half, true),
        dots: sized(a.value, "/size", None, Vec3::ZERO, Vec3::ONE, true),
        ring: false,
    }])
}

/// The area of a lake, which lies flat however its entity is turned or
/// scaled. A sea has none.
fn water(a: &Asked) -> Option<Vec<Form>> {
    let place = a.place().filter(|_| a.solid)?;
    if a.value.pointer("/desc/follow_camera") == Some(&Value::Bool(true)) {
        return Some(Vec::new());
    }
    let side = |axis: usize| number(a.value, &format!("/desc/size/{axis}"));
    let half = vec3(side(0)?, side(1)?, 0.0) / 2.0;
    Some(vec![Form {
        frame: Frame {
            // Its height is the depth of the area.
            turn: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            ..place.frame
        },
        lines: cuboid(-half, half, false),
        dots: sized(a.value, "/desc/size", None, Vec3::ZERO, Vec3::ONE, false),
        ring: false,
    }])
}

fn vehicle(a: &Asked) -> Option<Vec<Form>> {
    let place = a.place().filter(|_| a.solid)?;
    let count = number(a.value, "/wheel_count")? as usize;
    let wheel = |i: usize| {
        let field = format!("/wheels/{i}/position");
        let at = vector(a.value, &field)? * place.scale;
        Some(point(&field, "Wheel", at, place.scale, true))
    };
    Some(vec![Form {
        frame: place.frame,
        lines: Vec::new(),
        dots: (0..count).filter_map(wheel).collect(),
        ring: false,
    }])
}

/// Its points are places in the world.
fn platform(a: &Asked) -> Option<Vec<Form>> {
    let points = path(a.value, "/points", Vec3::ONE, a.solid);
    let line = points.iter().map(|dot| dot.at).collect();
    Some(vec![Form {
        frame: Frame::WORLD,
        lines: vec![open(line, false)],
        dots: points,
        ring: false,
    }])
}

/// A dot for each point of a list.
pub fn path(value: &Value, field: &str, scale: Vec3, solid: bool) -> Vec<Dot> {
    let dot = |i: usize| {
        let field = format!("{field}/{i}");
        let mut at = vector(value, &field)? * scale;
        if !solid {
            at.z = 0.0;
        }
        Some(point(&field, "Point", at, scale, solid))
    };
    (0..super::points(value, field)).filter_map(dot).collect()
}

/// How large the angles of a joint are drawn, in pixels and in meters.
const JOINT: [f32; 2] = [40.0, 0.6];

fn joint(a: &Asked) -> Option<Vec<Form>> {
    let large = JOINT[usize::from(a.solid)];
    // It lies in the bodies, whatever their scale is.
    let body = |field: &str| {
        let id = a.value.get(field)?.as_u64()?;
        Some(place(a.doc, id, a.solid)?.frame)
    };
    // A frame on a body that says where it is.
    let inner = |field: &str| {
        let frame = a.value.get(field).filter(|frame| !frame.is_null())?;
        let turn = match frame.get("rotation") {
            Some(Value::Array(list)) => {
                let list: Vec<f32> = list.iter().filter_map(|v| Some(v.as_f64()? as f32)).collect();
                list.try_into().ok().map(|list| Quat::from_array(list).normalize())
            }
            Some(turn) => turn.as_f64().map(|turn| Quat::from_rotation_z(turn as f32)),
            None => None,
        };
        Some((
            vector(frame, "/position").unwrap_or_default(),
            turn.unwrap_or(Quat::IDENTITY),
        ))
    };
    let (on_a, on_b) = (body("body_a")?, body("body_b"));
    let at = |on: Frame, (at, turn): (Vec3, Quat)| Frame {
        origin: on.put(at),
        turn: on.turn * turn,
    };
    let rope = a.value.get("distance").is_some_and(|way| way != "Free");
    // Where the game will find it: see `Joint3D`.
    let mut middle = match (inner("frame_a"), inner("frame_b"), on_b) {
        (Some(frame), ..) => at(on_a, frame),
        (None, Some(frame), Some(on_b)) => at(on_b, frame),
        _ if rope => on_a,
        (None, _, on_b) => a.place().map(|own| own.frame).or(on_b)?,
    };
    let mut forms = Vec::new();
    let ends = [(Some(on_a), "frame_a", "Anchor in A"), (on_b, "frame_b", "Anchor in B")];
    for (on, field, name) in ends {
        let Some(frame) = on else { continue };
        let (to, dots) = match inner(field) {
            Some((at, _)) => {
                let field = format!("/{field}/position");
                (at, vec![point(&field, name, at, Vec3::ONE, a.solid)])
            }
            None => (frame.back(middle.origin), Vec::new()),
        };
        forms.push(Form {
            frame,
            lines: vec![open(vec![Vec3::ZERO, to], true)],
            dots,
            ring: false,
        });
    }
    let axis = vector(a.value, "/axis").unwrap_or(Vec3::X).normalize_or(Vec3::X);
    middle.turn *= Quat::from_rotation_arc(Vec3::X, axis);
    let mut limits = Form {
        frame: middle,
        lines: Vec::new(),
        dots: Vec::new(),
        ring: false,
    };
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let cone_wide = number(a.value, "/swing_cone");
    // In 2D there are X, Y and turning around Z.
    let ways: &[usize] = if a.solid { &[0, 1, 2, 3, 4, 5] } else { &[0, 1, 5] };
    for (place, &i) in ways.iter().enumerate() {
        if rope && i < 3 {
            continue;
        }
        let ends = [0, 1].map(|end| format!("/axes/{place}/Limited/{end}"));
        let [Some(low), Some(high)] = [0, 1].map(|end: usize| number(a.value, &ends[end])) else {
            continue;
        };
        let names = [["Least X", "Most X"], ["Least Y", "Most Y"], ["Least Z", "Most Z"]][i % 3];
        if i < 3 {
            limits.lines.push(open(vec![axes[i] * low, axes[i] * high], false));
            for (end, now, least, most) in [(0, low, f32::MIN, high), (1, high, low, f32::MAX)] {
                limits.dots.push(Dot {
                    at: axes[i] * now,
                    from: Vec3::ZERO,
                    main: end == 1,
                    way: Way::Along(axes[i]),
                    name: names[end].into(),
                    does: Does::Reach {
                        field: ends[end].clone(),
                        per: 1.0,
                        least,
                        most,
                    },
                });
            }
        } else if i == 3 || cone_wide.is_none() {
            let ways = [axes[(i + 1) % 3], axes[(i + 2) % 3]];
            let mut edge = arc(Vec3::ZERO, ways[0] * large, ways[1] * large, [low, high]);
            edge.insert(0, Vec3::ZERO);
            limits.lines.push(closed(edge));
            let pi = std::f32::consts::PI;
            let ends = [(&ends[0], [-pi, high], low), (&ends[1], [low, pi], high)];
            for (name, (field, most, now)) in names.into_iter().zip(ends) {
                limits.dots.push(angle(field, name, ways, most, large, now));
            }
        }
    }
    if let Some(wide) = cone_wide {
        limits
            .lines
            .extend(cone(Vec3::X, [Vec3::Y, Vec3::Z], large, wide, false));
        let ways = [Vec3::X, Vec3::Y];
        let most = [0.0, std::f32::consts::PI];
        limits.dots.push(angle("/swing_cone", "Swing", ways, most, large, wide));
    }
    forms.push(limits);
    Some(forms)
}

/// Where the game's camera starts, as the level's look says it: `window` is
/// how large the game's is.
pub fn camera(look: &Value, window: Vec2, solid: bool) -> Vec<Form> {
    let mut form = Form {
        frame: Frame::WORLD,
        lines: Vec::new(),
        dots: Vec::new(),
        ring: false,
    };
    if !solid {
        flat_camera(look, window, &mut form);
        return vec![form];
    }
    let Some((at, turn, view)) = super::start_3d(look) else {
        return Vec::new();
    };
    let to = vector(look, "/camera/look_at");
    form.dots.push(point("/camera/position", "Camera", at, Vec3::ONE, true));
    let far = to.map_or(4.0, |to| to.distance(at)).max(0.1);
    if let Some(to) = to {
        form.lines.push(open(vec![at, to], true));
        form.dots
            .push(point("/camera/look_at", "Looks at", to, Vec3::ONE, true));
    }
    let half = (view.to_radians() / 2.0).tan() * far;
    let wide = half * window.x / window.y.max(1.0);
    let corner = |x: f32, y: f32| vec3(wide * x, half * y, -far);
    let ring = [
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ];
    let mut sight = Form {
        frame: Frame { origin: at, turn },
        lines: ring.iter().map(|to| open(vec![Vec3::ZERO, *to], false)).collect(),
        dots: Vec::new(),
        ring: false,
    };
    sight.lines.push(closed(ring.to_vec()));
    let now = view.to_radians() / 2.0;
    let long = half.hypot(far);
    for side in [Vec3::Y, Vec3::NEG_Y] {
        let limits = [0.01, 75f32.to_radians()];
        let mut dot = angle("/camera/view", "Field of view", [Vec3::NEG_Z, side], limits, long, now);
        if let Does::Angle { per, .. } = &mut dot.does {
            // From top to bottom, in degrees.
            *per = 360.0 / std::f32::consts::PI;
        }
        sight.dots.push(dot);
    }
    vec![form, sight]
}

fn flat_camera(look: &Value, window: Vec2, form: &mut Form) {
    let bounds = [
        vector(look, "/camera_2d/bounds/min"),
        vector(look, "/camera_2d/bounds/max"),
    ];
    if let [Some(min), Some(max)] = bounds {
        let mut lines = cuboid(min, max, false);
        lines[0].faint = true;
        form.lines.append(&mut lines);
        form.dots
            .append(&mut edges("/camera_2d/bounds", [min, max], Vec3::ONE, false));
    }
    if let Some(center) = super::start_2d(look, window).map(|(center, _)| center.extend(0.0)) {
        let zoom = number(look, "/camera_2d/zoom").unwrap_or(1.0).max(0.01);
        let half = window.extend(0.0) / 2.0 / zoom;
        form.lines.append(&mut cuboid(center - half, center + half, false));
        form.dots
            .push(point("/camera_2d/center", "Camera", center, Vec3::ONE, false));
        for (axis, sign) in sides(false) {
            form.dots.push(Dot {
                at: center + unit(axis) * sign * half[axis],
                from: center,
                main: true,
                way: Way::Along(unit(axis)),
                name: "Zoom".into(),
                does: Does::Zoom {
                    field: "/camera_2d/zoom".into(),
                    length: window[axis] / 2.0,
                },
            });
        }
    }
}

/// Dots on the sides of a box that is kept as `min` and `max`.
pub fn edges(field: &str, [min, max]: [Vec3; 2], scale: Vec3, solid: bool) -> Vec<Dot> {
    let middle = (min + max) / 2.0 * scale;
    let dot = |(axis, sign): (usize, f32)| {
        let ends = if sign > 0.0 { ["max", "min"] } else { ["min", "max"] };
        let [here, there] = ends.map(|end| format!("{field}/{end}/{axis}"));
        let mut at = middle;
        at[axis] = scale[axis] * if sign > 0.0 { max[axis] } else { min[axis] };
        Dot {
            at,
            from: middle,
            main: sign > 0.0,
            way: Way::Along(unit(axis)),
            name: [["Left", "Right"], ["Top", "Bottom"], ["Back", "Front"]][axis][usize::from(sign > 0.0)].into(),
            does: Does::Edge {
                field: here,
                other: there,
                axis,
                sign,
                per: signed(scale[axis]),
                least: thin(solid),
            },
        }
    };
    sides(solid).map(dot).collect()
}
