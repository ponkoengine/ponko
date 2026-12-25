//! The pieces between a camera and what it follows: a crown that hides the
//! hero is faded. They leave their instance batch meanwhile and are drawn as
//! [loose models](crate::three::collect::LooseModel), their shadows whole.

use super::*;
use crate::render::ModelFade;
use crate::three::collect::LooseModel;

/// Pieces less wide and high than this are never faded: grass, flowers.
const SMALL: f32 = 1.0;
/// How near the line of sight counts as in it.
const NEAR: f32 = 0.3;
/// The same for a piece that is faded already, or it would flicker there.
const STILL_NEAR: f32 = 0.6;
/// This far before what it wants to see the line ends: a tree it stands
/// beside or in front of hides nothing.
const SHORT: f32 = 0.7;
/// How long fading out and in takes, in seconds.
const TAKES: f32 = 0.2;

/// What a camera wants to see.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineOfSight {
    pub from: Vec3,
    pub to: Vec3,
    /// The share left of the pieces between.
    pub leaves: f32,
}

/// A piece on its way out or back.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fading {
    /// The share of it that is drawn.
    share: f32,
    /// Its number among all that ever faded.
    key: u32,
}

/// Whether the way from `from` to `to` comes nearer than `near` to what fills
/// the box between two corners, which is placed `at`. Trees are round, so
/// its corners are empty.
fn meets(from: Vec3, to: Vec3, near: f32, (at, low, high): (Mat4, Vec3, Vec3)) -> bool {
    let size = at.to_scale_rotation_translation().0.abs();
    let half = (high - low) * 0.5 + near / size.max(Vec3::splat(1e-6));
    let back = at.inverse();
    let local = |p: Vec3| (back.transform_point3(p) - (low + high) * 0.5) / half;
    let (a, b) = (local(from), local(to));
    let along = b - a;
    let nearest = (-a.dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (a + along * nearest).length_squared() <= 1.0
}

impl Live {
    /// The large pieces in the line of sight.
    fn between(&self, sight: LineOfSight) -> BTreeSet<ScatterId> {
        let looks = self.looks.as_deref().unwrap_or_default();
        // How far a piece of each item reaches at scale 1; 0 for small ones.
        let most = self.map.rules.scale.map(f32::abs);
        let most = most[0].max(most[1]);
        let reach: Vec<f32> = looks
            .iter()
            .map(|look| {
                let Some((low, high)) = look.around() else { return 0.0 };
                if (high - low).max_element() * most < SMALL {
                    return 0.0;
                }
                low.abs().max(high.abs()).length()
            })
            .collect();
        let widest = reach.iter().copied().fold(0.0, f32::max) * most;
        if widest == 0.0 {
            return BTreeSet::new();
        }
        let (from, to) = (sight.from - self.at, sight.to - self.at);
        let to = to + (from - to).clamp_length_max(SHORT);
        let flat = |p: Vec3| vec2(p.x, p.z);
        let far = widest + STILL_NEAR;
        let low = self.map.square_at(flat(from.min(to)) - far);
        let high = self.map.square_at(flat(from.max(to)) + far);
        let hides = |piece: &&Piece| {
            let reach = reach.get(piece.item).copied().unwrap_or_default() * piece.scale.abs();
            if reach == 0.0 {
                return false;
            }
            let near = if self.fading.contains_key(&piece.id) {
                STILL_NEAR
            } else {
                NEAR
            };
            let place = Mat4::from_scale_rotation_translation(Vec3::splat(piece.scale), piece.rotation, piece.position);
            let boxes = &looks[piece.item].boxes;
            boxes
                .iter()
                .any(|(at, low, high)| meets(from, to, near, (place * *at, *low, *high)))
        };
        self.within(low, high).filter(hides).map(|piece| piece.id).collect()
    }
}

/// Fades the pieces of `live` that are in the line of sight, and brings back
/// the others.
pub(super) fn follow(ctx: &mut Ctx, live: &mut Live, sight: Option<LineOfSight>, next: &mut u32) {
    let sight = sight.filter(|s| !live.hidden && s.from.is_finite() && s.to.is_finite() && s.leaves < 1.0);
    if sight.is_none() && live.fading.is_empty() {
        return;
    }
    if sight.is_some() && !live.pieces.is_empty() {
        need_looks(ctx, live);
    }
    let now = sight.map(|s| live.between(s)).unwrap_or_default();
    for id in &now {
        if !live.fading.contains_key(id) {
            *next = next.wrapping_add(1);
            live.fading.insert(*id, Fading { share: 1.0, key: *next });
            live.undrawn.insert(live.map.square_of(*id));
        }
    }
    let step = ctx.time.frame_dt().max(0.0) / TAKES;
    let leaves = sight.map_or(1.0, |s| s.leaves.max(0.0));
    let mut fading = std::mem::take(&mut live.fading);
    fading.retain(|id, piece| {
        let want = if now.contains(id) { leaves } else { 1.0 };
        piece.share += (want - piece.share).clamp(-step, step);
        // One that was taken away is gone at once.
        let stays = (piece.share < 1.0 || now.contains(id)) && !live.hidden && live.find(*id).is_some();
        if !stays {
            live.undrawn.insert(live.map.square_of(*id));
        }
        stays
    });
    live.fading = fading;
    for (id, fading) in &live.fading {
        let Some(piece) = live.find(*id) else { continue };
        let Some(look) = live.looks.as_ref().and_then(|looks| looks.get(piece.item)) else {
            continue;
        };
        let place = live.in_world(piece).matrix();
        for (k, part) in look.parts.iter().enumerate() {
            ctx.gfx.assets3d.loose.push(LooseModel {
                key: u64::from(fading.key) << 32 | k as u64,
                mesh: part.mesh,
                transform: place * part.local,
                color: part.tint,
                fade: ModelFade(fading.share),
                cast_shadows: live.map.rules.shadows,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_meets_what_fills_a_box_not_its_corners() {
        // Four wide, six high, on the ground, twice as large as its model.
        let tree = (
            Mat4::from_scale(Vec3::splat(2.0)),
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(1.0, 3.0, 1.0),
        );
        let past = |x: f32, y: f32| meets(Vec3::new(x, y, 9.0), Vec3::new(x, y, -9.0), 0.3, tree);
        assert!(past(0.0, 3.0), "through the middle");
        assert!(past(2.2, 3.0), "close by its side");
        assert!(!past(2.5, 3.0), "past it");
        assert!(!past(1.9, 0.2), "beside the trunk");
        let short = |to: f32| meets(Vec3::new(0.0, 3.0, 9.0), Vec3::new(0.0, 3.0, to), 0.3, tree);
        assert!(!short(3.0), "in front of it");
        assert!(short(1.0), "ends in it");
        let inside = Vec3::new(0.0, 3.0, 0.5);
        assert!(meets(inside, inside, 0.3, tree), "a camera in the crown");
    }
}
