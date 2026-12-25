//! `Ctx::order_move`: a place on the mesh for each agent of a group. The
//! order itself is in [`crate::orders`].

use super::{NavAgent3D, NavAgentStatus, NavMesh3D, NavRules, NavState, Reach, Search, Transform3D, detour};
use crate::ctx::Ctx;
use crate::formation::{self, Arrangement, Unit};
use crate::orders::{self, GroupOrder, Groups, Part, Walking};
use glam::{Vec2, Vec3};
use ponko_ecs::{Entity, World};

/// How far from the mesh a target may be, in metres.
const OFF_MESH: f32 = 5.0;

/// What a settled agent says of itself.
pub(super) fn status(part: &Part) -> NavAgentStatus {
    if part.short {
        NavAgentStatus::AsNearAsPossible
    } else {
        NavAgentStatus::Arrived
    }
}

impl NavAgent3D {
    /// Whether it takes part in the crowd. A point has nothing to bump into.
    pub(super) fn avoids(&self) -> bool {
        self.avoidance && self.radius != 0.0
    }

    /// Its part in an order, if it still follows it.
    pub(crate) fn part(&self) -> Option<&Part> {
        self.state
            .order
            .as_ref()
            .filter(|part| self.destination == Some(part.place))
    }

    /// Whether an order has nothing more to wait for from it.
    pub(crate) fn is_done(&self) -> bool {
        self.state.order.as_ref().is_none_or(|part| part.settled)
            || (self.state.planned_destination == self.destination
                && matches!(
                    self.state.status,
                    NavAgentStatus::NoRoute | NavAgentStatus::InvalidSettings
                ))
    }
}

/// # Orders to units
impl Ctx {
    /// Sends a group of [`NavAgent`](NavAgent3D)s to `target`: each gets a
    /// place of its own, on ground that leads to the target, and takes one it
    /// reaches without crossing the others.
    ///
    /// Sets their [`destination`](NavAgent3D::destination), so a new order, or
    /// a destination of your own, takes an agent out of this one. A single
    /// agent goes to the target itself. One that stands on its place, or can't
    /// get closer in the crowd, stays there and stops pushing.
    ///
    /// `None`, and nobody moves, when `target` is more than 5 m from the
    /// [`NavMesh`](NavMesh3D), or none of `units` is an agent with a
    /// transform.
    /// ```
    /// use ponko::d3::{NavAgent, NavMesh, Transform};
    /// use ponko::flow::Formation;
    /// use ponko::prelude::*;
    /// # let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(20.0), Transform::default());
    /// # Game::new("orders", 1, 1).run_headless_with(1, |ctx| {
    /// # ctx.world.insert_resource(NavMesh::bake(&[floor], Default::default()).unwrap());
    /// let squad: Vec<Entity> = (0..5)
    ///     .map(|i| ctx.world.spawn((Transform::at(Vec3::X * i as f32), NavAgent::default())))
    ///     .collect();
    /// let order = ctx.order_move(&squad, vec3(0.0, 0.0, 6.0), Formation::Loose).unwrap();
    /// assert_eq!(order.places().len(), 5);
    /// assert!(!ctx.order_done(order.id));
    /// # });
    /// ```
    pub fn order_move(
        &mut self,
        units: &[Entity],
        target: Vec3,
        arrangement: impl Into<Arrangement>,
    ) -> Option<GroupOrder<Vec3>> {
        let tick = self.time.sim_tick();
        // Out of the resource while the agents are looked at, as in a step.
        let mut nav = self.world.get_resource_mut::<NavMesh3D>()?.state.take()?;
        let order = give(&mut self.world, &mut nav, tick, units, target, &arrangement.into());
        self.world.resource_mut::<NavMesh3D>().state = Some(nav);
        order
    }
}

fn flat(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

fn give(
    world: &mut World,
    nav: &mut NavState,
    tick: u64,
    units: &[Entity],
    target: Vec3,
    arrangement: &Arrangement,
) -> Option<GroupOrder<Vec3>> {
    if !target.is_finite() {
        return None;
    }
    let o = nav.offset;
    // By entity: the order they were chosen in changes nothing.
    let mut who = units.to_vec();
    who.sort_unstable();
    who.dedup();
    let mut group = Vec::with_capacity(who.len());
    let mut slowest = f32::INFINITY;
    // A place is good for everyone in the group.
    let mut rules = NavRules::default();
    who.retain(|&entity| {
        let (Some(t), Some(a)) = (world.get::<Transform3D>(entity), world.get::<NavAgent3D>(entity)) else {
            return false;
        };
        if !t.position.is_finite() || !a.radius.is_finite() {
            return false;
        }
        slowest = slowest.min(a.speed);
        rules = rules.both(a.rules);
        group.push(Unit {
            entity,
            at: flat(t.position + o),
            radius: a.radius,
        });
        true
    });
    let to = target + o;
    let mut search = Search::new(&nav.mesh, &nav.settings);
    search.filter = nav.filters.of(&rules);
    let near = |place: &super::Place| Vec3::from_array(place.1).distance(to) <= OFF_MESH;
    let mut middle = search
        .on_surface(to)
        .or_else(|| search.below(to).filter(near))
        .or_else(|| search.nearest(to).filter(near))?;
    // Somewhere they can get to: as near as the closest of them can.
    let closest = group.iter().min_by(|a, b| {
        a.at.distance_squared(flat(to))
            .total_cmp(&b.at.distance_squared(flat(to)))
    })?;
    let from = world.get::<Transform3D>(closest.entity)?.position + o;
    let mut corridor = Vec::new();
    let mut short = false;
    if let Some((_, end, Reach::Near)) = search.way(from, Vec3::from_array(middle.1), false, &mut corridor) {
        middle = (*corridor.last()?, end);
        short = true;
    }
    let biggest = group.iter().map(|u| u.radius).fold(0.0, f32::max);
    let apart = (biggest * orders::APART).max(nav.settings.cell_size);
    // Together, not one up a ladder.
    search.filter = nav.filters.of(&rules.without_links());
    let mut ground = Ground::new(&mut search, middle, formation::reach(group.len(), apart));
    let places = formation::places(&group, flat(Vec3::from_array(middle.1)), apart, arrangement, |spot| {
        ground.stand(spot)
    });

    // The nearest plan first, a few in each tick.
    let middle = Vec3::from_array(middle.1);
    let mut turns: Vec<usize> = (0..group.len()).collect();
    turns.sort_by(|&a, &b| {
        let far = |i: usize| group[i].at.distance_squared(flat(middle));
        far(a).total_cmp(&far(b)).then(a.cmp(&b))
    });
    let around = formation::extent(places.iter().flatten().map(|&p| flat(p)), flat(middle), apart);
    let id = orders::next_id(world, tick);
    let speed = arrangement.one_speed.then_some(slowest);
    for (turn, i) in turns.into_iter().enumerate() {
        let at = world.get::<Transform3D>(group[i].entity)?.position;
        let mut part = Part::new(id, middle - o, around, speed, at, turn);
        part.place = places[i].map_or(part.middle, |place| place - o);
        part.cut_off = short;
        part.no_room = places[i].is_none();
        let a = world.get_mut::<NavAgent3D>(group[i].entity)?;
        a.destination = Some(part.place);
        // Planned afresh, also when it was on its way there already.
        a.state.planned_destination = None;
        a.state.order = Some(part);
    }
    let places = places.into_iter().flatten().map(|p| p - o).collect();
    Some(GroupOrder::new(id, places))
}

/// Where one can stand around the middle of an order.
struct Ground<'s, 'a> {
    search: &'s mut Search<'a>,
    middle: super::Place,
    /// The polygons that lead to the middle without going far around it: a
    /// spot on another one needs no search of its own.
    connected: Vec<detour::PolyRef>,
    passed: Vec<detour::PolyRef>,
}

impl<'s, 'a> Ground<'s, 'a> {
    fn new(search: &'s mut Search<'a>, middle: super::Place, around: f32) -> Self {
        let mut found = Vec::new();
        let filter = search.filter.clone();
        if let Ok(query) = search.query() {
            // Without it only spots in a straight line are good: fewer places.
            let _ = query.find_polys_around_circle(
                middle.0,
                &middle.1,
                around * 2.0,
                &filter,
                &mut found,
                super::SEARCH_LIMIT,
            );
        }
        let mut connected: Vec<_> = found.into_iter().map(|(poly, ..)| poly).collect();
        connected.sort_unstable();
        Self {
            search,
            middle,
            connected,
            passed: Vec::new(),
        }
    }

    /// The ground at `spot` (x and z), if it leads to the middle: straight, or
    /// around something in the way for at most twice the distance.
    fn stand(&mut self, spot: Vec2) -> Option<(Vec2, Vec3)> {
        let (cell, step) = (self.search.settings.cell_size, self.search.settings.step_height);
        let filter = self.search.filter.clone();
        let middle = Vec3::from_array(self.middle.1);
        let aim = Vec3::new(spot.x, middle.y, spot.y);
        let straight = flat(middle).distance(spot);
        let query = self.search.query().ok()?;
        if let Ok((end, status)) = query.move_along_surface(
            self.middle.0,
            &self.middle.1,
            &aim.to_array(),
            &filter,
            &mut self.passed,
            256,
        ) && !status.has_detail(detour::Status::BUFFER_TOO_SMALL | detour::Status::OUT_OF_NODES)
            && flat(Vec3::from_array(end)).distance(spot) <= cell * 0.1
        {
            // The walk leaves the height to whoever needs it.
            let end = self
                .passed
                .last()
                .and_then(|&poly| query.closest_point_on_poly(poly, &end).ok())
                .map_or(end, |(on, _)| on);
            let end = Vec3::from_array(end);
            return Some((flat(end), end));
        }
        let (poly, end, _) = query
            .find_nearest_poly(&aim.to_array(), &[cell, straight + step, cell], &filter)
            .ok()?;
        if poly == 0
            || flat(Vec3::from_array(end)).distance(spot) > cell
            || self.connected.binary_search(&poly).is_err()
        {
            return None;
        }
        let mut corridor = std::mem::take(&mut self.passed);
        let reach = self.search.polygons(self.middle, (poly, end), &mut corridor);
        let corners = (reach == Some(Reach::There))
            .then(|| self.search.corners(self.middle.1, end, &corridor).ok())
            .flatten();
        self.passed = corridor;
        let way: f32 = corners?.windows(2).map(|p| p[0].distance(p[1])).sum();
        let end = Vec3::from_array(end);
        (way <= straight * 2.0).then_some((flat(end), end))
    }
}

/// Looks after the orders before the agents move: who has got there, who can't
/// get closer, and which order ends.
pub(super) fn step(world: &mut World, groups: &mut Groups, dt: f32) {
    groups.clear();
    world
        .query::<(Entity, &Transform3D, &mut NavAgent3D)>()
        .for_each(|(e, t, a)| {
            if a.state.order.is_none() {
                return;
            }
            if a.part().is_none() {
                // Sent elsewhere.
                a.state.order = None;
                return;
            }
            let hopeless = !a.state.order.as_ref().is_some_and(|part| part.settled) && a.is_done();
            let status = a.state.status;
            let walking = (a.state.planned_destination == a.destination).then_some(Walking {
                at: t.position,
                radius: a.radius,
                speed: a.state.velocity.length(),
                top_speed: a.speed,
                there: matches!(status, NavAgentStatus::Arrived | NavAgentStatus::AsNearAsPossible),
                dt,
            });
            if let Some(part) = &mut a.state.order {
                part.cut_off |= walking.is_some() && status == NavAgentStatus::AsNearAsPossible;
                groups.note(e, part, walking.as_ref(), hopeless);
            }
        });
    if groups.trade() {
        world
            .query::<(Entity, &Transform3D, &mut NavAgent3D)>()
            .for_each(|(e, t, a)| {
                let radius = a.radius;
                if let Some(part) = &mut a.state.order
                    && let Some(place) = groups.apply(e, part, t.position, radius)
                {
                    a.destination = Some(place);
                }
            });
    }
}
