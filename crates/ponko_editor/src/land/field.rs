//! The ground a brush goes over: a terrain, and those that lie beside it on
//! the same grid. A stroke crosses from one to the next as if they were one,
//! and the points on an edge that two have in common stay the same in both.

use std::path::PathBuf;

use glam::{DVec2, IVec2, Vec3, dvec2, ivec2, vec3};
use ponko::terrain::{GridRect, TerrainMap};

use super::store;
use crate::document::{Document, Id};
use crate::ids::Ids;
use crate::stage::Stage;
use crate::tools::gizmo::Ray;
use crate::transform;

/// A terrain that an entity shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub id: Id,
    pub name: String,
    pub file: PathBuf,
    /// Where its corner is.
    pub corner: Vec3,
    pub size: f32,
    /// How many points it has along a side, of heights and of weights.
    pub points: usize,
    pub side: usize,
    /// How far apart the heights are.
    pub spacing: f32,
    /// Where its first point is on the grid of the field.
    pub first: IVec2,
}

/// Where a ray meets the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Met {
    pub at: Vec3,
    pub tile: Id,
    along: f32,
}

/// A part of the grid, from its first point up to but without its last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub min: IVec2,
    pub max: IVec2,
}

impl Area {
    pub fn is_empty(self) -> bool {
        self.min.cmpge(self.max).any()
    }

    pub fn size(self) -> IVec2 {
        (self.max - self.min).max(IVec2::ZERO)
    }

    pub fn grown(self, by: i32) -> Self {
        Self {
            min: self.min - by,
            max: self.max + by,
        }
    }

    pub fn within(self, other: Self) -> Self {
        Self {
            min: self.min.max(other.min),
            max: self.max.min(other.max),
        }
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

impl Tile {
    /// The terrain that entity `id` shows, if its file reads.
    pub fn of(doc: &Document, stage: &Stage, id: Id) -> Option<Self> {
        let entity = doc.entity(id)?;
        let name = entity.get("TerrainFile")?.get("path")?.as_str()?;
        let file = stage.file_of(name)?;
        let corner = entity.get("Transform3D").map(transform::read_3d)?.position;
        let sizes = |map: &TerrainMap| (map.size(), map.points(), map.weight_side(), map.spacing());
        let (size, points, side, spacing) = store::with(&file, sizes).ok()?;
        Some(Self {
            id,
            name: name.to_string(),
            file,
            corner,
            size,
            points,
            side,
            spacing,
            first: IVec2::ZERO,
        })
    }

    /// The grid points of the field it has.
    pub fn area(&self) -> Area {
        Area {
            min: self.first,
            max: self.first + self.points as i32,
        }
    }

    /// The part of its own grid that `area` covers.
    pub fn own(&self, area: Area) -> GridRect {
        let area = area.within(self.area());
        if area.is_empty() {
            return GridRect::default();
        }
        let (min, max) = ((area.min - self.first).as_uvec2(), (area.max - self.first).as_uvec2());
        GridRect::new(min.x as usize, min.y as usize, max.x as usize, max.y as usize)
    }

    /// Where the ray meets it, in lengths of the ray's direction.
    fn meets(&self, ray: &Ray) -> Option<f32> {
        let from = ray.from - self.corner;
        store::with(&self.file, |map| map.cast_ray_over_holes(from, ray.dir, f32::MAX))
            .ok()
            .flatten()
    }
}

/// All terrains of a level.
pub fn tiles(doc: &Document, stage: &Stage, locked: &Ids) -> Vec<Tile> {
    let terrain = |&&id: &&Id| doc.component(id, "TerrainFile").is_some() && !locked.contains(&id);
    let ids = doc.ids().iter().filter(terrain);
    ids.filter_map(|&id| Tile::of(doc, stage, id)).collect()
}

/// The first of `tiles` that the ray meets, and where.
pub fn met(tiles: &[Tile], ray: &Ray) -> Option<Met> {
    let hits = tiles.iter().filter_map(|tile| Some((tile.meets(ray)?, tile.id)));
    let (along, tile) = hits.min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(Met {
        at: ray.at(along),
        tile,
        along,
    })
}

/// A terrain with its neighbours.
#[derive(Debug, Clone)]
pub struct Field {
    /// The first is the one the others were looked for around.
    pub tiles: Vec<Tile>,
    /// Where the first point of the grid is.
    pub origin: Vec3,
    pub spacing: f32,
}

impl Field {
    /// Tile `main` with those of `tiles` that go on with its grid.
    pub fn around(tiles: &[Tile], main: Id) -> Option<Self> {
        let main = tiles.iter().find(|tile| tile.id == main)?.clone();
        let (origin, spacing) = (main.corner, main.spacing);
        let beside = |tile: &Tile| {
            let by = tile.corner - origin;
            let first = (by / spacing).round();
            // A hair's breadth off is still on the grid.
            let on = (by - first * spacing).with_y(by.y).abs().max_element() < spacing * 0.01;
            let same = (tile.spacing / spacing - 1.0).abs() < 1e-4;
            (on && same && tile.id != main.id && tile.file != main.file).then(|| Tile {
                first: ivec2(first.x as i32, first.z as i32),
                ..tile.clone()
            })
        };
        let others: Vec<Tile> = tiles.iter().filter_map(beside).collect();
        Some(Self {
            tiles: std::iter::once(main).chain(others).collect(),
            origin,
            spacing,
        })
    }

    /// A place in the world on the grid, between points.
    pub fn grid(&self, at: Vec3) -> DVec2 {
        let by = (at - self.origin).as_dvec3() / f64::from(self.spacing);
        dvec2(by.x, by.z)
    }

    /// Where a grid point is in the world, on the level of the field.
    pub fn world(&self, at: DVec2) -> Vec3 {
        let by = at * f64::from(self.spacing);
        self.origin + vec3(by.x as f32, 0.0, by.y as f32)
    }

    /// How high the ground is at a place of the world, in the world.
    pub fn height(&self, at: Vec3) -> Option<f32> {
        self.tiles.iter().find_map(|tile| {
            let by = at - tile.corner;
            // Over a hole too: the ring goes on there.
            let height = store::with(&tile.file, |map| map.closed_height_at(by.x, by.z));
            Some(height.ok()?? + tile.corner.y)
        })
    }

    /// The grid points within `radius` metres of `at`.
    pub fn round(&self, at: DVec2, radius: f32) -> Area {
        let cells = f64::from(radius / self.spacing);
        Area {
            min: (at - cells).floor().as_ivec2(),
            max: (at + cells).ceil().as_ivec2() + 1,
        }
    }
}
