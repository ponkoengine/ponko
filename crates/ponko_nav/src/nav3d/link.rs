//! Ways that aren't walked: [`NavLink`]s, and the agents that take them.

use super::area::{LINK_FLAG, NavArea};
use super::changes::Area;
use super::{NavAgent3D, NavAgentStatus, NavState, Transform3D};
use detour::Landing;
use glam::Vec3;
use navmesh_rs::detour;
use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

/// The tile layer that holds the links; the ground's start at 0.
pub(super) const LINK_LAYER: i32 = 1 << 16;
/// How many ends of links the ground of one tile can hold.
pub(super) const LINKS_PER_TILE: u32 = 32;

/// How an agent gets over a [`NavLink`]: what the engine does with its
/// transform, and which animation your game plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NavLinkKind {
    /// Straight there, such as over a plank.
    #[default]
    Walk,
    /// In an arc.
    Jump,
    /// Straight up from its foot and onto the edge, or the other way round, at
    /// half its speed.
    Ladder,
    /// Over the edge and down, falling.
    Drop,
    /// Straight through, such as a door that opens.
    Door,
    /// At once.
    Teleport,
}

/// A way from one place of the ground to another that isn't walked: a jump, a
/// ladder, a drop, a door, a teleporter. Spawn it as an entity; its points are
/// in the world, on the ground or at most a step from it.
///
/// ```
/// use ponko::d3::{NavAgent, NavAgentStatus, NavLink, NavLinkKind};
/// use ponko::prelude::*;
/// fn build(ctx: &mut Ctx) {
///     ctx.world.spawn((NavLink::ladder(vec3(4.0, 0.0, 0.0), vec3(5.0, 3.0, 0.0)),));
///     ctx.world.spawn((NavLink::jump(vec3(0.0, 0.0, 2.0), vec3(0.0, 0.0, 5.0)),));
/// }
/// // Agents take it when that is shorter, and say so.
/// fn animate(ctx: &mut Ctx) {
///     ctx.world.query::<&NavAgent>().for_each(|agent| {
///         if let Some(crossing) = agent.crossing() {
///             match crossing.kind {
///                 NavLinkKind::Ladder => { /* climb, `crossing.progress` of the way */ }
///                 _ => { /* jump */ }
///             }
///         }
///     });
/// }
/// ```
///
/// It counts as long as it is, times what its [`area`](Self::area) costs. The
/// engine moves the agent over it; with [`by_game`](Self::by_game) your game
/// does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct NavLink {
    /// Where it starts.
    pub from: Vec3,
    /// Where it leads.
    pub to: Vec3,
    /// How agents get over it.
    pub kind: NavLinkKind,
    /// It can be taken from [`to`](Self::to) to [`from`](Self::from) as well.
    pub both_ways: bool,
    /// Set it to false to close it, for a door or a bridge that is up. Agents
    /// on their way to it look for another way; one that is on it goes on.
    pub open: bool,
    /// Its kind of ground: for a cost, and for agents whose
    /// [`rules`](NavAgent3D::rules) keep them off it.
    pub area: NavArea,
    /// How long getting over it takes. `None`: as the agent's speed gives it.
    pub seconds: Option<f32>,
    /// The engine leaves the agent at the start and your game moves it, or
    /// opens the door for it. Call
    /// [`finish_crossing`](NavAgent3D::finish_crossing) when it is over.
    pub by_game: bool,
}

impl Default for NavLink {
    fn default() -> Self {
        Self {
            from: Vec3::ZERO,
            to: Vec3::ZERO,
            kind: NavLinkKind::Walk,
            both_ways: false,
            open: true,
            area: NavArea::GROUND,
            seconds: None,
            by_game: false,
        }
    }
}

impl NavLink {
    /// A jump over a gap or onto something, one way.
    #[must_use]
    pub fn jump(from: Vec3, to: Vec3) -> Self {
        Self {
            from,
            to,
            kind: NavLinkKind::Jump,
            ..Self::default()
        }
    }

    /// A ladder, up and down: from the ground at its foot to the ground its
    /// top leads to.
    #[must_use]
    pub fn ladder(foot: Vec3, top: Vec3) -> Self {
        Self {
            kind: NavLinkKind::Ladder,
            both_ways: true,
            ..Self::jump(foot, top)
        }
    }

    /// A drop off an edge, one way.
    #[must_use]
    pub fn drop(from: Vec3, to: Vec3) -> Self {
        Self {
            kind: NavLinkKind::Drop,
            ..Self::jump(from, to)
        }
    }

    /// A door, both ways. Agents wait before it until your game calls
    /// [`finish_crossing`](NavAgent3D::finish_crossing).
    #[must_use]
    pub fn door(from: Vec3, to: Vec3) -> Self {
        Self {
            kind: NavLinkKind::Door,
            both_ways: true,
            by_game: true,
            ..Self::jump(from, to)
        }
    }

    /// A teleporter, one way.
    #[must_use]
    pub fn teleport(from: Vec3, to: Vec3) -> Self {
        Self {
            kind: NavLinkKind::Teleport,
            ..Self::jump(from, to)
        }
    }

    /// The same link in both directions.
    #[must_use]
    pub fn both_ways(mut self) -> Self {
        self.both_ways = true;
        self
    }

    /// The same link as a kind of ground.
    #[must_use]
    pub fn with_area(mut self, area: NavArea) -> Self {
        self.area = area;
        self
    }

    #[doc(hidden)]
    pub fn shift_origin(&mut self, delta: Vec3) {
        self.from -= delta;
        self.to -= delta;
    }
}

/// An agent on its way over a [`NavLink`], from
/// [`NavAgent::crossing`](NavAgent3D::crossing).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct NavCrossing {
    /// The link's entity, to open its door for example. `None` just after the
    /// agent was loaded from a save.
    pub link: Option<Entity>,
    /// How it gets over.
    pub kind: NavLinkKind,
    /// Where it left the ground.
    pub from: Vec3,
    /// Where it comes down.
    pub to: Vec3,
    /// How much of the time is over, 0 to 1. Stays 0 for a link that is
    /// [`by_game`](NavLink::by_game).
    pub progress: f32,
}

/// The same, as the agent keeps it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Crossing {
    kind: NavLinkKind,
    /// Where the agent was when it took it; the link's own start is `from`.
    start: Vec3,
    from: Vec3,
    to: Vec3,
    seconds: f32,
    done: f32,
    by_game: bool,
    #[serde(skip)]
    link: Option<Entity>,
}

impl Crossing {
    /// Over `link` by an agent that goes at `speed`, from the link's end
    /// `from` to its end `to` (on the mesh, so a little off the link's own).
    fn new(link: &Kept, from: Vec3, to: Vec3) -> Self {
        Self {
            kind: link.link.kind,
            start: from,
            from,
            to,
            seconds: link.link.seconds.unwrap_or(f32::NAN),
            done: 0.0,
            by_game: link.link.by_game,
            link: link.entity,
        }
    }

    /// Takes the agent from `at`.
    pub(super) fn begin(mut self, at: Vec3, speed: f32) -> Self {
        self.start = at;
        if !self.seconds.is_finite() {
            self.seconds = self.natural_seconds(speed);
        }
        self
    }

    fn natural_seconds(&self, speed: f32) -> f32 {
        let across = (self.to - self.start).with_y(0.0).length() / speed;
        match self.kind {
            NavLinkKind::Ladder => {
                let legs = self.ladder();
                legs.windows(2).map(|leg| leg[0].distance(leg[1])).sum::<f32>() * 2.0 / speed
            }
            // As a body falls.
            NavLinkKind::Drop => across.max((2.0 * (self.start.y - self.to.y).max(0.0) / 9.81).sqrt()),
            NavLinkKind::Jump => across.max((8.0 * self.arc() / 9.81).sqrt()),
            NavLinkKind::Teleport => 0.0,
            NavLinkKind::Walk | NavLinkKind::Door => self.start.distance(self.to) / speed,
        }
    }

    /// How far a jump rises above the straight line, in its middle.
    fn arc(&self) -> f32 {
        let flat = (self.to - self.start).with_y(0.0).length();
        let up = (self.to.y - self.start.y).abs();
        (flat * 0.2).clamp(0.3, 1.5) + up * 0.5
    }

    /// The corners of the way over a ladder.
    fn ladder(&self) -> [Vec3; 4] {
        let corner = if self.to.y >= self.from.y {
            self.from.with_y(self.to.y)
        } else {
            self.to.with_y(self.from.y)
        };
        [self.start, self.from, corner, self.to]
    }

    /// Where the agent is now.
    fn at(&self) -> Vec3 {
        let p = self.done.clamp(0.0, 1.0);
        let straight = self.start.lerp(self.to, p);
        match self.kind {
            NavLinkKind::Jump => straight + Vec3::Y * (4.0 * self.arc() * p * (1.0 - p)),
            NavLinkKind::Drop => straight.with_y(self.start.y + (self.to.y - self.start.y) * p * p),
            NavLinkKind::Ladder => {
                let legs = self.ladder();
                let mut left = p * legs.windows(2).map(|leg| leg[0].distance(leg[1])).sum::<f32>();
                for leg in legs.windows(2) {
                    let long = leg[0].distance(leg[1]);
                    if left < long {
                        return leg[0].lerp(leg[1], left / long);
                    }
                    left -= long;
                }
                self.to
            }
            _ => straight,
        }
    }

    pub(super) fn shift_origin(&mut self, delta: Vec3) {
        self.start -= delta;
        self.from -= delta;
        self.to -= delta;
    }
}

impl NavAgent3D {
    /// The link it is on, for its animation. Its
    /// [`status`](Self::status) is [`Crossing`](NavAgentStatus::Crossing) then.
    #[must_use]
    pub fn crossing(&self) -> Option<NavCrossing> {
        self.state.crossing.map(|c| NavCrossing {
            link: c.link,
            kind: c.kind,
            from: c.start,
            to: c.to,
            progress: c.done.clamp(0.0, 1.0),
        })
    }

    /// Ends the crossing: in the next step the agent is at the end of the link
    /// and walks on. For a link that your game does itself
    /// ([`by_game`](NavLink::by_game)).
    pub fn finish_crossing(&mut self) {
        if let Some(crossing) = &mut self.state.crossing {
            crossing.done = 1.0;
        }
    }

    /// Gives the crossing up: the agent looks for its way again from where it
    /// is. Close the link first ([`NavLink::open`]) or it will take it again.
    pub fn cancel_crossing(&mut self) {
        if self.state.crossing.take().is_some() {
            self.state.planned_destination = None;
            self.state.status = NavAgentStatus::Moving;
        }
    }
}

/// A link on the mesh, its points in the mesh's coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Kept {
    id: u32,
    entity: Option<Entity>,
    pub(super) link: NavLink,
}

impl Kept {
    pub(super) fn new(id: u32, entity: Option<Entity>, link: NavLink) -> Self {
        Self { id, entity, link }
    }

    fn is_usable(&self) -> bool {
        self.link.from.is_finite() && self.link.to.is_finite()
    }
}

/// The links on a mesh.
#[derive(Default)]
pub(super) struct Links {
    /// By id.
    kept: Vec<Kept>,
    pub(super) scratch: Vec<Kept>,
}

impl Links {
    pub(super) fn kept(&self) -> &[Kept] {
        &self.kept
    }

    pub(super) fn open(&self) -> impl Iterator<Item = &NavLink> {
        self.kept.iter().map(|k| &k.link).filter(|link| link.open)
    }

    /// The way over link `poly` of a path that comes from `from`, both in the
    /// mesh's coordinates; the result is `offset` less.
    pub(super) fn crossing(
        &self,
        mesh: &detour::NavMesh,
        poly: detour::PolyRef,
        from: Vec3,
        to: Vec3,
        offset: Vec3,
    ) -> Option<Crossing> {
        let id = mesh.runtime_link_id(poly)?.0;
        let i = self.kept.binary_search_by_key(&id, |k| k.id).ok()?;
        Some(Crossing::new(&self.kept[i], from - offset, to - offset))
    }

    fn entity_at(&self, crossing: &Crossing, offset: Vec3) -> Option<Entity> {
        let near = |p: Vec3, q: Vec3| (p + offset).distance_squared(q);
        let far = |k: &Kept| {
            let there = near(crossing.from, k.link.from) + near(crossing.to, k.link.to);
            let back = near(crossing.from, k.link.to) + near(crossing.to, k.link.from);
            there.min(back)
        };
        let same = self.kept.iter().filter(|k| k.link.kind == crossing.kind);
        same.min_by(|a, b| far(a).total_cmp(&far(b))).and_then(|k| k.entity)
    }
}

impl NavState {
    /// Puts the links in `links.scratch` onto the mesh.
    pub(super) fn sync_links(&mut self) {
        let wanted = &mut self.links.scratch;
        wanted.sort_unstable_by_key(|k| k.id);
        wanted.dedup_by_key(|k| k.id);
        if *wanted == self.links.kept {
            return;
        }
        let _ = self.mesh.set_link_layer(Some(LINK_LAYER));
        let same =
            |a: &NavLink, b: &NavLink| (a.from, a.to, a.both_ways, a.area) == (b.from, b.to, b.both_ways, b.area);
        for old in self.links.kept.iter().filter(|k| k.is_usable()) {
            let stays = wanted.binary_search_by_key(&old.id, |k| k.id);
            if !stays.is_ok_and(|i| same(&wanted[i].link, &old.link)) {
                let _ = self.mesh.remove_runtime_link(detour::LinkId(old.id));
            }
        }
        let s = &self.settings;
        // The ground ends an agent's radius from an edge or a wall, and where a
        // link is drawn is right at it.
        let radius = s.agent_radius * 1.5 + s.cell_size * 3.0 + s.cell_height * 2.0;
        for new in wanted.iter() {
            let NavLink {
                from,
                to,
                both_ways,
                area,
                open,
                ..
            } = new.link;
            let id = detour::LinkId(new.id);
            let report = if !new.is_usable() {
                Err("a point of it isn't a finite number".to_string())
            } else if self.mesh.runtime_link_report(id).is_some() {
                self.mesh.set_runtime_link_enabled(id, open).map_err(|e| e.to_string())
            } else {
                let mut spec = detour::LinkSpec::new(id, from.to_array(), to.to_array(), radius);
                spec.bidirectional = both_ways;
                spec.area = area.code();
                spec.flags = NavArea::flag_of(area.code()) | LINK_FLAG;
                self.mesh.add_runtime_link(spec, open).map_err(|e| e.to_string())
            };
            let trouble = match report {
                Ok(report) if !open || report.is_traversable() => continue,
                Ok(report) => match (report.start, report.end) {
                    (Landing::NoPolygonInRadius, _) => {
                        format!("there is no ground at its start, {}", from - self.offset)
                    }
                    (_, Landing::NoPolygonInRadius) => format!("there is no ground at its end, {}", to - self.offset),
                    _ => format!("there are more than {LINKS_PER_TILE} of them in one place"),
                },
                Err(why) => why,
            };
            if !self.links.kept.contains(new) {
                ponko_base::say!(
                    Warn,
                    "warning: no agent takes the {:?} from {} to {}: {trouble}",
                    new.link.kind,
                    from - self.offset,
                    to - self.offset
                );
            }
        }
        std::mem::swap(&mut self.links.kept, &mut self.links.scratch);
        self.note_links();
    }

    /// Tells the agents which links there are now.
    pub(super) fn note_links(&mut self) {
        let mesh = &self.mesh;
        let ways = self.links.kept.iter().filter(|k| {
            let report = mesh.runtime_link_report(detour::LinkId(k.id));
            report.is_some_and(|report| report.is_traversable())
        });
        let ways = ways.map(|k| Area::link(k.id, k.link.from, k.link.to, k.link.both_ways));
        self.changes.set_links(ways.collect());
    }
}

/// Moves the agents that are on a link.
pub(super) fn step(world: &mut World, links: &Links, offset: Vec3, dt: f32) {
    world.query::<(&mut Transform3D, &mut NavAgent3D)>().for_each(|(t, a)| {
        let Some(mut c) = a.state.crossing else {
            return;
        };
        let start = t.position;
        if c.link.is_none() {
            c.link = links.entity_at(&c, offset);
        }
        if c.by_game {
            if c.done < 1.0 {
                a.state.crossing = Some(c);
                a.state.velocity = Vec3::ZERO;
                a.state.expected_position = start;
                return;
            }
        } else {
            if start != a.state.expected_position {
                // Taken off it: a teleport, a hit.
                a.cancel_crossing();
                a.state.speed = 0.0;
                return;
            }
            c.done = if c.seconds > dt { c.done + dt / c.seconds } else { 1.0 };
        }
        if c.done < 1.0 {
            t.position = c.at();
            a.state.crossing = Some(c);
            a.state.status = NavAgentStatus::Crossing;
        } else {
            t.position = c.to;
            a.cancel_crossing();
        }
        a.state.velocity = if c.kind == NavLinkKind::Teleport {
            Vec3::ZERO
        } else {
            (t.position - start) / dt
        };
        a.state.expected_position = t.position;
    });
}
