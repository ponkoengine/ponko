//! A road that isn't built yet: where it runs, how high it lies, what it
//! costs, and what is wrong with it.

use glam::{Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};

use super::crossing::crosses;
use super::kind::RoadKind;
use super::network::{Arm, JointId, PieceId, RoadNetwork, RoadPiece, RoadSnap, flat};

/// How far one point of a road is from the next.
const STEP: f32 = 2.0;
/// How much higher or lower than the ground a free end may lie so that the
/// road isn't too steep.
const GIVES: f32 = 5.0;

/// The ground that roads are planned on: as it is without them, since the
/// network says itself how they change it ([`RoadNetwork::shape`]).
///
/// A function from a place (x and z) to a height is one already:
/// `roads.plan(&|at: Vec2| hills(at), ..)`. A game that has water and houses
/// writes it for its own map.
pub trait RoadGround {
    /// How high the ground is at a place (x and z).
    fn height(&self, at: Vec2) -> f32;

    /// How high the water stands there, if there is any. Roads cross it on
    /// bridges.
    fn water(&self, at: Vec2) -> Option<f32> {
        let _ = at;
        None
    }

    /// Whether something stands within `radius` of the place that no road
    /// can go through: a house, the edge of the map.
    fn blocked(&self, at: Vec2, radius: f32) -> bool {
        let _ = (at, radius);
        false
    }
}

impl<F: Fn(Vec2) -> f32> RoadGround for F {
    fn height(&self, at: Vec2) -> f32 {
        self(at)
    }
}

/// How a road goes from where it starts to where it leads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Bend {
    /// Straight there.
    Straight,
    /// On from the road it starts at in one even bend, and into the one it
    /// leads to, if those end there. Straight otherwise.
    #[default]
    Smooth,
    /// In a bend that leaves towards this point and arrives from there: for
    /// a tool with three clicks.
    Around(Vec3),
}

/// How [`RoadNetwork::plan`] goes about it. A [`Bend`] is one with everything
/// else as usual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct RoadOptions {
    /// Which of the network's kinds it is.
    pub kind: usize,
    /// How it bends.
    pub bend: Bend,
    /// Crosses other roads on a bridge instead of meeting them.
    pub over: bool,
}

impl RoadOptions {
    /// Of kind number `kind`.
    #[must_use]
    pub fn kind(kind: usize) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }
    /// The same with another bend.
    #[must_use]
    pub fn with_bend(self, bend: Bend) -> Self {
        Self { bend, ..self }
    }
    /// The same, crossing other roads on a bridge.
    #[must_use]
    pub fn with_over(self, over: bool) -> Self {
        Self { over, ..self }
    }
}

impl From<Bend> for RoadOptions {
    fn from(bend: Bend) -> Self {
        Self::default().with_bend(bend)
    }
}

/// Why a road can't be built, and where: what to tell the player. It writes
/// itself as a short sentence in English.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum RoadProblem {
    /// Its start and its end, or two of its crossings, are too close
    /// together.
    TooShort(Vec3),
    /// It climbs more than [`RoadKind::max_slope`].
    TooSteep(Vec3),
    /// A bend is tighter than [`RoadKind::min_radius`].
    TooTight(Vec3),
    /// It meets another one at less than [`RoadKind::min_angle`].
    TooSharp(Vec3),
    /// It cuts deeper into the ground than [`RoadKind::max_cut`].
    TooDeep(Vec3),
    /// It runs along another one or over a crossing, too close to it.
    TooClose(Vec3),
    /// [`RoadGround::blocked`] says that something stands there.
    Blocked(Vec3),
    /// What it starts at or leads to is gone.
    Gone,
}

impl RoadProblem {
    /// Where it is, if it is anywhere.
    #[must_use]
    pub fn place(self) -> Option<Vec3> {
        match self {
            Self::TooShort(at)
            | Self::TooSteep(at)
            | Self::TooTight(at)
            | Self::TooSharp(at)
            | Self::TooDeep(at)
            | Self::TooClose(at)
            | Self::Blocked(at) => Some(at),
            Self::Gone => None,
        }
    }
}

impl std::fmt::Display for RoadProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooShort(_) => "Too short",
            Self::TooSteep(_) => "Too steep: go a longer way",
            Self::TooTight(_) => "The bend is too tight",
            Self::TooSharp(_) => "Meets the other one at too sharp an angle",
            Self::TooDeep(_) => "Too deep into the hill: go around it",
            Self::TooClose(_) => "Too close to another one",
            Self::Blocked(_) => "Something is in the way",
            Self::Gone => "What it was joined to is gone",
        })
    }
}

/// A road that isn't built yet, from [`RoadNetwork::plan`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RoadPlan {
    /// Which kind it is.
    pub kind: usize,
    /// The points along its middle.
    pub points: Vec<Vec3>,
    /// For each stretch between two points, whether it is a bridge.
    pub bridge: Vec<bool>,
    /// How long it is.
    pub length: f32,
    /// How much of it is a bridge.
    pub bridge_length: f32,
    /// How steep it is where it is steepest: 0.05 climbs 5 for every 100.
    pub slope: f32,
    /// What it costs, from the prices of its kind, in whole units.
    pub cost: i64,
    /// Why it can't be built. The first thing one notices; the rest of the
    /// plan is still there to be drawn.
    pub problem: Option<RoadProblem>,
    /// Where it starts, what it meets on the way, and where it leads, each
    /// with how far along it is.
    pub(super) stops: Vec<(f32, RoadSnap)>,
    pub(super) ends: [Vec2; 2],
    pub(super) planned_for: u64,
    /// Half of what it takes up.
    pub(super) half: f32,
}

impl RoadPlan {
    /// Where it leads: the place for its price.
    #[must_use]
    pub fn end(&self) -> Vec3 {
        self.points[self.points.len() - 1]
    }

    /// The roads it will meet or cross, its ends left out.
    #[must_use]
    pub fn crossings(&self) -> usize {
        self.stops.len().saturating_sub(2)
    }

    pub(super) fn piece(&self) -> RoadPiece {
        let ends = [JointId::default(); 2];
        RoadPiece::new(self.kind, ends, self.points.clone(), self.bridge.clone(), self.ends)
    }
}

/// A height the road must have at some point: a joint, a road it meets.
struct Pin {
    along: f32,
    height: f32,
    /// How far around it the road stays level.
    level: f32,
}

/// Another road that crosses the line.
struct Meets {
    along: f32,
    piece: PieceId,
    on: f32,
    height: f32,
    /// How far along the plan the other one lies under it.
    wide: f32,
}

impl RoadNetwork {
    /// Works out a road from one place to another: how it bends, how it
    /// climbs, where it needs a bridge, what it crosses, what it costs, and
    /// what is wrong with it. Nothing is changed, so it can be asked anew in
    /// every frame while the player draws.
    ///
    /// `ground` is the ground without roads. A road that comes from a joint
    /// or a road ([`snap`](Self::snap)) will be joined to it, and one that
    /// crosses another meets it in a new joint, unless it passes high above
    /// or below it.
    #[must_use]
    pub fn plan(
        &self,
        ground: &impl RoadGround,
        from: impl Into<RoadSnap>,
        to: impl Into<RoadSnap>,
        options: impl Into<RoadOptions>,
    ) -> RoadPlan {
        self.plan_on(ground, from.into(), to.into(), options.into())
    }

    fn plan_on(&self, ground: &dyn RoadGround, from: RoadSnap, to: RoadSnap, options: RoadOptions) -> RoadPlan {
        let number = options.kind.min(self.kinds.len() - 1);
        let kind = &self.kinds[number];
        let (a, b) = (self.place(from), self.place(to));
        let gone = a.is_none() || b.is_none();
        let a = a.or(b).unwrap_or_default();
        let b = b.unwrap_or(a);
        let mut plan = RoadPlan {
            kind: number,
            points: vec![a, b],
            bridge: vec![false],
            length: a.distance(b),
            bridge_length: 0.0,
            slope: 0.0,
            cost: 0,
            problem: gone.then_some(RoadProblem::Gone),
            stops: vec![(0.0, from), (0.0, to)],
            ends: [(flat(b) - flat(a)).normalize_or(Vec2::X); 2],
            planned_for: self.fingerprint(),
            half: kind.half(),
        };
        // Shorter than this there is no road left between the joints.
        let short = (kind.width * 1.2).max(kind.min_radius * 0.3).max(1.0);
        if gone || flat(a).distance(flat(b)) < short {
            plan.problem = plan.problem.or(Some(RoadProblem::TooShort(b)));
            return plan;
        }

        // The line, from above.
        let (mut line, ends) = self.line(kind, (flat(a), from), (flat(b), to), options.bend);
        plan.ends = ends;
        let joints = self.pull_to_joints(&mut line, from, to);
        let mut along = vec![0.0f32; line.len()];
        for i in 1..line.len() {
            along[i] = along[i - 1] + line[i].distance(line[i - 1]);
        }
        let total = along[along.len() - 1];

        // What it crosses.
        let mut meets = self.meets(&line, &along, from, to, &joints);
        let mut stops = vec![(0.0, from)];
        stops.extend(joints.iter().map(|(i, id)| (along[*i], RoadSnap::Joint(*id))));

        // How high it lies.
        let half = kind.half();
        let own: Vec<f32> = line.iter().map(|p| self.shape(*p, ground.height(*p))).collect();
        let mut floor = vec![f32::MIN; line.len()];
        for (f, p) in floor.iter_mut().zip(&line) {
            if let Some(water) = ground.water(*p).filter(|w| *w > ground.height(*p) - 0.5) {
                *f = water + kind.above_water;
            }
        }
        // On free ground an end may lie a little higher or lower than the
        // player pointed, if it is too steep otherwise.
        let (mut low, mut high) = (a.y, b.y);
        if kind.earthworks && kind.max_slope > 0.0 && joints.is_empty() {
            let level = self.level_at(from) + self.level_at(to);
            let most = (total - level).max(0.0) * kind.max_slope * 0.95;
            let over = (high - low).abs() - most;
            if over > 0.0 && over <= GIVES {
                let by = over.copysign(high - low);
                if matches!(to, RoadSnap::Free(_)) {
                    high -= by;
                } else if matches!(from, RoadSnap::Free(_)) {
                    low += by;
                }
            }
        }
        let mut pins = vec![
            Pin {
                along: 0.0,
                height: low,
                level: self.level_at(from),
            },
            Pin {
                along: total,
                height: high,
                level: self.level_at(to),
            },
        ];
        for (i, id) in &joints {
            pins.push(Pin {
                along: along[*i],
                height: self.joints[id].at.y,
                level: self.level_at(RoadSnap::Joint(*id)),
            });
        }
        if kind.switches() {
            self.beside_tracks(kind, &line, &along, from, to, &mut pins);
        }
        let mut heights = heights(kind, &along, &own, &pins, &floor).0;
        // High above or below another road it passes by; else they meet.
        let mut over = Vec::new();
        for m in std::mem::take(&mut meets) {
            let own = value_at(&along, &heights, m.along);
            let room = kind.clearance.max(self.kind_of(&self.pieces[&m.piece]).clearance) + 1.0;
            if options.over || own - m.height > room {
                for (f, s) in floor.iter_mut().zip(&along) {
                    if (s - m.along).abs() < m.wide {
                        *f = f.max(m.height + room);
                    }
                }
                over.push((m.along, m.wide));
            } else if m.height - own <= room || !self.pieces[&m.piece].is_bridge(m.on) {
                // Not under a bridge.
                meets.push(m);
            }
        }
        for m in &meets {
            pins.push(Pin {
                along: m.along,
                height: m.height,
                level: m.wide,
            });
            stops.push((m.along, self.snap_on(m.piece, m.on)));
        }
        let steep;
        (heights, steep) = self::heights(kind, &along, &own, &pins, &floor);
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        stops.push((total, to));

        plan.points = line.iter().zip(&heights).map(|(p, y)| vec3(p.x, *y, p.y)).collect();
        plan.bridge = bridges(kind, ground, &plan.points, &along, &over, &floor);
        let steep = steep.map(|i| plan.points[i]);
        self.judge(kind, ground, &mut plan, steep, half, &own);
        let mut cost = 0.0f64;
        let (mut length, mut bridge) = (0.0, 0.0);
        for (i, w) in plan.points.windows(2).enumerate() {
            let long = w[0].distance(w[1]);
            length += long;
            if plan.bridge[i] {
                bridge += long;
                cost += f64::from(long * kind.bridge_cost);
            } else {
                let deep = if kind.earthworks { (w[0].y - own[i]).abs() } else { 0.0 };
                let earth = deep * (2.0 * half + deep / kind.bank.max(0.1));
                cost += f64::from(long * (kind.cost + earth * kind.earth_cost));
            }
        }
        (plan.length, plan.bridge_length, plan.cost) = (length, bridge, cost.round() as i64);
        // The stops are measured on the slope from here on, as pieces are.
        let piece = plan.piece();
        for (s, _) in &mut stops {
            let i = along.partition_point(|a| *a <= *s).clamp(1, along.len() - 1) - 1;
            let part = (*s - along[i]) / (along[i + 1] - along[i]).max(1e-5);
            *s = piece.along(i) + (piece.along(i + 1) - piece.along(i)) * part;
        }
        // Twice at the same joint is once.
        stops.dedup_by(|b, a| a.1 == b.1);
        plan.stops = stops;
        self.judge_stops(kind, &mut plan, &piece, short);
        plan
    }

    /// The line from above, and which way it goes at its ends.
    fn line(
        &self,
        kind: &RoadKind,
        from: (Vec2, RoadSnap),
        to: (Vec2, RoadSnap),
        bend: Bend,
    ) -> (Vec<Vec2>, [Vec2; 2]) {
        let ((a, start), (b, end)) = (from, to);
        let way = b - a;
        let far = way.length();
        let straight = way / far;
        let steps = |long: f32| (long / STEP).ceil().clamp(2.0, 20_000.0) as usize;
        let (out, into) = match bend {
            Bend::Straight => (None, None),
            Bend::Around(p) => {
                let p = flat(p);
                let curve = |t: f32| a * ((1.0 - t) * (1.0 - t)) + p * (2.0 * t * (1.0 - t)) + b * (t * t);
                let n = steps(a.distance(p) + p.distance(b));
                let ends = [(p - a).normalize_or(straight), (b - p).normalize_or(straight)];
                return (
                    even(&(0..=n).map(|i| curve(i as f32 / n as f32)).collect::<Vec<_>>()),
                    ends,
                );
            }
            Bend::Smooth => (
                self.goes_on(kind, start, straight),
                self.goes_on(kind, end, -straight).map(|d| -d),
            ),
        };
        let line = match (out, into) {
            // Nearly behind it: no bend helps.
            (Some(out), None) if out.dot(straight) > -0.5 => arc(a, b, out, steps),
            (None, Some(into)) if into.dot(straight) > -0.5 => {
                let mut line = arc(b, a, -into, steps);
                line.reverse();
                line
            }
            (Some(out), Some(into)) if out.dot(straight).min(into.dot(straight)) > -0.3 => {
                let pull = far * 0.4;
                let (p, q) = (a + out * pull, b - into * pull);
                let curve = |t: f32| {
                    let u = 1.0 - t;
                    a * (u * u * u) + p * (3.0 * u * u * t) + q * (3.0 * u * t * t) + b * (t * t * t)
                };
                let n = steps(far * 1.3);
                even(&(0..=n).map(|i| curve(i as f32 / n as f32)).collect::<Vec<_>>())
            }
            _ => {
                let n = steps(far);
                (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).collect()
            }
        };
        let last = line.len() - 1;
        let bent = line.len() > 2 && (line[1] - line[0]).normalize_or(straight).dot(straight) < 0.999_999
            || (line[last] - line[last - 1]).normalize_or(straight).dot(straight) < 0.999_999;
        let ends = if bent {
            // Of the curve itself where it is given, else of its last steps.
            let edge = |own: Option<Vec2>, p: [Vec2; 3]| {
                own.unwrap_or_else(|| (p[0] * -1.5 + p[1] * 2.0 - p[2] * 0.5).normalize_or(straight))
            };
            [
                edge(out, [line[0], line[1], line[2.min(last)]]),
                edge(into, [-line[last], -line[last - 1], -line[last.saturating_sub(2)]]),
            ]
        } else {
            [straight; 2]
        };
        (line, ends)
    }

    /// Which way a new road goes on from a place without a corner: from a
    /// dead end, or, for rails, out of a switch.
    fn goes_on(&self, kind: &RoadKind, from: RoadSnap, towards: Vec2) -> Option<Vec2> {
        if kind.min_radius <= 0.0 {
            return None;
        }
        let best = |ways: &mut dyn Iterator<Item = Vec2>| ways.max_by(|a, b| a.dot(towards).total_cmp(&b.dot(towards)));
        match from {
            RoadSnap::Free(_) => None,
            RoadSnap::Joint(id) => {
                let joint = self.joints.get(&id)?;
                if joint.arms.len() > 1 && !kind.switches() {
                    return None;
                }
                best(&mut joint.arms.iter().map(|a| -a.out))
            }
            RoadSnap::On(piece, along) if kind.switches() => {
                let way = flat(self.pieces.get(&piece)?.at(along).direction).normalize_or_zero();
                best(&mut [way, -way].into_iter())
            }
            RoadSnap::On(..) => None,
        }
    }

    /// Joints that the line passes over almost: it is bent to go through
    /// them. Which point of the line each one is.
    fn pull_to_joints(&self, line: &mut [Vec2], from: RoadSnap, to: RoadSnap) -> Vec<(usize, JointId)> {
        let mut found: Vec<(usize, JointId, f32)> = Vec::new();
        let ends = [line[0], line[line.len() - 1]];
        for (i, p) in line.iter().enumerate() {
            self.near(*p, 0.0, |id, _, _| {
                let piece = &self.pieces[&id];
                for joint in [piece.from, piece.to] {
                    if from == RoadSnap::Joint(joint) || to == RoadSnap::Joint(joint) {
                        continue;
                    }
                    let own = &self.joints[&joint];
                    let far = flat(own.at).distance(*p);
                    let wide = own.arms.iter().fold(0.0f32, |w, a| w.max(self.arm_kind(a).width));
                    if far > wide * 1.2 || own.arms.iter().all(|a| self.arm_kind(a).switches()) {
                        continue;
                    }
                    match found.iter_mut().find(|f| f.1 == joint) {
                        Some(f) if far < f.2 => (f.0, f.2) = (i, far),
                        Some(_) => {}
                        None => found.push((i, joint, far)),
                    }
                }
            });
        }
        // Not where it would have to leave its own ends.
        let last = line.len() - 1;
        found.retain(|f| {
            let at = flat(self.joints[&f.1].at);
            f.0 > 0 && f.0 < last && ends.iter().all(|e| e.distance(at) > STEP * 4.0)
        });
        for (i, joint, _) in &found {
            let by = flat(self.joints[joint].at) - line[*i];
            for (k, p) in line.iter_mut().enumerate() {
                // Over some 30 units on both sides, and nothing at the ends.
                let room = (*i).min(last - *i).min(15) as f32;
                let part = 1.0 - k.abs_diff(*i) as f32 / room;
                if part > 0.0 {
                    *p += by * (part * part * (3.0 - 2.0 * part));
                }
            }
        }
        found.sort_by_key(|f| (f.0, f.1));
        found.into_iter().map(|(i, joint, _)| (i, joint)).collect()
    }

    /// The pieces the line crosses, what it starts at, leads to and passes
    /// through left out.
    fn meets(
        &self,
        line: &[Vec2],
        along: &[f32],
        from: RoadSnap,
        to: RoadSnap,
        joints: &[(usize, JointId)],
    ) -> Vec<Meets> {
        let (total, last) = (along[along.len() - 1], line.len() - 1);
        let mut found: Vec<Meets> = Vec::new();
        for i in 0..last {
            let (a, b) = (line[i], line[i + 1]);
            self.near(a, 0.0, |id, start, end| {
                let piece = &self.pieces[&id];
                for k in start..end {
                    let (c, d) = (flat(piece.points[k]), flat(piece.points[k + 1]));
                    let Some((t, u)) = crosses(a, b, c, d) else {
                        continue;
                    };
                    let s = along[i] + (along[i + 1] - along[i]) * t;
                    let on = piece.along(k) + (piece.along(k + 1) - piece.along(k)) * u;
                    // Where it is joined anyway.
                    let own = |snap: RoadSnap, s: f32| match snap {
                        RoadSnap::On(own, at) => own == id && s < 6.0 && (at - on).abs() < 6.0,
                        RoadSnap::Joint(j) => {
                            let ours = (j == piece.from && on < 6.0) || (j == piece.to && on > piece.length() - 6.0);
                            s < 6.0 && ours
                        }
                        RoadSnap::Free(_) => false,
                    };
                    let through = joints.iter().any(|(k, j)| {
                        (*j == piece.from || *j == piece.to) && (along[*k] - s).abs() < self.kind_of(piece).width * 1.5
                    });
                    let twice = found.iter().any(|f| f.piece == id && (f.along - s).abs() < 3.0);
                    if own(from, s) || own(to, total - s) || through || twice {
                        continue;
                    }
                    let sharp = (b - a)
                        .normalize_or_zero()
                        .perp_dot((d - c).normalize_or_zero())
                        .abs()
                        .max(0.2);
                    found.push(Meets {
                        along: s,
                        piece: id,
                        on,
                        height: piece.at(on).position.y,
                        wide: self.kind_of(piece).half() / sharp + 1.0,
                    });
                }
            });
        }
        found.sort_by(|a, b| a.along.total_cmp(&b.along).then(a.piece.cmp(&b.piece)));
        found
    }

    /// In a switch both tracks lie on one bed: as high as each other until
    /// they are apart.
    fn beside_tracks(
        &self,
        kind: &RoadKind,
        line: &[Vec2],
        along: &[f32],
        from: RoadSnap,
        to: RoadSnap,
        pins: &mut Vec<Pin>,
    ) {
        let mut follow = |points: &mut dyn Iterator<Item = usize>| {
            for i in points {
                let beside = self.nearest(line[i], kind.half() * 2.0);
                let Some((id, on, _)) = beside.filter(|(id, on, _)| {
                    let piece = &self.pieces[id];
                    self.kind_of(piece).switches() && *on > 0.0 && *on < piece.length()
                }) else {
                    break;
                };
                pins.push(Pin {
                    along: along[i],
                    height: self.pieces[&id].at(on).position.y,
                    level: 0.0,
                });
            }
        };
        if !matches!(from, RoadSnap::Free(_)) {
            follow(&mut (1..line.len() / 2));
        }
        if !matches!(to, RoadSnap::Free(_)) {
            follow(&mut (line.len() / 2..line.len() - 1).rev());
        }
    }

    /// How far from a place a road that starts there stays level: as far as
    /// the surface of what it starts at reaches.
    fn level_at(&self, at: RoadSnap) -> f32 {
        match at {
            RoadSnap::Free(_) => 0.0,
            RoadSnap::On(id, _) => self.pieces.get(&id).map_or(0.0, |p| self.kind_of(p).width / 2.0 + 1.0),
            RoadSnap::Joint(id) => self.joints.get(&id).map_or(0.0, |j| match &j.arms[..] {
                [] | [_] => 0.0,
                arms => arms
                    .iter()
                    .fold(0.0, |w, a| f32::max(w, self.arm_kind(a).width / 2.0 + 1.0)),
            }),
        }
    }

    /// What is wrong with the line and its heights.
    fn judge(
        &self,
        kind: &RoadKind,
        ground: &dyn RoadGround,
        plan: &mut RoadPlan,
        steep: Option<Vec3>,
        half: f32,
        own: &[f32],
    ) {
        let points = &plan.points;
        let last = points.len() - 1;
        let mut slope = 0.0f32;
        let mut problem = None;
        let mut say = |p: RoadProblem| {
            if problem.is_none() {
                problem = Some(p);
            }
        };
        let mut steepest = Vec3::ZERO;
        for w in points.windows(2) {
            let level = flat(w[1] - w[0]).length().max(0.01);
            let s = (w[1].y - w[0].y).abs() / level;
            if s > slope {
                (slope, steepest) = (s, w[0]);
            }
        }
        if kind.max_slope > 0.0 {
            if let Some(at) = steep {
                say(RoadProblem::TooSteep(at));
            } else if slope > kind.max_slope * 1.02 + 0.002 {
                say(RoadProblem::TooSteep(steepest));
            }
        }
        if kind.min_radius > 0.0 {
            // Over 3 points on both sides, so that a kink counts too.
            let reach = 3.min(last / 2).max(1);
            for i in reach..=last - reach {
                let (a, b, c) = (flat(points[i - reach]), flat(points[i]), flat(points[i + reach]));
                let turn = 2.0 * (b - a).perp_dot(c - b).abs();
                let radius = a.distance(b) * b.distance(c) * a.distance(c) / turn.max(1e-6);
                if radius < kind.min_radius * 0.95 {
                    say(RoadProblem::TooTight(points[i]));
                    break;
                }
            }
        }
        for (i, p) in points.iter().enumerate() {
            let over = p.y - own[i];
            if kind.max_cut > 0.0 && kind.earthworks && -over > kind.max_cut {
                say(RoadProblem::TooDeep(*p));
            }
            // A house can stand under a high bridge.
            if over < 8.0 && ground.blocked(flat(*p), half) {
                say(RoadProblem::Blocked(*p));
            }
        }
        plan.slope = slope;
        plan.problem = plan.problem.or(problem);
    }

    /// What is wrong where it meets others.
    fn judge_stops(&self, kind: &RoadKind, plan: &mut RoadPlan, piece: &RoadPiece, short: f32) {
        let mut problem = None;
        let mut say = |p: RoadProblem| {
            if problem.is_none() {
                problem = Some(p);
            }
        };
        for w in plan.stops.windows(2) {
            if w[1].0 - w[0].0 < short {
                say(RoadProblem::TooShort(piece.at(w[1].0).position));
            }
        }
        // The sharpest angle, as a cosine.
        let sharp = kind.min_angle.cos();
        let count = plan.stops.len();
        // How far from each stop others may be close: until they are apart.
        let mut around: Vec<(f32, f32)> = Vec::new();
        for (i, (s, snap)) in plan.stops.iter().enumerate() {
            let spot = piece.at(*s);
            let way = flat(spot.direction).normalize_or_zero();
            let mut own = Vec::new();
            if i > 0 {
                own.push(if i + 1 == count { -plan.ends[1] } else { -way });
            }
            if i + 1 < count {
                own.push(if i == 0 { plan.ends[0] } else { way });
            }
            let others: Vec<(Vec2, f32)> = match snap {
                RoadSnap::Free(_) => Vec::new(),
                RoadSnap::Joint(id) => {
                    let arms: &[Arm] = self.joints.get(id).map_or(&[], |j| &j.arms);
                    arms.iter().map(|a| (a.out, self.arm_kind(a).width / 2.0)).collect()
                }
                RoadSnap::On(id, at) => self.pieces.get(id).map_or(Vec::new(), |p| {
                    let way = flat(p.at(*at).direction).normalize_or_zero();
                    let half = self.kind_of(p).width / 2.0;
                    vec![(way, half), (-way, half)]
                }),
            };
            let mut reach = 0.0f32;
            for out in &own {
                for (other, half) in &others {
                    let cos = out.dot(*other);
                    if cos > sharp + 1e-3 {
                        say(RoadProblem::TooSharp(spot.position));
                    }
                    let sin = out.perp_dot(*other).abs();
                    let clear = half + kind.half() + 1.0;
                    let far = if cos < 0.0 {
                        clear * 1.5
                    } else {
                        clear / sin.max(0.05) * 1.2
                    };
                    reach = reach.max(if kind.switches() { far.max(90.0) } else { far });
                }
            }
            around.push((*s, reach));
        }
        // Along another one.
        for (i, p) in piece.points.iter().enumerate().step_by(2) {
            let s = piece.along(i);
            if around.iter().any(|(at, reach)| (s - at).abs() < *reach) {
                continue;
            }
            self.near(flat(*p), 0.0, |id, from, end| {
                let other = &self.pieces[&id];
                let (at, _, far) = other.nearest_in(flat(*p), from, end);
                let apart =
                    kind.width / 2.0 + self.kind_of(other).width / 2.0 + kind.edge.max(self.kind_of(other).edge) * 0.5;
                if far < apart && (other.at(at).position.y - p.y).abs() < kind.clearance.min(4.0) {
                    say(RoadProblem::TooClose(*p));
                }
            });
        }
        plan.problem = plan.problem.or(problem);
    }
}

/// A line of points at even steps.
fn even(line: &[Vec2]) -> Vec<Vec2> {
    let mut along = vec![0.0f32];
    for w in line.windows(2) {
        along.push(along[along.len() - 1] + w[0].distance(w[1]));
    }
    let total = along[along.len() - 1];
    let n = (total / STEP).ceil().max(2.0) as usize;
    (0..=n)
        .map(|i| {
            let s = total * i as f32 / n as f32;
            let k = along.partition_point(|a| *a <= s).clamp(1, line.len() - 1) - 1;
            let part = (s - along[k]) / (along[k + 1] - along[k]).max(1e-6);
            line[k].lerp(line[k + 1], part.min(1.0))
        })
        .collect()
}

/// The part of a circle that leaves `a` towards `out` and goes through `b`.
fn arc(a: Vec2, b: Vec2, out: Vec2, steps: impl Fn(f32) -> usize) -> Vec<Vec2> {
    let way = b - a;
    let far = way.length();
    let dir = way / far;
    let (cos, sin) = (out.dot(dir), out.perp_dot(dir));
    if sin.abs() < 0.01 && cos > 0.0 {
        let n = steps(far);
        return (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).collect();
    }
    // Halved again and again: each half leaves at half the angle, which
    // needs square roots only.
    let mut line = vec![a, b];
    let (mut cos, mut turn) = (cos, sin.signum());
    let mut long = far;
    while long > STEP * 0.6 && line.len() < 20_000 {
        // The middle of the arc lies on the line that leaves at half the
        // angle between `out` and the chord.
        let half_cos = ((1.0 + cos) / 2.0).max(0.0).sqrt();
        let half_sin = ((1.0 - cos) / 2.0).max(0.0).sqrt() * turn;
        let mut next = Vec::with_capacity(line.len() * 2);
        for w in line.windows(2) {
            let chord = w[1] - w[0];
            // Turned back by half the angle, as long as half the arc's chord.
            let turned = Vec2::new(
                chord.x * half_cos + chord.y * half_sin,
                chord.y * half_cos - chord.x * half_sin,
            );
            next.push(w[0]);
            next.push(w[0] + turned / (2.0 * half_cos));
        }
        next.push(b);
        line = next;
        long = line[0].distance(line[1]);
        cos = half_cos;
        turn = turn.signum();
    }
    even(&line)
}

/// The value at `at` of a line of values.
fn value_at(along: &[f32], values: &[f32], at: f32) -> f32 {
    let k = along.partition_point(|a| *a <= at).clamp(1, along.len() - 1) - 1;
    let part = ((at - along[k]) / (along[k + 1] - along[k]).max(1e-5)).clamp(0.0, 1.0);
    values[k] + (values[k + 1] - values[k]) * part
}

/// How high the road lies at each point: along the ground, through the pins,
/// over the floor, never steeper than it may. And where that can't be done.
fn heights(kind: &RoadKind, along: &[f32], own: &[f32], pins: &[Pin], floor: &[f32]) -> (Vec<f32>, Option<usize>) {
    let n = along.len();
    if !kind.earthworks {
        let mut y = own.to_vec();
        for pin in pins {
            let k = along.partition_point(|a| *a < pin.along).min(n - 1);
            y[k] = pin.height;
        }
        return (y, None);
    }
    // A little less than allowed, so that rounding and joints don't count.
    let slope = if kind.max_slope > 0.0 {
        kind.max_slope * 0.97
    } else {
        10.0
    };
    let pinned = |i: usize| pins.iter().any(|p| (along[i] - p.along).abs() <= p.level + 0.01);
    let (mut lo, mut hi) = (vec![f32::MIN; n], vec![f32::MAX; n]);
    let mut steep = None;
    for pin in pins {
        for i in 0..n {
            let by = slope * ((along[i] - pin.along).abs() - pin.level).max(0.0);
            lo[i] = lo[i].max(pin.height - by);
            hi[i] = hi[i].min(pin.height + by);
        }
    }
    for i in 0..n {
        if lo[i] > hi[i] + 0.05 && steep.is_none() {
            steep = Some(i);
        }
        if lo[i] > hi[i] {
            let middle = (lo[i] + hi[i]) / 2.0;
            (lo[i], hi[i]) = (middle, middle);
        }
    }
    let mut y: Vec<f32> = (0..n).map(|i| own[i].max(floor[i]).clamp(lo[i], hi[i])).collect();
    // Small bumps go first, then what is too steep: the middle between the
    // lowest line above the ground and the highest one below it.
    let smooth = |y: &mut Vec<f32>, times: usize| {
        let mut old = y.clone();
        for _ in 0..times {
            old.copy_from_slice(y);
            for i in 1..n - 1 {
                if !pinned(i) {
                    y[i] = (old[i - 1] + old[i] * 2.0 + old[i + 1]) / 4.0;
                }
            }
        }
    };
    smooth(&mut y, 30);
    let (mut up, mut down) = (y.clone(), y.clone());
    for i in 1..n {
        let by = slope * (along[i] - along[i - 1]);
        up[i] = up[i].min(up[i - 1] + by);
        down[i] = down[i].max(down[i - 1] - by);
    }
    for i in (0..n - 1).rev() {
        let by = slope * (along[i + 1] - along[i]);
        up[i] = up[i].min(up[i + 1] + by);
        down[i] = down[i].max(down[i + 1] - by);
    }
    for i in 0..n {
        y[i] = ((up[i] + down[i]) / 2.0).clamp(lo[i], hi[i]);
    }
    smooth(&mut y, 30);
    // Over water and over other roads, rising towards them in time.
    let mut least = floor.to_vec();
    for i in 1..n {
        least[i] = least[i].max(least[i - 1] - slope * (along[i] - along[i - 1]));
    }
    for i in (0..n - 1).rev() {
        least[i] = least[i].max(least[i + 1] - slope * (along[i + 1] - along[i]));
    }
    for i in 0..n {
        if least[i] > hi[i] + 0.3 && floor[i] > f32::MIN && !pinned(i) && steep.is_none() {
            steep = Some(i);
        }
        y[i] = y[i].max(least[i].min(hi[i]));
    }
    (y, steep)
}

/// Which stretches are bridges.
fn bridges(
    kind: &RoadKind,
    ground: &dyn RoadGround,
    points: &[Vec3],
    along: &[f32],
    over: &[(f32, f32)],
    floor: &[f32],
) -> Vec<bool> {
    let n = points.len() - 1;
    if !kind.earthworks {
        return vec![false; n];
    }
    let mut out: Vec<bool> = (0..n)
        .map(|i| {
            let middle = (points[i] + points[i + 1]) / 2.0;
            let s = (along[i] + along[i + 1]) / 2.0;
            let own = ground.height(flat(middle));
            let wet = ground.water(flat(middle)).is_some_and(|w| w > own);
            wet && floor[i].max(floor[i + 1]) > f32::MIN
                || (kind.bridge > 0.0 && middle.y - own > kind.bridge)
                || over.iter().any(|(at, wide)| (s - at).abs() < wide + 2.0)
        })
        .collect();
    // No short banks between two bridges.
    let mut i = 0;
    while i < n {
        let end = (i..n).find(|k| out[*k] != out[i]).unwrap_or(n);
        if !out[i] && i > 0 && end < n && along[end] - along[i] < 10.0 {
            out[i..end].fill(true);
        }
        i = end;
    }
    out
}
