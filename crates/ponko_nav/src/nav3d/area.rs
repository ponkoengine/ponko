//! Kinds of ground: what a level is made of, what each kind costs, and which
//! agents go there.

use super::detour;
use glam::{Vec2, Vec3};
use ponko_ecs::Component;
use serde::{Deserialize, Serialize};

/// How many kinds of ground there are.
pub(super) const AREAS: usize = 15;
/// The polygon flag of a link; ground has the bit of its kind.
pub(super) const LINK_FLAG: u16 = 1 << 15;

/// A kind of ground, such as road, mud or water. Your game gives the numbers
/// their meaning:
///
/// ```
/// use ponko::nav::NavArea;
/// const ROAD: NavArea = NavArea::new(1);
/// const WATER: NavArea = NavArea::new(2);
/// # assert_ne!(ROAD, WATER);
/// ```
///
/// Give it to a [`NavSource`](crate::nav3d::NavSource), paint it onto the ground
/// with a [`NavZone`], or put it on the entity of a collider:
/// `d3::NavMesh::bake_level` takes a solid one as that kind of ground, and a
/// sensor as a zone. Where two kinds lie at the same height, the one with the
/// higher number counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Component)]
#[serde(try_from = "u8", into = "u8")]
pub struct NavArea(u8);

impl NavArea {
    /// What everything is that has no other kind.
    pub const GROUND: Self = Self(0);

    /// Kind number `n`, 1 to 14 (0 is [`GROUND`](Self::GROUND)).
    ///
    /// # Panics
    ///
    /// If `n` is above 14. In a `const` the compiler says so.
    #[must_use]
    pub const fn new(n: u8) -> Self {
        assert!((n as usize) < AREAS, "NavArea::new: there are kinds 0 to 14");
        Self(n)
    }

    /// Its number.
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0
    }

    /// The backend's number for it, whose 0 means no floor.
    pub(super) fn code(self) -> u8 {
        self.0 + 1
    }

    /// The polygon flag of the backend's area `code`.
    pub(super) fn flag_of(code: u8) -> u16 {
        1 << code.saturating_sub(1).min(AREAS as u8 - 1)
    }
}

impl TryFrom<u8> for NavArea {
    type Error = &'static str;
    fn try_from(n: u8) -> Result<Self, Self::Error> {
        if usize::from(n) < AREAS {
            Ok(Self(n))
        } else {
            Err("there are nav areas 0 to 14")
        }
    }
}

impl From<NavArea> for u8 {
    fn from(area: NavArea) -> Self {
        area.0
    }
}

/// A piece of the level whose ground is of one [`NavArea`]: a road or a pond
/// painted onto a terrain. It goes into a bake with
/// [`NavSource::zone`](crate::nav3d::NavSource::zone); later zones cover earlier
/// ones.
///
/// ```
/// use ponko::nav::{NavArea, NavZone};
/// use ponko::prelude::*;
/// const MUD: NavArea = NavArea::new(1);
/// let field = NavZone::cuboid(vec3(0.0, 0.0, 5.0), vec3(8.0, 2.0, 4.0), MUD).unwrap();
/// // Or any convex outline, from height -1 to 2:
/// let pond = NavZone::convex(&[Vec2::ZERO, vec2(4.0, 0.0), vec2(2.0, 3.0)], -1.0, 2.0, MUD).unwrap();
/// # let _ = (field, pond);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct NavZone {
    pub(super) points: Vec<Vec2>,
    pub(super) bottom: f32,
    pub(super) top: f32,
    pub(super) area: NavArea,
}

impl NavZone {
    /// A box. The ground inside it, up to `size.y / 2` above and below
    /// `center`, is `area`. `None` for values that aren't finite or a size
    /// that isn't positive.
    #[must_use]
    pub fn cuboid(center: Vec3, size: Vec3, area: NavArea) -> Option<Self> {
        if !size.is_finite() || size.min_element() <= 0.0 {
            return None;
        }
        let (at, half) = (Vec2::new(center.x, center.z), Vec2::new(size.x, size.z) / 2.0);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let points = corners.map(|(x, z)| at + half * Vec2::new(x, z));
        Self::convex(&points, center.y - size.y / 2.0, center.y + size.y / 2.0, area)
    }

    /// The outline around `points` (x and z; a point inside it changes
    /// nothing), between the heights `bottom` and `top`. `None` for values that
    /// aren't finite or points that enclose nothing.
    #[must_use]
    pub fn convex(points: &[Vec2], bottom: f32, top: f32, area: NavArea) -> Option<Self> {
        if !bottom.is_finite() || !top.is_finite() || bottom > top || points.iter().any(|p| !p.is_finite()) {
            return None;
        }
        let points = outline(points);
        (points.len() >= 3).then_some(Self {
            points,
            bottom,
            top,
            area,
        })
    }
}

/// The convex outline of `points` (Andrew's monotone chain).
fn outline(points: &[Vec2]) -> Vec<Vec2> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    sorted.dedup();
    let mut hull: Vec<Vec2> = Vec::new();
    for way in [false, true] {
        let first = hull.len();
        let mut add = |p: Vec2| {
            while hull.len() >= first + 2 {
                let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                if (b - a).perp_dot(p - b) > 0.0 {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        };
        if way {
            sorted.iter().rev().for_each(|&p| add(p));
        } else {
            sorted.iter().for_each(|&p| add(p));
        }
        hull.pop();
    }
    hull
}

/// Where one agent goes, if that differs from the others: what kinds of ground
/// cost it, and which it stays off. In `d3::NavAgent::rules`.
///
/// ```
/// use ponko::nav::{NavArea, NavRules};
/// const WATER: NavArea = NavArea::new(2);
/// const LADDER: NavArea = NavArea::new(3);
/// let duck = NavRules::default().with_cost(WATER, 1.0);
/// let cat = NavRules::default().never(WATER);
/// let tank = NavRules::default().never(LADDER).without_links();
/// # let _ = (duck, cat, tank);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NavRules {
    /// Per kind; 0: what it costs everybody.
    costs: [f32; AREAS],
    /// The polygon flags it doesn't enter.
    never: u16,
}

impl NavRules {
    /// A metre on `area` counts as `cost` metres for this agent. A cost that
    /// isn't a positive number is ignored.
    #[must_use]
    pub fn with_cost(mut self, area: NavArea, cost: f32) -> Self {
        if cost.is_finite() && cost > 0.0 {
            self.costs[usize::from(area.0)] = cost;
        }
        self
    }

    /// It doesn't go onto `area`, nor over a link of that kind.
    #[must_use]
    pub fn never(mut self, area: NavArea) -> Self {
        self.never |= 1 << area.0;
        self
    }

    /// It only walks: no jumps, ladders or other links.
    #[must_use]
    pub fn without_links(mut self) -> Self {
        self.never |= LINK_FLAG;
        self
    }

    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Only where both go, at what it costs everybody.
    pub(super) fn both(self, other: Self) -> Self {
        Self {
            costs: [0.0; AREAS],
            never: self.never | other.never,
        }
    }
}

/// What the kinds of ground cost, as the backend's filters.
#[derive(Clone)]
pub(super) struct Filters {
    costs: [f32; AREAS],
    /// One for each set of rules agents have; the first is of those without.
    known: Vec<(NavRules, detour::DefaultFilter)>,
    /// Which of them the crowd has.
    sent: [bool; Filters::MOST],
}

impl Filters {
    /// As many as a crowd takes.
    const MOST: usize = 16;

    pub(super) fn new() -> Self {
        let mut new = Self {
            costs: [1.0; AREAS],
            known: Vec::new(),
            sent: [false; Self::MOST],
        };
        new.forget();
        new
    }

    fn forget(&mut self) {
        self.known.clear();
        self.sent = [false; Self::MOST];
        self.known.push((NavRules::default(), self.of(&NavRules::default())));
    }

    /// What a metre of `area` costs everybody.
    pub(super) fn cost(&self, area: NavArea) -> f32 {
        self.costs[usize::from(area.0)]
    }

    /// Whether that is new.
    pub(super) fn set_cost(&mut self, area: NavArea, cost: f32) -> bool {
        let old = std::mem::replace(&mut self.costs[usize::from(area.0)], cost);
        if old != cost {
            self.forget();
        }
        old != cost
    }

    /// The filter of an agent with `rules`.
    pub(super) fn of(&self, rules: &NavRules) -> detour::DefaultFilter {
        let mut filter = detour::DefaultFilter {
            exclude_flags: rules.never,
            ..Default::default()
        };
        let costs = std::array::from_fn::<f32, AREAS, _>(|i| {
            if rules.costs[i] > 0.0 {
                rules.costs[i]
            } else {
                self.costs[i]
            }
        });
        // The search expects that no metre costs less than one: only how they
        // compare matters.
        let least = costs.iter().copied().fold(1.0, f32::min);
        for (i, cost) in costs.into_iter().enumerate() {
            filter.area_cost[i + 1] = cost / least;
        }
        filter
    }

    /// Before a step: forgets the rules nobody may have any more when there is
    /// no room for others.
    pub(super) fn make_room(&mut self) {
        if self.known.len() >= Self::MOST {
            self.forget();
        }
    }

    /// A new crowd has none of them.
    pub(super) fn new_crowd(&mut self) {
        self.sent = [false; Self::MOST];
    }

    /// Filter `index`, if the crowd doesn't have it yet.
    pub(super) fn unsent(&mut self, index: usize) -> Option<detour::DefaultFilter> {
        let sent = std::mem::replace(&mut self.sent[index], true);
        (!sent).then(|| self.known[index].1.clone())
    }

    /// The number of the filter for `rules`.
    pub(super) fn index(&mut self, rules: &NavRules) -> usize {
        if rules.is_default() {
            return 0;
        }
        if let Some(i) = self.known.iter().position(|(known, _)| known == rules) {
            return i;
        }
        if self.known.len() == Self::MOST {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                ponko_base::say!(
                    Warn,
                    "warning: agents of one level have more than {} different NavRules: some of them follow the wrong ones",
                    Self::MOST
                );
            });
            self.known.pop();
            self.sent[Self::MOST - 1] = false;
        }
        self.known.push((*rules, self.of(rules)));
        self.known.len() - 1
    }

    pub(super) fn get(&self, index: usize) -> &detour::DefaultFilter {
        &self.known[index].1
    }
}

/// Whether a filter takes every kind of ground alike, so that the shortest way
/// is the best.
pub(super) fn is_plain(filter: &detour::DefaultFilter) -> bool {
    filter.exclude_flags == 0 && filter.area_cost.iter().all(|&c| c == 1.0)
}
