//! Where the units of a group stand when they are sent to one spot: a place
//! for each, and who takes which. [`crate::orders`] has the orders themselves.

use glam::{Vec2, Vec3};
use ponko_ecs::Entity;
use serde::{Deserialize, Serialize};

/// How a group stands at the end of an order.
///
/// ```
/// use ponko::flow::Formation;
/// use ponko::prelude::*;
/// let loose = Formation::Loose; // most games need only this
/// let line = Formation::Rows { columns: 5 }.facing(Vec2::X).at_one_speed();
/// # let _ = (loose, line);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Formation {
    /// Around the target, close together, the big ones in the middle.
    #[default]
    Loose,
    /// Lines across the direction they go in, the first one at the front.
    Rows {
        /// Units in a line.
        columns: u32,
    },
    /// The shape they stand in now, moved. Those too close together, or whose
    /// place is taken by a wall, get the next free place around the target.
    Keep,
}

impl Formation {
    /// This formation, turned to `direction` (a `Vec2`, or a `Vec3` of which
    /// x and z count) instead of the way they come.
    #[must_use]
    pub fn facing(self, direction: impl Into<Facing>) -> Arrangement {
        Arrangement::from(self).facing(direction)
    }

    /// This formation, reached by all at the speed of the slowest, until the
    /// first is there.
    #[must_use]
    pub fn at_one_speed(self) -> Arrangement {
        Arrangement::from(self).at_one_speed()
    }
}

/// A [`Formation`] and how to go there. Made by [`Formation::facing`] and
/// [`Formation::at_one_speed`]; an order takes either.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Arrangement {
    formation: Formation,
    facing: Option<Vec2>,
    pub(crate) one_speed: bool,
}

impl From<Formation> for Arrangement {
    fn from(formation: Formation) -> Self {
        Self {
            formation,
            facing: None,
            one_speed: false,
        }
    }
}

impl Arrangement {
    /// Turned to `direction`; see [`Formation::facing`].
    #[must_use]
    pub fn facing(mut self, direction: impl Into<Facing>) -> Self {
        self.facing = direction.into().0.try_normalize();
        self
    }

    /// All at the speed of the slowest; see [`Formation::at_one_speed`].
    #[must_use]
    pub fn at_one_speed(mut self) -> Self {
        self.one_speed = true;
        self
    }
}

/// A direction on the ground: a `Vec2`, or the x and z of a `Vec3`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facing(Vec2);

impl From<Vec2> for Facing {
    fn from(d: Vec2) -> Self {
        Self(d)
    }
}

impl From<Vec3> for Facing {
    fn from(d: Vec3) -> Self {
        Self(Vec2::new(d.x, d.z))
    }
}

/// One of the group, seen from above.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unit {
    pub entity: Entity,
    pub at: Vec2,
    pub radius: f32,
}

/// Millimetres (or thousandths of a unit): whole numbers sort the same on
/// every machine.
fn whole(v: f32) -> i64 {
    (f64::from(v) * 1000.0).round() as i64
}

/// The rings around the target that are looked at for `n` units.
fn rings(n: usize) -> u32 {
    (n as f32 / 3.0).sqrt().ceil() as u32 * 2 + 4
}

/// How far from the target the places of `n` units can be.
#[cfg(feature = "navmesh")]
pub(crate) fn reach(n: usize, spacing: f32) -> f32 {
    rings(n) as f32 * spacing
}

/// How far `places` are from `middle` at most, and one more place.
pub(crate) fn extent(places: impl IntoIterator<Item = Vec2>, middle: Vec2, spacing: f32) -> f32 {
    let far = places.into_iter().map(|p| p.distance(middle)).fold(0.0, f32::max);
    far + spacing
}

/// Spots one apart, ring after ring around zero, like coins around a coin: as
/// close as they go, and without a sine, which isn't the same everywhere.
struct Rings {
    /// The six directions to the neighbours of a spot.
    around: [Vec2; 6],
    ring: u32,
    /// How many spots of the ring were given out.
    given: u32,
}

impl Rings {
    fn new(ahead: Vec2, side: Vec2) -> Self {
        let (long, half) = (side * (0.75_f32).sqrt(), ahead * 0.5);
        Self {
            around: [ahead, half + long, long - half, -ahead, -half - long, half - long],
            ring: 0,
            given: 0,
        }
    }

    fn next_spot(&mut self) -> Vec2 {
        if self.given >= self.ring * 6 {
            let first = self.ring == 0 && self.given == 0;
            self.given = u32::from(first);
            if first {
                return Vec2::ZERO;
            }
            self.ring += 1;
            self.given = 0;
        }
        // Along the six sides, from corner to corner.
        let (corner, along) = ((self.given / self.ring) as usize, (self.given % self.ring) as f32);
        self.given += 1;
        let (a, b) = (self.around[corner], self.around[(corner + 1) % 6]);
        a * self.ring as f32 + (b - a) * along
    }
}

/// The place of each unit, in the order of `units`: what `fit` made of a spot
/// near `target`, or `None` when there was no room left. `fit` gets a spot and
/// says where on the ground one would stand there, if one can.
///
/// Places are `spacing` apart. The same units, target and ground give the same
/// places.
pub(crate) fn places<P: Copy>(
    units: &[Unit],
    target: Vec2,
    spacing: f32,
    arrangement: &Arrangement,
    mut fit: impl FnMut(Vec2) -> Option<(Vec2, P)>,
) -> Vec<Option<P>> {
    let n = units.len();
    let middle = units.iter().map(|u| u.at).sum::<Vec2>() / n.max(1) as f32;
    let ahead = arrangement
        .facing
        .or_else(|| (target - middle).try_normalize())
        .unwrap_or(Vec2::Y);
    let side = ahead.perp();
    let mut taken: Vec<(Vec2, P)> = Vec::with_capacity(n);
    // A little closer than asked is close enough: spots are rounded to cells.
    let apart = (spacing * 0.95).powi(2);
    let mut take = |spot: Vec2, taken: &mut Vec<(Vec2, P)>| {
        let place = fit(spot)?;
        if taken.iter().any(|(other, _)| other.distance_squared(place.0) < apart) {
            return None;
        }
        taken.push(place);
        Some(place.1)
    };
    let mut result = vec![None; n];
    // The shape they keep: everyone has their own spot.
    if arrangement.formation == Formation::Keep {
        for (unit, place) in units.iter().zip(&mut result) {
            *place = take(target + unit.at - middle, &mut taken);
        }
    }
    let kept = taken.len();
    let missing = n - kept;
    if let Formation::Rows { columns } = arrangement.formation {
        let columns = (columns.max(1) as usize).min(n.max(1));
        let rows = n.div_ceil(columns);
        for i in 0..n {
            let (row, column) = (i / columns, i % columns);
            // The last line may be shorter: it stands in the middle too.
            let in_row = columns.min(n - row * columns);
            let across = (column as f32 - (in_row - 1) as f32 * 0.5) * spacing;
            let back = (row as f32 - (rows - 1) as f32 * 0.5) * spacing;
            take(target + side * across - ahead * back, &mut taken);
        }
    }
    // Rings around the target, until everyone has a place. Behind walls there
    // may be none: a few rings more than an open field needs.
    let mut spots = Rings::new(ahead, side);
    while taken.len() - kept < missing && spots.ring <= rings(n) {
        take(target + spots.next_spot() * spacing, &mut taken);
    }
    // The big ones first: the first places are the ones in the middle.
    let mut left: Vec<usize> = (0..n).filter(|&i| result[i].is_none()).collect();
    left.sort_by_key(|&i| (std::cmp::Reverse(whole(units[i].radius)), units[i].entity));
    let mut free = taken.split_off(kept);
    let by_size = arrangement.formation == Formation::Loose;
    while !left.is_empty() && !free.is_empty() {
        let size = whole(units[left[0]].radius);
        let same = left
            .iter()
            .take_while(|&&i| !by_size || whole(units[i].radius) == size)
            .count()
            .min(free.len());
        pair(units, &mut left[..same], &mut free[..same], ahead, side, &mut result);
        left.drain(..same);
        free.drain(..same);
    }
    result
}

/// Gives each of `who` one of as many `free` places: whoever is in front goes
/// to the front, whoever is on the left to the left, so that they don't cross.
fn pair<P: Copy>(
    units: &[Unit],
    who: &mut [usize],
    free: &mut [(Vec2, P)],
    ahead: Vec2,
    side: Vec2,
    result: &mut [Option<P>],
) {
    who.sort_by_key(|&i| (whole(-units[i].at.dot(ahead)), units[i].entity));
    free.sort_by_key(|(at, _)| (whole(-at.dot(ahead)), whole(at.dot(side))));
    let line = (who.len() as f32).sqrt().ceil().max(1.0) as usize;
    for (who, free) in who.chunks_mut(line).zip(free.chunks_mut(line)) {
        who.sort_by_key(|&i| (whole(units[i].at.dot(side)), units[i].entity));
        free.sort_by_key(|(at, _)| whole(at.dot(side)));
        for (&i, (_, place)) in who.iter().zip(free.iter()) {
            result[i] = Some(*place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(at: &[(f32, f32)]) -> Vec<Unit> {
        let mut world = ponko_ecs::World::new();
        at.iter()
            .map(|&(x, y)| Unit {
                entity: world.spawn((ponko_base::transform::Transform2D::default(),)),
                at: Vec2::new(x, y),
                radius: 0.5,
            })
            .collect()
    }

    #[test]
    fn places_are_as_far_apart_as_asked_and_nobody_crosses() {
        let from: Vec<(f32, f32)> = (0..37).map(|i| ((i % 6) as f32, (i / 6) as f32)).collect();
        let group = units(&from);
        for how in [Formation::Loose, Formation::Rows { columns: 5 }, Formation::Keep] {
            let target = Vec2::new(40.0, 3.0);
            let to: Vec<Vec2> = places(&group, target, 1.5, &how.into(), |p| Some((p, p)))
                .into_iter()
                .map(|p| p.expect("room for all"))
                .collect();
            for (i, a) in to.iter().enumerate() {
                assert!(a.distance(target) < 8.0, "{how:?}: {a}");
                for b in &to[..i] {
                    assert!(a.distance(*b) > 1.4, "{how:?}: {a} and {b}");
                }
            }
        }
        // Side by side they stay: the left one on the left.
        let two = units(&[(0.0, 5.0), (0.0, -5.0)]);
        let to = places(
            &two,
            Vec2::new(50.0, 0.0),
            2.0,
            &Formation::Rows { columns: 2 }.into(),
            |p| Some((p, p)),
        );
        assert!(to[0].unwrap().y > to[1].unwrap().y);
    }

    #[test]
    fn places_nobody_can_stand_on_are_replaced() {
        let group = units(&[(0.0, 0.0); 12]);
        // A wall on the right half.
        let to = places(&group, Vec2::ZERO, 1.0, &Formation::Loose.into(), |p| {
            (p.x <= 0.01).then_some((p, p))
        });
        assert!(to.iter().all(|p| p.is_some_and(|p| p.x <= 0.01)), "{to:?}");
        // And no room at all for some.
        let to = places(&group, Vec2::ZERO, 1.0, &Formation::Loose.into(), |p| {
            (p.length() < 0.5).then_some((p, p))
        });
        assert_eq!(to.iter().flatten().count(), 1);
    }
}
