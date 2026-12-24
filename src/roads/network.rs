//! The network itself: joints and the pieces between them, and how they are
//! found, joined, split, taken away and put back.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};

use super::kind::RoadKind;
use super::plan::RoadPlan;
use crate::camera::Rect;

/// Which joint of a [`RoadNetwork`]. An id is never given twice, so one of a
/// joint that is gone finds nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JointId(pub u32);

/// Which piece of a [`RoadNetwork`]. An id is never given twice, so one of a
/// piece that is gone finds nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PieceId(pub u32);

/// A place that a road can start from or lead to: what
/// [`RoadNetwork::snap`] finds under the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoadSnap {
    /// Free ground.
    Free(Vec3),
    /// A joint.
    Joint(JointId),
    /// On a piece, so far from its start. A road that is built from here
    /// splits it.
    On(PieceId, f32),
}

impl From<Vec3> for RoadSnap {
    fn from(at: Vec3) -> Self {
        Self::Free(at)
    }
}
impl From<JointId> for RoadSnap {
    fn from(joint: JointId) -> Self {
        Self::Joint(joint)
    }
}

/// A place on a road, and which way it goes there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct RoadSpot {
    /// Where it is, on the surface.
    pub position: Vec3,
    /// Which way one goes there, 1 long, up and down with the slope.
    pub direction: Vec3,
}

impl RoadSpot {
    /// The place so far to the right of it (to the left, if negative): a
    /// bus stop beside the lane, a lamp beside the road.
    #[must_use]
    pub fn beside(self, side: f32) -> Self {
        let right = right_of(flat(self.direction).normalize_or_zero());
        Self {
            position: self.position + vec3(right.x, 0.0, right.y) * side,
            ..self
        }
    }

    /// The transform of something that stands there and looks ahead.
    #[must_use]
    pub fn transform(self) -> crate::d3::Transform {
        let mut transform = crate::d3::Transform::at(self.position);
        if self.direction != Vec3::ZERO {
            transform.rotation = ponko_base::transform::look_rotation(self.direction);
        }
        transform
    }
}

/// From above: x and z.
pub(super) fn flat(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}
/// The right-hand side of something that goes `d` (x and z).
pub(super) fn right_of(d: Vec2) -> Vec2 {
    d.perp()
}

/// A piece of road between two joints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedPiece", into = "SavedPiece")]
pub struct RoadPiece {
    pub(super) kind: usize,
    pub(super) from: JointId,
    pub(super) to: JointId,
    pub(super) points: Vec<Vec3>,
    /// For each stretch between two points, whether it is a bridge.
    pub(super) bridge: Vec<bool>,
    /// Which way it goes at its start and its end, from above.
    pub(super) ends: [Vec2; 2],
    // What follows from the rest:
    along: Vec<f32>,
    bounds: Rect,
    pub(super) hash: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedPiece {
    kind: usize,
    from: JointId,
    to: JointId,
    points: Vec<Vec3>,
    bridge: Vec<bool>,
    ends: [Vec2; 2],
}

impl From<SavedPiece> for RoadPiece {
    fn from(s: SavedPiece) -> Self {
        Self::new(s.kind, [s.from, s.to], s.points, s.bridge, s.ends)
    }
}
impl From<RoadPiece> for SavedPiece {
    fn from(p: RoadPiece) -> Self {
        Self {
            kind: p.kind,
            from: p.from,
            to: p.to,
            points: p.points,
            bridge: p.bridge,
            ends: p.ends,
        }
    }
}

/// Mixes `value` into `hash` (FNV-1a over words).
pub(super) fn mix(hash: u64, value: u64) -> u64 {
    let h = (hash ^ value).wrapping_mul(0x0000_0100_0000_01B3);
    h ^ (h >> 29)
}
pub(super) const SEED: u64 = 0xCBF2_9CE4_8422_2325;

impl RoadPiece {
    pub(super) fn new(
        kind: usize,
        [from, to]: [JointId; 2],
        mut points: Vec<Vec3>,
        mut bridge: Vec<bool>,
        ends: [Vec2; 2],
    ) -> Self {
        // A broken file: a piece always has two points.
        while points.len() < 2 {
            points.push(points.last().copied().unwrap_or_default());
        }
        bridge.resize(points.len() - 1, false);
        let mut along = Vec::with_capacity(points.len());
        let mut hash = mix(mix(mix(SEED, kind as u64), u64::from(from.0)), u64::from(to.0));
        let (mut length, mut min, mut max) = (0.0, Vec2::MAX, Vec2::MIN);
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                length += p.distance(points[i - 1]);
            }
            along.push(length);
            (min, max) = (min.min(flat(*p)), max.max(flat(*p)));
            hash = mix(hash, u64::from(p.x.to_bits()) << 32 | u64::from(p.z.to_bits()));
            hash = mix(hash, u64::from(p.y.to_bits()));
        }
        for b in &bridge {
            hash = mix(hash, u64::from(*b));
        }
        Self {
            kind,
            from,
            to,
            points,
            bridge,
            ends,
            along,
            bounds: Rect { min, max },
            hash,
        }
    }

    /// Which of the network's kinds it is.
    #[must_use]
    pub fn kind(&self) -> usize {
        self.kind
    }
    /// The joint it starts at.
    #[must_use]
    pub fn from(&self) -> JointId {
        self.from
    }
    /// The joint it ends at.
    #[must_use]
    pub fn to(&self) -> JointId {
        self.to
    }
    /// The points along its middle.
    #[must_use]
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }
    /// How long it is, from joint to joint.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.along[self.along.len() - 1]
    }
    /// How far it reaches from above (x and z), its middle line only.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        self.bounds
    }
    /// Whether it is a bridge so far from its start.
    #[must_use]
    pub fn is_bridge(&self, distance: f32) -> bool {
        self.bridge[self.stretch(distance)]
    }
    /// How much of its length is a bridge.
    #[must_use]
    pub fn bridge_length(&self) -> f32 {
        (0..self.bridge.len())
            .filter(|i| self.bridge[*i])
            .map(|i| self.along[i + 1] - self.along[i])
            .sum()
    }

    /// The same line as a [`Path`](crate::path::Path): for a
    /// [`PathFollower`](crate::path::PathFollower), instances that go along
    /// it, or a sound beside it.
    #[must_use]
    pub fn path(&self) -> crate::path::Path {
        crate::path::Path::straight(self.points.iter().copied())
    }

    /// The stretch between two points that `distance` lies on.
    pub(super) fn stretch(&self, distance: f32) -> usize {
        self.along
            .partition_point(|a| *a <= distance)
            .clamp(1, self.points.len() - 1)
            - 1
    }
    /// How far along point `i` lies.
    pub(super) fn along(&self, i: usize) -> f32 {
        self.along[i]
    }

    /// Which way it goes at point `i`, from above.
    pub(super) fn heading(&self, i: usize) -> Vec2 {
        let last = self.points.len() - 1;
        if i == 0 {
            return self.ends[0];
        }
        if i >= last {
            return self.ends[1];
        }
        flat(self.points[i + 1] - self.points[i - 1]).normalize_or(self.ends[0])
    }

    /// The place so far from its start, on its middle.
    #[must_use]
    pub fn at(&self, distance: f32) -> RoadSpot {
        let distance = distance.clamp(0.0, self.length());
        let i = self.stretch(distance);
        let (a, b) = (self.points[i], self.points[i + 1]);
        let long = (self.along[i + 1] - self.along[i]).max(1e-5);
        let part = (distance - self.along[i]) / long;
        let heading = self.heading(i).lerp(self.heading(i + 1), part).normalize_or_zero();
        let level = flat(b - a).length();
        RoadSpot {
            position: a.lerp(b, part),
            direction: vec3(heading.x * level, b.y - a.y, heading.y * level).normalize_or_zero(),
        }
    }

    /// The place on its middle nearest to `to` from above: how far from its
    /// start, and how far away.
    #[must_use]
    pub fn nearest(&self, to: Vec2) -> (f32, f32) {
        let (along, _, far) = self.nearest_in(to, 0, self.bridge.len());
        (along, far)
    }

    /// The same on the stretches `from..end` only; how far along, which
    /// stretch, how far away.
    pub(super) fn nearest_in(&self, to: Vec2, from: usize, end: usize) -> (f32, usize, f32) {
        let mut best = (0.0, from, f32::MAX);
        for i in from..end {
            let (a, b) = (flat(self.points[i]), flat(self.points[i + 1]));
            let line = b - a;
            let part = ((to - a).dot(line) / line.length_squared().max(1e-6)).clamp(0.0, 1.0);
            let far = to.distance_squared(a + line * part);
            if far < best.2 {
                best = (self.along[i] + (self.along[i + 1] - self.along[i]) * part, i, far);
            }
        }
        best.2 = best.2.sqrt();
        best
    }

    /// The two pieces it falls into so far from its start.
    fn cut(&self, distance: f32, joint: JointId) -> [Self; 2] {
        let spot = self.at(distance);
        let i = self.stretch(distance);
        let (mut left, mut right) = (self.points[..=i].to_vec(), self.points[i + 1..].to_vec());
        let (mut before, mut after) = (self.bridge[..=i].to_vec(), self.bridge[i..].to_vec());
        // No stretch of no length.
        if left.len() > 1 && left[i].distance(spot.position) < 0.3 {
            left.pop();
            before.pop();
        }
        if right.len() > 1 && right[0].distance(spot.position) < 0.3 {
            right.remove(0);
            after.remove(0);
        }
        left.push(spot.position);
        right.insert(0, spot.position);
        let middle = flat(spot.direction).normalize_or(self.ends[0]);
        [
            Self::new(self.kind, [self.from, joint], left, before, [self.ends[0], middle]),
            Self::new(self.kind, [joint, self.to], right, after, [middle, self.ends[1]]),
        ]
    }
}

/// Where a piece comes to a joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arm {
    pub piece: PieceId,
    /// Whether the piece starts here.
    pub starts: bool,
    /// Which way it leaves the joint, from above.
    pub out: Vec2,
    /// How far from the joint its own surface begins.
    pub trim: f32,
}

/// Where pieces meet, or one ends.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadJoint {
    pub(super) at: Vec3,
    /// Clockwise seen from above.
    pub(super) arms: Vec<Arm>,
    pub(super) hash: u64,
}

impl RoadJoint {
    /// Where it is.
    #[must_use]
    pub fn position(&self) -> Vec3 {
        self.at
    }
    /// The pieces that meet here, clockwise seen from above.
    pub fn pieces(&self) -> impl Iterator<Item = PieceId> + '_ {
        self.arms.iter().map(|a| a.piece)
    }
    /// How many pieces meet here: 1 is a dead end, 3 and more a crossing.
    #[must_use]
    pub fn count(&self) -> usize {
        self.arms.len()
    }
}

/// How wide a cell of the index is, and how far around a piece it is noted.
const CELL: f32 = 48.0;
pub(super) const REACH: f32 = 44.0;

/// Which stretches of which pieces come near a cell.
pub(super) type Near = (PieceId, u32, u32);

fn cell(at: Vec2) -> (i32, i32) {
    ((at.x / CELL).floor() as i32, (at.y / CELL).floor() as i32)
}

/// Roads, tracks, walls or fences and where they meet: plain data that the
/// simulation changes, saves and rolls back like any other.
///
/// The ground ([`shape`](Self::shape), [`RoadEarth`](super::RoadEarth)), the
/// picture ([`RoadView`](super::RoadView)) and the ways of the vehicles
/// ([`way`](Self::way)) all follow from it, so nothing else has to be undone,
/// saved or sent.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::roads::{Bend, RoadKind, RoadNetwork};
///
/// let hills = |at: Vec2| at.x * 0.02;
/// let mut roads = RoadNetwork::new(RoadKind::street());
/// // While the player draws, from what the mouse is over:
/// let (from, to) = (roads.snap(vec3(0.0, 0.0, 0.0), 12.0), roads.snap(vec3(80.0, 1.6, 0.0), 12.0));
/// let plan = roads.plan(&hills, from, to, Bend::Smooth);
/// assert_eq!(plan.problem, None);
/// // On the click:
/// let change = roads.build(&plan).expect("nothing is wrong with it");
/// assert_eq!(roads.pieces().count(), 1);
/// // And if the player thinks again:
/// change.undo(&mut roads);
/// assert_eq!(roads.pieces().count(), 0);
/// ```
///
/// Keep it as a resource: it is registered for saves and tools. Only square
/// roots and the four basic operations go into it, which give the same bits
/// on every platform, and everything is done in the order of the ids.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "SavedNetwork", into = "SavedNetwork")]
pub struct RoadNetwork {
    pub(super) kinds: Vec<RoadKind>,
    pub(super) pieces: BTreeMap<PieceId, Arc<RoadPiece>>,
    pub(super) joints: BTreeMap<JointId, Arc<RoadJoint>>,
    next: u32,
    // What follows from the rest:
    index: BTreeMap<(i32, i32), Arc<Vec<Near>>>,
    hash: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedNetwork {
    kinds: Vec<RoadKind>,
    joints: Vec<(JointId, Vec3)>,
    pieces: Vec<(PieceId, RoadPiece)>,
    next: u32,
}

impl Default for RoadNetwork {
    fn default() -> Self {
        Self::new(RoadKind::default())
    }
}

impl From<SavedNetwork> for RoadNetwork {
    fn from(saved: SavedNetwork) -> Self {
        let mut roads = Self::default();
        if !saved.kinds.is_empty() {
            roads.kinds = saved.kinds;
        }
        roads.next = saved.next;
        for (id, at) in saved.joints {
            roads.next = roads.next.max(id.0);
            roads.put_joint(id, at);
        }
        for (id, mut piece) in saved.pieces {
            roads.next = roads.next.max(id.0);
            piece.kind = piece.kind.min(roads.kinds.len() - 1);
            // A piece whose joint is missing in a broken file is left out.
            if roads.joints.contains_key(&piece.from) && roads.joints.contains_key(&piece.to) {
                roads.link(id, Arc::new(piece));
            }
        }
        let all: Vec<JointId> = roads.joints.keys().copied().collect();
        roads.settle(&all);
        roads
    }
}
impl From<RoadNetwork> for SavedNetwork {
    fn from(roads: RoadNetwork) -> Self {
        Self {
            joints: roads.joints.iter().map(|(id, j)| (*id, j.at)).collect(),
            pieces: roads.pieces.iter().map(|(id, p)| (*id, (**p).clone())).collect(),
            next: roads.next,
            kinds: roads.kinds,
        }
    }
}

impl PartialEq for RoadNetwork {
    /// Whether they are the same roads: the ids count, how they came to be
    /// doesn't.
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
            && self.kinds == other.kinds
            && self.pieces == other.pieces
            && self.joints == other.joints
    }
}

/// What a change to a [`RoadNetwork`] did: what to redraw, and how to take
/// it back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RoadChange {
    /// The pieces that are new, the longer ones that were split included.
    pub built: Vec<PieceId>,
    /// The pieces that are gone.
    pub gone: Vec<PieceId>,
    /// The joint the plan started at, and the one it led to.
    pub ends: Option<[JointId; 2]>,
    new: Vec<(PieceId, RoadPiece)>,
    old: Vec<(PieceId, RoadPiece)>,
    new_joints: Vec<(JointId, Vec3)>,
    old_joints: Vec<(JointId, Vec3)>,
}

impl RoadChange {
    /// Takes the change back: what was built goes, and what went is there
    /// again with its old ids. Gives the change that does it anew, for a
    /// redo, or `None` (and changes nothing) if somebody has built on it or
    /// changed the same pieces since. Take changes back in the opposite
    /// order and that doesn't happen.
    pub fn undo(self, roads: &mut RoadNetwork) -> Option<Self> {
        let ours = |id: &PieceId| self.new.iter().any(|(new, _)| new == id);
        let there = self
            .new
            .iter()
            .all(|(id, p)| roads.pieces.get(id).is_some_and(|now| **now == *p));
        let left = self.new_joints.iter().all(|(id, _)| {
            roads
                .joints
                .get(id)
                .is_some_and(|j| j.arms.iter().all(|a| ours(&a.piece)))
        });
        let ends = self
            .old
            .iter()
            .flat_map(|(_, p)| [p.from, p.to])
            .all(|j| roads.joints.contains_key(&j) || self.old_joints.iter().any(|(id, _)| *id == j));
        if !(there && left && ends) {
            return None;
        }
        let mut change = Edit::new(roads);
        for (id, _) in &self.new {
            change.unlink(*id);
        }
        for (id, at) in &self.old_joints {
            change.put_joint(*id, *at);
        }
        for (id, piece) in self.old {
            change.link(id, piece);
        }
        for (id, _) in &self.new_joints {
            change.drop_joint(*id);
        }
        Some(change.done())
    }

    /// The parts of the ground that changed (x and z): what to refresh in a
    /// terrain whose heights come from [`RoadNetwork::shape`]. A
    /// [`RoadEarth`](super::RoadEarth) finds them by itself.
    pub fn areas(&self) -> impl Iterator<Item = Rect> + '_ {
        self.new.iter().chain(&self.old).map(|(_, p)| around(p))
    }
}

/// The ground a piece can change.
pub(super) fn around(piece: &RoadPiece) -> Rect {
    let reach = Vec2::splat(REACH);
    Rect {
        min: piece.bounds.min - reach,
        max: piece.bounds.max + reach,
    }
}

/// A change that is being made: does it, and notes it.
pub(super) struct Edit<'a> {
    pub roads: &'a mut RoadNetwork,
    change: RoadChange,
    touched: Vec<JointId>,
    /// Which pieces were split here: the old one, where, and both halves.
    splits: Vec<(PieceId, f32, [PieceId; 2])>,
}

impl<'a> Edit<'a> {
    pub fn new(roads: &'a mut RoadNetwork) -> Self {
        Self {
            roads,
            change: RoadChange::default(),
            touched: Vec::new(),
            splits: Vec::new(),
        }
    }

    fn id(&mut self) -> u32 {
        self.roads.next += 1;
        self.roads.next
    }

    fn put_joint(&mut self, id: JointId, at: Vec3) {
        self.roads.put_joint(id, at);
        self.change.new_joints.push((id, at));
        self.touched.push(id);
    }

    fn drop_joint(&mut self, id: JointId) {
        if let Some(joint) = self.roads.joints.remove(&id) {
            self.roads.hash = self.roads.hash.wrapping_sub(joint.hash);
            match self.change.new_joints.iter().position(|(new, _)| *new == id) {
                Some(i) => drop(self.change.new_joints.remove(i)),
                None => self.change.old_joints.push((id, joint.at)),
            }
        }
    }

    pub fn link(&mut self, id: PieceId, piece: RoadPiece) {
        self.touched.extend([piece.from, piece.to]);
        self.roads.link(id, Arc::new(piece.clone()));
        self.change.new.push((id, piece));
    }

    /// Joins two joints with a new piece.
    pub fn join(&mut self, piece: RoadPiece) -> PieceId {
        let id = PieceId(self.id());
        self.link(id, piece);
        id
    }

    pub fn unlink(&mut self, id: PieceId) -> bool {
        let Some(piece) = self.roads.unlink(id) else {
            return false;
        };
        self.touched.extend([piece.from, piece.to]);
        match self.change.new.iter().position(|(new, _)| *new == id) {
            Some(i) => drop(self.change.new.remove(i)),
            None => self.change.old.push((id, Arc::unwrap_or_clone(piece))),
        }
        true
    }

    /// The joint at a place: a new one on free ground, or where a piece has
    /// to be split for it. `None` if the place is gone.
    pub fn joint(&mut self, at: RoadSnap) -> Option<JointId> {
        let (mut piece, mut distance) = match at {
            RoadSnap::Joint(id) => return self.roads.joints.contains_key(&id).then_some(id),
            RoadSnap::Free(at) => {
                let id = JointId(self.id());
                self.put_joint(id, at);
                return Some(id);
            }
            RoadSnap::On(piece, distance) => (piece, distance),
        };
        // It may have been split a moment ago.
        for (old, cut, [left, right]) in &self.splits {
            if *old == piece {
                (piece, distance) = if distance < *cut {
                    (*left, distance)
                } else {
                    (*right, distance - *cut)
                };
            }
        }
        let whole = self.roads.pieces.get(&piece)?.clone();
        if distance < 0.5 {
            return Some(whole.from);
        }
        if distance > whole.length() - 0.5 {
            return Some(whole.to);
        }
        let joint = JointId(self.id());
        let halves = whole.cut(distance, joint);
        self.put_joint(joint, halves[1].points[0]);
        self.unlink(piece);
        let halves = halves.map(|half| self.join(half));
        self.splits.push((piece, distance, halves));
        Some(joint)
    }

    /// Joints that nothing leads to any more are gone.
    pub fn tidy(&mut self) {
        for id in self.touched.clone() {
            if self.roads.joints.get(&id).is_some_and(|j| j.arms.is_empty()) {
                self.drop_joint(id);
            }
        }
    }

    pub fn done(self) -> RoadChange {
        let mut change = self.change;
        self.roads.settle(&self.touched);
        change.built = change.new.iter().map(|(id, _)| *id).collect();
        change.gone = change.old.iter().map(|(id, _)| *id).collect();
        change
    }
}

impl RoadNetwork {
    /// An empty network of one kind of road. More kinds come with
    /// [`with_kind`](Self::with_kind).
    #[must_use]
    pub fn new(kind: RoadKind) -> Self {
        Self {
            kinds: vec![kind],
            pieces: BTreeMap::new(),
            joints: BTreeMap::new(),
            next: 0,
            index: BTreeMap::new(),
            hash: 0,
        }
    }

    /// The same with one more kind, whose number is one higher than the
    /// last one's. Roads of different kinds can meet.
    #[must_use]
    pub fn with_kind(mut self, kind: RoadKind) -> Self {
        self.kinds.push(kind);
        self
    }

    /// Its kinds, by number.
    #[must_use]
    pub fn kinds(&self) -> &[RoadKind] {
        &self.kinds
    }

    /// Replaces a kind by one with other prices, limits or looks: after a
    /// load, when the game's own data is newer than the save. Adds it if
    /// `number` is the first one that isn't there.
    ///
    /// # Panics
    ///
    /// If `number` leaves a gap.
    pub fn set_kind(&mut self, number: usize, kind: RoadKind) {
        assert!(
            number <= self.kinds.len(),
            "RoadNetwork::set_kind: there are {} kinds, so the next number is {0}, not {number}",
            self.kinds.len()
        );
        if number == self.kinds.len() {
            self.kinds.push(kind);
        } else {
            self.kinds[number] = kind;
        }
        let all: Vec<JointId> = self.joints.keys().copied().collect();
        self.settle(&all);
    }

    /// All pieces, by id.
    pub fn pieces(&self) -> impl ExactSizeIterator<Item = (PieceId, &RoadPiece)> {
        self.pieces.iter().map(|(id, p)| (*id, &**p))
    }
    /// All joints, by id.
    pub fn joints(&self) -> impl ExactSizeIterator<Item = (JointId, &RoadJoint)> {
        self.joints.iter().map(|(id, j)| (*id, &**j))
    }
    /// A piece, if it is still there.
    #[must_use]
    pub fn piece(&self, id: PieceId) -> Option<&RoadPiece> {
        self.pieces.get(&id).map(|p| &**p)
    }
    /// A joint, if it is still there.
    #[must_use]
    pub fn joint(&self, id: JointId) -> Option<&RoadJoint> {
        self.joints.get(&id).map(|j| &**j)
    }
    /// The kind of a piece.
    #[must_use]
    pub fn kind_of(&self, piece: &RoadPiece) -> &RoadKind {
        &self.kinds[piece.kind.min(self.kinds.len() - 1)]
    }

    /// A number that is another one whenever the roads are: what follows
    /// from them (a map, a list of stations) is worked out again when it
    /// changes. It is the same again after an undo.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        self.hash
    }

    /// Where a snap lies.
    #[must_use]
    pub fn place(&self, snap: RoadSnap) -> Option<Vec3> {
        match snap {
            RoadSnap::Free(at) => Some(at),
            RoadSnap::Joint(id) => self.joints.get(&id).map(|j| j.at),
            RoadSnap::On(id, distance) => self.pieces.get(&id).map(|p| p.at(distance).position),
        }
    }

    /// What is under the mouse: a joint within `reach`, else a place on a
    /// piece within `reach`, else the free ground at `point`
    /// ([`MapCamera::ground_under`](crate::d3::MapCamera::ground_under)
    /// gives one). A place just beside a joint counts as the joint.
    #[must_use]
    pub fn snap(&self, point: Vec3, reach: f32) -> RoadSnap {
        let at = flat(point);
        let mut best = (reach * reach, None);
        self.near(at, reach, |id, _, _| {
            let piece = &self.pieces[&id];
            for joint in [piece.from, piece.to] {
                let far = flat(self.joints[&joint].at).distance_squared(at);
                if far < best.0 || (far == best.0 && best.1.is_none_or(|b| joint < b)) {
                    best = (far, Some(joint));
                }
            }
        });
        if let Some(joint) = best.1 {
            return RoadSnap::Joint(joint);
        }
        match self.nearest(at, reach) {
            Some((id, along, _)) => self.snap_on(id, along),
            None => RoadSnap::Free(point),
        }
    }

    /// A place on a piece, or the joint at its end if it is as good as there.
    pub(super) fn snap_on(&self, id: PieceId, along: f32) -> RoadSnap {
        let piece = &self.pieces[&id];
        let own = self.kind_of(piece).half();
        let room = |joint: JointId, starts: bool| {
            let joint = &self.joints[&joint];
            let trim = joint
                .arms
                .iter()
                .find(|a| a.piece == id && a.starts == starts)
                .map_or(0.0, |a| a.trim);
            (trim + own).max(own * 2.0).max(1.0).min(piece.length() / 2.0)
        };
        if along < room(piece.from, true) {
            RoadSnap::Joint(piece.from)
        } else if along > piece.length() - room(piece.to, false) {
            RoadSnap::Joint(piece.to)
        } else {
            RoadSnap::On(id, along)
        }
    }

    /// The nearest piece from above whose middle is within `reach` of `at`
    /// (x and z): which one, how far from its start, and how far away.
    #[must_use]
    pub fn nearest(&self, at: Vec2, reach: f32) -> Option<(PieceId, f32, f32)> {
        let mut best: Option<(PieceId, f32, f32)> = None;
        self.near(at, reach, |id, from, end| {
            let (along, _, far) = self.pieces[&id].nearest_in(at, from, end);
            if far < reach && best.is_none_or(|b| far < b.2 || (far == b.2 && id < b.0)) {
                best = Some((id, along, far));
            }
        });
        best
    }

    /// Calls `each` for the stretches that may come within `reach` of `at`,
    /// some of them more than once if `reach` is long.
    pub(super) fn near(&self, at: Vec2, reach: f32, mut each: impl FnMut(PieceId, usize, usize)) {
        // Pieces are noted in every cell within REACH.
        let more = Vec2::splat((reach - REACH).max(0.0));
        let ((x0, y0), (x1, y1)) = (cell(at - more), cell(at + more));
        for x in x0..=x1 {
            for y in y0..=y1 {
                for (id, from, end) in self.index.get(&(x, y)).into_iter().flat_map(|c| c.iter()) {
                    each(*id, *from as usize, *end as usize);
                }
            }
        }
    }

    /// The stretches noted in the cells between two corners.
    pub(super) fn cells_near(&self, at: Vec2) -> &[Near] {
        self.index.get(&cell(at)).map_or(&[], |c| c.as_slice())
    }

    /// Builds what was planned: joins it to what it starts from and leads
    /// to, and crosses what lies between. `None`, and nothing is changed, if
    /// the plan has a [`problem`](RoadPlan::problem) or the roads it was
    /// planned for have changed since.
    pub fn build(&mut self, plan: &RoadPlan) -> Option<RoadChange> {
        if plan.problem.is_some() || plan.planned_for != self.hash || plan.kind >= self.kinds.len() {
            return None;
        }
        let mut edit = Edit::new(self);
        let mut joints = Vec::with_capacity(plan.stops.len());
        for (_, snap) in &plan.stops {
            joints.push(edit.joint(*snap)?);
        }
        let whole = plan.piece();
        for (stop, pair) in plan.stops.windows(2).zip(joints.windows(2)) {
            let (points, bridge, ends) = whole.between(stop[0].0, stop[1].0);
            let mut points: Vec<Vec3> = points;
            // Exactly where the joint is.
            let last = points.len() - 1;
            points[0] = edit.roads.joints[&pair[0]].at;
            points[last] = edit.roads.joints[&pair[1]].at;
            edit.join(RoadPiece::new(plan.kind, [pair[0], pair[1]], points, bridge, ends));
        }
        edit.tidy();
        let mut change = edit.done();
        change.ends = Some([joints[0], joints[joints.len() - 1]]);
        Some(change)
    }

    /// Takes a piece away, and the joints that nothing leads to then. `None`
    /// if it is gone already.
    pub fn remove(&mut self, piece: PieceId) -> Option<RoadChange> {
        let mut edit = Edit::new(self);
        if !edit.unlink(piece) {
            return None;
        }
        edit.tidy();
        Some(edit.done())
    }

    /// A joint at a place on a road, splitting the piece there if there is
    /// none yet: a station, a gate. `None` on free ground or if the place is
    /// gone.
    pub fn split(&mut self, at: RoadSnap) -> Option<(JointId, RoadChange)> {
        if matches!(at, RoadSnap::Free(_)) {
            return None;
        }
        let mut edit = Edit::new(self);
        let joint = edit.joint(at)?;
        Some((joint, edit.done()))
    }

    /// Makes a piece another kind: a street an avenue. Its bends and slopes
    /// stay as they are. `None` if the piece is gone or there is no such
    /// kind.
    pub fn change_kind(&mut self, piece: PieceId, kind: usize) -> Option<RoadChange> {
        if kind >= self.kinds.len() {
            return None;
        }
        let mut new = (**self.pieces.get(&piece)?).clone();
        new.kind = kind;
        let new = <RoadPiece as From<SavedPiece>>::from(SavedPiece::from(new));
        let mut edit = Edit::new(self);
        edit.unlink(piece);
        edit.join(new);
        Some(edit.done())
    }

    fn put_joint(&mut self, id: JointId, at: Vec3) {
        let joint = RoadJoint {
            at,
            arms: Vec::new(),
            hash: 0,
        };
        self.joints.insert(id, Arc::new(joint));
    }

    fn link(&mut self, id: PieceId, piece: Arc<RoadPiece>) {
        for (joint, starts, out) in [(piece.from, true, piece.ends[0]), (piece.to, false, -piece.ends[1])] {
            if let Some(joint) = self.joints.get_mut(&joint).map(Arc::make_mut) {
                joint.arms.push(Arm {
                    piece: id,
                    starts,
                    out,
                    trim: 0.0,
                });
            }
        }
        for (cell, from, end) in cells_of(&piece) {
            let list = Arc::make_mut(self.index.entry(cell).or_default());
            // In the order of the ids, whatever happened before.
            let i = list.partition_point(|n| n.0 < id);
            list.insert(i, (id, from, end));
        }
        self.hash = self.hash.wrapping_add(mix(piece.hash, u64::from(id.0)));
        self.pieces.insert(id, piece);
    }

    fn unlink(&mut self, id: PieceId) -> Option<Arc<RoadPiece>> {
        let piece = self.pieces.remove(&id)?;
        for joint in [piece.from, piece.to] {
            if let Some(joint) = self.joints.get_mut(&joint).map(Arc::make_mut) {
                joint.arms.retain(|a| a.piece != id);
            }
        }
        for (cell, _, _) in cells_of(&piece) {
            if let Some(list) = self.index.get_mut(&cell).map(Arc::make_mut) {
                list.retain(|n| n.0 != id);
                if list.is_empty() {
                    self.index.remove(&cell);
                }
            }
        }
        self.hash = self.hash.wrapping_sub(mix(piece.hash, u64::from(id.0)));
        Some(piece)
    }

    /// Works out again how the pieces meet at `joints`.
    fn settle(&mut self, joints: &[JointId]) {
        let mut joints = joints.to_vec();
        joints.sort_unstable();
        joints.dedup();
        for id in joints {
            let Some(joint) = self.joints.remove(&id) else {
                continue;
            };
            let mut joint = Arc::unwrap_or_clone(joint);
            self.meet(&mut joint);
            let mut hash = mix(SEED, u64::from(id.0));
            for v in joint.at.to_array() {
                hash = mix(hash, u64::from(v.to_bits()));
            }
            for arm in &joint.arms {
                hash = mix(hash, u64::from(arm.piece.0) << 32 | u64::from(arm.trim.to_bits()));
            }
            self.hash = self.hash.wrapping_sub(joint.hash).wrapping_add(hash);
            joint.hash = hash;
            self.joints.insert(id, Arc::new(joint));
        }
    }
}

impl RoadPiece {
    /// The part between two distances: its points, its bridges, and which
    /// way it goes at its ends.
    fn between(&self, from: f32, to: f32) -> (Vec<Vec3>, Vec<bool>, [Vec2; 2]) {
        let (a, b) = (self.at(from), self.at(to));
        let (mut points, mut bridge) = (vec![a.position], Vec::new());
        for i in 1..self.points.len() - 1 {
            if self.along[i] > from + 0.3 && self.along[i] < to - 0.3 {
                points.push(self.points[i]);
                bridge.push(self.bridge[i - 1]);
            }
        }
        points.push(b.position);
        bridge.push(self.bridge[self.stretch((to - 0.01).max(0.0))]);
        let ends = [a, b].map(|spot| flat(spot.direction).normalize_or_zero());
        (points, bridge, ends)
    }
}

/// The cells a piece comes near to, with the stretches that do.
fn cells_of(piece: &RoadPiece) -> Vec<((i32, i32), u32, u32)> {
    let mut cells: BTreeMap<(i32, i32), (u32, u32)> = BTreeMap::new();
    let reach = Vec2::splat(REACH);
    // Many short stretches at a time touch the same cells.
    let last = piece.points.len() - 1;
    let mut i = 0;
    while i < last {
        let mut end = i + 1;
        while end < last && piece.along[end] - piece.along[i] < CELL / 3.0 {
            end += 1;
        }
        let (mut min, mut max) = (Vec2::MAX, Vec2::MIN);
        for p in &piece.points[i..=end] {
            (min, max) = (min.min(flat(*p)), max.max(flat(*p)));
        }
        let ((x0, y0), (x1, y1)) = (cell(min - reach), cell(max + reach));
        for x in x0..=x1 {
            for y in y0..=y1 {
                cells
                    .entry((x, y))
                    .and_modify(|r| r.1 = end as u32)
                    .or_insert((i as u32, end as u32));
            }
        }
        i = end;
    }
    cells.into_iter().map(|(c, (from, end))| (c, from, end)).collect()
}
/// A direction from above, level.
pub(super) fn vec3_of(d: Vec2) -> Vec3 {
    vec3(d.x, 0.0, d.y)
}
