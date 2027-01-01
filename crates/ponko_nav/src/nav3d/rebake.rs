//! What a bake reads, and baking a part of a mesh again.

use super::carve::{LayerTile, TileGrid};
use super::*;

/// The sources as the backend takes them, measured from the mesh's own zero.
pub(super) struct Level {
    pub(super) verts: Vec<f32>,
    tris: Vec<i32>,
    areas: Vec<u8>,
    zones: Vec<Zone>,
    pub(super) origin: Vec3,
}

struct Zone {
    outline: Vec<f32>,
    bottom: f32,
    top: f32,
    area: u8,
}

impl Level {
    /// The triangles and zones of `sources` less `origin`, or (`None`) the
    /// middle of them (see [`NavState::origin`]).
    pub(super) fn gather(
        sources: &[NavSource],
        s: &NavBakeSettings,
        origin: Option<Vec3>,
    ) -> Result<Self, NavBakeError> {
        let mut verts = Vec::new();
        let mut tris = Vec::new();
        let mut areas = Vec::new();
        for source in sources {
            areas.resize(areas.len() + source.triangles.len(), source.area.code());
            for triangle in &source.triangles {
                for p in triangle {
                    if !p.is_finite() {
                        return Err(error("nonfinite source triangle"));
                    }
                    tris.push(i32::try_from(verts.len() / 3).map_err(error)?);
                    verts.extend(p.to_array());
                }
            }
        }
        for (source, triangle) in solid::ceilings(sources, s) {
            areas.push(sources[source].area.code());
            for p in triangle {
                tris.push(i32::try_from(verts.len() / 3).map_err(error)?);
                verts.extend(p.to_array());
            }
        }
        if tris.is_empty() {
            return Err(error("no source triangles"));
        }
        // Baked from the middle of the sources, so far from zero the
        // mesh's numbers stay small (a whole grid step less is exact).
        let origin = origin.unwrap_or_else(|| bake_origin(&verts));
        if origin != Vec3::ZERO {
            for p in verts.as_chunks_mut::<3>().0 {
                *p = (Vec3::from_array(*p) - origin).to_array();
            }
        }
        let zones = sources.iter().flat_map(|source| &source.zones).map(|zone| {
            let corner = |p: &Vec2| [p.x - origin.x, 0.0, p.y - origin.z];
            Zone {
                outline: zone.points.iter().flat_map(corner).collect(),
                // The heights of a floor are rounded to cells.
                bottom: zone.bottom - origin.y - s.cell_height,
                top: zone.top - origin.y + s.cell_height,
                area: zone.area.code(),
            }
        });
        Ok(Self {
            zones: zones.collect(),
            verts,
            tris,
            areas,
            origin,
        })
    }

    /// How far down and up it goes, if the backend can take that.
    pub(super) fn heights(&self, bottom: Option<f32>, s: &NavBakeSettings) -> Result<(f32, f32), NavBakeError> {
        let ys = self.verts.iter().skip(1).step_by(3);
        let (low, high) = ys.fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &y| (a.min(y), b.max(y)));
        // Whole cells below where the mesh began, so that new tiles have the
        // heights of the old.
        let low = bottom.map_or_else(
            || low - self.below(low, s.cell_height),
            |b| b - ((b - low) / s.cell_height).ceil().max(0.0) * s.cell_height,
        );
        if (high - low) / s.cell_height > MAX_HEIGHT_CELLS {
            return Err(error(format!(
                "the level is {} high, more than {MAX_HEIGHT_CELLS} cells of NavBakeSettings::cell_height (now {}): raise it",
                high - low,
                s.cell_height
            )));
        }
        Ok((low, high.max(low)))
    }

    /// How far below `low` cells of `height` have to begin so that the level's
    /// largest flat floor is where one ends, and with it every floor that is
    /// whole cells away. Ground counts as high as the cell it is in, and a
    /// floor right between two is in the upper one: so a little less.
    fn below(&self, low: f32, height: f32) -> f32 {
        const LESS: f64 = 0.02;
        const PARTS: usize = 64;
        let corner = |i: i32| Vec3::from_slice(&self.verts[i as usize * 3..][..3]);
        // How much floor there is at each part of a cell, and the largest piece.
        let mut floors = [(0.0f64, 0.0f64, 0.0f64); PARTS];
        for t in self.tris.as_chunks::<3>().0 {
            let [a, b, c] = t.map(corner);
            let size = f64::from((b - a).cross(c - a).y);
            if size <= 0.0 || (a.y - b.y).abs().max((a.y - c.y).abs()) > 1e-4 {
                continue;
            }
            let part = ((f64::from(a.y) - f64::from(low)) / f64::from(height)).rem_euclid(1.0);
            // What is a hair under a cell's end counts as its end.
            let place = (part * PARTS as f64).round() as usize % PARTS;
            let floor = &mut floors[place];
            floor.0 += size;
            if size > floor.1 {
                (floor.1, floor.2) = (size, part);
            }
        }
        let most = floors
            .iter()
            .fold((0.0, 0.0, 0.0), |a, b| if b.0 > a.0 { *b } else { a });
        if most.0 == 0.0 {
            return 0.0;
        }
        ((1.0 - LESS - most.2).rem_euclid(1.0) * f64::from(height)) as f32
    }

    pub(super) fn volumes(&self) -> Vec<bake::AreaVolume<'_>> {
        let volumes = self.zones.iter().map(|zone| {
            let mut out = bake::AreaVolume::default();
            out.verts = &zone.outline;
            (out.hmin, out.hmax, out.area) = (zone.bottom, zone.top, zone.area);
            out
        });
        volumes.collect()
    }

    pub(super) fn input<'a>(&'a self, volumes: &'a [bake::AreaVolume<'a>]) -> bake::Input<'a> {
        let mut input = bake::Input::new(&self.verts, &self.tris);
        input.areas = Some(&self.areas);
        input.volumes = volumes;
        input
    }

    /// Leaves only the triangles that reach the box `min` to `max` across the
    /// ground, in their order.
    fn keep(&mut self, min: Vec2, max: Vec2) {
        let mut tris = Vec::new();
        let mut areas = Vec::new();
        for (t, area) in self.tris.as_chunks::<3>().0.iter().zip(&self.areas) {
            let corners = t.map(|i| Vec2::new(self.verts[i as usize * 3], self.verts[i as usize * 3 + 2]));
            let lo = corners[0].min(corners[1]).min(corners[2]);
            let hi = corners[0].max(corners[1]).max(corners[2]);
            if lo.cmple(max).all() && hi.cmpge(min).all() {
                tris.extend_from_slice(t);
                areas.push(*area);
            }
        }
        (self.tris, self.areas) = (tris, areas);
    }

    /// The bounds across the ground of what of it lies in the box `min` to
    /// `max`, if anything does.
    fn within(&self, min: Vec2, max: Vec2) -> Option<(Vec2, Vec2)> {
        let mut all: Option<(Vec2, Vec2)> = None;
        for t in self.verts.as_chunks::<9>().0 {
            let corners = [0, 3, 6].map(|i| Vec2::new(t[i], t[i + 2]));
            let lo = corners[0].min(corners[1]).min(corners[2]).max(min);
            let hi = corners[0].max(corners[1]).max(corners[2]).min(max);
            if lo.cmple(hi).all() {
                all = Some(all.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
        }
        all
    }
}

/// The backend's settings for tiles of `grid`.
pub(super) fn config(s: &NavBakeSettings, grid: &TileGrid) -> bake::BakeConfig {
    let mut config = bake::BakeConfig::default();
    config.spare_links_per_tile = link::LINKS_PER_TILE;
    config.recast.cs = s.cell_size;
    config.recast.ch = s.cell_height;
    config.recast.walkable_height = (s.agent_height / s.cell_height).ceil() as i32;
    config.recast.walkable_radius = (s.agent_radius / s.cell_size).ceil() as i32;
    config.recast.walkable_climb = step_cells(s);
    config.recast.walkable_slope_angle = s.max_slope.to_degrees();
    config.recast.min_region_area = 0;
    config.recast.merge_region_area = 0;
    config.recast.detail_sample_dist = s.cell_size * 6.0;
    config.recast.detail_sample_max_error = s.cell_height;
    config.walkable_height = s.agent_height;
    config.walkable_radius = s.agent_radius;
    config.walkable_climb = s.step_height;
    config.strict_triangulation = true;
    config.recast.tile_size = grid.tile_size as i32;
    config.tile_limits.max_bytes = TILE_WORKING_BYTES;
    config.tile_limits.max_work = TILE_WORK;
    config.tile_limits.max_tile_bytes = grid.max_tile_bytes();
    // The backend charges every tile's byte cap up front, so the total grows
    // with the tile count instead of capping the level size.
    let tiles = grid.count().saturating_mul(config.tile_limits.max_tile_bytes);
    let workers = rayon::current_num_threads().saturating_mul(TILE_WORKING_BYTES);
    config.max_total_bytes = SETUP_BYTES.saturating_add(tiles).saturating_add(workers);
    config
}

impl NavMesh3D {
    /// Bakes a part of the level again: a wall fell, a house was built. Only
    /// the tiles that the box of whole `size` around `center` touches are baked
    /// (6.4 m squares at the default settings, from the bottom of the level to
    /// its top), and agents walk on. Returns how many. For something that
    /// moved, take a box around where it was and where it is.
    ///
    /// `sources` is the whole level as it is now, not just the new part. The
    /// settings, the costs and the obstacles stay.
    ///
    /// ```
    /// use ponko::nav::{NavBakeSettings, NavSource};
    /// use ponko::prelude::*;
    /// use ponko::render::MeshData;
    /// let floor = NavSource::from_mesh(&MeshData::plane(40.0), d3::Transform::default());
    /// let wall = |z| NavSource::from_mesh(&MeshData::cube(8.0), d3::Transform::at(vec3(0.0, 2.0, z)));
    /// let (left, right) = (wall(-4.0), wall(4.0));
    /// let level = [floor.clone(), left.clone(), right];
    /// let mut nav = d3::NavMesh::bake(&level, NavBakeSettings::default()).unwrap();
    /// let there = |nav: &d3::NavMesh| nav.find_path(vec3(-6.0, 0.0, 4.0), vec3(6.0, 0.0, 4.0)).unwrap();
    /// assert!(there(&nav).len() > 2);
    /// // The right one falls.
    /// let tiles = nav.rebake(&[floor, left], vec3(0.0, 2.0, 4.0), Vec3::splat(8.0)).unwrap();
    /// assert!(there(&nav).len() == 2 && tiles <= 9);
    /// ```
    ///
    /// # Errors
    ///
    /// A [`NavBakeError`] as from [`bake`](Self::bake), or when the changed
    /// part reaches past the ground the mesh was baked for: bake the whole
    /// level then. The mesh stays as it was.
    pub fn rebake(&mut self, sources: &[NavSource], center: Vec3, size: Vec3) -> Result<usize, NavBakeError> {
        let state = self.state.as_mut().ok_or_else(|| error("the navmesh is in use"))?;
        let half = size.abs() / 2.0;
        if !center.is_finite() || !half.is_finite() {
            return Err(error("the box to bake again isn't finite"));
        }
        let tiles = state.rebake(sources, center - half, center + half)?;
        state.input_hash = Self::hash_inputs(sources, &state.settings);
        Ok(tiles)
    }
}

impl NavState {
    fn rebake(&mut self, sources: &[NavSource], min: Vec3, max: Vec3) -> Result<usize, NavBakeError> {
        let s = self.settings;
        let mut level = Level::gather(sources, &s, Some(-self.offset))?;
        let grid = TileGrid::of(self.mesh.params(), self.grid, &s);
        let ground = |p: Vec3| Vec2::new(p.x, p.z);
        let (min, max) = (ground(min + self.offset), ground(max + self.offset));
        let (start, end) = grid.bounds();
        if let Some((lo, hi)) = level.within(min, max)
            && (lo.cmplt(start - s.cell_size).any() || hi.cmpgt(end + s.cell_size).any())
        {
            return Err(error(
                "the changed part reaches past the ground this navmesh was baked for: bake the whole level again",
            ));
        }
        let heights = level.heights(Some(self.mesh.params().orig[1]), &s)?;
        let keys = grid.touched(min, max);
        if keys.is_empty() {
            return Ok(0);
        }
        let near = grid.reach(&keys);
        level.keep(near.0, near.1);
        let config = config(&s, &grid);
        let volumes = level.volumes();
        let input = level.input(&volumes);
        // First bake all of them: an error leaves the mesh as it is.
        let done = if self.cache.is_some() {
            let layers = carve::bake_tiles(&input, &s, &config, &grid, &keys, heights)?;
            self.put_layers(&keys, layers)
        } else {
            let tiles = grid
                .bake(&input, &config, &keys, heights)
                .map_err(|e| bake_error(&e, &s))?;
            self.put_tiles(tiles)
        };
        collect_polygon_bounds(&self.mesh, &mut self.polygons);
        self.changes.all();
        self.ground = NEXT_MESH.fetch_add(1, Ordering::Relaxed);
        self.apply_obstacles();
        self.note_links();
        done.map(|()| keys.len())
    }

    /// Swaps the ground of tiles of a mesh without layers.
    fn put_tiles(&mut self, tiles: Vec<bake::TileOutput>) -> Result<(), NavBakeError> {
        for tile in tiles {
            if let Some(old) = self.mesh.tile_index_at(tile.key.x, tile.key.z, 0) {
                self.mesh.remove_tile(self.mesh.tile_ref(old)).map_err(error)?;
            }
            if let Some(data) = tile.data {
                self.mesh.add_tile(data).map_err(error)?;
            }
        }
        Ok(())
    }

    /// Swaps the layers of the tiles `keys` of a mesh with them, and carves
    /// what was carved.
    fn put_layers(&mut self, keys: &[(i32, i32)], layers: Vec<LayerTile>) -> Result<(), NavBakeError> {
        let cache = self.cache.as_mut().expect("only called for a mesh with layers");
        cache.replace(&mut self.mesh, keys, layers, &self.carved)
    }
}
