//! The ground under roads: cut into hills, filled up over hollows. It is
//! worked out from the network wherever it is asked for, so there is nothing
//! to save and nothing to undo.

use std::sync::{Arc, PoisonError, RwLock};

use glam::Vec2;

use super::network::{REACH, RoadNetwork, RoadPiece, around, flat};
use crate::camera::Rect;
use crate::terrain::TerrainRegion;

impl RoadNetwork {
    /// The height of the ground at a place (x and z) with the roads in it,
    /// from its height without them: flat under a road, and beside it a bank
    /// as steep as its kind says, up or down to where the ground is its own
    /// again. Under a bridge the ground is its own, except where it would
    /// come through the deck.
    ///
    /// Use it wherever the game asks for the ground: under houses, for the
    /// camera, for the terrain. For a terrain that builds on worker threads
    /// there is [`RoadEarth`].
    #[must_use]
    pub fn shape(&self, at: Vec2, ground: f32) -> f32 {
        // The lowest and the highest the ground may be, each with how near
        // the road is that says so.
        let (mut low, mut high) = ((f32::MIN, 0.0f32), (f32::MAX, 0.0f32));
        let mut under = f32::MAX;
        self.each_near(at, |road, y, far, bridge| {
            let kind = &self.kinds[road];
            if !kind.earthworks {
                return;
            }
            let y = y - kind.raised;
            let out = far - kind.half() - kind.verge;
            if out <= 0.0 {
                under = under.min(y);
            }
            if bridge {
                return;
            }
            let out = out.max(0.0);
            let room = REACH - kind.half() - kind.verge - 1.0;
            if out >= room {
                return;
            }
            // Steeper and steeper, so that the road's hold ends smoothly.
            let part = out / room;
            let rise = kind.bank * out / (1.0 - part * part);
            let near = 1.0 / (out + 0.1);
            if y - rise > low.0 {
                low = (y - rise, near);
            }
            if y + rise < high.0 {
                high = (y + rise, near);
            }
        });
        let height = if low.0 <= high.0 {
            ground.clamp(low.0, high.0)
        } else {
            // Two roads want different things here: the nearer one more so.
            (low.0 * low.1 + high.0 * high.1) / (low.1 + high.1)
        };
        height.min(under)
    }

    /// How far a place (x and z) is from the edge of the nearest road,
    /// bridges left out: 0 on it, infinite more than some 40 units away.
    /// To keep trees off it, and to paint the ground beside it.
    #[must_use]
    pub fn beside(&self, at: Vec2) -> f32 {
        let mut best = f32::INFINITY;
        self.each_near(at, |kind, _, far, bridge| {
            if !bridge {
                best = best.min((far - self.kinds[kind].half()).max(0.0));
            }
        });
        best
    }

    /// [`shape`](Self::shape) for a whole region of a
    /// [`LargeTerrain`](crate::terrain::LargeTerrain), whose heights without
    /// roads are in `heights` already.
    pub fn shape_region(&self, region: &TerrainRegion, heights: &mut [f32]) {
        let n = region.count();
        for (k, height) in heights.iter_mut().enumerate() {
            *height = self.shape(region.point(k % n, k / n), *height);
        }
    }

    /// Each piece near a place, on the ground and as a bridge apart: its
    /// kind, how high it lies there, how far away it is, whether that is the
    /// bridge.
    fn each_near(&self, at: Vec2, mut each: impl FnMut(usize, f32, f32, bool)) {
        for (id, from, end) in self.cells_near(at) {
            let piece = &self.pieces[id];
            let mut nearest = [(REACH * REACH, None); 2];
            for i in *from as usize..*end as usize {
                let (a, b) = (piece.points[i], piece.points[i + 1]);
                let line = flat(b) - flat(a);
                let part = ((at - flat(a)).dot(line) / line.length_squared().max(1e-6)).clamp(0.0, 1.0);
                let d = at.distance_squared(flat(a) + line * part);
                let best = &mut nearest[usize::from(piece.bridge[i])];
                if d < best.0 {
                    *best = (d, Some(a.y + (b.y - a.y) * part));
                }
            }
            for (bridge, (far, height)) in [false, true].into_iter().zip(nearest) {
                if let Some(height) = height {
                    each(piece.kind.min(self.kinds.len() - 1), height, far.sqrt(), bridge);
                }
            }
        }
    }
}

/// The roads as the terrain sees them: a copy that its worker threads read
/// while the game goes on. Clones share it.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::roads::{RoadEarth, RoadKind, RoadNetwork};
/// use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
///
/// fn hills(at: Vec2) -> f32 { at.x * 0.02 }
///
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let roads = RoadNetwork::new(RoadKind::country());
///     let earth = RoadEarth::default();
///     let own = earth.clone();
///     let grass = ctx.gfx.default_material();
///     let desc = LargeTerrainDesc::new(Vec2::splat(-512.0), 1024.0, 4);
///     let mut terrain = LargeTerrain::new(desc, grass, move |region: &TerrainRegion, out: &mut [f32]| {
///         let n = region.count();
///         for (k, h) in out.iter_mut().enumerate() {
///             *h = hills(region.point(k % n, k / n));
///         }
///         own.shape_region(region, out);
///     });
///     // In every frame: does nothing while the roads are the same.
///     for area in earth.follow(&roads) {
///         terrain.refresh_region(ctx, area.min, area.max);
///     }
///     terrain.update(ctx);
/// });
/// ```
#[derive(Clone, Debug, Default)]
pub struct RoadEarth(Arc<RwLock<Arc<RoadNetwork>>>);

impl RoadEarth {
    /// Takes over the roads as they are now, and gives the parts of the
    /// ground (x and z) that have changed since the last time. It finds them
    /// by itself, so undo, a load and a rollback need nothing more.
    #[must_use = "refresh the terrain in these areas"]
    pub fn follow(&self, roads: &RoadNetwork) -> Vec<Rect> {
        let old = self.roads();
        if old.fingerprint() == roads.fingerprint() {
            return Vec::new();
        }
        // What is still there is the very same piece, not only an equal one,
        // unless it was loaded.
        let mut areas: Vec<Rect> = Vec::new();
        let same =
            |a: &Arc<RoadPiece>, b: Option<&Arc<RoadPiece>>| b.is_some_and(|b| Arc::ptr_eq(a, b) || a.hash == b.hash);
        for (these, others) in [(&old.pieces, &roads.pieces), (&roads.pieces, &old.pieces)] {
            // Both go up in the order of the ids.
            let mut others = others.iter().peekable();
            for (id, piece) in these {
                while others.next_if(|(other, _)| *other < id).is_some() {}
                let other = others.next_if(|(other, _)| *other == id).map(|(_, p)| p);
                if !same(piece, other) {
                    areas.push(around(piece));
                }
            }
        }
        let both = |a: Rect, b: Rect| Rect {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        };
        // Everything, after a load.
        if areas.len() > 64 {
            areas = areas.into_iter().reduce(both).into_iter().collect();
        }
        // One area for what lies together, as most changes do.
        let mut i = 0;
        while i < areas.len() {
            let mut k = i + 1;
            while k < areas.len() {
                let (a, b) = (areas[i], areas[k]);
                if a.min.cmple(b.max).all() && b.min.cmple(a.max).all() {
                    areas[i] = both(a, b);
                    areas.swap_remove(k);
                    k = i + 1;
                } else {
                    k += 1;
                }
            }
            i += 1;
        }
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(roads.clone());
        areas
    }

    /// The roads as they were when it last followed them.
    #[must_use]
    pub fn roads(&self) -> Arc<RoadNetwork> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// [`RoadNetwork::shape_region`] of these roads: for the function that
    /// gives a [`LargeTerrain`](crate::terrain::LargeTerrain) its heights.
    pub fn shape_region(&self, region: &TerrainRegion, heights: &mut [f32]) {
        self.roads().shape_region(region, heights);
    }
}
