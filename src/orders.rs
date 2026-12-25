//! Orders to a group of agents: what `Ctx::order_move` and
//! [`Ctx::order_move_2d`] have in common.
//!
//! What an order needs is in its agents ([`Part`]), so it is saved, rolled
//! back and gone with them. The places come from [`crate::formation`].

use crate::ctx::Ctx;
use glam::Vec3;
use ponko_ecs::{Entity, World};
use serde::{Deserialize, Serialize};

/// Agents of one order that plan their way in one tick.
const PLANS: usize = 64;
/// Places are this many times the radius of the biggest agent apart: a little
/// more than a crowd keeps two of them (1.3 radii each).
pub(crate) const APART: f32 = 2.75;
/// Standing still this long, in seconds, close to its place, an agent stays.
const SETTLES: f32 = 0.5;
/// How close that is, in radii.
const CLOSE: f32 = 3.0;
/// Among the others, without getting any nearer for this long, in seconds, an
/// agent stays as well: they stand between it and its place.
const YIELDS: f32 = 1.5;
/// Every so many ticks those near the target look whether they had better
/// trade places.
const TRADES: u32 = 10;
/// Without anyone getting nearer for this long, in seconds, an order ends.
const GIVES_UP: f32 = 2.0;

/// Names an order to a group, for [`Ctx::order_done`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct OrderId(u64);

impl OrderId {
    /// As a number, for the C interface.
    #[doc(hidden)]
    #[must_use]
    pub fn to_bits(self) -> u64 {
        self.0
    }
    /// The order [`to_bits`](Self::to_bits) gave this number for.
    #[doc(hidden)]
    #[must_use]
    pub fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

/// An order on its way, from `ctx.order_move` (with places in 3D) or
/// [`ctx.order_move_2d`](Ctx::order_move_2d).
#[derive(Clone, Debug)]
pub struct GroupOrder<P> {
    /// Its name, for [`Ctx::order_done`].
    pub id: OrderId,
    places: Vec<P>,
}

impl<P> GroupOrder<P> {
    pub(crate) fn new(id: OrderId, places: Vec<P>) -> Self {
        Self { id, places }
    }

    /// Where the agents will stand: for markers. Agents that found no room
    /// have no place here; they wait at the edge of the others.
    #[must_use]
    pub fn places(&self) -> &[P] {
        &self.places
    }
}

/// An agent's part in an order. Points in 2D have a z of 0.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Part {
    id: OrderId,
    /// The middle of the group's places.
    pub middle: Vec3,
    /// Where it stands at the end: its destination, as long as nobody sends it
    /// elsewhere.
    pub place: Vec3,
    /// It is there and stays, without pushing its neighbours.
    pub settled: bool,
    /// It settled, but not where the order wanted it.
    pub short: bool,
    /// Nothing leads to the target itself.
    pub cut_off: bool,
    /// It found no room: `place` is only the middle.
    pub no_room: bool,
    /// Ticks since the order was given.
    age: u32,
    /// Ticks until it may plan its way.
    pub waits: u32,
    /// The speed of the group, until the first is there.
    speed: Option<f32>,
    /// How far the places reach around the middle.
    around: f32,
    /// The nearest it has been to its place, and where it was when it last got
    /// on.
    nearest: f32,
    mark: Vec3,
    /// Seconds since it last got on, and since it last moved.
    stuck: f32,
    still: f32,
}

impl Part {
    /// The part of the agent at `at`. `turn`: how many of the group plan
    /// before it.
    pub fn new(id: OrderId, middle: Vec3, around: f32, speed: Option<f32>, at: Vec3, turn: usize) -> Self {
        let batch = (turn / PLANS) as u32;
        Self {
            id,
            middle,
            place: middle,
            settled: false,
            short: false,
            cut_off: false,
            no_room: false,
            age: 0,
            // One less at every step, before the agents plan.
            waits: if batch == 0 { 0 } else { batch + 1 },
            speed,
            around,
            nearest: f32::INFINITY,
            mark: at,
            stuck: 0.0,
            still: 0.0,
        }
    }

    /// The speed of an agent that could go at `own`.
    pub fn speed(&self, own: f32) -> f32 {
        self.speed.map_or(own, |slowest| slowest.min(own))
    }

    #[cfg(feature = "navmesh")]
    pub fn shift_origin(&mut self, delta: Vec3) {
        self.middle -= delta;
        self.place -= delta;
        self.mark -= delta;
    }

    /// Whether `at` is among the places of the group.
    pub fn is_near(&self, at: Vec3) -> bool {
        at.distance(self.middle) <= self.around * 1.5
    }

    fn settle(&mut self, at: Vec3, radius: f32) {
        self.settled = true;
        self.short = self.cut_off || self.no_room || at.distance(self.place) > radius * CLOSE;
    }

    /// Whether one that is on its way has got on since the last tick, and
    /// whether it stays where it is.
    fn look_at(&mut self, now: &Walking) {
        let left = now.at.distance(self.place);
        self.still = if now.speed < now.top_speed * 0.1 {
            self.still + now.dt
        } else {
            0.0
        };
        if now.there || (self.still >= SETTLES && left <= now.radius * CLOSE) {
            self.settle(now.at, now.radius);
            return;
        }
        // Far away any walking counts, as the way there may lead around
        // things; among the others only what brings it nearer, or two that push
        // each other to and fro would keep the order open.
        let nearer = left < self.nearest - now.radius * 0.5;
        let walked = !self.is_near(now.at) && now.at.distance(self.mark) > now.radius;
        if nearer || walked {
            self.nearest = self.nearest.min(left);
            self.mark = now.at;
            self.stuck = 0.0;
        } else {
            self.stuck += now.dt;
        }
    }
}

/// How an agent of an order stands after the last tick.
pub(crate) struct Walking {
    pub at: Vec3,
    pub radius: f32,
    /// How fast it went, and could.
    pub speed: f32,
    pub top_speed: f32,
    /// At the end of its way.
    pub there: bool,
    /// The seconds of a tick.
    pub dt: f32,
}

/// How an order is getting on, over its agents in one tick.
struct Group {
    id: OrderId,
    /// The shortest time since one of those on their way got on.
    stuck: f32,
    someone_there: bool,
}

/// An agent that may trade its place.
struct Trader {
    id: OrderId,
    entity: Entity,
    at: Vec3,
    place: Vec3,
    radius: f32,
    settled: bool,
    traded: bool,
}

/// The orders under way in one tick: first [`note`](Self::note) for every
/// agent, then, if [`trade`](Self::trade) says so, [`apply`](Self::apply) for
/// every agent.
#[derive(Default)]
pub(crate) struct Groups {
    groups: Vec<Group>,
    traders: Vec<Trader>,
    any_open: bool,
}

impl Groups {
    pub fn clear(&mut self) {
        self.groups.clear();
        self.traders.clear();
        self.any_open = false;
    }

    /// Finds places for those near the target with a shorter walk to them.
    /// False when nobody is on the way.
    ///
    /// A door mixes up who is in front, so some find others standing around
    /// their place. Two trade when that makes the sum of the squares of their
    /// ways smaller: so one on the edge moves up into the gap, and the late one
    /// takes the edge. Each trade makes the sum smaller, so they come to an end.
    pub fn trade(&mut self) -> bool {
        // Not in the order of the world's tables, which a rollback may change.
        self.traders.sort_unstable_by_key(|t| (t.id, t.entity));
        for group in self.traders.chunk_by_mut(|a, b| a.id == b.id) {
            for i in 0..group.len() {
                if group[i].settled {
                    continue;
                }
                let least = group[i].radius.powi(2);
                let gain = |a: &Trader, b: &Trader| {
                    let now = a.at.distance_squared(a.place) + b.at.distance_squared(b.place);
                    now - a.at.distance_squared(b.place) - b.at.distance_squared(a.place)
                };
                let best = (0..group.len())
                    .filter(|&j| j != i && group[j].radius == group[i].radius)
                    .map(|j| (gain(&group[i], &group[j]), j))
                    .filter(|(gain, _)| *gain > least)
                    .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
                if let Some((_, j)) = best {
                    let place = group[i].place;
                    group[i].place = group[j].place;
                    group[j].place = place;
                    for k in [i, j] {
                        group[k].traded = true;
                        group[k].settled = false;
                    }
                }
            }
        }
        self.traders.retain(|t| t.traded);
        self.traders.sort_unstable_by_key(|t| t.entity);
        self.any_open
    }

    /// `walking`: how `entity` stands, or `None` while its way isn't planned.
    /// `hopeless`: nothing leads there, so nobody waits for it.
    pub fn note(&mut self, entity: Entity, part: &mut Part, walking: Option<&Walking>, hopeless: bool) {
        part.age = part.age.wrapping_add(1);
        if !part.settled {
            part.waits = part.waits.saturating_sub(1);
            if let Some(now) = walking.filter(|_| !hopeless) {
                part.look_at(now);
            }
        }
        if let Some(now) = walking
            && part.age.is_multiple_of(TRADES)
            && !part.no_room
            && !hopeless
            && now.at.distance(part.middle) <= part.around * 2.0
        {
            self.traders.push(Trader {
                id: part.id,
                entity,
                at: now.at,
                place: part.place,
                radius: now.radius,
                settled: part.settled,
                traded: false,
            });
        }
        let i = match self.groups.binary_search_by_key(&part.id, |g| g.id) {
            Ok(i) => i,
            Err(i) => {
                let group = Group {
                    id: part.id,
                    stuck: f32::INFINITY,
                    someone_there: false,
                };
                self.groups.insert(i, group);
                i
            }
        };
        let group = &mut self.groups[i];
        group.someone_there |= part.settled;
        if !part.settled && !hopeless {
            self.any_open = true;
            group.stuck = group.stuck.min(part.stuck);
        }
    }

    /// Ends the order for an agent at `at` when nobody in it gets on any more.
    /// Returns its new place if it traded with another.
    pub fn apply(&self, entity: Entity, part: &mut Part, at: Vec3, radius: f32) -> Option<Vec3> {
        if let Ok(i) = self.traders.binary_search_by_key(&entity, |t| t.entity) {
            part.place = self.traders[i].place;
            part.nearest = at.distance(part.place);
            if part.settled {
                part.settled = false;
                (part.stuck, part.still) = (0.0, 0.0);
            }
            return Some(part.place);
        }
        if part.settled {
            return None;
        }
        let i = self.groups.binary_search_by_key(&part.id, |g| g.id).ok()?;
        let group = &self.groups[i];
        if group.someone_there {
            part.speed = None;
        }
        let among_them = group.someone_there && part.is_near(at);
        let nobody_gets_on = group.stuck.is_finite() && group.stuck >= GIVES_UP;
        if nobody_gets_on || (among_them && part.stuck >= YIELDS) {
            part.settle(at, radius);
        }
        None
    }
}

/// Runs `f` for every agent's part in an order, if it still follows one, with
/// whether the order has nothing more to wait for from it.
fn for_each_part(world: &mut World, mut f: impl FnMut(&Part, bool)) {
    #[cfg(feature = "navmesh")]
    world.query::<&crate::d3::NavAgent>().for_each(|a| {
        if let Some(part) = a.part() {
            f(part, a.is_done());
        }
    });
    world.query::<&crate::d2::NavAgent>().for_each(|a| {
        if let Some(part) = a.part() {
            f(part, a.is_done());
        }
    });
}

/// A name no agent has: the tick, and the how manieth order in it.
pub(crate) fn next_id(world: &mut World, tick: u64) -> OrderId {
    let mut next = tick << 16;
    for_each_part(world, |part, _| {
        if part.id.0 >> 16 == tick {
            next = next.max(part.id.0 + 1);
        }
    });
    OrderId(next)
}

/// # Orders to units
impl Ctx {
    /// Whether everyone in an order (`ctx.order_move`,
    /// [`ctx.order_move_2d`](Self::order_move_2d)) is at their place, or as
    /// near to it as they can get. Agents that were sent elsewhere since, or
    /// are gone, don't count.
    #[must_use]
    pub fn order_done(&mut self, order: OrderId) -> bool {
        let mut done = true;
        for_each_part(&mut self.world, |part, is_done| {
            done &= is_done || part.id != order;
        });
        done
    }
}
