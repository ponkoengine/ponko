//! Where pieces meet: how far each one's own surface goes, and the curves
//! that vehicles take from one lane into another.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use super::kind::RoadKind;
use super::network::{Arm, JointId, PieceId, RoadJoint, RoadNetwork, RoadSpot, flat, vec3_of};

/// One lane of a piece, seen the way one drives on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoadLaneId {
    /// The piece it is on.
    pub piece: PieceId,
    /// Whether it goes the way the piece was drawn.
    pub forward: bool,
    /// Which of the lanes that go this way, in the order of
    /// [`RoadKind::lanes`]: 0 is the one at the kerb in the ready kinds. A
    /// [`RoadWay`](super::RoadWay) has 0 everywhere; a game can put its
    /// vehicles on others.
    pub number: u8,
}

/// The way over a joint from one lane into another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoadTurn {
    /// The joint it goes over.
    pub joint: JointId,
    /// Where it comes from.
    pub from: RoadLaneId,
    /// Where it goes.
    pub to: RoadLaneId,
}

/// A number that grows with the angle of `d`, from 0 to 4, without the
/// functions that differ between platforms.
fn around(d: Vec2) -> f32 {
    let part = d.y / (d.x.abs() + d.y.abs()).max(1e-9);
    if d.x < 0.0 {
        2.0 - part
    } else if part < 0.0 {
        4.0 + part
    } else {
        part
    }
}

/// How far from a joint two arms with half widths `a` and `b` have come
/// apart, for each of them, with a corner of radius `round` between them.
/// `from` and `to` are the ways they leave, `to` clockwise after `from`.
fn apart(from: Vec2, to: Vec2, a: f32, b: f32, round: f32) -> (f32, f32) {
    let (cos, sin) = (from.dot(to), from.perp_dot(to));
    // Half a turn or more: they part at once, at the back of the joint.
    if sin <= 1e-4 {
        return if cos < 0.0 {
            ((a - b).abs() * 1.5, (a - b).abs() * 1.5)
        } else {
            (0.0, 0.0)
        };
    }
    let half = (1.0 + cos) / sin;
    if cos < -0.985 {
        let taper = (a - b).abs() * 1.5 + half * a.max(b);
        return (taper, taper);
    }
    let round = (round * half).min(10.0);
    (
        ((b + a * cos) / sin).max(0.0) + round,
        ((a + b * cos) / sin).max(0.0) + round,
    )
}

impl RoadNetwork {
    /// Puts the arms of a joint in order and works out where their own
    /// surfaces begin.
    pub(super) fn meet(&self, joint: &mut RoadJoint) {
        let arms = &mut joint.arms;
        arms.sort_unstable_by(|a, b| {
            let by_angle = around(a.out).total_cmp(&around(b.out));
            by_angle.then(a.piece.cmp(&b.piece)).then(a.starts.cmp(&b.starts))
        });
        for arm in arms.iter_mut() {
            arm.trim = 0.0;
        }
        // Fences and walls have no surface that others could meet.
        let solid: Vec<usize> = (0..arms.len())
            .filter(|i| self.arm_kind(&arms[*i]).look.surface.is_some())
            .collect();
        for (i, own) in solid.iter().enumerate() {
            let next = solid[(i + 1) % solid.len()];
            if next == *own {
                break;
            }
            let (a, b) = (self.arm_kind(&arms[*own]), self.arm_kind(&arms[next]));
            if a.switches() && b.switches() {
                continue;
            }
            // Rails are crossed straight.
            let round = if a.switches() || b.switches() {
                0.0
            } else {
                a.corner.max(b.corner)
            };
            let (x, y) = apart(arms[*own].out, arms[next].out, a.width / 2.0, b.width / 2.0, round);
            arms[*own].trim = arms[*own].trim.max(x);
            arms[next].trim = arms[next].trim.max(y);
        }
        for arm in arms.iter_mut() {
            let length = self.pieces.get(&arm.piece).map_or(0.0, |p| p.length());
            arm.trim = arm.trim.min(length * 0.45);
        }
    }

    pub(super) fn arm_kind(&self, arm: &Arm) -> &RoadKind {
        let kind = self.pieces.get(&arm.piece).map_or(0, |p| p.kind);
        &self.kinds[kind.min(self.kinds.len() - 1)]
    }

    /// How far from its start and from its end a piece leaves its joints.
    pub(super) fn trims(&self, id: PieceId) -> [f32; 2] {
        let Some(piece) = self.pieces.get(&id) else {
            return [0.0; 2];
        };
        [(piece.from, true), (piece.to, false)].map(|(joint, starts)| {
            let arms = self.joints.get(&joint).map_or(&[][..], |j| &j.arms);
            arms.iter()
                .find(|a| a.piece == id && a.starts == starts)
                .map_or(0.0, |a| a.trim)
        })
    }

    /// The place so far along a lane, measured on the middle of the road
    /// from the joint the lane comes from. `None` if the lane is gone.
    #[must_use]
    pub fn at(&self, lane: RoadLaneId, distance: f32) -> Option<RoadSpot> {
        let piece = self.pieces.get(&lane.piece)?;
        let lanes = &self.kind_of(piece).lanes;
        let mut own = lanes.iter().filter(|l| l.back != lane.forward);
        let side = own.clone().nth(lane.number.into()).or(own.next_back())?.side;
        let along = if lane.forward {
            distance
        } else {
            piece.length() - distance
        };
        let spot = piece.at(along).beside(side);
        Some(if lane.forward {
            spot
        } else {
            RoadSpot {
                direction: -spot.direction,
                ..spot
            }
        })
    }

    /// The part of a lane that is its own, from where the joint it comes
    /// from ends to where the next one begins.
    #[must_use]
    pub fn lane_range(&self, lane: RoadLaneId) -> Option<[f32; 2]> {
        let piece = self.pieces.get(&lane.piece)?;
        let [from, to] = self.trims(lane.piece);
        let (from, to) = if lane.forward { (from, to) } else { (to, from) };
        Some([from, piece.length() - to])
    }

    /// The joint a lane leads to.
    #[must_use]
    pub fn end_of(&self, lane: RoadLaneId) -> Option<JointId> {
        let piece = self.pieces.get(&lane.piece)?;
        Some(if lane.forward { piece.to } else { piece.from })
    }

    /// The curve of a turn, as points at even steps of its parameter, and
    /// its length.
    pub(super) fn curve(&self, turn: RoadTurn) -> Option<(Curve, f32)> {
        let (leaves, enters) = (self.lane_range(turn.from)?[1], self.lane_range(turn.to)?[0]);
        let before = self.pieces.get(&turn.from.piece)?.length() - leaves;
        let from = self.at(turn.from, leaves)?;
        let to = self.at(turn.to, enters)?;
        let far = from.position.distance(to.position);
        // A third is a straight line, 0.39 a quarter of a circle, two thirds
        // half of one.
        let straight = flat(from.direction).dot(flat(to.direction));
        let pull = far
            * if straight > 0.0 {
                0.39 - 0.057 * straight
            } else {
                0.39 - 0.28 * straight
            };
        // Back around the tip between two roads: over the joint, not over
        // the grass.
        let pull = if straight < -0.4 {
            pull.max(before.min(enters) * 0.75)
        } else {
            pull
        };
        let curve = Curve([
            from.position,
            from.position + from.direction * pull,
            to.position - to.direction * pull,
            to.position,
        ]);
        let mut long = 0.0;
        let mut last = from.position;
        for i in 1..=Curve::STEPS {
            let next = curve.at(i as f32 / Curve::STEPS as f32).position;
            long += last.distance(next);
            last = next;
        }
        Some((curve, long))
    }

    /// Whether two ways over the same joint get in each other's way: who
    /// goes first is the game's to say. Two that come from the same lane
    /// follow each other and don't.
    #[must_use]
    pub fn turns_cross(&self, a: RoadTurn, b: RoadTurn) -> bool {
        if a.joint != b.joint || a.from == b.from {
            return false;
        }
        if a.to == b.to {
            return true;
        }
        let (Some((a, _)), Some((b, _))) = (self.curve(a), self.curve(b)) else {
            return false;
        };
        let points = |c: &Curve| {
            let mut points = [Vec2::ZERO; Curve::STEPS + 1];
            for (i, p) in points.iter_mut().enumerate() {
                *p = flat(c.at(i as f32 / Curve::STEPS as f32).position);
            }
            points
        };
        let (a, b) = (points(&a), points(&b));
        a.windows(2).any(|p| {
            b.windows(2).any(|q| crosses(p[0], p[1], q[0], q[1]).is_some())
                || b.iter().any(|q| p[0].distance_squared(*q) < 1.6)
        })
    }
}

/// Where two lines cross, as a part of each, if they do.
pub(super) fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<(f32, f32)> {
    let (r, s) = (b - a, d - c);
    let k = r.perp_dot(s);
    if k.abs() < 1e-6 {
        return None;
    }
    let (t, u) = ((c - a).perp_dot(s) / k, (c - a).perp_dot(r) / k);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

/// A cubic Bézier curve.
#[derive(Clone, Copy, Debug)]
pub(super) struct Curve(pub [Vec3; 4]);

impl Curve {
    pub const STEPS: usize = 10;

    pub fn at(&self, t: f32) -> RoadSpot {
        let [a, b, c, d] = self.0;
        let u = 1.0 - t;
        let direction = (b - a) * (u * u) + (c - b) * (2.0 * u * t) + (d - c) * (t * t);
        RoadSpot {
            position: a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t),
            direction: direction.normalize_or((d - a).normalize_or_zero()),
        }
    }

    /// The place so far along it.
    pub fn along(&self, distance: f32) -> RoadSpot {
        let mut last = (0.0, self.0[0]);
        for i in 1..=Self::STEPS {
            let next = self.at(i as f32 / Self::STEPS as f32).position;
            let long = last.1.distance(next);
            if last.0 + long >= distance || i == Self::STEPS {
                let part = ((distance - last.0) / long.max(1e-5)).clamp(0.0, 1.0);
                return self.at((i as f32 - 1.0 + part) / Self::STEPS as f32);
            }
            last = (last.0 + long, next);
        }
        self.at(1.0)
    }
}

/// The corner between an arm and the next one clockwise: the edge of the
/// surface from one to the other, each point with the way that leads out.
pub(super) struct Corner {
    pub points: Vec<(Vec3, Vec2)>,
}

/// An arm as the surface of the joint sees it.
#[derive(Clone, Copy)]
pub(super) struct Mouth {
    pub arm: Arm,
    /// Whether the piece is a bridge there.
    pub bridge: bool,
    pub out: Vec2,
    /// The two edges of its surface where it begins: seen from the joint
    /// outward, the left and the right one.
    pub left: Vec3,
    pub right: Vec3,
}

impl RoadNetwork {
    /// Where the surfaces of a joint's arms begin, those that have one.
    pub(super) fn mouths(&self, joint: &RoadJoint) -> Vec<Mouth> {
        joint
            .arms
            .iter()
            .filter(|arm| self.arm_kind(arm).look.surface.is_some())
            .map(|arm| {
                let piece = &self.pieces[&arm.piece];
                let along = if arm.starts {
                    arm.trim
                } else {
                    piece.length() - arm.trim
                };
                let spot = piece.at(along);
                let out = flat(if arm.starts { spot.direction } else { -spot.direction }).normalize_or(arm.out);
                let half = vec3_of(out.perp()) * (self.kind_of(piece).width / 2.0);
                Mouth {
                    arm: *arm,
                    bridge: piece.is_bridge(along),
                    out,
                    left: spot.position - half,
                    right: spot.position + half,
                }
            })
            .collect()
    }

    /// The corner from one mouth to the next one clockwise.
    pub(super) fn corner(from: &Mouth, to: &Mouth) -> Corner {
        let (a, b) = (from.right, to.left);
        let far = flat(b) - flat(a);
        if far.length_squared() < 1e-4 {
            return Corner {
                points: vec![(a, from.out.perp()), (b, -to.out.perp())],
            };
        }
        // Both edges go on towards the joint and meet in the corner.
        let k = from.out.perp_dot(to.out);
        let middle = (flat(a) + flat(b)) / 2.0;
        let meet = if k.abs() > 0.05 {
            // a - out_a * s = b - out_b * t
            let s = -far.perp_dot(to.out) / k;
            let t = -far.perp_dot(from.out) / k;
            if s > 0.0 && t > 0.0 && s.max(t) < far.length() * 3.0 {
                flat(a) - from.out * s
            } else {
                middle
            }
        } else {
            middle
        };
        let straight = meet.distance_squared(middle) < 1e-3;
        let steps = if straight { 1 } else { 8 };
        let points = (0..=steps)
            .map(|i| {
                let t = i as f32 / steps as f32;
                let u = 1.0 - t;
                let p = flat(a) * (u * u) + meet * (2.0 * u * t) + flat(b) * (t * t);
                let along = (meet - flat(a)) * u + (flat(b) - meet) * t;
                // Clockwise around the joint: outward is on the left.
                let out = -along.normalize_or(far.normalize_or_zero()).perp();
                (Vec3::new(p.x, a.y * u + b.y * t, p.y), out)
            })
            .collect();
        Corner { points }
    }
}
