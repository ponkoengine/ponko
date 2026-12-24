//! What is closed on a navmesh now, and what has opened since an agent last
//! looked, so that an obstacle only makes the agents plan again whose route
//! it can affect.
//!
//! An agent keeps the [`Layout`] its route was checked against, shared with
//! every other agent that saw the same one. Whether it plans again depends on
//! that and the obstacles there are now, not on how many times or in which
//! order the obstacles changed: a world restored by a rollback decides the
//! same as it did the first time.

use super::*;
use std::sync::Arc;

/// One closed part of the mesh, seen from above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    /// `(0, polygon)` for a blocked polygon, `(layer + 1, rebuilds)` for a
    /// carved tile: a tile carved again is another area.
    key: (u64, u64),
    min: Vec2,
    max: Vec2,
    /// A link: the area is its start, and this where it leads, and whether it
    /// leads back.
    link: Option<(Vec2, bool)>,
}

impl Area {
    /// A blocked polygon with these bounds.
    pub(super) fn polygon(reference: detour::PolyRef, min: Vec3, max: Vec3) -> Self {
        Self {
            key: (0, reference),
            min: Vec2::new(min.x, min.z),
            max: Vec2::new(max.x, max.z),
            link: None,
        }
    }
    /// The tile of cached layer `layer`, rebuilt `rebuilds` times.
    pub(super) fn carved(layer: usize, rebuilds: u32, min: Vec3, max: Vec3) -> Self {
        Self {
            key: (layer as u64 + 1, u64::from(rebuilds)),
            min: Vec2::new(min.x, min.z),
            max: Vec2::new(max.x, max.z),
            link: None,
        }
    }
    /// Link `id` from `from` to `to`.
    pub(super) fn link(id: u32, from: Vec3, to: Vec3, both_ways: bool) -> Self {
        let from = Vec2::new(from.x, from.z);
        Self {
            key: (u64::MAX, u64::from(id)),
            min: from,
            max: from,
            link: Some((Vec2::new(to.x, to.z), both_ways)),
        }
    }
    /// How far `p` is from it across the ground (0 above or below it).
    pub(super) fn distance(&self, p: Vec3) -> f32 {
        let p = Vec2::new(p.x, p.z);
        p.distance(p.clamp(self.min, self.max))
    }
    /// Whether going from `from` to `to` through it could be shorter than
    /// `length`: a straight line there and on is the shortest it can be.
    pub(super) fn could_shorten(&self, from: Vec3, to: Vec3, length: f32) -> bool {
        if let Some((end, both_ways)) = self.link {
            let out = |p: Vec3| Vec2::new(p.x, p.z).distance(end);
            let there = self.distance(from) + out(to);
            let back = out(from) + self.distance(to);
            return there + 0.01 < length || (both_ways && back + 0.01 < length);
        }
        // A centimetre isn't worth a search, and covers the rounding.
        self.distance(from) + self.distance(to) + 0.01 < length
    }
}

/// Everything closed on one mesh at one time, in key order.
#[derive(Debug)]
pub(super) struct Layout {
    /// Which mesh: a new one shares nothing with the old.
    mesh: u64,
    areas: Vec<Area>,
    /// The links that can be taken, in key order.
    links: Vec<Area>,
}

/// The mesh's [`Layout`] now, and what opened since an earlier one.
pub(super) struct Changes {
    now: Arc<Layout>,
    /// The layout `opened` was worked out from: agents that planned together
    /// share it, so it is worked out once.
    since: Option<Arc<Layout>>,
    opened: Vec<Area>,
}

impl Changes {
    /// A new mesh with nothing closed.
    pub(super) fn new() -> Self {
        Self {
            now: Arc::new(Layout {
                mesh: NEXT_MESH.fetch_add(1, Ordering::Relaxed),
                areas: Vec::new(),
                links: Vec::new(),
            }),
            since: None,
            opened: Vec::new(),
        }
    }

    /// The layout now, for an agent to keep.
    pub(super) fn now(&self) -> &Arc<Layout> {
        &self.now
    }

    /// The world went back to when this was the layout.
    pub(super) fn go_back(&mut self, then: &Arc<Layout>) {
        self.now = then.clone();
        self.since = None;
    }

    /// Whether an agent's layout is the one there is now.
    pub(super) fn is_now(&self, seen: Option<&Arc<Layout>>) -> bool {
        seen.is_some_and(|seen| Arc::ptr_eq(seen, &self.now))
    }

    /// `areas` (in any order; sorted here) are closed now. Closing the same
    /// ones as before changes nothing.
    pub(super) fn set(&mut self, areas: &mut [Area]) {
        areas.sort_unstable_by_key(|a| a.key);
        if *areas != *self.now.areas {
            self.now = Arc::new(Layout {
                mesh: self.now.mesh,
                areas: areas.to_vec(),
                links: self.now.links.clone(),
            });
            self.since = None;
        }
    }

    /// `links` (in key order) can be taken now.
    pub(super) fn set_links(&mut self, links: Vec<Area>) {
        if links != self.now.links {
            self.now = Arc::new(Layout {
                mesh: self.now.mesh,
                areas: self.now.areas.clone(),
                links,
            });
            self.since = None;
        }
    }

    /// Every route may be another now: the ground costs something else.
    pub(super) fn all(&mut self) {
        self.now = Arc::new(Layout {
            mesh: NEXT_MESH.fetch_add(1, Ordering::Relaxed),
            areas: self.now.areas.clone(),
            links: self.now.links.clone(),
        });
        self.since = None;
    }

    /// The areas closed in `seen` that aren't now, and the links there are only
    /// now. `None`: `seen` is of
    /// another mesh.
    pub(super) fn opened_since(&mut self, seen: &Arc<Layout>) -> Option<&[Area]> {
        if seen.mesh != self.now.mesh {
            return None;
        }
        if !self.since.as_ref().is_some_and(|since| Arc::ptr_eq(since, seen)) {
            self.opened.clear();
            let mut now = self.now.areas.iter().peekable();
            for area in &seen.areas {
                while now.next_if(|n| n.key < area.key).is_some() {}
                if now.peek().is_none_or(|n| n.key != area.key) {
                    self.opened.push(*area);
                }
            }
            let links = self.now.links.iter().filter(|link| !seen.links.contains(link));
            self.opened.extend(links);
            self.since = Some(seen.clone());
        }
        Some(&self.opened)
    }
}

/// Whether every polygon of a corridor is still there and open.
pub(super) fn is_open(mesh: &detour::NavMesh, corridor: &[detour::PolyRef]) -> bool {
    corridor
        .iter()
        .all(|&poly| mesh.poly_flags(poly).is_ok_and(|flags| flags != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn areas(polygons: &[u64]) -> Vec<Area> {
        polygons
            .iter()
            .map(|&p| Area::polygon(p, Vec3::splat(p as f32), Vec3::splat(p as f32 + 1.0)))
            .collect()
    }

    fn opened(changes: &mut Changes, seen: &Arc<Layout>) -> Vec<u64> {
        changes.opened_since(seen).unwrap().iter().map(|a| a.key.1).collect()
    }

    #[test]
    fn what_opened_is_the_difference_whatever_happened_between() {
        let mut c = Changes::new();
        c.set(&mut areas(&[7, 2, 5]));
        let seen = c.now().clone();
        assert!(c.is_now(Some(&seen)) && opened(&mut c, &seen).is_empty());
        c.set(&mut areas(&[2, 5, 7]));
        assert!(c.is_now(Some(&seen)), "the same areas are the same layout");
        c.set(&mut areas(&[1, 5, 9]));
        assert_eq!(opened(&mut c, &seen), [2, 7]);
        // The long way round to the same place gives the same answer.
        c.set(&mut areas(&[]));
        assert_eq!(opened(&mut c, &seen), [2, 5, 7]);
        c.set(&mut areas(&[1, 5, 9]));
        assert_eq!(opened(&mut c, &seen), [2, 7]);
        assert!(Changes::new().opened_since(&seen).is_none(), "another mesh");
    }
}
