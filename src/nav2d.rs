//! [`d2::NavAgent`](crate::d2::NavAgent): units that walk over a
//! [`NavGrid`] by themselves, around walls and each other,
//! [`d2::NavLink`](crate::d2::NavLink): the doors and ladders on their way,
//! and `Ctx::order_move_2d`, which sends a group of them.
//!
//! Agents that want to get to the same cell share one [`FlowField`]; whoever
//! sees its place walks straight there. Everything an agent knows is in its
//! component; the fields are only kept to save time, so the same world walks
//! on the same way after a load or a rollback.

use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::flow::{FlowField, FlowStatus, GridLink, NavGrid};
use crate::formation::{self, Arrangement, Unit};
use crate::orders::{self, GroupOrder, Groups, Part, Walking};
use crate::spatial::SpatialGrid;
use glam::{IVec2, Vec2};
use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

/// Fields kept for cells nobody goes to right now, and for how many steps.
const KEPT: usize = 8;
const KEEPS: u64 = 600;
/// How far around agents look ahead for others, in radii of both.
const LOOKS: f32 = 3.0;
/// How far apart they like to be, in radii of both.
const ROOM: f32 = 1.2;

/// A way over the world's [`NavGrid`] that isn't walked: a door into another
/// room, a ladder, a teleporter, a ferry. Spawn it as an entity, and
/// [`d2::NavAgent`](crate::d2::NavAgent)s take it where that is the shorter
/// way to their destination, also through several, one after the other.
///
/// ```
/// use ponko::d2::{NavAgent, NavLink, Transform};
/// use ponko::flow::{FlowStatus, NavGrid};
/// use ponko::prelude::*;
/// let mut world = Game::new("inn", 1, 1).run_headless_with(600, |ctx| {
///     // The street on the left, the inn on the right, a wall between them.
///     let mut nav = NavGrid::new(40, 10, 16.0);
///     for y in 0..10 { nav.set_cost(20, y, NavGrid::WALL); }
///     ctx.world.insert_resource(nav);
///     ctx.world.spawn((NavLink::door(vec2(100.0, 8.0), vec2(500.0, 150.0)),));
///     let guest = NavAgent { destination: Some(vec2(600.0, 20.0)), ..Default::default() };
///     ctx.world.spawn((Transform::at(vec2(40.0, 100.0)), guest));
/// });
/// let guest = world.query::<&NavAgent>().iter().next().unwrap().clone();
/// assert_eq!(guest.status(), Some(FlowStatus::Arrived));
/// ```
///
/// With a [`d2::Transform`](crate::d2::Transform) on its entity, the two
/// ends move, turn and scale with that: a house brings its door along.
/// Without one they are places in the world. An end on a wall, as a door in
/// the front of a house is, means the open cell next to it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct NavLink2D {
    /// Where it starts.
    #[field(handle = "point")]
    pub from: Vec2,
    /// Where it leads.
    #[field(handle = "point")]
    pub to: Vec2,
    /// It can be taken from [`to`](Self::to) to [`from`](Self::from) as well.
    /// Default true.
    pub both_ways: bool,
    /// Set it to false to close it: a locked door, a shop at night. Agents
    /// take another way or come as near as they can
    /// ([`FlowStatus::AsNearAsPossible`]); one that is on it goes on.
    /// Default true.
    pub open: bool,
    /// How long getting over it takes; 0 is at once. `None`, the default: as
    /// long as an agent needs for the distance.
    pub seconds: Option<f32>,
    /// How long a way it counts as when agents look for the shortest one, in
    /// world units. `None`, the default: the distance, or 100 for each of
    /// its [`seconds`](Self::seconds); at least a cell.
    pub length: Option<f32>,
    /// Agents wait at its start until the game calls
    /// [`finish_crossing`](NavAgent2D::finish_crossing): for a door that is
    /// opened first, or a crossing the game animates. Default false.
    pub by_game: bool,
}

impl Default for NavLink2D {
    fn default() -> Self {
        Self {
            from: Vec2::ZERO,
            to: Vec2::ZERO,
            both_ways: true,
            open: true,
            seconds: None,
            length: None,
            by_game: false,
        }
    }
}

impl NavLink2D {
    /// Who walks to one end comes out at the other, both ways: a door into a
    /// room that is somewhere else on the map, a teleporter.
    #[must_use]
    pub fn door(from: Vec2, to: Vec2) -> Self {
        Self {
            seconds: Some(0.0),
            ..Self::over(from, to)
        }
    }

    /// Straight from one end to the other, at the agent's speed, whatever is
    /// between them, both ways: a ladder, a plank over a gap.
    #[must_use]
    pub fn over(from: Vec2, to: Vec2) -> Self {
        Self {
            from,
            to,
            ..Self::default()
        }
    }

    /// This one, only from its start to its end: a jump down.
    #[must_use]
    pub const fn one_way(mut self) -> Self {
        self.both_ways = false;
        self
    }

    /// This one, taking so many seconds: a ferry.
    #[must_use]
    pub const fn in_seconds(mut self, seconds: f32) -> Self {
        self.seconds = Some(seconds);
        self
    }
}

/// The [`d2::NavLink`](crate::d2::NavLink) an agent is on:
/// [`NavAgent::crossing`](NavAgent2D::crossing).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct NavCrossing2D {
    /// The link's entity.
    pub link: Entity,
    /// Where it began.
    pub from: Vec2,
    /// Where it leads.
    pub to: Vec2,
    /// How much of it is done, from 0 to 1.
    pub progress: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Crossing {
    link: Entity,
    from: Vec2,
    to: Vec2,
    seconds: f32,
    gone: f32,
    by_game: bool,
}

/// Walks its entity's [`d2::Transform`](crate::d2::Transform) to a
/// [`destination`](Self::destination) over the world's [`NavGrid`], around
/// walls and other agents. A game steers nothing:
///
/// ```
/// use ponko::d2::{NavAgent, Transform};
/// use ponko::flow::{FlowStatus, NavGrid};
/// use ponko::prelude::*;
/// let mut world = Game::new("hunt", 1, 1).run_headless_with(300, |ctx| {
///     let mut nav = NavGrid::new(20, 10, 16.0);
///     for y in 0..8 { nav.set_cost(10, y, NavGrid::WALL); }
///     ctx.world.insert_resource(nav);
///     let hunter = NavAgent { destination: Some(vec2(300.0, 20.0)), ..Default::default() };
///     ctx.world.spawn((Transform::at(vec2(20.0, 20.0)), hunter));
/// });
/// let hunter = world.query::<&NavAgent>().iter().next().unwrap().clone();
/// assert_eq!(hunter.status(), Some(FlowStatus::Arrived));
/// ```
///
/// The grid is a resource, say from [`NavGrid::bake_level`]; without one
/// agents stand still. The game moves them every tick at the end of
/// [`Phase::AfterPhysics`](crate::game::Phase::AfterPhysics). They own their
/// transform: don't give the entity a moving body as well.
/// [`Ctx::order_move_2d`] sends a group.
#[derive(Clone, Debug, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct NavAgent2D {
    /// How fast it goes, in world units a second. Slow ground divides it by
    /// its cost. Default 100.
    pub speed: f32,
    /// How much room it takes up: half its width, in world units. Default 8.
    pub radius: f32,
    /// How fast it gets up to speed and turns, in world units per second and
    /// second. Default 800.
    pub acceleration: f32,
    /// Where it goes. It may follow a moving target every tick. On a wall or
    /// behind walls it means the nearest place that can be reached. `None`:
    /// it stands still.
    pub destination: Option<Vec2>,
    /// Walk around other agents, and keep out of them. Default true. Those
    /// without it walk through everyone and are ignored.
    pub avoidance: bool,
    /// Its progress. Opaque: fill it with `..Default::default()`.
    #[serde(skip_serializing_if = "NavAgent2DState::is_new")]
    pub state: NavAgent2DState,
}

impl Default for NavAgent2D {
    fn default() -> Self {
        Self {
            speed: 100.0,
            radius: 8.0,
            acceleration: 800.0,
            destination: None,
            avoidance: true,
            state: NavAgent2DState::default(),
        }
    }
}

/// The opaque progress of a [`d2::NavAgent`](crate::d2::NavAgent).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NavAgent2DState {
    velocity: Vec2,
    status: Option<FlowStatus>,
    /// The destination that `status` is about.
    planned: Option<Vec2>,
    order: Option<Part>,
    /// The way of its order ends before its own place is in sight: it takes a
    /// way of its own.
    own_way: bool,
    /// The link it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    crossing: Option<Crossing>,
    /// Where it goes in this step.
    #[serde(skip)]
    heading: Heading,
}

impl NavAgent2DState {
    fn is_new(&self) -> bool {
        self.planned.is_none() && self.order.is_none() && self.crossing.is_none() && self.velocity == Vec2::ZERO
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Heading {
    #[default]
    Stay,
    /// Straight to a place it sees.
    Straight(Vec2),
    /// Along the field to a cell.
    Field(IVec2),
}

impl NavAgent2D {
    /// Whether it is on its way, there, or as near as it can get, as of the
    /// last tick; `None` without a destination. A place is reached within the
    /// agent's radius.
    #[must_use]
    pub fn status(&self) -> Option<FlowStatus> {
        self.state.status
    }

    /// How fast it goes and where to, in world units a second: for its
    /// picture and animation.
    #[must_use]
    pub fn velocity(&self) -> Vec2 {
        self.state.velocity
    }

    /// The [`d2::NavLink`](crate::d2::NavLink) it is on or waits at: to play
    /// the climbing, or to open the door. A door that is taken at once is
    /// over in the same tick.
    #[must_use]
    pub fn crossing(&self) -> Option<NavCrossing2D> {
        self.state.crossing.map(|c| NavCrossing2D {
            link: c.link,
            from: c.from,
            to: c.to,
            progress: if c.seconds > 0.0 {
                (c.gone / c.seconds).clamp(0.0, 1.0)
            } else {
                0.0
            },
        })
    }

    /// Ends the crossing: in the next step the agent is at the end of the
    /// link and goes on from there. For links that are
    /// [`by_game`](NavLink2D::by_game).
    pub fn finish_crossing(&mut self) {
        if let Some(crossing) = &mut self.state.crossing {
            (crossing.by_game, crossing.seconds) = (false, 0.0);
        }
    }

    /// Its part in an order, if it still follows it.
    pub(crate) fn part(&self) -> Option<&Part> {
        self.state
            .order
            .as_ref()
            .filter(|part| self.destination == Some(part.place.truncate()))
    }

    /// Whether an order has nothing more to wait for from it.
    pub(crate) fn is_done(&self) -> bool {
        self.part().is_none_or(|part| part.settled) || !self.can_walk()
    }

    fn can_walk(&self) -> bool {
        [self.speed, self.acceleration]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
            && self.radius.is_finite()
            && self.radius >= 0.0
    }

    /// Whether it is on a link, out of everybody's way.
    fn is_between(&self) -> bool {
        self.state.crossing.is_some_and(|c| !c.by_game)
    }

    /// Goes on over its link; false if it isn't on it any more.
    fn cross(&mut self, position: &mut Vec2, dt: f32) -> bool {
        let Some(c) = &mut self.state.crossing else {
            return false;
        };
        let was = *position;
        let share = if c.seconds > 0.0 { c.gone / c.seconds } else { 0.0 };
        if was.distance(c.from.lerp(c.to, share.min(1.0))) > self.radius.max(1.0) {
            // The game has put it somewhere else.
            self.state.crossing = None;
            return false;
        }
        c.gone += dt;
        if c.gone >= c.seconds {
            *position = c.to;
            self.state.crossing = None;
        } else {
            *position = c.from.lerp(c.to, c.gone / c.seconds);
        }
        let went = (*position - was) / dt;
        self.state.velocity = went.clamp_length_max(self.speed);
        true
    }

    /// Where it wants to go in this step.
    fn choose(&mut self, at: Vec2, nav: &NavGrid) -> Heading {
        let walks = self.can_walk() && at.is_finite();
        let to = self.destination.filter(|to| to.is_finite() && walks);
        let part = self.part().copied();
        let Some(to) = to else {
            self.state.status = self.destination.map(|_| FlowStatus::NoWay);
            return Heading::Stay;
        };
        if let Some(part) = part.filter(|part| part.settled) {
            self.state.status = Some(if part.short {
                FlowStatus::AsNearAsPossible
            } else {
                FlowStatus::Arrived
            });
            return Heading::Stay;
        }
        if nav.sees(at, to) {
            return Heading::Straight(to);
        }
        match part {
            Some(part) if !self.state.own_way => Heading::Field(nav.cell_around(part.middle.truncate())),
            _ => Heading::Field(nav.cell_around(to)),
        }
    }
}

/// The way to one cell.
struct Field {
    cell: IVec2,
    /// Of the grid as it was at this [`NavGrid::stamp`].
    stamp: u64,
    flow: FlowField,
    /// The step it was last asked for.
    used: u64,
}

/// What the agents of a world share in a step.
#[derive(Default)]
struct Walkers {
    fields: Vec<Field>,
    wanted: Vec<IVec2>,
    crowd: Option<SpatialGrid<Body>>,
    groups: Groups,
    steps: u64,
}

/// An agent as the others see it.
#[derive(Clone, Copy, Debug)]
struct Body {
    radius: f32,
    velocity: Vec2,
    /// It stays where it is and makes nobody room.
    settled: bool,
}

impl Walkers {
    /// The field to `cell`, made now if it isn't there.
    fn field(&mut self, nav: &NavGrid, cell: IVec2) -> &FlowField {
        let i = match self.fields.iter().position(|f| f.cell == cell) {
            Some(i) => i,
            None => {
                // The memory of one that nobody needs any more.
                let old = (0..self.fields.len())
                    .filter(|_| self.fields.len() >= KEPT)
                    .min_by_key(|&i| self.fields[i].used)
                    .filter(|&i| self.fields[i].used + 1 < self.steps);
                let i = old.unwrap_or(self.fields.len());
                if i == self.fields.len() {
                    self.fields.push(Field {
                        cell,
                        stamp: 0,
                        flow: FlowField::new(),
                        used: 0,
                    });
                }
                self.fields[i].cell = cell;
                self.fields[i].stamp = 0;
                i
            }
        };
        let field = &mut self.fields[i];
        field.used = self.steps;
        if field.stamp != nav.stamp() || !field.flow.is_over(nav) {
            field.flow.compute(nav, &[nav.middle_of(cell)]);
            field.stamp = nav.stamp();
        }
        &field.flow
    }

    /// The field to `cell`, if someone asked for it in this step.
    fn made(&self, cell: IVec2) -> Option<&FlowField> {
        self.fields.iter().find(|f| f.cell == cell).map(|f| &f.flow)
    }
}

/// Moves the [`d2::NavAgent`](crate::d2::NavAgent)s over the world's
/// [`NavGrid`]. The game runs it every tick at the end of
/// [`Phase::AfterPhysics`](crate::game::Phase::AfterPhysics)
/// ([`Systems::STEP_NAV2D`](crate::game::Systems::STEP_NAV2D)), so a
/// destination set by a simulation system counts in the same tick; add it
/// where you want it instead. It holds while the 2D physics is paused.
pub fn step_nav2d(ctx: &mut Ctx) {
    #[cfg(feature = "physics")]
    if ctx.physics.is_paused() {
        return;
    }
    follow_links(&mut ctx.world);
    let dt = ctx.time.dt();
    if dt <= 0.0 || ctx.world.query::<&NavAgent2D>().iter().next().is_none() {
        return;
    }
    with_grid(&mut ctx.world, |world, nav, walkers| step(world, nav, walkers, dt));
}

/// Gives the grid the links as they are now.
fn follow_links(world: &mut World) {
    let some = world.query::<&NavLink2D>().iter().next().is_some();
    if world
        .get_resource::<NavGrid>()
        .is_none_or(|nav| !some && !nav.has_links())
    {
        return;
    }
    let mut links = Vec::new();
    for (link, l, t) in world.query::<(Entity, &NavLink2D, Option<&Transform2D>)>().iter() {
        let place = |p: Vec2| match t {
            Some(t) => t.position + Vec2::from_angle(t.rotation).rotate(p * t.scale),
            None => p,
        };
        let (from, to) = (place(l.from), place(l.to));
        if !l.open || !from.is_finite() || !to.is_finite() {
            continue;
        }
        let seconds = l.seconds.filter(|s| s.is_finite()).map(|s| s.max(0.0));
        let length = l.length.filter(|l| l.is_finite());
        let length = length.unwrap_or_else(|| seconds.map_or(from.distance(to), |s| s * NavAgent2D::default().speed));
        let one = GridLink {
            link,
            from,
            to,
            length,
            seconds,
            by_game: l.by_game,
        };
        links.push(one);
        if l.both_ways {
            links.push(GridLink {
                from: to,
                to: from,
                ..one
            });
        }
    }
    // The same on every machine: which of two equal ways is taken.
    links.sort_by_key(|l| l.link);
    world.resource_mut::<NavGrid>().set_links(&links);
}

/// Runs `f` with the world's grid and what the agents share, which are out of
/// the world meanwhile. `None` without a grid.
fn with_grid<T>(world: &mut World, f: impl FnOnce(&mut World, &NavGrid, &mut Walkers) -> T) -> Option<T> {
    let nav = std::mem::replace(world.get_resource_mut::<NavGrid>()?, NavGrid::nothing());
    if world.get_resource::<Walkers>().is_none() {
        world.insert_resource(Walkers::default());
    }
    let mut walkers = std::mem::take(world.resource_mut::<Walkers>());
    let result = f(world, &nav, &mut walkers);
    *world.resource_mut::<Walkers>() = walkers;
    *world.resource_mut::<NavGrid>() = nav;
    Some(result)
}

fn step(world: &mut World, nav: &NavGrid, walkers: &mut Walkers, dt: f32) {
    walkers.steps += 1;
    step_orders(world, &mut walkers.groups, dt);
    // Who goes where, and the ways that takes.
    world.query::<(&Transform2D, &mut NavAgent2D)>().par_for_each(|(t, a)| {
        if a.state.planned != a.destination {
            a.state.planned = a.destination;
            a.state.own_way = false;
        }
        a.state.heading = a.choose(t.position, nav);
    });
    let mut wanted = std::mem::take(&mut walkers.wanted);
    wanted.clear();
    let mut widest = 0.0_f32;
    world.query::<&NavAgent2D>().for_each(|a| {
        if a.avoidance && a.can_walk() {
            widest = widest.max(a.radius);
        }
        if let Heading::Field(cell) = a.state.heading
            && wanted.last() != Some(&cell)
        {
            wanted.push(cell);
        }
    });
    wanted.sort_unstable_by_key(|c| (c.y, c.x));
    wanted.dedup();
    for &cell in &wanted {
        walkers.field(nav, cell);
    }
    walkers.wanted = wanted;
    let steps = walkers.steps;
    walkers.fields.retain(|f| f.used + KEEPS > steps);
    // Where everyone is, before anyone moves.
    let reach = (widest * 2.0 * LOOKS).max(nav.cell_size() * 0.5);
    let mut crowd = match walkers.crowd.take() {
        Some(crowd) if crowd.cell_size() == reach => crowd,
        _ => SpatialGrid::with_data(reach),
    };
    crowd.rebuild_with_data(
        world
            .query::<(Entity, &Transform2D, &NavAgent2D)>()
            .iter()
            .filter(|(_, t, a)| a.avoidance && a.can_walk() && t.position.is_finite() && !a.is_between())
            .map(|(e, t, a)| {
                let body = Body {
                    radius: a.radius,
                    velocity: a.state.velocity,
                    settled: a.part().is_some_and(|part| part.settled),
                };
                (e, t.position, body)
            }),
    );
    {
        let (walkers, crowd) = (&*walkers, &crowd);
        world
            .query::<(Entity, &mut Transform2D, &mut NavAgent2D)>()
            .par_for_each(|(e, t, a)| walk(e, t, a, nav, walkers, crowd, dt));
    }
    walkers.crowd = Some(crowd);
}

/// One step of one agent.
fn walk(
    me: Entity,
    t: &mut Transform2D,
    a: &mut NavAgent2D,
    nav: &NavGrid,
    walkers: &Walkers,
    crowd: &SpatialGrid<Body>,
    dt: f32,
) {
    if !a.can_walk() || !t.position.is_finite() {
        a.state.velocity = Vec2::ZERO;
        return;
    }
    if a.is_between() && a.cross(&mut t.position, dt) {
        if a.destination.is_some() {
            a.state.status = Some(FlowStatus::Moving);
        }
        return;
    }
    let at = t.position;
    let mut speed = a.part().map_or(a.speed, |part| part.speed(a.speed));
    if let Some(cost) = nav.cell_at(at).and_then(|c| nav.cost(c.x, c.y)) {
        speed /= f32::from(cost.max(1));
    }
    // The link that is next, once it is in the cell where that starts.
    let way = match a.state.heading {
        Heading::Field(cell) => walkers.made(cell).and_then(|flow| flow.way_at(at)).map(|w| w.link),
        _ => None,
    };
    if let Some(way) = way {
        a.state.status = Some(FlowStatus::Moving);
        let waits = a.state.crossing.is_some_and(|c| c.link == way.link);
        if !waits && at.distance(way.from) <= a.radius.max(speed * dt) {
            a.state.crossing = Some(Crossing {
                link: way.link,
                from: at,
                to: way.to,
                seconds: way.seconds.unwrap_or(at.distance(way.to) / speed),
                gone: 0.0,
                by_game: way.by_game,
            });
            if a.is_between() {
                a.cross(&mut t.position, dt);
                return;
            }
        }
    }
    if a.state
        .crossing
        .is_some_and(|c| way.is_none_or(|way| way.link != c.link))
    {
        // It was closed before the game let it through, or the agent is
        // wanted elsewhere.
        a.state.crossing = None;
    }
    // Where it would go if it were alone, and how far.
    let (ahead, left) = match a.state.heading {
        Heading::Stay => (Vec2::ZERO, 0.0),
        // Up to the link, or waiting there.
        Heading::Field(_) if let Some(way) = way => {
            let left = if a.state.crossing.is_some() {
                0.0
            } else {
                at.distance(way.from)
            };
            ((way.from - at).normalize_or_zero(), left)
        }
        Heading::Straight(to) => {
            let left = at.distance(to);
            a.state.status = Some(if left <= a.radius.max(speed * dt) {
                FlowStatus::Arrived
            } else {
                FlowStatus::Moving
            });
            ((to - at).normalize_or_zero(), left)
        }
        Heading::Field(cell) => match walkers.made(cell) {
            Some(flow) => {
                let mut status = flow.status_at(at);
                if status != FlowStatus::Moving && a.part().is_some() && !a.state.own_way {
                    a.state.own_way = true;
                    status = FlowStatus::Moving;
                }
                a.state.status = Some(status);
                (flow.direction_at(at), f32::INFINITY)
            }
            None => (Vec2::ZERO, 0.0),
        },
    };
    // Not past its place, and no faster near it than it can stop.
    let brake = (2.0 * a.acceleration * left).sqrt();
    let mut want = ahead * speed.min(brake).min(left / dt);
    let mut apart = Vec2::ZERO;
    if a.avoidance {
        let settled = a.part().is_some_and(|part| part.settled);
        let mut aside = Vec2::ZERO;
        crowd.for_each_in_radius(at, crowd.cell_size(), |other| {
            if other.entity == me {
                return;
            }
            let (off, body) = (at - other.position, other.data);
            let far = off.length();
            let both = a.radius + body.radius;
            // Two in the same spot: each its own way out.
            let away = if far > both * 1.0e-3 {
                off / far
            } else {
                spread(me, other.entity)
            };
            if far < both {
                // The one that has settled stays; else each goes half the way.
                let share = match (settled, body.settled) {
                    (true, false) => 0.0,
                    (false, true) => 1.0,
                    _ => 0.5,
                };
                apart += away * (both - far) * share;
            }
            if ahead == Vec2::ZERO || far > both * LOOKS {
                return;
            }
            if far < both * ROOM {
                aside += away * (1.0 - far / (both * ROOM));
            }
            // Someone in the way: pass on the side they are less on.
            let along = -off.dot(ahead);
            let across = off.dot(ahead.perp());
            if along > 0.0 && along < left && across.abs() < both {
                let same_way = (body.velocity.dot(ahead) / speed).clamp(0.0, 1.0);
                let near = 1.0 - along / (both * LOOKS);
                let side = if across.abs() > both * 0.01 {
                    across.signum()
                } else {
                    1.0
                };
                aside += ahead.perp() * side * near.max(0.0) * (1.0 - same_way);
            }
        });
        want = (want + aside * speed).clamp_length_max(speed);
        // Not all at once: many neighbours push together.
        apart = apart.clamp_length_max(a.radius * 0.5);
    }
    let change = (want - a.state.velocity).clamp_length_max(a.acceleration * dt);
    a.state.velocity += change;
    if a.destination == Some(at) && want == Vec2::ZERO {
        // It is there: the speed it came with must not carry it past.
        a.state.velocity = Vec2::ZERO;
    }
    let to = match a.state.heading {
        // The last bit: exactly there.
        Heading::Straight(to) if left <= speed * dt && apart == Vec2::ZERO => to,
        _ => at + a.state.velocity * dt + apart,
    };
    t.position = nav.slide(at, to);
    if t.position != to || (to - at).length() < (a.state.velocity * dt).length() {
        // As fast as it really went: along a wall, or the last bit.
        a.state.velocity = (t.position - at - apart) / dt;
        a.state.velocity = a.state.velocity.clamp_length_max(speed);
    }
}

/// Where one of two agents in the same spot goes.
fn spread(me: Entity, other: Entity) -> Vec2 {
    const S: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const WAYS: [Vec2; 4] = [Vec2::X, Vec2::new(S, S), Vec2::Y, Vec2::new(-S, S)];
    let way = WAYS[(me.index() ^ other.index()) as usize % 4];
    if me < other { way } else { -way }
}

/// Looks after the orders before the agents move.
fn step_orders(world: &mut World, groups: &mut Groups, dt: f32) {
    groups.clear();
    world
        .query::<(Entity, &Transform2D, &mut NavAgent2D)>()
        .for_each(|(e, t, a)| {
            if a.state.order.is_none() {
                return;
            }
            if a.part().is_none() {
                a.state.order = None;
                return;
            }
            let hopeless = !a.can_walk();
            let status = a.state.status;
            let walking = (a.state.planned == a.destination).then_some(Walking {
                at: t.position.extend(0.0),
                radius: a.radius,
                speed: a.state.velocity.length(),
                top_speed: a.speed,
                // Exactly: in a crowd, standing close to it for a moment is enough.
                there: a.destination == Some(t.position) || status == Some(FlowStatus::AsNearAsPossible),
                dt,
            });
            if let Some(part) = &mut a.state.order {
                part.cut_off |= walking.is_some() && status == Some(FlowStatus::AsNearAsPossible);
                groups.note(e, part, walking.as_ref(), hopeless);
            }
        });
    if groups.trade() {
        world
            .query::<(Entity, &Transform2D, &mut NavAgent2D)>()
            .for_each(|(e, t, a)| {
                let radius = a.radius;
                if let Some(part) = &mut a.state.order
                    && let Some(place) = groups.apply(e, part, t.position.extend(0.0), radius)
                {
                    a.destination = Some(place.truncate());
                }
            });
    }
}

/// # Orders to units
impl Ctx {
    /// Sends a group of [`d2::NavAgent`](crate::d2::NavAgent)s to `target`:
    /// each gets a place of its own that it can stand on and reach, and takes
    /// one it gets to without crossing the others. The 2D form of
    /// `ctx.order_move`.
    ///
    /// Sets their [`destination`](NavAgent2D::destination), so a new order, or
    /// a destination of your own, takes an agent out of this one. A single
    /// agent goes to the target itself. One that stands on its place, or can't
    /// get closer in the crowd, stays there and makes nobody room. A target
    /// they can't reach means the nearest place they can.
    ///
    /// `None`, and nobody moves, without a [`NavGrid`] in the world or when
    /// none of `units` is an agent with a transform.
    /// ```
    /// use ponko::d2::{NavAgent, Transform};
    /// use ponko::flow::{Formation, NavGrid};
    /// use ponko::prelude::*;
    /// # Game::new("orders", 1, 1).run_headless_with(1, |ctx| {
    /// ctx.world.insert_resource(NavGrid::new(40, 40, 16.0));
    /// let squad: Vec<Entity> = (0..5)
    ///     .map(|i| ctx.world.spawn((Transform::at(vec2(20.0 * i as f32, 50.0)), NavAgent::default())))
    ///     .collect();
    /// let order = ctx.order_move_2d(&squad, vec2(300.0, 300.0), Formation::Loose).unwrap();
    /// assert_eq!(order.places().len(), 5);
    /// assert!(!ctx.order_done(order.id));
    /// # });
    /// ```
    pub fn order_move_2d(
        &mut self,
        units: &[Entity],
        target: Vec2,
        arrangement: impl Into<Arrangement>,
    ) -> Option<GroupOrder<Vec2>> {
        let (tick, arrangement) = (self.time.sim_tick(), arrangement.into());
        follow_links(&mut self.world);
        with_grid(&mut self.world, |world, nav, walkers| {
            give(world, nav, walkers, tick, units, target, &arrangement)
        })?
    }
}

fn give(
    world: &mut World,
    nav: &NavGrid,
    walkers: &mut Walkers,
    tick: u64,
    units: &[Entity],
    target: Vec2,
    arrangement: &Arrangement,
) -> Option<GroupOrder<Vec2>> {
    if !target.is_finite() {
        return None;
    }
    // By entity: the order they were chosen in changes nothing.
    let mut who = units.to_vec();
    who.sort_unstable();
    who.dedup();
    let mut slowest = f32::INFINITY;
    let mut group = Vec::with_capacity(who.len());
    for entity in who {
        if let (Some(t), Some(a)) = (world.get::<Transform2D>(entity), world.get::<NavAgent2D>(entity))
            && t.position.is_finite()
            && a.can_walk()
        {
            slowest = slowest.min(a.speed);
            group.push(Unit {
                entity,
                at: t.position,
                radius: a.radius,
            });
        }
    }
    let closest = group
        .iter()
        .min_by(|a, b| a.at.distance_squared(target).total_cmp(&b.at.distance_squared(target)))?;
    // Somewhere they can get to: where the way of the closest of them ends.
    let end = walkers.field(nav, nav.cell_around(target)).end_of_way(closest.at)?;
    let short = nav.cell_at(target) != Some(end);
    let middle = if short { nav.center_of(end) } else { target };
    let biggest = group.iter().map(|u| u.radius).fold(0.0, f32::max);
    let apart = (biggest * orders::APART).max(nav.cell_size() * 0.1);
    let ways = walkers.field(nav, end.as_ivec2());
    let places = formation::places(&group, middle, apart, arrangement, |spot| {
        // In sight of the middle, or around something for at most twice the
        // distance.
        let near = nav.sees(middle, spot)
            || (nav.walkable(spot)
                && ways.status_at(spot) == FlowStatus::Moving
                && ways.leads_to_goal(spot)
                && ways
                    .distance_at(spot)
                    .is_some_and(|way| way <= middle.distance(spot) * 2.0));
        near.then_some((spot, spot))
    });
    let around = formation::extent(places.iter().flatten().copied(), middle, apart);
    let id = orders::next_id(world, tick);
    let speed = arrangement.one_speed.then_some(slowest);
    for (unit, place) in group.iter().zip(&places) {
        let mut part = Part::new(id, middle.extend(0.0), around, speed, unit.at.extend(0.0), 0);
        part.place = place.unwrap_or(middle).extend(0.0);
        part.cut_off = short;
        part.no_room = place.is_none();
        let a = world.get_mut::<NavAgent2D>(unit.entity)?;
        a.destination = Some(part.place.truncate());
        a.state.planned = None;
        a.state.order = Some(part);
    }
    Some(GroupOrder::new(id, places.into_iter().flatten().collect()))
}
