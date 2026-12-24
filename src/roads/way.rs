//! Ways: which lanes lead from one place to another, and where one is on
//! them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::crossing::{RoadLaneId, RoadTurn};
use super::network::{PieceId, RoadNetwork, RoadSnap, RoadSpot, flat};

/// The way of a vehicle: lanes in order, and the turns between them. Its
/// length counts the turns too, so whoever goes along it with
/// [`RoadNetwork::on`] goes at an even speed through every crossing.
///
/// It is plain data that can be saved. When the roads have changed, ask
/// [`RoadNetwork::still_goes`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoadWay {
    legs: Vec<Leg>,
    length: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Leg {
    lane: RoadLaneId,
    /// How far along the way it begins.
    begins: f32,
    /// Which part of the lane it is.
    from: f32,
    to: f32,
    /// How long the turn after it is.
    turn: f32,
}

impl Leg {
    /// Where its turn begins.
    fn turns(&self) -> f32 {
        self.begins + (self.to - self.from)
    }
}

/// Where somebody on a [`RoadWay`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct RoadWaySpot {
    /// Where it is and which way it goes.
    pub spot: RoadSpot,
    /// The lane it is on, or comes from while it turns.
    pub lane: RoadLaneId,
    /// How far along that lane, for [`RoadNetwork::at`]. Past the end of
    /// [`RoadNetwork::lane_range`] while it turns.
    pub distance: f32,
    /// The turn it is in.
    pub turn: Option<RoadTurn>,
}

/// A turn on a [`RoadWay`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RoadWayTurn {
    /// How far along the way it begins: where to wait for others.
    pub begins: f32,
    /// How far along the way it ends.
    pub ends: f32,
    /// The turn.
    pub turn: RoadTurn,
}

impl RoadWay {
    /// How long it is, in units.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.length
    }
    /// Its lanes in order.
    pub fn lanes(&self) -> impl ExactSizeIterator<Item = RoadLaneId> + '_ {
        self.legs.iter().map(|l| l.lane)
    }
    /// Its lane number `i`, counted from 0.
    ///
    /// # Panics
    ///
    /// If it doesn't have that many; a way has at least one.
    #[must_use]
    pub fn lane(&self, i: usize) -> RoadLaneId {
        assert!(
            i < self.legs.len(),
            "RoadWay::lane: it has {} lanes, not {}",
            self.legs.len(),
            i + 1
        );
        self.legs[i].lane
    }
    /// Its turns from `distance` along it on, their joints left out.
    fn turns_from(&self, distance: f32) -> impl Iterator<Item = RoadWayTurn> + '_ {
        let first = self.legs.partition_point(|l| l.turns() + l.turn < distance);
        (first..self.legs.len().saturating_sub(1)).map(|i| self.turn_after(i))
    }

    fn turn_after(&self, i: usize) -> RoadWayTurn {
        let (a, b) = (&self.legs[i], &self.legs[i + 1]);
        RoadWayTurn {
            begins: a.turns(),
            ends: b.begins,
            turn: RoadTurn {
                joint: super::JointId::default(),
                from: a.lane,
                to: b.lane,
            },
        }
    }
}

/// A lane while a way is searched. The last part says whether it is the lane
/// one starts on, one on the way, or the goal.
type State = (PieceId, bool, u8);
/// What has been found out about the lanes. It is only looked up in, never
/// gone through, so its order doesn't matter.
type Found = HashMap<State, (u64, Option<State>), BuildHasherDefault<Mix>>;

/// Mixes the few small numbers of a [`State`].
#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u32(u32::from(*b));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u32(u32::from(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0 ^ u64::from(i))
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(5);
    }
}

const FIRST: u8 = 0;
const GOING: u8 = 1;
const THERE: u8 = 2;

impl RoadNetwork {
    /// The quickest way from one place to another along the lanes, both of
    /// them a joint, a place on a piece ([`snap`](Self::snap) gives one) or
    /// a point near a road. `None` if none leads there.
    ///
    /// Turning round costs ten seconds, except where the road ends, so it
    /// happens only where nothing else leads there.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::roads::{Bend, RoadKind, RoadNetwork};
    /// let mut roads = RoadNetwork::new(RoadKind::street());
    /// let mut draw = |from: Vec3, to: Vec3| {
    ///     let (from, to) = (roads.snap(from, 8.0), roads.snap(to, 8.0));
    ///     let plan = roads.plan(&|_: Vec2| 0.0, from, to, Bend::Straight);
    ///     roads.build(&plan).unwrap().ends.unwrap()[1]
    /// };
    /// draw(Vec3::ZERO, vec3(100.0, 0.0, 0.0));
    /// let stop = draw(vec3(100.0, 0.0, 0.0), vec3(100.0, 0.0, 80.0));
    ///
    /// let way = roads.way(vec3(10.0, 0.0, 2.0), stop).unwrap();
    /// assert_eq!(way.lanes().len(), 2);
    /// let bus = roads.on(&way, 40.0).unwrap().spot;
    /// assert_eq!(bus.position.z, 1.75, "on the right-hand side of the road");
    /// ```
    #[must_use]
    pub fn way(&self, from: impl Into<RoadSnap>, to: impl Into<RoadSnap>) -> Option<RoadWay> {
        let starts: Vec<(RoadLaneId, f32)> = match self.on_road(from.into())? {
            RoadSnap::Joint(id) => {
                let arms = &self.joints.get(&id)?.arms;
                arms.iter().map(|a| (lane(a.piece, a.starts), a.trim)).collect()
            }
            RoadSnap::On(piece, along) => {
                let length = self.pieces.get(&piece)?.length();
                vec![(lane(piece, true), along), (lane(piece, false), length - along)]
            }
            RoadSnap::Free(_) => return None,
        };
        self.search(&starts, to.into())
    }

    /// The way of somebody who is on the road already and looks `ahead`: it
    /// goes on from there and turns round only if it must. For a vehicle
    /// whose road has changed under it, or that has a new goal.
    #[must_use]
    pub fn way_from(&self, position: Vec3, ahead: Vec3, to: impl Into<RoadSnap>) -> Option<RoadWay> {
        let (id, along, _) = self.nearest(flat(position), 30.0)?;
        let piece = &self.pieces[&id];
        let forward = piece.at(along).direction.dot(ahead) >= 0.0;
        let goes = |forward: bool| self.has_lane(id, forward);
        let forward = if goes(forward) { forward } else { !forward };
        let along = if forward { along } else { piece.length() - along };
        self.search(&[(lane(id, forward), along)], to.into())
    }

    /// A point near a road becomes a place on it.
    fn on_road(&self, snap: RoadSnap) -> Option<RoadSnap> {
        match snap {
            RoadSnap::Free(at) => match self.nearest(flat(at), 30.0) {
                Some((id, along, _)) => Some(RoadSnap::On(id, along)),
                None => None,
            },
            other => Some(other),
        }
    }

    fn has_lane(&self, piece: PieceId, forward: bool) -> bool {
        let piece = &self.pieces[&piece];
        self.kind_of(piece).lanes.iter().any(|l| l.back != forward)
    }

    fn search(&self, starts: &[(RoadLaneId, f32)], to: RoadSnap) -> Option<RoadWay> {
        let to = self.on_road(to)?;
        let goal = flat(self.place(to)?);
        let fastest = self.kinds.iter().fold(0.1f32, |s, k| s.max(k.speed));
        // Whole milliseconds, so that the order is the same everywhere.
        let time = |far: f32, speed: f32| (far / speed.max(0.1) * 1000.0) as u64;
        let mut best = Found::default();
        let mut open: BinaryHeap<Reverse<(u64, u64, State)>> = BinaryHeap::new();
        let mut from: BTreeMap<State, f32> = BTreeMap::new();
        for (lane, along) in starts {
            if self.has_lane(lane.piece, lane.forward) {
                let state = (lane.piece, lane.forward, FIRST);
                from.insert(state, *along);
                best.insert(state, (0, None));
                open.push(Reverse((0, 0, state)));
            }
        }
        while let Some(Reverse((_, so_far, state))) = open.pop() {
            if best.get(&state).is_none_or(|b| b.0 < so_far) {
                continue;
            }
            let (id, forward, stage) = state;
            if stage == THERE {
                return self.trace(&best, state, &from, to);
            }
            let piece = &self.pieces[&id];
            let kind = self.kind_of(piece);
            let start = from.get(&state).copied().unwrap_or(0.0);
            let mut offer = |next: State, cost: u64, left: u64| {
                if best.get(&next).is_none_or(|b| cost < b.0) {
                    best.insert(next, (cost, Some(state)));
                    open.push(Reverse((cost + left, cost, next)));
                }
            };
            let end = if forward { piece.to } else { piece.from };
            match to {
                RoadSnap::On(goal, along) if goal == id => {
                    let along = if forward { along } else { piece.length() - along };
                    if along >= start - 0.01 {
                        offer((id, forward, THERE), so_far + time(along - start, kind.speed), 0);
                    }
                }
                RoadSnap::Joint(goal) if goal == end => {
                    offer(
                        (id, forward, THERE),
                        so_far + time(piece.length() - start, kind.speed),
                        0,
                    );
                }
                _ => {}
            }
            let cost = so_far + time((piece.length() - start).max(0.0), kind.speed);
            let joint = &self.joints[&end];
            let arrive = if forward { piece.ends[1] } else { -piece.ends[0] };
            let left = time(flat(joint.at).distance(goal), fastest);
            for arm in &joint.arms {
                let back = arm.piece == id && arm.starts != forward;
                let next = self.arm_kind(arm);
                if !self.has_lane(arm.piece, arm.starts) || !kind.turns(arrive, arm.out) || !next.turns(arrive, arm.out)
                {
                    continue;
                }
                let round = if back && joint.arms.len() > 1 { 10_000 } else { 0 };
                offer((arm.piece, arm.starts, GOING), cost + round, left);
            }
        }
        None
    }

    /// The way that led to `end`.
    fn trace(&self, best: &Found, end: State, from: &BTreeMap<State, f32>, to: RoadSnap) -> Option<RoadWay> {
        let mut states = Vec::new();
        // The goal is the end of the lane it was found on.
        let mut at = best.get(&end)?.1;
        while let Some(state) = at {
            states.push(state);
            at = best.get(&state)?.1;
        }
        states.reverse();
        let last = states.len() - 1;
        let mut way = RoadWay::default();
        for (i, state) in states.iter().enumerate() {
            let lane = lane(state.0, state.1);
            let [mut a, mut b] = self.lane_range(lane)?;
            if let Some(start) = from.get(state) {
                // Between the lanes of a joint one starts where its own lane does.
                a = start.min(b);
                a = if i < last { a } else { *start };
            }
            if let (true, RoadSnap::On(id, along)) = (i == last, to) {
                b = if lane.forward {
                    along
                } else {
                    self.pieces[&id].length() - along
                };
            }
            let b = b.max(a);
            way.legs.push(Leg {
                lane,
                begins: 0.0,
                from: a,
                to: b,
                turn: 0.0,
            });
        }
        let mut length = 0.0;
        for i in 0..way.legs.len() {
            if i < last {
                way.legs[i].turn = self.curve(self.turn_of(way.legs[i].lane, way.legs[i + 1].lane)?)?.1;
            }
            let leg = &mut way.legs[i];
            leg.begins = length;
            length = leg.turns() + leg.turn;
        }
        way.length = length;
        Some(way)
    }

    fn turn_of(&self, from: RoadLaneId, to: RoadLaneId) -> Option<RoadTurn> {
        Some(RoadTurn {
            joint: self.end_of(from)?,
            from,
            to,
        })
    }

    /// Where somebody is who has come `distance` along a way: before its
    /// start and past its end they stay there. `None` if the roads have
    /// changed so that the way no longer goes there.
    #[must_use]
    pub fn on(&self, way: &RoadWay, distance: f32) -> Option<RoadWaySpot> {
        let i = way.legs.partition_point(|l| l.begins <= distance).max(1) - 1;
        let leg = way.legs.get(i)?;
        let along = (distance - leg.begins).max(0.0);
        let own = leg.to - leg.from;
        if along > own
            && let Some(next) = way.legs.get(i + 1)
        {
            let turn = self.turn_of(leg.lane, next.lane)?;
            let (curve, _) = self.curve(turn)?;
            return Some(RoadWaySpot {
                spot: curve.along(along - own),
                lane: leg.lane,
                distance: leg.from + along,
                turn: Some(turn),
            });
        }
        let distance = leg.from + along.min(own);
        Some(RoadWaySpot {
            spot: self.at(leg.lane, distance)?,
            lane: leg.lane,
            distance,
            turn: None,
        })
    }

    /// Whether a way still goes as it was planned: all its lanes are there,
    /// and its crossings are as wide as they were. If not,
    /// [`way_from`](Self::way_from) finds a new one from where the vehicle
    /// is.
    #[must_use]
    pub fn still_goes(&self, way: &RoadWay) -> bool {
        let last = way.legs.len().saturating_sub(1);
        way.legs.iter().enumerate().all(|(i, leg)| {
            let Some([from, to]) = self.lane_range(leg.lane) else {
                return false;
            };
            (i == 0 || (from - leg.from).abs() < 0.01)
                && (i == last || (to - leg.to).abs() < 0.01 || leg.to == leg.from)
        }) && way
            .legs
            .windows(2)
            .all(|pair| self.turn_of(pair[0].lane, pair[1].lane).is_some())
    }

    /// The turns of a way from `distance` along it on, in order: the next
    /// crossing is the first one.
    pub fn turns<'a>(&'a self, way: &'a RoadWay, distance: f32) -> impl Iterator<Item = RoadWayTurn> + 'a {
        way.turns_from(distance).filter_map(|mut t| {
            t.turn = self.turn_of(t.turn.from, t.turn.to)?;
            Some(t)
        })
    }
}

fn lane(piece: PieceId, forward: bool) -> RoadLaneId {
    RoadLaneId {
        piece,
        forward,
        number: 0,
    }
}
