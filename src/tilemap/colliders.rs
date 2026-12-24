//! Collision from tiles: solid cells merged into few rectangles.

use glam::{IVec2, Vec2};

use super::{TileMap, TileShape};
use crate::camera::Rect;

/// Covers the cells `solid(x, y)` picks in a `width` × `height` grid with
/// few rectangles, `[x, y, width, height]` in cells: each grows right as
/// far as it can, then down while the whole row below is solid. A room's
/// walls become four rectangles, a solid block one.
pub(crate) fn merge_cells(width: u32, height: u32, solid: impl Fn(u32, u32) -> bool) -> Vec<[u32; 4]> {
    merge(width, height, u32::MAX, solid)
}

/// Covers the cells `ledge(x, y)` picks with one rectangle for each run of
/// them in a row: one-way tiles above each other are a ledge each.
pub(crate) fn merge_rows(width: u32, height: u32, ledge: impl Fn(u32, u32) -> bool) -> Vec<[u32; 4]> {
    merge(width, height, 1, ledge)
}

fn merge(width: u32, height: u32, tallest: u32, solid: impl Fn(u32, u32) -> bool) -> Vec<[u32; 4]> {
    let (w, h) = (width as usize, height as usize);
    let mut taken = vec![false; w * h];
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if taken[y * w + x] || !solid(x as u32, y as u32) {
                continue;
            }
            let free = |cx: usize, cy: usize| !taken[cy * w + cx] && solid(cx as u32, cy as u32);
            let mut rw = 1;
            while x + rw < w && free(x + rw, y) {
                rw += 1;
            }
            let mut rh = 1;
            while rh < tallest as usize && y + rh < h && (x..x + rw).all(|cx| free(cx, y + rh)) {
                rh += 1;
            }
            for cy in y..y + rh {
                taken[cy * w + x..cy * w + x + rw].fill(true);
            }
            out.push([x as u32, y as u32, rw as u32, rh as u32]);
        }
    }
    out
}

/// Areas of cells that `solid` picks on a map of `shape`, as [`merge_cells`]
/// has them, or [`merge_rows`] with `rows`. Only cells side by side in
/// straight lines can be one: staggered and hexagonal ones stay alone.
pub(crate) fn merge_shaped(
    shape: TileShape,
    [w, h]: [u32; 2],
    rows: bool,
    solid: impl Fn(u32, u32) -> bool,
) -> Vec<[u32; 4]> {
    match shape {
        TileShape::Square | TileShape::Isometric if rows => merge_rows(w, h, solid),
        TileShape::Square | TileShape::Isometric => merge_cells(w, h, solid),
        _ => {
            let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
            all.filter(|(x, y)| solid(*x, *y)).map(|(x, y)| [x, y, 1, 1]).collect()
        }
    }
}

/// Cells of a map that are solid together, from the map's corner.
#[derive(Clone, Debug)]
pub(crate) struct Area {
    /// The box around them.
    pub rect: Rect,
    /// Their corners, if they aren't that box.
    pub corners: Vec<Vec2>,
}

impl Area {
    /// The cells `[x, y, width, height]` that [`merge_shaped`] gave.
    pub fn new(shape: TileShape, [x, y, w, h]: [u32; 4], size: Vec2) -> Self {
        if shape.is_square() {
            return Self {
                rect: cell_rect([x, y, w, h], size),
                corners: Vec::new(),
            };
        }
        let corners: Vec<Vec2> = if shape == TileShape::Isometric {
            // Where the lines between cells meet: the top corners of cells.
            let at = |x: u32, y: u32| shape.corner(IVec2::new(x as i32, y as i32), size) + Vec2::new(size.x * 0.5, 0.0);
            vec![at(x, y), at(x + w, y), at(x + w, y + h), at(x, y + h)]
        } else {
            let corner = shape.corner(IVec2::new(x as i32, y as i32), size);
            shape.outline(size).map(|at| corner + at).collect()
        };
        let min = corners.iter().fold(Vec2::MAX, |a, b| a.min(*b));
        let max = corners.iter().fold(Vec2::MIN, |a, b| a.max(*b));
        Self {
            rect: Rect { min, max },
            corners,
        }
    }

    /// The same `by` further on.
    pub fn moved(mut self, by: Vec2) -> Self {
        self.rect.min += by;
        self.rect.max += by;
        self.corners.iter_mut().for_each(|corner| *corner += by);
        self
    }

    /// A fixed body covering it, relative to `position`.
    #[cfg(feature = "physics")]
    pub fn body(
        &self,
        position: Vec2,
    ) -> (
        crate::d2::Transform,
        crate::physics::RigidBody,
        crate::physics::Collider,
    ) {
        let (transform, body, rect) = rect_body(position, self.rect);
        if self.corners.is_empty() {
            return (transform, body, rect);
        }
        let middle = self.rect.center();
        let corners: Vec<Vec2> = self.corners.iter().map(|corner| *corner - middle).collect();
        (transform, body, crate::physics::Collider::polygon(&corners))
    }
}

impl TileMap {
    /// Rectangles covering every tile `solid` picks (by tile value), merged
    /// into as few as practical, relative to the map's top-left corner in
    /// world units. For your own collision, or for physics with
    #[cfg_attr(feature = "physics", doc = " [`colliders`](Self::colliders).")]
    #[cfg_attr(not(feature = "physics"), doc = " `colliders`.")]
    ///
    /// On isometric and hexagonal maps they are the boxes around the cells;
    /// the colliders have the cells' own shape.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(map: &ponko::tilemap::TileMap) {
    /// const WALL: u16 = 3;
    /// for r in map.solid_rects(|tile| tile == WALL) {
    ///     println!("wall from {} to {}", r.min, r.max);
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn solid_rects(&self, solid: impl Fn(u16) -> bool) -> Vec<Rect> {
        self.areas(solid, false).into_iter().map(|area| area.rect).collect()
    }

    /// The areas of the tiles `picked` picks, or those of each row of them.
    fn areas(&self, picked: impl Fn(u16) -> bool, rows: bool) -> Vec<Area> {
        let w = self.size.x;
        let cells = merge_shaped(self.shape, self.size.into(), rows, |x, y| {
            let t = self.tiles[(y * w + x) as usize];
            t != TileMap::EMPTY && picked(t)
        });
        let area = |cells| Area::new(self.shape, cells, self.tile_size);
        cells.into_iter().map(area).collect()
    }

    /// Fixed physics bodies for the tiles `solid` picks, merged into few
    /// rectangles ([`solid_rects`](Self::solid_rects)), for a map whose
    /// entity is at `position`; polygons on isometric and hexagonal maps.
    /// Spawn them; despawn them to take the
    /// collision away. Feature `physics`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, map: &ponko::tilemap::TileMap) {
    /// const WALL: u16 = 3;
    /// ctx.world.spawn_batch(map.colliders(Vec2::ZERO, |tile| tile == WALL));
    /// # }
    /// ```
    #[cfg(feature = "physics")]
    #[must_use]
    pub fn colliders(
        &self,
        position: Vec2,
        solid: impl Fn(u16) -> bool,
    ) -> Vec<(
        crate::d2::Transform,
        crate::physics::RigidBody,
        crate::physics::Collider,
    )> {
        self.areas(solid, false)
            .iter()
            .map(|area| area.body(position))
            .collect()
    }

    /// Like [`colliders`](Self::colliders), for the tiles `ledge` picks to
    /// jump up through and stand on
    /// ([`Collider::one_way`](crate::physics::Collider::one_way)): one body
    /// for each run of them in a row. Feature `physics`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, map: &ponko::tilemap::TileMap) {
    /// const PLANK: u16 = 5;
    /// ctx.world.spawn_batch(map.one_way_colliders(Vec2::ZERO, |tile| tile == PLANK));
    /// # }
    /// ```
    #[cfg(feature = "physics")]
    #[must_use]
    pub fn one_way_colliders(
        &self,
        position: Vec2,
        ledge: impl Fn(u16) -> bool,
    ) -> Vec<(
        crate::d2::Transform,
        crate::physics::RigidBody,
        crate::physics::Collider,
    )> {
        self.areas(ledge, true)
            .iter()
            .map(|area| {
                let (transform, body, collider) = area.body(position);
                (transform, body, collider.one_way(Vec2::NEG_Y))
            })
            .collect()
    }
}

/// The cells `[x, y, width, height]` as a rectangle, for cells of `size`.
fn cell_rect([x, y, w, h]: [u32; 4], size: Vec2) -> Rect {
    Rect {
        min: Vec2::new(x as f32, y as f32) * size,
        max: Vec2::new((x + w) as f32, (y + h) as f32) * size,
    }
}

/// A fixed body covering `r` (relative to `position`).
#[cfg(feature = "physics")]
pub(crate) fn rect_body(
    position: Vec2,
    r: Rect,
) -> (
    crate::d2::Transform,
    crate::physics::RigidBody,
    crate::physics::Collider,
) {
    (
        crate::d2::Transform::at(position + (r.min + r.max) * 0.5),
        crate::physics::RigidBody::fixed(),
        crate::physics::Collider::rect(r.max - r.min),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: &[&str]) -> (u32, u32, impl Fn(u32, u32) -> bool) {
        let cells: Vec<Vec<bool>> = rows.iter().map(|r| r.bytes().map(|b| b == b'#').collect()).collect();
        (rows[0].len() as u32, rows.len() as u32, move |x: u32, y: u32| {
            cells[y as usize][x as usize]
        })
    }

    #[test]
    fn a_room_becomes_four_rectangles_and_covers_every_solid_cell_once() {
        let (w, h, solid) = grid(&["########", "#......#", "#......#", "########"]);
        let rects = merge_cells(w, h, &solid);
        assert_eq!(rects.len(), 4, "{rects:?}");
        let mut covered = vec![0; (w * h) as usize];
        for [x, y, rw, rh] in rects {
            for cy in y..y + rh {
                for cx in x..x + rw {
                    covered[(cy * w + cx) as usize] += 1;
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                assert_eq!(covered[(y * w + x) as usize], u32::from(solid(x, y)), "cell {x},{y}");
            }
        }
    }

    #[test]
    fn a_solid_block_is_one_rectangle_and_nothing_solid_is_none() {
        let (w, h, solid) = grid(&["###", "###"]);
        assert_eq!(merge_cells(w, h, solid), vec![[0, 0, 3, 2]]);
        let (w, h, solid) = grid(&["...", "..."]);
        assert!(merge_cells(w, h, solid).is_empty());
    }

    #[test]
    fn each_row_of_ledges_is_its_own_rectangle() {
        let (w, h, ledge) = grid(&["##.#", "##.."]);
        assert_eq!(merge_rows(w, h, ledge), vec![[0, 0, 2, 1], [3, 0, 1, 1], [0, 1, 2, 1]]);
    }
}
