use super::shape::{self, Footprint};
use super::*;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// The tile grid a bake produces, computed the way the backend's tile baker
/// does so both bake paths agree on tile positions and polygon references.
pub(super) struct TileGrid {
    origin: [f32; 3],
    tile_world: f32,
    /// How many along x and z.
    pub(super) tiles: [i32; 2],
    /// The tile width in cells that was chosen.
    pub(super) tile_size: u32,
    border: u32,
}
impl TileGrid {
    /// Lays out the tiles, growing `tile_size` (at most to 255) when the level
    /// would otherwise need more than `MAX_TILES`.
    pub(super) fn new(verts: &[f32], s: &NavBakeSettings) -> Result<Self, NavBakeError> {
        let (min, max) = recast::calc_bounds(verts);
        let cells =
            |axis: usize| ((f64::from(max[axis]) - f64::from(min[axis])) / f64::from(s.cell_size) + 0.5).floor();
        let (gw, gh) = (cells(0), cells(2));
        // Voxel coordinates are 32-bit in the backend.
        if gw.max(gh) >= f64::from(i32::MAX) / 2.0 {
            return Err(error(format!(
                "navigation bake grid is too large; raise NavBakeSettings::cell_size (now {})",
                s.cell_size
            )));
        }
        let tiles = |ts: u32| {
            let ts = f64::from(ts);
            (
                ((gw + ts - 1.0) / ts).floor().max(1.0),
                ((gh + ts - 1.0) / ts).floor().max(1.0),
            )
        };
        let tile_size = (s.tile_size..=255).find(|&ts| {
            let (tw, th) = tiles(ts);
            tw * th <= MAX_TILES as f64
        });
        let Some(tile_size) = tile_size else {
            let (tw, th) = tiles(255);
            return Err(error(format!(
                "navigation bake needs {tw} x {th} tiles even at the largest tile_size (255), but a navmesh \
                 holds at most {MAX_TILES} tiles; raise NavBakeSettings::cell_size (now {}) or bake the level \
                 in separate meshes",
                s.cell_size
            )));
        };
        let (tw, th) = tiles(tile_size);
        Ok(Self {
            origin: min,
            tile_world: tile_size as f32 * s.cell_size,
            tiles: [tw as i32, th as i32],
            tile_size,
            border: border(s),
        })
    }
    /// The same, with its cells counted up from `bottom`.
    pub(super) fn with_bottom(mut self, bottom: f32) -> Self {
        self.origin[1] = bottom;
        self
    }
    /// The grid of a mesh that is there, `tiles` long and wide.
    pub(super) fn of(mesh: &detour::NavMeshParams, tiles: [i32; 2], s: &NavBakeSettings) -> Self {
        Self {
            origin: mesh.orig,
            tile_world: mesh.tile_width,
            tiles,
            tile_size: (mesh.tile_width / s.cell_size).round() as u32,
            border: border(s),
        }
    }
    pub(super) fn count(&self) -> usize {
        self.tiles[0] as usize * self.tiles[1] as usize
    }
    /// Its corners across the ground.
    pub(super) fn bounds(&self) -> (Vec2, Vec2) {
        let start = Vec2::new(self.origin[0], self.origin[2]);
        let size = Vec2::new(self.tiles[0] as f32, self.tiles[1] as f32) * self.tile_world;
        (start, start + size)
    }
    /// The tiles whose ground can be another when something between `min` and
    /// `max` is, in the order of a bake.
    pub(super) fn touched(&self, min: Vec2, max: Vec2) -> Vec<(i32, i32)> {
        let start = self.bounds().0;
        let pad = self.pad();
        let tile = |v: f32| (v / self.tile_world).floor();
        let (lo, hi) = (min - pad - start, max + pad - start);
        let range = |lo: f32, hi: f32, n: i32| tile(lo).max(0.0) as i32..=tile(hi).clamp(-1.0, n as f32 - 1.0) as i32;
        let (xs, zs) = (range(lo.x, hi.x, self.tiles[0]), range(lo.y, hi.y, self.tiles[1]));
        zs.flat_map(|z| xs.clone().map(move |x| (x, z))).collect()
    }
    /// The box around the heightfields of `keys`.
    pub(super) fn reach(&self, keys: &[(i32, i32)]) -> (Vec2, Vec2) {
        let start = self.bounds().0;
        let mut all = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for &(x, z) in keys {
            let at = start + Vec2::new(x as f32, z as f32) * self.tile_world;
            all = (all.0.min(at - self.pad()), all.1.max(at + self.tile_world + self.pad()));
        }
        // A cell more, for the rounding.
        let cell = self.tile_world / self.tile_size as f32;
        (all.0 - cell, all.1 + cell)
    }
    /// How far past a tile its heightfield reaches.
    fn pad(&self) -> f32 {
        self.border as f32 * self.tile_world / self.tile_size as f32
    }
    /// Bakes the tiles `keys` of a mesh without layers, each on whichever core
    /// is free. `heights`: how far down and up the level goes.
    ///
    /// The backend has a `parallel` feature for this, but with it a crowd's
    /// step goes over threads as well and makes its searches again for each
    /// piece: 4 times slower for 200 agents.
    pub(super) fn bake(
        &self,
        input: &bake::Input<'_>,
        config: &bake::BakeConfig,
        keys: &[(i32, i32)],
        (bottom, top): (f32, f32),
    ) -> Result<Vec<bake::TileOutput>, bake::BakeError> {
        let origin = [self.origin[0], bottom, self.origin[2]];
        let layout = bake::GridLayout::new(origin, top, self.tiles[0], self.tiles[1], config)?;
        let level = input.indexed(&layout, &mut Workspace::new())?;
        let tile = |&(x, z): &(i32, i32)| {
            let key = vec![bake::TileKey { x, z }];
            let mut job = bake::BakeJob::new(&level, config, &layout, key, bake::JobOptions::default())?;
            job.run_parallel()?;
            let mut tile = job.next_ready().expect("a job that is done has its tile");
            if let Some(data) = &mut tile.data {
                put_on_ground(data, config.recast.cs, config.recast.ch);
            }
            Ok(tile)
        };
        // All of them before the first error, so that it is always the same one.
        let tiles: Vec<Result<_, bake::BakeError>> = keys.par_iter().map(tile).collect();
        tiles.into_iter().collect()
    }
    /// Cap on one tile's navmesh bytes. A tile has at most `(size + 2 * border)^2`
    /// cells and a polygon mesh needs well under 64 bytes per cell.
    pub(super) fn max_tile_bytes(&self) -> usize {
        let side = (self.tile_size + 2 * self.border) as usize;
        (side * side * 64).max(1 << 20)
    }
    /// All its tiles, row after row.
    pub(super) fn keys(&self) -> Vec<(i32, i32)> {
        let [nx, nz] = self.tiles;
        (0..nz).flat_map(|z| (0..nx).map(move |x| (x, z))).collect()
    }
    /// The navmesh layout the backend's tile baker would choose for this grid.
    pub(super) fn layout(&self) -> detour::NavMeshParams {
        let tile_bits = self.count().next_power_of_two().trailing_zeros();
        detour::NavMeshParams {
            orig: self.origin,
            tile_width: self.tile_world,
            tile_height: self.tile_world,
            max_tiles: 1 << tile_bits,
            max_polys: 1 << (22 - tile_bits).min(20),
        }
    }
}

/// The cells around a tile that its heightfield has as well.
fn border(s: &NavBakeSettings) -> u32 {
    (s.agent_radius / s.cell_size).ceil() as u32 + 3
}

/// One cached heightfield layer: the walkable floor of one tile at one height
/// band, stored with the raw codec.
pub(super) struct CachedLayer {
    pub(super) tx: i32,
    pub(super) ty: i32,
    pub(super) tlayer: i32,
    pub(super) min: Vec3,
    pub(super) max: Vec3,
    pub(super) data: Vec<u8>,
    /// The slot and the salt of the baked tile (0: the bake made none).
    pub(super) place: detour::TileRef,
    /// When the baked tile was added, see [`Rebuilt::put`].
    pub(super) put: u64,
    /// Once carving has rebuilt the layer's tile: the tile as the bake made
    /// it (`None` inside: the bake made no tile), kept so a saved navmesh holds
    /// the bake and not the carved state. `None` outside: not rebuilt yet, the
    /// mesh's tile is the baked one.
    pub(super) baked: Option<Option<Vec<u8>>>,
}

/// A layer and the navmesh tile it makes (`None`: no polygons).
pub(super) type LayerTile = (CachedLayer, Option<Vec<u8>>);

/// What carving has made of a layer.
pub(super) struct Rebuilt {
    /// How many times it was rebuilt.
    times: u32,
    /// When: later than any tile added before it. What a search finds first
    /// among ways of the same length goes by the order the tiles around it were
    /// added in, so a rollback adds them in it again. No two rebuilds have the
    /// same, so equal numbers are the same tile.
    put: u64,
    /// The slot and the salt of its tile, or of the last it had.
    place: detour::TileRef,
    /// The tile, `None` when nothing walkable is left.
    tile: Option<Vec<u8>>,
}

/// What carving has done to the layers, for a snapshot: as large as what was
/// carved, and shared until more is.
#[derive(Clone)]
pub(super) struct Carved {
    rebuilt: Arc<BTreeMap<usize, Arc<Rebuilt>>>,
    waiting: Vec<usize>,
}

/// What a layer rebuild needs from the bake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LayerParams {
    cs: f32,
    ch: f32,
    agent_radius: f32,
    agent_height: f32,
    step_height: f32,
    /// `step_height` in cells.
    climb: i32,
    /// Contour simplification, in cells (the backend tile cache's default).
    max_error: f32,
    detail_sample_dist: f32,
    detail_sample_error: f32,
}
impl LayerParams {
    /// What the bake of `s` rebuilds layers with. Settings alone decide it, so
    /// a loaded navmesh rebuilds exactly as the baked one did.
    pub(super) fn from_settings(s: &NavBakeSettings) -> Self {
        Self {
            cs: s.cell_size,
            ch: s.cell_height,
            agent_radius: s.agent_radius,
            agent_height: s.agent_height,
            step_height: s.step_height,
            climb: super::step_cells(s),
            max_error: 1.3,
            detail_sample_dist: s.cell_size * 6.0,
            detail_sample_error: s.cell_height,
        }
    }
}

/// Every tile's heightfield layers, kept so carving can rebuild a tile from
/// them without rasterizing source triangles again, and the queue of layers
/// waiting for a rebuild.
///
/// Rebuilding marks the carving obstacles' exact footprints on a copy of the
/// layer, then runs the backend's layer pipeline (regions, contours,
/// polygons) and builds the polygons' detail heights from the layer's floor
/// heights with the same sampling as a normal bake.
pub(super) struct LayerCache {
    layers: Vec<CachedLayer>,
    /// Layers waiting for a rebuild, oldest first, from `head`.
    queue: Vec<usize>,
    head: usize,
    queued: Vec<bool>,
    /// The layers whose tile isn't the baked one.
    rebuilt: Arc<BTreeMap<usize, Arc<Rebuilt>>>,
    /// The next [`Rebuilt::put`]. A rollback leaves it as it is.
    puts: u64,
    params: LayerParams,
    ws: Workspace,
    /// Scratch for the obstacles that touch the layer being rebuilt.
    touching: Vec<Footprint>,
}

impl LayerCache {
    /// A cache of `layers` for `mesh`, baked with `s` and with their tiles in
    /// it in the same order, nothing queued.
    pub(super) fn new(s: &NavBakeSettings, mut layers: Vec<CachedLayer>, mesh: &detour::NavMesh) -> Self {
        let count = layers.len();
        for (i, l) in layers.iter_mut().enumerate() {
            l.put = i as u64;
            l.place = place_of(mesh, l);
        }
        Self {
            layers,
            queue: Vec::new(),
            head: 0,
            queued: vec![false; count],
            rebuilt: Arc::default(),
            puts: count as u64,
            params: LayerParams::from_settings(s),
            ws: Workspace::with_limits(Limits {
                max_bytes: TILE_WORKING_BYTES,
                max_work: TILE_WORK,
                ..Limits::default()
            }),
            touching: Vec::new(),
        }
    }

    /// The layers, in the order the bake made them.
    pub(super) fn layers(&self) -> &[CachedLayer] {
        &self.layers
    }

    /// Whether layer rebuilds are queued.
    pub(super) fn pending(&self) -> bool {
        self.head < self.queue.len()
    }

    /// The tiles that were rebuilt since the bake, for agents to notice.
    pub(super) fn carved_areas(&self) -> impl Iterator<Item = Area> {
        self.rebuilt
            .iter()
            .map(|(&i, r)| Area::carved(i, r.times, self.layers[i].min, self.layers[i].max))
    }

    /// Queues every layer whose bounds meet `[min, max]`.
    fn queue_overlapping(&mut self, min: Vec3, max: Vec3) {
        for (i, l) in self.layers.iter().enumerate() {
            if !self.queued[i] && l.max.cmpge(min).all() && l.min.cmple(max).all() {
                self.queued[i] = true;
                self.queue.push(i);
            }
        }
    }

    /// The world bounds an obstacle can carve in: its footprint grown by the
    /// agent radius and half a cell, from the agent height below it to its top.
    fn reach(&self, f: &Footprint) -> (Vec3, Vec3) {
        let p = &self.params;
        let (min, max) = shape::reach_bounds(f, p.agent_radius + p.cs, p.agent_height + p.ch);
        (min, max + Vec3::Y * p.ch)
    }

    /// Puts `layers`, each with its tile, in the place of those of the tiles
    /// `keys`, and carves what `obstacles` carve there.
    pub(super) fn replace(
        &mut self,
        mesh: &mut detour::NavMesh,
        keys: &[(i32, i32)],
        layers: Vec<LayerTile>,
        obstacles: &[NavObstacle3D],
    ) -> Result<(), NavBakeError> {
        let old = std::mem::take(&mut self.layers).into_iter();
        let old = old.enumerate().zip(std::mem::take(&mut self.queued));
        let rebuilt = std::mem::take(&mut self.rebuilt);
        let mut all = Vec::new();
        for ((i, layer), queued) in old {
            if !keys.contains(&(layer.tx, layer.ty)) {
                all.push((layer, rebuilt.get(&i).cloned(), queued));
            } else {
                remove_tile(mesh, &layer)?;
            }
        }
        for (mut layer, tile) in layers {
            if let Some(tile) = tile {
                layer.place = mesh.add_tile(tile).map_err(error)?;
            }
            layer.put = self.puts;
            self.puts += 1;
            all.push((layer, None, false));
        }
        all.sort_by_key(|(l, _, _)| (bake_order(l.tx, l.ty), l.tlayer));
        (self.queue, self.head) = (Vec::new(), 0);
        let mut kept = BTreeMap::new();
        for (i, (layer, rebuilt, queued)) in all.into_iter().enumerate() {
            if queued {
                self.queue.push(i);
            }
            self.layers.push(layer);
            if let Some(rebuilt) = rebuilt {
                kept.insert(i, rebuilt);
            }
            self.queued.push(queued);
        }
        self.rebuilt = Arc::new(kept);
        for f in obstacles.iter().filter_map(Footprint::of) {
            let (min, max) = self.reach(&f);
            for (i, l) in self.layers.iter().enumerate() {
                let fresh = keys.contains(&(l.tx, l.ty)) && !self.queued[i];
                if fresh && l.max.cmpge(min).all() && l.min.cmple(max).all() {
                    self.queued[i] = true;
                    self.queue.push(i);
                }
            }
        }
        while self.pending() {
            self.rebuild_next(mesh, obstacles)?;
        }
        Ok(())
    }

    /// Rebuilds the front queued layer into `mesh`, carving `obstacles`. On an
    /// error the layer stays queued and the mesh keeps its old tile.
    fn rebuild_next(&mut self, mesh: &mut detour::NavMesh, obstacles: &[NavObstacle3D]) -> Result<(), NavBakeError> {
        let i = self.queue[self.head];
        self.touching.clear();
        let l = &self.layers[i];
        for o in obstacles {
            let f = Footprint::of(o).ok_or_else(|| error("invalid carving obstacle"))?;
            let (min, max) = self.reach(&f);
            if l.max.cmpge(min).all() && l.min.cmple(max).all() {
                self.touching.push(f);
            }
        }
        let data = build_tile(&mut self.ws, &self.params, &l.data, &self.touching)?;
        let before = self.rebuilt.get(&i);
        let times = before.map_or(0, |r| r.times).wrapping_add(1).max(1);
        let mut place = place_after(mesh, before.map_or(self.layers[i].place, |r| r.place));
        let old = remove_tile(mesh, &self.layers[i])?;
        self.layers[i].baked.get_or_insert(old);
        if let Some(data) = &data {
            place = add_tile(mesh, data.clone(), place)?;
        }
        let new = Rebuilt {
            times,
            put: self.puts,
            place,
            tile: data,
        };
        self.puts += 1;
        Arc::make_mut(&mut self.rebuilt).insert(i, Arc::new(new));
        self.queued[i] = false;
        self.head += 1;
        if self.head == self.queue.len() {
            self.queue.clear();
            self.head = 0;
        }
        Ok(())
    }
}

impl LayerCache {
    /// What [`put_back`](Self::put_back) needs to come back to this.
    pub(super) fn carved(&self) -> Carved {
        Carved {
            rebuilt: self.rebuilt.clone(),
            waiting: self.queue[self.head..].to_vec(),
        }
    }

    /// Makes the tiles in `mesh` what they were: the same ground, under the same
    /// references, linked in the same order. Returns whether any was another.
    ///
    /// A polygon lists the neighbours added after it latest first, so a tile
    /// goes back in with every later one that shares a neighbour with it.
    /// [`bake_order`] keeps those few.
    pub(super) fn put_back(&mut self, mesh: &mut detour::NavMesh, then: &Carved) -> Result<bool, NavBakeError> {
        self.queue.clone_from(&then.waiting);
        self.head = 0;
        self.queued.fill(false);
        for &i in &self.queue {
            self.queued[i] = true;
        }
        if Arc::ptr_eq(&self.rebuilt, &then.rebuilt) {
            return Ok(false);
        }
        let now = std::mem::replace(&mut self.rebuilt, then.rebuilt.clone());
        let put = |i: usize| then.rebuilt.get(&i).map_or(self.layers[i].put, |r| r.put);
        let was = |i: usize| now.get(&i).map_or(self.layers[i].put, |r| r.put);
        let other: BTreeSet<usize> = now
            .keys()
            .chain(then.rebuilt.keys())
            .copied()
            .filter(|&i| put(i) != was(i))
            .collect();
        let mut look: Vec<usize> = other.iter().copied().collect();
        let mut again: BTreeSet<(u64, usize)> = look.iter().map(|&i| (put(i), i)).collect();
        while let Some(i) = look.pop() {
            let l = &self.layers[i];
            for (j, near) in self.layers.iter().enumerate() {
                let apart = near.tx.abs_diff(l.tx) + near.ty.abs_diff(l.ty);
                if apart <= 2 && put(j) > put(i) && again.insert((put(j), j)) {
                    look.push(j);
                }
            }
        }
        let mut tiles = Vec::with_capacity(again.len());
        for &(_, i) in &again {
            let l = &self.layers[i];
            let removed = remove_tile(mesh, l)?;
            let (place, tile) = match then.rebuilt.get(&i) {
                Some(r) => (r.place, &r.tile),
                None => (l.place, l.baked.as_ref().unwrap_or(&removed)),
            };
            let tile = if other.contains(&i) { tile.clone() } else { removed };
            tiles.push((i, place, tile));
        }
        for (i, place, tile) in tiles {
            let Some(tile) = tile else {
                continue;
            };
            let at = add_tile(mesh, tile, place)?;
            if at == place {
                continue;
            }
            // Something else has its slot: the routes over it are planned again.
            if let Some(r) = Arc::make_mut(&mut self.rebuilt).get_mut(&i) {
                *r = Arc::new(Rebuilt {
                    place: at,
                    tile: r.tile.clone(),
                    ..**r
                });
            } else {
                self.layers[i].place = at;
            }
        }
        Ok(true)
    }
}

/// Where the tile of a layer is, 0 if it has none.
fn place_of(mesh: &detour::NavMesh, l: &CachedLayer) -> detour::TileRef {
    mesh.tile_index_at(l.tx, l.ty, l.tlayer).map_or(0, |k| mesh.tile_ref(k))
}

/// The same slot with the next salt, so that no reference to the tile before
/// means the one after it. They start over before they run out.
fn place_after(mesh: &detour::NavMesh, place: detour::TileRef) -> detour::TileRef {
    if place == 0 {
        return 0;
    }
    let (salt, slot, _) = mesh.decode_poly_id(place);
    let most = mesh.decode_poly_id(!0).0;
    mesh.encode_poly_id(if salt + 1 < most { salt + 1 } else { 1 }, slot, 0)
}

/// Adds a tile at `place`, or somewhere else when that is taken, and says where.
fn add_tile(
    mesh: &mut detour::NavMesh,
    data: Vec<u8>,
    place: detour::TileRef,
) -> Result<detour::TileRef, NavBakeError> {
    let slot = mesh.decode_poly_id_tile(place) as usize;
    if place != 0 && mesh.tile(slot).is_none() {
        mesh.restore_tile_allow_stale(data, place)
    } else {
        mesh.add_tile(data)
    }
    .map_err(error)
}

/// Takes the tile of `layer` out, if it has one.
fn remove_tile(mesh: &mut detour::NavMesh, layer: &CachedLayer) -> Result<Option<Vec<u8>>, NavBakeError> {
    match place_of(mesh, layer) {
        0 => Ok(None),
        place => mesh.remove_tile(place).map(Some).map_err(error),
    }
}

/// Where the tile at `x`, `z` comes in a bake with layers. Each has another
/// first number than all tiles up to two steps away, so few have to
/// be added again to put one back where it was in the order
/// ([`LayerCache::put_back`]).
fn bake_order(x: i32, z: i32) -> (i32, i32, i32) {
    ((x + 2 * z).rem_euclid(5), z, x)
}

/// Builds the navmesh tile of one cached layer with `carve` marked
/// unwalkable: the backend's layer meshing, then a detail mesh sampled from
/// the layer's floor heights. `None` when nothing walkable is left.
fn build_tile(
    ws: &mut Workspace,
    p: &LayerParams,
    data: &[u8],
    carve: &[Footprint],
) -> Result<Option<Vec<u8>>, NavBakeError> {
    let mut layer = tilecache::decompress_layer(ws, &tilecache::RawCompressor, data).map_err(error)?;
    let h = layer.header().clone();
    if !carve.is_empty() {
        let mut areas = layer.areas().to_vec();
        let w = usize::from(h.width);
        let margin = p.agent_radius + p.cs * 0.5;
        let mut changed = false;
        for (i, (area, &height)) in areas.iter_mut().zip(layer.heights()).enumerate() {
            if *area == 0 {
                continue;
            }
            let at = Vec2::new(
                h.bmin[0] + ((i % w) as f32 + 0.5) * p.cs,
                h.bmin[2] + ((i / w) as f32 + 0.5) * p.cs,
            );
            let y = h.bmin[1] + f32::from(height) * p.ch;
            if carve
                .iter()
                .any(|f| y >= f.bottom - p.agent_height - p.ch && y <= f.top + p.ch && f.reaches(at, margin))
            {
                *area = 0;
                changed = true;
            }
        }
        if changed {
            let marked = tilecache::build_layer(
                ws,
                &tilecache::RawCompressor,
                &h,
                layer.heights(),
                &areas,
                layer.connections(),
            )
            .map_err(error)?;
            layer = tilecache::decompress_layer(ws, &tilecache::RawCompressor, &marked).map_err(error)?;
        }
    }
    tilecache::build_regions(ws, &mut layer, p.climb).map_err(error)?;
    let contours = tilecache::build_contours(ws, &layer, p.climb, p.max_error).map_err(error)?;
    let mut polys = tilecache::build_poly_mesh(ws, &contours).map_err(error)?;
    if polys.areas.is_empty() {
        return Ok(None);
    }
    // As the backend's default mesh process; the navmesh sets its own flags.
    polys.flags.fill(1);
    let detail = layer_detail(ws, p, &layer, &polys)?;
    let params = detour::NavMeshCreateParams {
        verts: &polys.verts,
        vert_count: i32::try_from(polys.verts.len() / 3).map_err(error)?,
        polys: &polys.polys,
        poly_flags: &polys.flags,
        poly_areas: &polys.areas,
        poly_count: i32::try_from(polys.areas.len()).map_err(error)?,
        nvp: 6,
        detail_meshes: &detail.meshes,
        detail_verts: &detail.verts,
        detail_verts_count: i32::try_from(detail.verts.len() / 3).map_err(error)?,
        detail_tris: &detail.tris,
        detail_tri_count: i32::try_from(detail.tris.len() / 4).map_err(error)?,
        tile_x: h.tx,
        tile_y: h.ty,
        tile_layer: h.tlayer,
        bmin: h.bmin,
        bmax: h.bmax,
        walkable_height: p.agent_height,
        walkable_radius: p.agent_radius,
        walkable_climb: p.step_height,
        cs: p.cs,
        ch: p.ch,
        build_bv_tree: true,
        ..detour::NavMeshCreateParams::default()
    };
    let mut data = detour::create_nav_mesh_data_with_spare_links(&params, link::LINKS_PER_TILE).map_err(error)?;
    put_on_ground(&mut data, p.cs, p.ch);
    Ok(Some(data))
}

/// Takes one cell off the heights inside the polygons of a baked tile. The
/// backend, like Recast, lifts those points by a cell and leaves the corners
/// where the ground is. Agents would hover.
fn put_on_ground(data: &mut [u8], cs: f32, ch: f32) {
    // The numbers of the tile's header, and the sizes of what follows it.
    const POINTS: usize = 10;
    const TRIANGLES: usize = 11;
    const NODES: usize = 12;
    const LINKS: usize = 13;
    const POINT: usize = 12;
    const TRIANGLE: usize = 4;
    const NODE: usize = 16;
    let count = |i: usize| {
        let bytes = data.get(i * 4..i * 4 + 4).and_then(|b| b.first_chunk::<4>());
        bytes.map_or(0, |b| u32::from_le_bytes(*b) as usize)
    };
    // Counted from the end, where the tile's own links would be.
    debug_assert_eq!(count(LINKS), 0, "a bake makes no links");
    let nodes = data.len() - count(NODES) * NODE;
    let points = nodes - count(TRIANGLES) * TRIANGLE - count(POINTS) * POINT;
    let points = points..points + count(POINTS) * POINT;
    for point in data[points].as_chunks_mut::<POINT>().0 {
        let y = f32::from_le_bytes([point[4], point[5], point[6], point[7]]) - ch;
        point[4..8].copy_from_slice(&y.to_le_bytes());
    }
    // The boxes that searches look through reach down to there as well: three
    // numbers for the lower corner, in cells of the ground.
    let down = (ch / cs).ceil() as u16;
    for node in data[nodes..].as_chunks_mut::<NODE>().0 {
        let y = u16::from_le_bytes([node[2], node[3]]).saturating_sub(down);
        node[2..4].copy_from_slice(&y.to_le_bytes());
    }
}

/// The detail mesh of a layer's polygons: Recast's detail builder run on the
/// layer seen as a one-span-per-cell compact heightfield.
fn layer_detail(
    ws: &mut Workspace,
    p: &LayerParams,
    layer: &tilecache::Layer,
    polys: &tilecache::LayerPolyMesh,
) -> Result<recast::PolyMeshDetail, NavBakeError> {
    let h = layer.header();
    let (w, d) = (usize::from(h.width), usize::from(h.height));
    let heights = layer.heights();
    let cons = layer.connections();
    let mut cells = vec![recast::CompactCell::default(); w * d];
    let mut spans = Vec::new();
    let mut areas = Vec::new();
    for (i, cell) in cells.iter_mut().enumerate() {
        if heights[i] == 255 {
            continue;
        }
        cell.index = spans.len() as u32;
        cell.count = 1;
        let (x, z) = (i % w, i / w);
        let mut span = recast::CompactSpan {
            y: u16::from(heights[i]),
            // One region for every span: the detail builder then reads every
            // floor height inside a polygon's bounds directly.
            reg: 1,
            con: 0,
            h: 255,
        };
        // Low four bits of a layer connection: neighbours within the layer,
        // in Recast's direction order (-x, +z, +x, -z).
        for dir in 0..4 {
            let (nx, nz) = match dir {
                0 => (x.wrapping_sub(1), z),
                1 => (x, z + 1),
                2 => (x + 1, z),
                _ => (x, z.wrapping_sub(1)),
            };
            let linked = cons[i] & (1 << dir) != 0 && nx < w && nz < d && heights[nx + nz * w] != 255;
            span.set_con(dir, if linked { 0 } else { recast::NOT_CONNECTED });
        }
        spans.push(span);
        areas.push(layer.areas()[i].max(1));
    }
    let chf = recast::CompactHeightfield {
        width: w as i32,
        height: d as i32,
        span_count: spans.len() as i32,
        walkable_height: (p.agent_height / p.ch).ceil() as i32,
        walkable_climb: p.climb,
        border_size: 0,
        max_distance: 0,
        max_regions: 2,
        bmin: h.bmin,
        bmax: h.bmax,
        cs: p.cs,
        ch: p.ch,
        cells,
        spans,
        dist: Vec::new(),
        areas,
    };
    let npolys = polys.areas.len();
    let mesh = recast::PolyMesh {
        verts: polys.verts.clone(),
        polys: polys.polys.clone(),
        regs: vec![1; npolys],
        flags: polys.flags.clone(),
        areas: polys.areas.clone(),
        nverts: (polys.verts.len() / 3) as i32,
        npolys: npolys as i32,
        maxpolys: npolys as i32,
        nvp: 6,
        bmin: h.bmin,
        bmax: h.bmax,
        cs: p.cs,
        ch: p.ch,
        border_size: 0,
        max_edge_error: p.max_error,
    };
    recast::PolyMeshDetail::build(ws, &mesh, &chf, p.detail_sample_dist, p.detail_sample_error).map_err(error)
}

/// For each tile of an `nx` by `nz` grid from `origin` (tiles `size` wide
/// on x and z, row by row along x), the triangles whose x/z bounds reach
/// the tile grown by `pad` on every side: the ones its heightfield can hold.
fn tile_bins(
    verts: &[f32],
    tris: &[i32],
    origin: Vec3,
    size: (f32, f32),
    (nx, nz): (i32, i32),
    pad: f32,
) -> Vec<Vec<u32>> {
    let mut bins = vec![Vec::new(); (nx.max(0) * nz.max(0)) as usize];
    if bins.is_empty() {
        return bins;
    }
    let corner = |i: i32| {
        let i = i as usize * 3;
        (verts[i], verts[i + 2])
    };
    let cell = |v: f32, o: f32, w: f32, n: i32| (((v - o) / w).floor() as i64).clamp(-1, i64::from(n)) as i32;
    for (t, tri) in tris.as_chunks::<3>().0.iter().enumerate() {
        let (mut lo, mut hi) = ((f32::INFINITY, f32::INFINITY), (f32::NEG_INFINITY, f32::NEG_INFINITY));
        for &i in tri {
            let (x, z) = corner(i);
            lo = (lo.0.min(x), lo.1.min(z));
            hi = (hi.0.max(x), hi.1.max(z));
        }
        let (x0, x1) = (
            cell(lo.0 - pad, origin.x, size.0, nx),
            cell(hi.0 + pad, origin.x, size.0, nx),
        );
        let (z0, z1) = (
            cell(lo.1 - pad, origin.z, size.1, nz),
            cell(hi.1 + pad, origin.z, size.1, nz),
        );
        for z in z0.max(0)..=z1.min(nz - 1) {
            for x in x0.max(0)..=x1.min(nx - 1) {
                bins[(z * nx + x) as usize].push(t as u32);
            }
        }
    }
    bins
}

/// Bakes the tiles from cached heightfield layers, keeping the layers so
/// carving can rebuild them.
pub(super) fn bake_layers(
    input: &bake::Input<'_>,
    settings: &NavBakeSettings,
    config: &bake::BakeConfig,
    grid: &TileGrid,
    heights: (f32, f32),
) -> Result<(detour::NavMesh, LayerCache), NavBakeError> {
    let layout = grid.layout();
    let mut mesh = detour::NavMesh::new(&detour::NavMeshParams {
        max_tiles: slots(layout.max_tiles, true),
        ..layout
    })
    .map_err(error)?;
    let mut keys = grid.keys();
    keys.sort_unstable_by_key(|&(x, z)| bake_order(x, z));
    let mut layers = Vec::new();
    for (layer, tile) in bake_tiles(input, settings, config, grid, &keys, heights)? {
        if let Some(tile) = tile {
            mesh.add_tile(tile).map_err(error)?;
        }
        layers.push(layer);
    }
    let cache = LayerCache::new(settings, layers, &mesh);
    Ok((mesh, cache))
}

/// The layers of the tiles `keys`, each with the navmesh tile it makes.
/// `heights`: how far down and up the level goes.
pub(super) fn bake_tiles(
    input: &bake::Input<'_>,
    settings: &NavBakeSettings,
    config: &bake::BakeConfig,
    grid: &TileGrid,
    keys: &[(i32, i32)],
    (bottom, top): (f32, f32),
) -> Result<Vec<LayerTile>, NavBakeError> {
    let c = config.recast;
    let (verts, tris) = (input.verts, input.tris);
    let params = LayerParams::from_settings(settings);
    let mut areas = vec![0; tris.len() / 3];
    recast::mark_walkable_triangles(&mut Workspace::new(), c.walkable_slope_angle, verts, tris, &mut areas)
        .map_err(error)?;
    // Each floor as the kind of ground it is.
    for (area, kind) in areas.iter_mut().zip(input.areas.into_iter().flatten()) {
        *area = if *area == 0 { 0 } else { *kind };
    }
    let origin = Vec3::from_array(grid.origin).with_y(bottom);
    let [nx, nz] = grid.tiles;
    let border = grid.border as i32;
    // Each tile rasterizes only the triangles that reach its heightfield
    // (the tile and its border), not the whole level's: the same spans,
    // far less work on big levels.
    let bins = tile_bins(
        verts,
        tris,
        origin,
        (grid.tile_world, grid.tile_world),
        (nx, nz),
        border as f32 * c.cs,
    );
    let bake = |&(x, z): &(i32, i32)| -> Result<Vec<_>, NavBakeError> {
        let mut ws = Workspace::new();
        let pad = Vec3::new(border as f32 * c.cs, 0.0, border as f32 * c.cs);
        let lo = origin + Vec3::new(x as f32 * grid.tile_world, 0.0, z as f32 * grid.tile_world);
        let hi = lo + Vec3::new(grid.tile_world, top - bottom + c.ch, grid.tile_world) + pad;
        let lo = lo - pad;
        let size = c.tile_size + 2 * border;
        let mut hf =
            recast::Heightfield::new(&mut ws, size, size, lo.to_array(), hi.to_array(), c.cs, c.ch).map_err(error)?;
        let (mut tile_tris, mut tile_areas) = (Vec::new(), Vec::new());
        for &t in &bins[(z * nx + x) as usize] {
            let t = t as usize;
            tile_tris.extend_from_slice(&tris[t * 3..t * 3 + 3]);
            tile_areas.push(areas[t]);
        }
        hf.rasterize_triangles(&mut ws, verts, &tile_tris, &tile_areas, c.walkable_climb)
            .map_err(error)?;
        hf.filter_low_hanging_walkable_obstacles(&mut ws, c.walkable_climb)
            .map_err(error)?;
        hf.filter_ledge_spans(&mut ws, c.walkable_height, c.walkable_climb)
            .map_err(error)?;
        hf.filter_walkable_low_height_spans(&mut ws, c.walkable_height)
            .map_err(error)?;
        let mut chf =
            recast::CompactHeightfield::build(&mut ws, c.walkable_height, c.walkable_climb, &hf).map_err(error)?;
        recast::erode_walkable_area(&mut ws, c.walkable_radius, &mut chf).map_err(error)?;
        for zone in input.volumes {
            recast::mark_convex_poly_area(&mut ws, zone.verts, zone.hmin, zone.hmax, zone.area, &mut chf)
                .map_err(error)?;
        }
        let set = recast::HeightfieldLayerSet::build(&mut ws, &chf, border, c.walkable_height).map_err(error)?;
        // Layer rebuilds get the same per-tile memory and work budget as a bake.
        let mut tile_ws = Workspace::with_limits(Limits {
            max_bytes: config.tile_limits.max_bytes,
            max_work: config.tile_limits.max_work,
            ..Limits::default()
        });
        let layers = set.layers.iter().enumerate().map(|(i, l)| {
            let mut h = tilecache::LayerHeader::new(l.width as u8, l.height as u8);
            h.tx = x;
            h.ty = z;
            h.tlayer = i as i32;
            h.bmin = l.bmin;
            h.bmax = l.bmax;
            h.hmin = l.hmin as u16;
            h.hmax = l.hmax as u16;
            h.minx = l.minx as u8;
            h.maxx = l.maxx as u8;
            h.miny = l.miny as u8;
            h.maxy = l.maxy as u8;
            let data = tilecache::build_layer(&mut ws, &tilecache::RawCompressor, &h, &l.heights, &l.areas, &l.cons)
                .map_err(error)?;
            let layer = CachedLayer {
                tx: x,
                ty: z,
                tlayer: i as i32,
                min: Vec3::from_array(l.bmin),
                max: Vec3::from_array(l.bmax),
                data,
                place: 0,
                put: 0,
                baked: None,
            };
            let tile = build_tile(&mut tile_ws, &params, &layer.data, &[])?;
            Ok((layer, tile))
        });
        layers.collect()
    };
    // Each tile is baked by itself, so the threads make no difference to it.
    let tiles: Vec<_> = keys.par_iter().map(bake).collect();
    let mut all = Vec::new();
    for tile in tiles {
        all.extend(tile?);
    }
    Ok(all)
}

impl NavState {
    /// The carving obstacles wanted now, in order.
    fn desired_carving(&self) -> impl Iterator<Item = &NavObstacle3D> {
        self.obstacles.iter().filter(|o| o.carve)
    }
    pub(super) fn carving_pending(&self) -> bool {
        self.cache.as_ref().is_some_and(LayerCache::pending) || self.carving_changed()
    }
    pub(super) fn carving_changed(&self) -> bool {
        if self.cache.is_none() {
            return false;
        }
        let threshold = self.settings.cell_size * 0.5;
        let mut desired = self.desired_carving();
        for b in &self.carved {
            let Some(a) = desired.next() else {
                return true;
            };
            if shape::carve_moved(a, b, threshold) {
                return true;
            }
        }
        desired.next().is_some()
    }
    /// Takes every changed carving obstacle into `carved` and queues the
    /// layers its old and new footprints touch. Ordered obstacle lists supply
    /// identity; obstacles that moved less than half a cell keep their last
    /// carved place. An invalid obstacle is an error and changes nothing.
    fn sync_carving(&mut self) -> Result<(), NavBakeError> {
        if !self.carving_changed() {
            return Ok(());
        }
        let threshold = self.settings.cell_size * 0.5;
        let desired: Vec<NavObstacle3D> = self.desired_carving().copied().collect();
        let mut wanted = Vec::with_capacity(desired.len());
        for o in &desired {
            wanted.push(Footprint::of(o).ok_or_else(|| error("invalid carving obstacle"))?);
        }
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        let count = desired.len().max(self.carved.len());
        for i in 0..count {
            let old = self.carved.get(i);
            let new = desired.get(i);
            if let (Some(a), Some(b)) = (new, old)
                && !shape::carve_moved(a, b, threshold)
            {
                continue;
            }
            if let Some(f) = old.and_then(Footprint::of) {
                let (min, max) = cache.reach(&f);
                cache.queue_overlapping(min, max);
            }
            if let Some(f) = wanted.get(i) {
                let (min, max) = cache.reach(f);
                cache.queue_overlapping(min, max);
            }
        }
        let mut carved = Vec::with_capacity(desired.len());
        for (i, o) in desired.iter().enumerate() {
            match self.carved.get(i) {
                Some(b) if !shape::carve_moved(o, b, threshold) => carved.push(*b),
                _ => carved.push(*o),
            }
        }
        self.carved = carved;
        Ok(())
    }
    pub(super) fn update_carving(&mut self, budget: usize) -> Result<usize, NavBakeError> {
        let mut count = 0;
        if self.cache.is_none() {
            return Ok(0);
        }
        if budget > 0 {
            self.sync_carving()?;
        }
        while count < budget {
            let cache = self.cache.as_mut().expect("checked above");
            if !cache.pending() {
                break;
            }
            if let Err(e) = cache.rebuild_next(&mut self.mesh, &self.carved) {
                // Earlier rebuilds of this call, or this one before it
                // failed, may have swapped tiles: the polygon cache must
                // follow the mesh, or the next obstacle change flags
                // references that no longer exist.
                collect_polygon_bounds(&self.mesh, &mut self.polygons);
                return Err(e);
            }
            count += 1;
        }
        let recover = self.carve_failed;
        self.carve_failed = false;
        if count > 0 || recover {
            collect_polygon_bounds(&self.mesh, &mut self.polygons);
            self.apply_obstacles();
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_mesh::MeshData;
    fn grid_for(size: f32, s: &NavBakeSettings) -> Result<TileGrid, NavBakeError> {
        let h = size / 2.0;
        TileGrid::new(&[-h, 0.0, -h, h, 0.0, h], s)
    }
    #[test]
    fn grid_layout_matches_the_backend_tile_baker() {
        for (size, tile_size, cell_size) in [
            (20.0, 32, 0.2),
            (40.0, 64, 0.2),
            (333.0, 48, 0.3),
            (7.0, 255, 0.1),
            (600.0, 8, 0.5),
        ] {
            let s = NavBakeSettings {
                tile_size,
                cell_size,
                ..Default::default()
            };
            let h = size / 2.0;
            let verts = [-h, 0.0, -h, -h, 0.0, h, h, 0.0, h, h, 0.0, -h];
            let tris = [0, 1, 2, 0, 2, 3];
            let grid = TileGrid::new(&verts, &s).unwrap();
            let mut config = bake::BakeConfig::default();
            config.recast.cs = cell_size;
            config.recast.tile_size = grid.tile_size as i32;
            let baked = bake::tiles(&bake::Input::new(&verts, &tris), &config, &mut Workspace::new()).unwrap();
            assert_eq!(grid.layout(), baked.params, "{size} {tile_size} {cell_size}");
            assert_eq!(grid.count(), baked.tiles.len());
        }
    }
    #[test]
    fn each_tile_gets_the_triangles_that_reach_it_and_its_border() {
        // Two triangles on a 4 by 2 grid of 10 m tiles from (0, 0): one in
        // tile (0, 0) only, one across tiles (2..3, 1).
        let verts = [
            1.0, 0.0, 1.0, 2.0, 0.0, 1.0, 1.0, 0.0, 2.0, // inside tile 0
            21.0, 0.0, 11.0, 39.0, 0.0, 11.0, 21.0, 0.0, 19.0, // tiles 6 and 7
        ];
        let tris = [0, 1, 2, 3, 4, 5];
        let bins = tile_bins(&verts, &tris, Vec3::ZERO, (10.0, 10.0), (4, 2), 0.5);
        assert_eq!(bins.len(), 8);
        assert_eq!(bins[0], [0]);
        assert_eq!((bins[6].as_slice(), bins[7].as_slice()), (&[1][..], &[1][..]));
        assert!(bins[1].is_empty() && bins[5].is_empty(), "the border is only 0.5 m");
        // A wide border reaches the neighbours too.
        let wide = tile_bins(&verts, &tris, Vec3::ZERO, (10.0, 10.0), (4, 2), 9.5);
        assert!(wide[1].contains(&0) && wide[4].contains(&0) && wide[5].contains(&0));
        assert!(wide[5].contains(&1), "tile 5 is 1 m from the second one");
        // Triangles past the grid, and an empty grid.
        let far = [100.0, 0.0, 100.0, 101.0, 0.0, 100.0, 100.0, 0.0, 101.0];
        assert!(
            tile_bins(&far, &[0, 1, 2], Vec3::ZERO, (10.0, 10.0), (4, 2), 0.5)
                .iter()
                .all(Vec::is_empty)
        );
        assert!(tile_bins(&verts, &tris, Vec3::ZERO, (10.0, 10.0), (0, 2), 0.5).is_empty());
    }
    #[test]
    fn tiles_grow_for_big_levels_until_the_largest_size_cannot_fit() {
        let s = NavBakeSettings::default();
        assert_eq!(grid_for(800.0, &s).unwrap().tile_size, 40);
        let grown = grid_for(1700.0, &s).unwrap();
        assert!(grown.tile_size > 40 && grown.count() <= MAX_TILES);
        assert_eq!(
            grid_for(1700.0, &NavBakeSettings { tile_size: 100, ..s })
                .unwrap()
                .tile_size,
            100
        );
        // 255 cells of 0.16 m: 41 m tiles, 16384 of them, 5.2 km square.
        assert!(grid_for(5200.0, &s).unwrap().tile_size >= 250);
        let message = grid_for(5600.0, &s).err().unwrap().to_string();
        assert!(message.contains("16384") && message.contains("cell_size"), "{message}");
    }
    fn refs(s: &NavState) -> Vec<Option<detour::PolyRef>> {
        (0..s.mesh.max_tiles() as usize)
            .map(|i| s.mesh.poly_ref_base(i))
            .collect()
    }
    #[test]
    fn rebuilding_preserves_untouched_tiles_and_respects_budget() {
        let floor = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::default());
        let settings = NavBakeSettings {
            carving: true,
            ..Default::default()
        };
        let mut s = NavState::bake(&[floor], settings).unwrap();
        let before = refs(&s);
        let mut o = NavObstacle3D::cuboid(Vec3::new(0.0, 1.0, 0.0), Vec3::splat(2.0));
        o.carve = true;
        s.set_obstacles(&[o]);
        let mut total = 0;
        while s.carving_pending() {
            let old = refs(&s);
            let n = s.update_carving(1).unwrap();
            let changed = old.iter().zip(refs(&s)).filter(|(a, b)| **a != *b).count();
            assert!(changed <= 1, "{changed}");
            total += n;
        }
        assert!(total > 0 && total <= 8);
        let changed = before.iter().zip(refs(&s)).filter(|(a, b)| **a != *b).count();
        assert_eq!(changed, total);
        assert!(changed < before.iter().filter(|r| r.is_some()).count());
    }
    /// The largest gap between the mesh and `height` over a grid of points.
    fn ground_error(s: &NavState, height: impl Fn(f32, f32) -> f32) -> f32 {
        let mut worst = 0.0f32;
        for i in -8..=8 {
            for j in -8..=8 {
                let (x, z) = (i as f32 * 0.7, j as f32 * 0.7);
                let Some(p) = s.sample_position(Vec3::new(x, height(x, z), z), 2.0) else {
                    return f32::INFINITY;
                };
                worst = worst.max((p.y - height(p.x, p.z)).abs());
            }
        }
        worst
    }
    #[test]
    fn layer_tiles_follow_curved_ground_only_with_detail_heights() {
        let height = |x: f32, z: f32| 2.0 * (-(x * x + z * z) / 24.5).exp();
        let mut triangles = Vec::new();
        let at = |i: i32, j: i32| {
            let (x, z) = (i as f32 * 0.5 - 12.0, j as f32 * 0.5 - 12.0);
            Vec3::new(x, height(x, z), z)
        };
        for i in 0..48 {
            for j in 0..48 {
                let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j), at(i + 1, j + 1));
                triangles.extend([[a, b, c], [c, b, d]]);
            }
        }
        let settings = NavBakeSettings {
            carving: true,
            ..Default::default()
        };
        let mut s = NavState::bake(&[NavSource::from_triangles(triangles)], settings).unwrap();
        let with = ground_error(&s, height);
        // Negative control: the same layers without detail samples keep only
        // the polygons' corner heights, as carved tiles did before.
        let cache = s.cache.as_mut().unwrap();
        cache.params.detail_sample_dist = 0.0;
        cache.queue_overlapping(Vec3::splat(-100.0), Vec3::splat(100.0));
        assert!(s.update_carving(usize::MAX).unwrap() > 0);
        let without = ground_error(&s, height);
        assert!(
            with < 0.3 && without > 2.0 * with,
            "with detail {with}, without {without}"
        );
    }
}
