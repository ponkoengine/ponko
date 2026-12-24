//! The triangles of roads: surfaces, corners, kerbs, rails, posts, bridges
//! and paint.

use glam::{Vec2, Vec3, vec2, vec3};

use super::crossing::Mouth;
use super::kind::RoadKind;
use super::network::{Arm, JointId, PieceId, RoadJoint, RoadNetwork, RoadPiece, flat, right_of, vec3_of};
use super::plan::{RoadGround, RoadPlan};
use crate::color::Color;
use crate::render::MeshData;

/// Units of road to one repeat of its image.
pub(super) const REPEAT: f32 = 8.0;
/// How far the floor of a bridge hangs under its surface.
const DECK: f32 = 0.95;
/// How thick the walls beside a bridge are.
const PARAPET: f32 = 0.32;
/// How much of a road before a joint is for people who cross it.
const ZEBRA: f32 = 4.4;
/// What lies beside the lanes on a bridge.
const FLOOR: Color = Color::rgb(0.42, 0.42, 0.41);

/// A cross-section of a road: where, how far along, and its right-hand side.
#[derive(Clone, Copy)]
struct Row {
    at: Vec3,
    along: f32,
    right: Vec2,
}

fn row(piece: &RoadPiece, along: f32) -> Row {
    let spot = piece.at(along);
    Row {
        at: spot.position,
        along,
        right: right_of(flat(spot.direction).normalize_or(piece.ends[0])),
    }
}

/// The cross-sections between two distances: fewer where it runs straight.
fn rows(piece: &RoadPiece, from: f32, to: f32) -> Vec<Row> {
    let mut rows = vec![row(piece, from)];
    let last = piece.points.len() - 1;
    for i in 1..last {
        let along = piece.along(i);
        if along < from + 0.4 || along > to - 0.4 {
            continue;
        }
        let before = rows[rows.len() - 1];
        let (here, next) = (piece.points[i], piece.points[i + 1]);
        let line = next - before.at;
        let part = (here - before.at).dot(line) / line.length_squared().max(1e-6);
        let off = here.distance(before.at + line * part);
        let turned = before.right.dot(right_of(piece.heading(i + 1))) < 0.9995;
        if off > 0.02 || turned || along - before.along > 40.0 {
            rows.push(Row {
                at: here,
                along,
                right: right_of(piece.heading(i)),
            });
        }
    }
    rows.push(row(piece, to));
    rows
}

/// Adds four corners that face `normal`.
fn quad(mesh: &mut MeshData, corners: [Vec3; 4], uvs: [Vec2; 4], normals: [Vec3; 4], color: Color) {
    let first = mesh.positions.len() as u32;
    mesh.positions.extend(corners);
    mesh.normals.extend(normals);
    mesh.uvs.extend(uvs);
    mesh.colors.extend([color; 4]);
    let [a, b, c, d] = corners;
    // The longer diagonal has the normal even if a side has no length.
    let turns = (c - a).cross(d - b).dot(normals[0] + normals[2]) < 0.0;
    let order = if turns { [0, 2, 1, 0, 3, 2] } else { [0, 1, 2, 0, 2, 3] };
    mesh.indices.extend(order.map(|i| first + i));
}

/// A block between two places, across `right`, without its bottom.
fn block(mesh: &mut MeshData, low: Vec3, right: Vec3, up: Vec3, ahead: Vec3, color: Color) {
    let (r, a) = (right / 2.0, ahead / 2.0);
    let faces = [(r, a), (-r, a), (a, r), (-a, r)];
    for (out, side) in faces {
        let n = out.normalize_or_zero();
        quad(
            mesh,
            [
                low + out - side,
                low + out + side,
                low + out + side + up,
                low + out - side + up,
            ],
            [Vec2::ZERO; 4],
            [n; 4],
            color,
        );
    }
    let top = low + up;
    quad(
        mesh,
        [top - r - a, top + r - a, top + r + a, top - r + a],
        [Vec2::ZERO; 4],
        [Vec3::Y; 4],
        color,
    );
}

/// A round column between two places.
fn column(mesh: &mut MeshData, low: Vec3, radius: f32, height: f32, color: Color) {
    const SIDES: usize = 12;
    let around = |i: usize| {
        let (y, x) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
        vec3(x, 0.0, y)
    };
    for i in 0..SIDES {
        let (a, b) = (around(i), around(i + 1));
        let up = Vec3::Y * height;
        quad(
            mesh,
            [
                low + a * radius,
                low + b * radius,
                low + b * radius + up,
                low + a * radius + up,
            ],
            [Vec2::ZERO; 4],
            [a, b, b, a],
            color,
        );
    }
}

/// A line of points, each with the way that leads out of the road there, and
/// the shape that goes along it outward and up.
fn loft(mesh: &mut MeshData, line: &[(Vec3, Vec2)], shape: &[(Vec2, Color)]) {
    let mut before = Vec2::ZERO;
    for (to, color) in shape {
        let step = *to - before;
        if step.length_squared() < 1e-8 {
            continue;
        }
        let normal = vec2(-step.y, step.x).normalize();
        for w in line.windows(2) {
            let point = |(at, out): (Vec3, Vec2), p: Vec2| at + vec3_of(out) * p.x + Vec3::Y * p.y;
            let n = |(_, out): (Vec3, Vec2)| vec3_of(out) * normal.x + Vec3::Y * normal.y;
            quad(
                mesh,
                [
                    point(w[0], before),
                    point(w[1], before),
                    point(w[1], *to),
                    point(w[0], *to),
                ],
                [Vec2::ZERO; 4],
                [n(w[0]), n(w[1]), n(w[1]), n(w[0])],
                *color,
            );
        }
        before = *to;
    }
}

/// Closes the end of such a shape.
fn cap(mesh: &mut MeshData, (at, out): (Vec3, Vec2), shape: &[(Vec2, Color)], normal: Vec3) {
    let foot = shape.iter().fold(0.0f32, |low, (p, _)| low.min(p.y));
    let point = |p: Vec2| at + vec3_of(out) * p.x + Vec3::Y * p.y;
    let mut before = Vec2::ZERO;
    for (to, color) in shape {
        if to.x > before.x + 1e-4 {
            let corners = [before, *to, vec2(to.x, foot), vec2(before.x, foot)].map(point);
            quad(mesh, corners, [Vec2::ZERO; 4], [normal; 4], *color);
        }
        before = *to;
    }
}

/// The shape beside a bridge: what is level of the edge, the wall, and the
/// side of the floor.
fn bridge_shape(kind: &RoadKind) -> Vec<(Vec2, Color)> {
    let (look, edge) = (&kind.look, kind.edge);
    let mut shape: Vec<(Vec2, Color)> = look
        .edge
        .iter()
        .filter(|(p, _)| p.y > -0.3 && p.x <= edge)
        // No gravel up there.
        .map(|(p, color)| (*p, if p.y > 0.0 { *color } else { FLOOR }))
        .collect();
    let up = shape.last().map_or(0.0, |(p, _)| p.y);
    let top = up + look.parapet;
    let color = look.stone;
    shape.extend([
        (vec2(edge, up), shape.last().map_or(color, |s| s.1)),
        (vec2(edge, top), color),
        (vec2(edge + PARAPET, top), color),
        (vec2(edge + PARAPET, -DECK), color),
    ]);
    shape
}

/// What is drawn of the roads in one part of the world.
#[derive(Default)]
pub(super) struct Meshes {
    /// The painted surfaces, by kind.
    pub lined: Vec<MeshData>,
    /// The surfaces of the joints.
    pub plain: MeshData,
    /// Kerbs, rails, walls, bridges.
    pub solid: MeshData,
    /// What is too small to see from afar: sleepers, posts, stop lines.
    pub small: MeshData,
}

impl RoadNetwork {
    pub(super) fn draw_piece(&self, out: &mut Meshes, id: PieceId, ground: &dyn RoadGround) {
        let piece = &self.pieces[&id];
        let kind = self.kind_of(piece);
        let look = &kind.look;
        let length = piece.length();
        let [first, last] = self.trims(id);
        let (from, to) = (first, (length - last).max(first + 0.01));
        let half = kind.width / 2.0;
        if look.surface.is_some() {
            let number = piece.kind.min(self.kinds.len() - 1);
            out.lined
                .resize_with(out.lined.len().max(number + 1), MeshData::default);
            // Without lines where people cross.
            let [start, end] = [(piece.from, first), (piece.to, last)].map(|(joint, trim)| {
                let zebra = look.paint.is_some() && self.has_zebra(joint, kind) && to - from > 10.0;
                trim + if zebra { ZEBRA } else { 0.0 }
            });
            let end = length - end;
            for (a, b) in [(from, start), (end, to)] {
                if b - a > 0.1 {
                    let begins = out.plain.positions.len();
                    strip(
                        &mut out.plain,
                        &rows(piece, a, b),
                        half,
                        0.0,
                        look.surface.unwrap_or(Color::WHITE),
                    );
                    let places = &out.plain.positions[begins..];
                    for (uv, p) in out.plain.uvs[begins..].iter_mut().zip(places) {
                        *uv = flat(*p) / REPEAT;
                    }
                }
            }
            // Its image has the colour.
            strip(
                &mut out.lined[number],
                &rows(piece, start, end.max(start + 0.01)),
                half,
                0.0,
                Color::WHITE,
            );
        }
        // Along runs that are a bridge, or not.
        let mut start = 0;
        while start < piece.bridge.len() {
            let bridge = piece.bridge[start];
            let end = (start..piece.bridge.len())
                .find(|i| piece.bridge[*i] != bridge)
                .unwrap_or(piece.bridge.len());
            let (a, b) = (piece.along(start).max(from), piece.along(end).min(to));
            start = end;
            if b - a < 0.02 {
                continue;
            }
            let rows = rows(piece, a, b);
            let shape = if bridge { bridge_shape(kind) } else { look.edge.clone() };
            for side in [-1.0, 1.0] {
                let line: Vec<(Vec3, Vec2)> = rows
                    .iter()
                    .map(|r| (r.at + vec3_of(r.right) * (half * side), r.right * side))
                    .collect();
                loft(&mut out.solid, &line, &shape);
                if !bridge {
                    for (joint, at, end) in [(piece.from, a <= from, 0), (piece.to, b >= to, line.len() - 1)] {
                        if at && self.edge_ends(joint, kind) {
                            let ahead = vec3(rows[end].right.y, 0.0, -rows[end].right.x);
                            cap(&mut out.solid, line[end], &shape, if end == 0 { -ahead } else { ahead });
                        }
                    }
                }
            }
            if bridge {
                let wide = kind.half() + PARAPET;
                for w in rows.windows(2) {
                    let point = |r: &Row, side: f32| r.at + vec3_of(r.right) * (wide * side) - Vec3::Y * DECK;
                    let corners = [
                        point(&w[0], -1.0),
                        point(&w[1], -1.0),
                        point(&w[1], 1.0),
                        point(&w[0], 1.0),
                    ];
                    quad(&mut out.solid, corners, [Vec2::ZERO; 4], [Vec3::NEG_Y; 4], look.stone);
                }
                self.piers(&mut out.solid, id, (a, b), ground);
            }
        }
        for bar in &look.bars {
            // From joint to joint, over the crossings.
            let line: Vec<(Vec3, Vec2)> = rows(piece, 0.0, length)
                .iter()
                .map(|r| {
                    (
                        r.at + vec3_of(r.right) * (bar.at.x - bar.size.x / 2.0) + Vec3::Y * bar.at.y,
                        r.right,
                    )
                })
                .collect();
            let (w, h) = (bar.size.x, bar.size.y);
            loft(
                &mut out.solid,
                &line,
                &[
                    (vec2(0.0, h), bar.color),
                    (vec2(w, h), bar.color),
                    (vec2(w, 0.0), bar.color),
                ],
            );
            for (end, way) in [(0, -1.0), (line.len() - 1, 1.0)] {
                let (at, right) = line[end];
                let ahead = vec3(right.y, 0.0, -right.x) * way;
                let (r, up) = (vec3_of(right) * w, Vec3::Y * h);
                quad(
                    &mut out.solid,
                    [at, at + r, at + r + up, at + up],
                    [Vec2::ZERO; 4],
                    [ahead; 4],
                    bar.color,
                );
            }
        }
        for post in &look.posts {
            let (from, to) = if look.surface.is_some() {
                (from, to)
            } else {
                (0.0, length)
            };
            let count = ((to - from) / post.every.max(0.05)).round().max(1.0) as usize;
            for i in 0..count.min(20_000) {
                let r = row(piece, from + (to - from) * (i as f32 + 0.5) / count as f32);
                let spot = piece.at(r.along);
                let right = vec3_of(r.right);
                let low = r.at + right * post.at.x + Vec3::Y * post.at.y;
                let size = post.size;
                block(
                    &mut out.small,
                    low,
                    right * size.x,
                    Vec3::Y * size.y,
                    spot.direction * size.z,
                    post.color,
                );
            }
        }
        if let Some(paint) = look.paint {
            for (joint, trim, starts) in [(piece.from, first, true), (piece.to, last, false)] {
                if self.joints[&joint].arms.len() > 2 && to - from > 10.0 {
                    self.stop_line(&mut out.small, piece, trim, starts, paint);
                }
            }
        }
    }

    /// Whether what lies beside a road ends at a joint, because something
    /// else is beside the next one.
    fn edge_ends(&self, joint: JointId, kind: &RoadKind) -> bool {
        let arms = &self.joints[&joint].arms;
        arms.iter()
            .map(|a| self.arm_kind(a))
            .any(|k| k.look.surface.is_some() && k.look.edge != kind.look.edge)
    }

    /// Whether people cross in front of a joint: where roads meet, but not
    /// over rails.
    fn has_zebra(&self, joint: JointId, kind: &RoadKind) -> bool {
        let arms = &self.joints[&joint].arms;
        kind.look.zebra && arms.len() > 2 && !arms.iter().any(|a| self.arm_kind(a).switches())
    }

    /// Where vehicles wait before a crossing, and people cross.
    fn stop_line(&self, mesh: &mut MeshData, piece: &RoadPiece, trim: f32, starts: bool, paint: Color) {
        let kind = self.kind_of(piece);
        let along = |far: f32| {
            if starts {
                trim + far
            } else {
                piece.length() - trim - far
            }
        };
        let mut patch = |far: f32, long: f32, side: f32, wide: f32| {
            let (a, b) = (row(piece, along(far)), row(piece, along(far + long)));
            let point = |r: &Row, side: f32| r.at + vec3_of(r.right) * side + Vec3::Y * 0.02;
            let corners = [
                point(&a, side),
                point(&b, side),
                point(&b, side + wide),
                point(&a, side + wide),
            ];
            quad(mesh, corners, [Vec2::ZERO; 4], [Vec3::Y; 4], paint);
        };
        let mut stop = 0.5;
        if self.has_zebra(if starts { piece.from } else { piece.to }, kind) {
            let count = ((kind.width - 0.6) / 1.0).floor().max(1.0);
            for i in 0..count as usize {
                patch(0.6, 2.6, (i as f32 - count / 2.0) + 0.25, 0.5);
            }
            stop = ZEBRA - 0.4;
        }
        // Across the lanes that lead to the joint.
        let lanes = kind.lanes.iter().filter(|l| l.back == starts);
        let (low, high) = lanes.fold((f32::MAX, f32::MIN), |(l, h), lane| {
            (l.min(lane.side), h.max(lane.side))
        });
        if low <= high && low * high > 0.0 {
            let room = (kind.width / 2.0 - high.abs().max(low.abs())).max(0.3);
            patch(stop, 0.4, low - room + 0.2, high - low + room * 2.0 - 0.4);
        }
    }

    /// The columns under a bridge.
    fn piers(&self, mesh: &mut MeshData, id: PieceId, (from, to): (f32, f32), ground: &dyn RoadGround) {
        let piece = &self.pieces[&id];
        let kind = self.kind_of(piece);
        let count = ((to - from) / 26.0).ceil().max(1.0) as usize;
        let half = kind.half();
        for i in 0..count {
            let middle = from + (to - from) * (i as f32 + 0.5) / count as f32;
            // Beside a road that passes below, not on it.
            let free = |along: &f32| {
                let r = row(piece, *along);
                let mut free = *along > from && *along < to;
                self.near(flat(r.at), 0.0, |other, a, b| {
                    let below = &self.pieces[&other];
                    let (at, _, far) = below.nearest_in(flat(r.at), a, b);
                    if other != id && far < self.kind_of(below).half() + 1.5 && below.at(at).position.y < r.at.y - 1.0 {
                        free = false;
                    }
                });
                free
            };
            let Some(along) = [0.0, 5.0, -5.0, 10.0, -10.0]
                .map(|by| middle + by)
                .into_iter()
                .find(free)
            else {
                continue;
            };
            let r = row(piece, along);
            let right = vec3_of(r.right);
            let top = r.at.y - DECK;
            let feet: &[f32] = if half > 5.5 { &[-0.55, 0.55] } else { &[0.0] };
            let floor = |side: f32| {
                let at = r.at + right * (half * side);
                self.shape(flat(at), ground.height(flat(at)))
            };
            if feet.iter().any(|side| top - floor(*side) < 1.5) {
                continue;
            }
            let ahead = vec3(r.right.y, 0.0, -r.right.x);
            let beam = Vec3::Y * 0.9;
            let low = r.at - Vec3::Y * DECK - beam;
            block(mesh, low, right * (half * 1.7), beam, ahead * 1.5, kind.look.stone);
            quad(
                mesh,
                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                    .map(|(x, z)| low + right * (half * 0.85 * x) + ahead * (0.75 * z)),
                [Vec2::ZERO; 4],
                [Vec3::NEG_Y; 4],
                kind.look.stone,
            );
            for side in feet {
                let bottom = floor(*side) - 1.5;
                let at = low + right * (half * *side);
                column(
                    mesh,
                    vec3(at.x, bottom, at.z),
                    0.75,
                    low.y - bottom + 0.1,
                    kind.look.stone,
                );
            }
        }
    }

    pub(super) fn draw_joint(&self, out: &mut Meshes, id: JointId, ground: &dyn RoadGround) {
        let joint = &self.joints[&id];
        // Fences and walls: something stands at every corner.
        if let Some(arm) = joint.arms.iter().find(|a| self.arm_kind(a).look.surface.is_none()) {
            let look = &self.arm_kind(arm).look;
            let straight = joint.arms.len() == 2 && joint.arms[0].out.dot(joint.arms[1].out) < -0.99;
            let right = vec3_of(arm.out.perp());
            if let Some(post) = look.posts.first() {
                let size = post.size * vec3(1.15, 1.04, 1.15);
                let low = joint.at + Vec3::Y * post.at.y;
                block(
                    &mut out.small,
                    low,
                    right * size.x,
                    Vec3::Y * size.y,
                    vec3_of(arm.out) * size.z,
                    post.color,
                );
            } else if !straight {
                let wide = look.bars.iter().fold(0.0f32, |w, b| w.max(b.size.x)) * 1.35;
                let low = look.bars.iter().fold(0.0f32, |w, b| w.min(b.at.y));
                let high = look.bars.iter().fold(0.0f32, |w, b| w.max(b.at.y + b.size.y)) + 0.25;
                let up = Vec3::Y * (high - low);
                block(
                    &mut out.solid,
                    joint.at + Vec3::Y * low,
                    right * wide,
                    up,
                    vec3_of(arm.out) * wide,
                    look.stone,
                );
            }
        }
        let mouths = self.mouths(joint);
        let Some(widest) = mouths.iter().max_by(|a, b| {
            let wide = |m: &Mouth| {
                let kind = self.arm_kind(&m.arm);
                (!kind.switches(), kind.width)
            };
            let (a, b) = (wide(a), wide(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        }) else {
            return;
        };
        let main = self.arm_kind(&widest.arm);
        let color = main.look.surface.unwrap_or(Color::WHITE);
        // One corner after the other, clockwise; around a dead end, one.
        let mut edge: Vec<Vec3> = Vec::new();
        if let [mouth] = &mouths[..] {
            if joint.arms.len() > 1 {
                return;
            }
            let (half, right) = (main.width / 2.0, mouth.out.perp());
            let line: Vec<(Vec3, Vec2)> = (0..=12)
                .map(|i| {
                    let (sin, cos) = (i as f32 / 12.0 * std::f32::consts::PI).sin_cos();
                    let to = right * cos - mouth.out * sin;
                    (joint.at + vec3_of(to) * half, to)
                })
                .collect();
            let shape = if mouth.bridge {
                bridge_shape(main)
            } else {
                main.look.edge.clone()
            };
            loft(&mut out.solid, &line, &shape);
            edge.extend(line.iter().map(|p| p.0));
        } else {
            if mouths.iter().all(|m| m.arm.trim < 0.01) {
                return;
            }
            for (i, from) in mouths.iter().enumerate() {
                let to = &mouths[(i + 1) % mouths.len()];
                let mut corner = Self::corner(from, to);
                let last = corner.points.len() - 1;
                for (i, (p, _)) in corner.points.iter_mut().enumerate() {
                    let part = i as f32 / last as f32;
                    p.y = self.arm_height(joint, &from.arm, flat(*p)) * (1.0 - part)
                        + self.arm_height(joint, &to.arm, flat(*p)) * part;
                }
                let (a, b) = (self.arm_kind(&from.arm), self.arm_kind(&to.arm));
                let kind = if a.edge <= b.edge { a } else { b };
                let shape = if from.bridge && to.bridge {
                    bridge_shape(kind)
                } else {
                    kind.look.edge.clone()
                };
                loft(&mut out.solid, &corner.points, &shape);
                edge.push(from.left);
                edge.extend(corner.points.iter().map(|p| p.0));
            }
        }
        let count = edge.len();
        let middle = edge.iter().sum::<Vec3>() / count as f32;
        // Inside it is as high as the arms are there, the nearer the more.
        let height = |p: Vec3| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for m in &mouths {
                let off = flat(p) - flat(joint.at);
                let far = off - m.arm.out * off.dot(m.arm.out).max(0.0);
                let near = 1.0 / (far.length_squared() + 0.5);
                sum += self.arm_height(joint, &m.arm, flat(p)) * near * near;
                weight += near * near;
            }
            vec3(p.x, sum / weight, p.z)
        };
        let middle = height(middle);
        let wide = edge.iter().fold(0.0f32, |w, p| w.max(p.distance(middle)));
        let rings = if wide > 5.0 { 3 } else { 1 };
        let mut inner = edge.clone();
        for ring in (1..rings).rev() {
            let part = ring as f32 / (ring as f32 + 1.0);
            let next: Vec<Vec3> = inner.iter().map(|p| height(middle.lerp(*p, part))).collect();
            band(&mut out.plain, &inner, &next, color);
            inner = next;
        }
        fan(&mut out.plain, middle, &inner, Vec3::Y, color);
        if mouths.iter().any(|m| m.bridge) {
            let down = Vec3::Y * DECK;
            let wide = 1.0 + (main.edge + PARAPET) / (main.width / 2.0);
            let floor: Vec<Vec3> = edge.iter().map(|p| middle + (*p - middle) * wide - down).collect();
            fan(&mut out.solid, middle - down, &floor, Vec3::NEG_Y, main.look.stone);
            let foot = self.shape(flat(middle), ground.height(flat(middle))) - 1.5;
            let high = middle.y - DECK - foot;
            if high > 3.0 {
                column(
                    &mut out.solid,
                    vec3(middle.x, foot, middle.z),
                    1.1,
                    high,
                    main.look.stone,
                );
            }
        }
    }

    /// What one drives on around a place, bridges too, as one mesh: every
    /// piece and every joint that comes within `reach` of `at` (x and z).
    /// For the collider of vehicles with physics, since the ground alone
    /// carries nobody over a bridge.
    #[must_use]
    pub fn surface(&self, at: Vec2, reach: f32) -> MeshData {
        let mut ids = std::collections::BTreeSet::new();
        self.near(at, reach, |id, from, end| {
            if self.pieces[&id].nearest_in(at, from, end).2 <= reach {
                ids.insert(id);
            }
        });
        let mut joints = std::collections::BTreeSet::new();
        let mut out = MeshData::default();
        for id in ids {
            let piece = &self.pieces[&id];
            joints.extend([piece.from, piece.to]);
            if self.kind_of(piece).look.surface.is_some() {
                let ([from, to], half) = (self.trims(id), self.kind_of(piece).width / 2.0);
                let rows = rows(piece, from, (piece.length() - to).max(from + 0.01));
                strip(&mut out, &rows, half, 0.0, Color::WHITE);
            }
        }
        let mut all = Meshes::default();
        for id in joints {
            self.draw_joint(&mut all, id, &|_: Vec2| 0.0);
        }
        let first = out.positions.len() as u32;
        out.positions.append(&mut all.plain.positions);
        out.normals.append(&mut all.plain.normals);
        out.uvs.append(&mut all.plain.uvs);
        out.colors.append(&mut all.plain.colors);
        out.indices.extend(all.plain.indices.iter().map(|i| i + first));
        out
    }

    /// How high an arm of a joint lies beside a place near the joint.
    fn arm_height(&self, joint: &RoadJoint, arm: &Arm, at: Vec2) -> f32 {
        let piece = &self.pieces[&arm.piece];
        let far = (at - flat(joint.at)).dot(arm.out).clamp(0.0, arm.trim);
        let along = if arm.starts { far } else { piece.length() - far };
        piece.at(along).position.y
    }

    /// A flat strip that lies just over a piece, as wide as everything of
    /// it: to mark the one under the mouse. `None` if it is gone.
    #[must_use]
    pub fn mesh(&self, piece: PieceId) -> Option<MeshData> {
        let piece = self.pieces.get(&piece)?;
        let mut mesh = MeshData::default();
        strip(
            &mut mesh,
            &rows(piece, 0.0, piece.length()),
            self.kind_of(piece).half(),
            0.3,
            Color::WHITE,
        );
        Some(mesh)
    }
}

/// Triangles from the middle to an edge that goes around it.
fn fan(mesh: &mut MeshData, middle: Vec3, edge: &[Vec3], normal: Vec3, color: Color) {
    let first = mesh.positions.len() as u32;
    let count = edge.len() as u32;
    for p in std::iter::once(&middle).chain(edge) {
        mesh.positions.push(*p);
        mesh.normals.push(normal);
        mesh.uvs.push(flat(*p) / REPEAT);
        mesh.colors.push(color);
    }
    for i in 0..count {
        let next = (i + 1) % count;
        let (a, b) = (edge[i as usize] - middle, edge[next as usize] - middle);
        let (i, next) = if a.cross(b).dot(normal) >= 0.0 {
            (i, next)
        } else {
            (next, i)
        };
        mesh.indices.extend([first, first + 1 + i, first + 1 + next]);
    }
}

/// The surface between two lines around the same middle.
fn band(mesh: &mut MeshData, outer: &[Vec3], inner: &[Vec3], color: Color) {
    let (first, count) = (mesh.positions.len() as u32, outer.len() as u32);
    for p in outer.iter().chain(inner) {
        mesh.positions.push(*p);
        mesh.normals.push(Vec3::Y);
        mesh.uvs.push(flat(*p) / REPEAT);
        mesh.colors.push(color);
    }
    for i in 0..count {
        let next = (i + 1) % count;
        let corners = [i, next, count + next, count + i];
        let [a, b, c, d] = corners.map(|i| mesh.positions[(first + i) as usize]);
        let up = (c - a).cross(d - b).y >= 0.0;
        let order = if up { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        mesh.indices.extend(order.map(|k: usize| first + corners[k]));
    }
}

/// The surface along some cross-sections.
fn strip(mesh: &mut MeshData, rows: &[Row], half: f32, lift: f32, color: Color) {
    let first = mesh.positions.len() as u32;
    // Wide roads get a row of corners in the middle too, against the kink
    // of two long triangles in a bend.
    let sides = [-1.0, 0.0, 1.0];
    for r in rows {
        for side in sides {
            mesh.positions
                .push(r.at + vec3_of(r.right) * (half * side) + Vec3::Y * lift);
            mesh.normals.push(Vec3::Y);
            mesh.uvs.push(vec2(side * 0.5 + 0.5, r.along / REPEAT));
            mesh.colors.push(color);
        }
    }
    for i in 0..rows.len().saturating_sub(1) as u32 {
        for k in 0..2 {
            let a = first + i * 3 + k;
            // Facing up: right, then ahead.
            mesh.indices.extend([a, a + 1, a + 4, a, a + 4, a + 3]);
        }
    }
}

impl RoadPlan {
    /// A flat strip that lies just over where the road will be, as wide as
    /// everything of it: the preview. Give it to
    /// [`update_mesh`](crate::gfx::Graphics::update_mesh) while the player
    /// draws.
    #[must_use]
    pub fn mesh(&self) -> MeshData {
        let mut mesh = MeshData::default();
        if self.length > 0.1 {
            let piece = self.piece();
            strip(
                &mut mesh,
                &rows(&piece, 0.0, piece.length()),
                self.half,
                0.3,
                Color::WHITE,
            );
        }
        mesh
    }
}
