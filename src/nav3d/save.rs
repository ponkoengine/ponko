//! Saving a baked navmesh to bytes and loading it back, without baking.
//!
//! The file holds the bake and nothing a game does to it afterwards:
//! the tiles as the baker made them (the backend's own tile bytes), the
//! settings, the navmesh layout, the cached heightfield layers of a carving
//! bake, and a hash of what it was baked from. Obstacles, carving and the
//! crowd are runtime state: a loaded mesh starts with none, and the step system
//! sets them again from the world's components, as it does after a bake.
//!
//! Layout, all integers little-endian, floats as their IEEE bits:
//!
//! | | |
//! |---|---|
//! | 8 bytes | magic `PONKONAV` |
//! | `u32` | format version ([`VERSION`]) |
//! | `u64` | [`NavMesh3D::hash_inputs`] of the bake's inputs |
//! | 6 `f32`, 2 `u32` | the settings: radius, height, step, slope (radians), cell size, cell height, tile size, carving (0 or 1) |
//! | 5 `f32`, 2 `u32`, 2 `i32` | the layout: origin (3), tile width, tile height, most tiles, most polygons, tiles along x and z |
//! | `u32`, then per tile | tile count; byte length and the tile's bytes |
//! | `u32`, then per layer | layer count (0 unless carving); tile x, y, layer (`i32`), bounds min and max (6 `f32`), byte length and the layer's bytes |
//! | 3 `f32` | where the mesh's own zero is in the coordinates it was baked from |
//! | 32 bytes | SHA-256 of everything before it |
//!
//! The version is read before anything else, so a file from another version
//! is refused by name instead of being misread, whatever its body looks like.
//! Every count is checked against the bytes left before it allocates, every
//! tile is validated by the backend's tile reader (which checks each index a
//! query follows) and every layer is decoded and checked against its entry.

use super::carve::{CachedLayer, LayerCache};
use super::{NavBakeSettings, NavMesh3D, NavSource, NavState, check_settings};
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use glam::{Vec2, Vec3};
use navmesh_rs::detour::{self, content_hash};
use navmesh_rs::{Limits, Workspace, tilecache};

const MAGIC: &[u8; 8] = b"PONKONAV";
/// Version 5: the layout above. No other version loads: bake again.
const VERSION: u32 = 5;
/// Counted into [`NavMesh3D::hash_inputs`]: raise it when a change to the baker
/// changes what a bake of the same inputs makes, so files baked before it
/// no longer match.
const BAKE_REVISION: u32 = 4;
/// Bytes of the checksum that ends a file.
const CHECKSUM: usize = 32;
/// Most polygons one tile of the layout may hold (the backend's 64-bit
/// reference layout).
const MAX_POLYS: u32 = 1 << 20;
/// Bytes one layer's entry holds besides its data: three `i32`, six `f32`
/// and a length.
const LAYER_ENTRY: usize = 12 + 24 + 4;

fn bad(why: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::Decode, format!("navmesh file: {why}"))
}

/// Bounds-checked reading: nothing here can read past the end or allocate.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.bytes.len());
        let end = end.ok_or_else(|| bad("it is cut short"))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Result<i32, Error> {
        self.array().map(i32::from_le_bytes)
    }
    fn u64(&mut self) -> Result<u64, Error> {
        self.array().map(u64::from_le_bytes)
    }
    fn f32(&mut self) -> Result<f32, Error> {
        self.array().map(f32::from_le_bytes)
    }
    fn vec3(&mut self) -> Result<[f32; 3], Error> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    /// A length-prefixed byte string, as long as the bytes left allow.
    fn blob(&mut self) -> Result<&'a [u8], Error> {
        let len = self.u32()? as usize;
        self.take(len)
    }
}

/// Writing, the other way round.
trait Put {
    fn put_u32(&mut self, v: u32);
    fn put_i32(&mut self, v: i32);
    fn put_f32(&mut self, v: f32);
    fn put_vec3(&mut self, v: [f32; 3]);
    fn put_blob(&mut self, bytes: &[u8]);
}
impl Put for Vec<u8> {
    fn put_u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn put_i32(&mut self, v: i32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f32(&mut self, v: f32) {
        self.extend_from_slice(&v.to_le_bytes());
    }
    fn put_vec3(&mut self, v: [f32; 3]) {
        v.into_iter().for_each(|x| self.put_f32(x));
    }
    fn put_blob(&mut self, bytes: &[u8]) {
        self.put_u32(u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        self.extend_from_slice(bytes);
    }
}

/// A hash over 32-bit words: FNV-1a's multiply on whole words, then a
/// finalizing mix. Not cryptographic; it tells inputs apart, it doesn't
/// resist anyone trying to match them.
struct WordHash(u64);
impl WordHash {
    fn word(&mut self, w: u32) {
        self.0 = (self.0 ^ u64::from(w)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    fn float(&mut self, v: f32) {
        self.word(v.to_bits());
    }
    fn finish(self) -> u64 {
        let mut h = self.0;
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^ (h >> 31)
    }
}

impl NavMesh3D {
    /// A hash of what a bake is made from: the bake settings, every triangle
    /// and zone of `sources` in order (how they are split into sources doesn't
    /// matter), and the baker itself, so a newer engine whose baker makes
    /// something else from the same inputs hashes them differently. A mesh
    /// remembers it ([`inputs_hash`](Self::inputs_hash)) and a saved file keeps
    /// it: comparing the two tells whether a file still matches the level.
    ///
    /// The hash is stable across platforms and runs. It is not
    /// cryptographic: it tells inputs apart, it doesn't resist someone
    /// matching it on purpose. Hashing is a pass over the triangles, a small
    /// fraction of a bake.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let plane = |size| ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(size), ponko::d3::Transform::default());
    /// let settings = ponko::nav::NavBakeSettings::default();
    /// let a = ponko::d3::NavMesh::hash_inputs(&[plane(10.0)], &settings);
    /// assert_eq!(a, ponko::d3::NavMesh::hash_inputs(&[plane(10.0)], &settings));
    /// assert_ne!(a, ponko::d3::NavMesh::hash_inputs(&[plane(11.0)], &settings));
    /// let finer = settings.with_cell_size(0.1);
    /// assert_ne!(a, ponko::d3::NavMesh::hash_inputs(&[plane(10.0)], &finer));
    /// ```
    #[must_use]
    pub fn hash_inputs(sources: &[NavSource], settings: &NavBakeSettings) -> u64 {
        let mut h = WordHash(0xcbf2_9ce4_8422_2325);
        h.word(BAKE_REVISION);
        for v in [
            settings.agent_radius,
            settings.agent_height,
            settings.step_height,
            settings.max_slope,
            settings.cell_size,
            settings.cell_height,
        ] {
            h.float(v);
        }
        h.word(settings.tile_size);
        h.word(u32::from(settings.carving));
        let mut triangles = 0u64;
        for source in sources {
            // One closed shape is solid, two in one source aren't.
            if !source.triangles.is_empty() {
                h.word(source.triangles.len() as u32);
            }
            for triangle in &source.triangles {
                triangles += 1;
                for p in triangle {
                    p.to_array().into_iter().for_each(|v| h.float(v));
                }
                h.word(u32::from(source.area.number()));
            }
        }
        for zone in sources.iter().flat_map(|s| &s.zones) {
            for v in zone.points.iter().flat_map(Vec2::to_array) {
                h.float(v);
            }
            h.float(zone.bottom);
            h.float(zone.top);
            h.word(u32::from(zone.area.number()));
        }
        h.word(triangles as u32);
        h.word((triangles >> 32) as u32);
        h.finish()
    }

    /// The [`hash_inputs`](Self::hash_inputs) of what this mesh was baked
    /// from (a loaded mesh: of what the file's was). Compare it with the hash
    /// of the level's current sources and settings to know whether a
    /// loaded mesh is stale:
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// let settings = ponko::nav::NavBakeSettings::default();
    /// let baked = ponko::d3::NavMesh::bake(&[floor.clone()], settings).unwrap();
    /// let loaded = ponko::d3::NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    /// assert_eq!(loaded.inputs_hash(), ponko::d3::NavMesh::hash_inputs(&[floor], &settings));
    /// ```
    #[must_use]
    pub fn inputs_hash(&self) -> u64 {
        self.state.as_ref().map_or(0, |s| s.input_hash)
    }

    /// The bake as bytes, to keep in a file and load with
    /// [`from_bytes`](Self::from_bytes) (or [`load`](Self::load)) instead of
    /// baking again. It holds the bake only: obstacles and carving are
    /// runtime state, so a mesh that has been carved saves as it was baked
    /// (the cached layers of a carving bake are in the file, so the loaded
    /// mesh carves like the baked one). The same inputs and settings give the
    /// same bytes on any machine. It is in the coordinates it was baked in:
    /// a mesh loaded after the world origin has shifted
    /// ([`origin::shift`](crate::origin::shift)) is placed as if it hadn't,
    /// so load it before shifting, as the shifts it lived through are not
    /// in the file.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// let baked = ponko::d3::NavMesh::bake(&[floor], ponko::nav::NavBakeSettings::default()).unwrap();
    /// let loaded = ponko::d3::NavMesh::from_bytes(&baked.to_bytes()).unwrap();
    /// assert_eq!(loaded.find_path(Vec3::ZERO, Vec3::X), baked.find_path(Vec3::ZERO, Vec3::X));
    /// ```
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        // The state is out of the resource only while `step_navmesh3d` runs,
        // which nothing else overlaps; then there is nothing to save.
        self.state.as_ref().map(NavState::to_bytes).unwrap_or_default()
    }

    /// Reads what [`to_bytes`](Self::to_bytes) wrote. The mesh answers
    /// queries exactly as the baked one did and carves like it, whatever the
    /// platform. Compare [`inputs_hash`](Self::inputs_hash) with
    /// [`hash_inputs`](Self::hash_inputs) of the current level to bake again
    /// when the file is stale.
    ///
    /// The bytes may come from anywhere (a download, a mod): nothing in
    /// them can make this panic or allocate more than a small multiple of
    /// their length, and a bit of damage anywhere is caught by the checksum.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Decode`] for bytes that aren't a navmesh file, a file
    /// of another format version (the message names both versions, so the
    /// game can bake again), a damaged or cut-short file, and contents no
    /// bake makes (settings out of range, a tile the backend refuses).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let err = ponko::d3::NavMesh::from_bytes(b"not a navmesh").err().unwrap();
    /// assert_eq!(err.kind(), ErrorKind::Decode);
    ///
    /// // A file of another version is refused by name.
    /// let floor = ponko::nav::NavSource::from_mesh(&ponko::render::MeshData::plane(10.0), ponko::d3::Transform::default());
    /// let baked = ponko::d3::NavMesh::bake(&[floor], ponko::nav::NavBakeSettings::default()).unwrap();
    /// let mut bytes = baked.to_bytes();
    /// bytes[8..12].copy_from_slice(&0u32.to_le_bytes());
    /// let message = ponko::d3::NavMesh::from_bytes(&bytes).err().unwrap().to_string();
    /// assert!(message.contains("format version 0"), "{message}");
    /// ```
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        NavState::from_bytes(bytes).map(|state| Self {
            state: Some(state),
            stepped: false,
        })
    }

    /// Loads a navmesh saved with [`to_bytes`](Self::to_bytes) from an added
    /// asset source or the `assets/` folder (what
    /// [`Graphics::try_load_baked_lighting`](crate::gfx::Graphics::try_load_baked_lighting)
    /// does for baked lighting). Insert the result as the world's resource.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`] when there is no such file; otherwise as
    /// [`from_bytes`](Self::from_bytes), with the path in the error.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("nav", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ponko::d3::NavMesh::load(ctx, "village.nav").err().unwrap();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn load(ctx: &Ctx, path: &str) -> Result<Self, Error> {
        let bytes = ctx
            .assets
            .asset_sources
            .find(path)?
            .into_bytes()
            .map_err(|e| e.with_path(path))?;
        Self::from_bytes(&bytes).map_err(|e| e.with_path(path))
    }
}

impl NavState {
    /// The tiles as the baker made them, in the order it added them: a fresh
    /// mesh's tile slots are in that order; a carving bake keeps the order
    /// in its layers and the tile a rebuilt layer had before it was carved.
    fn baked_tiles(&self) -> Vec<&[u8]> {
        let ground = |t: &&detour::MeshTile| t.header.layer != super::link::LINK_LAYER;
        let in_mesh = |i: usize| self.mesh.tile(i).filter(ground).map(|t| t.data.as_slice());
        match &self.cache {
            None => (0..self.mesh.max_tiles() as usize).filter_map(in_mesh).collect(),
            Some(cache) => cache
                .layers()
                .iter()
                .filter_map(|l| match &l.baked {
                    Some(baked) => baked.as_deref(),
                    None => self.mesh.tile_index_at(l.tx, l.ty, l.tlayer).and_then(in_mesh),
                })
                .collect(),
        }
    }

    pub(super) fn to_bytes(&self) -> Vec<u8> {
        let tiles = self.baked_tiles();
        let layers = self.cache.as_ref().map_or(&[][..], |c| c.layers());
        let size = 128
            + tiles.iter().map(|t| t.len() + 4).sum::<usize>()
            + layers.iter().map(|l| l.data.len() + LAYER_ENTRY).sum::<usize>()
            + CHECKSUM;
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(MAGIC);
        out.put_u32(VERSION);
        out.extend_from_slice(&self.input_hash.to_le_bytes());
        let s = &self.settings;
        for v in [
            s.agent_radius,
            s.agent_height,
            s.step_height,
            s.max_slope,
            s.cell_size,
            s.cell_height,
        ] {
            out.put_f32(v);
        }
        out.put_u32(s.tile_size);
        out.put_u32(u32::from(s.carving));
        let p = self.mesh.params();
        out.put_vec3(p.orig);
        out.put_f32(p.tile_width);
        out.put_f32(p.tile_height);
        out.put_u32(p.max_tiles as u32);
        out.put_u32(p.max_polys as u32);
        self.grid.into_iter().for_each(|n| out.put_i32(n));
        out.put_u32(tiles.len() as u32);
        for tile in tiles {
            out.put_blob(tile);
        }
        out.put_u32(layers.len() as u32);
        for l in layers {
            out.put_i32(l.tx);
            out.put_i32(l.ty);
            out.put_i32(l.tlayer);
            out.put_vec3(l.min.to_array());
            out.put_vec3(l.max.to_array());
            out.put_blob(&l.data);
        }
        out.put_vec3(self.origin.to_array());
        let checksum = content_hash(&out);
        out.extend_from_slice(&checksum);
        out
    }

    pub(super) fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut head = Reader { bytes, at: 0 };
        if head.take(MAGIC.len()).ok() != Some(MAGIC.as_slice()) {
            return Err(bad("not a navmesh file (made by NavMesh3D::to_bytes)"));
        }
        let version = head.u32()?;
        if version != VERSION {
            let (which, advice) = if version < VERSION {
                ("an older", "bake it again")
            } else {
                ("a newer", "update the engine, or bake it again")
            };
            return Err(bad(format!(
                "it is format version {version}, made by {which} version of Ponko, and this one reads version {VERSION}; {advice}"
            )));
        }
        let Some(body_len) = bytes.len().checked_sub(CHECKSUM).filter(|&n| n >= head.at) else {
            return Err(bad("it is cut short"));
        };
        let (body, checksum) = bytes.split_at(body_len);
        if content_hash(body) != checksum {
            return Err(bad("its checksum doesn't match: the file is damaged or cut short"));
        }
        let mut r = Reader {
            bytes: body,
            at: head.at,
        };
        let input_hash = r.u64()?;
        let settings = NavBakeSettings {
            agent_radius: r.f32()?,
            agent_height: r.f32()?,
            step_height: r.f32()?,
            max_slope: r.f32()?,
            cell_size: r.f32()?,
            cell_height: r.f32()?,
            tile_size: r.u32()?,
            carving: match r.u32()? {
                0 => false,
                1 => true,
                _ => return Err(bad("its carving flag is neither 0 nor 1")),
            },
        };
        check_settings(&settings).map_err(|e| bad(format!("{e}")))?;
        let params = detour::NavMeshParams {
            orig: r.vec3()?,
            tile_width: r.f32()?,
            tile_height: r.f32()?,
            max_tiles: i32::try_from(r.u32()?).unwrap_or(i32::MAX),
            max_polys: i32::try_from(r.u32()?).unwrap_or(i32::MAX),
        };
        let grid = [r.i32()?, r.i32()?];
        let most_tiles = super::slots(super::MAX_TILES as i32, settings.carving);
        let sized = |v: f32| v.is_finite() && v > 0.0;
        if !params.orig.iter().all(|v| v.is_finite())
            || !sized(params.tile_width)
            || !sized(params.tile_height)
            || !(1..=most_tiles).contains(&params.max_tiles)
            || !(1..=MAX_POLYS as i32).contains(&params.max_polys)
            || grid.iter().any(|&n| !(1..=super::MAX_TILES as i32).contains(&n))
            || grid[0] * grid[1] > super::MAX_TILES as i32
        {
            return Err(bad("its navmesh layout is out of range"));
        }
        let mut mesh = detour::NavMesh::with_limits(&params, Limits::default())
            .map_err(|e| bad(format!("its navmesh layout is refused: {e:?}")))?;

        let count = r.u32()? as usize;
        // Each tile is at least its length prefix, so a count the bytes can't
        // hold is refused before anything is reserved for it.
        if count > params.max_tiles as usize || count > r.left() / 4 {
            return Err(bad("it has more tiles than its layout or its bytes hold"));
        }
        for i in 0..count {
            let tile = r.blob()?.to_vec();
            mesh.add_tile(tile)
                .map_err(|e| bad(format!("tile {i} is not a valid navmesh tile: {e:?}")))?;
        }

        let count = r.u32()? as usize;
        if count > r.left() / LAYER_ENTRY || (count > 0 && !settings.carving) {
            return Err(bad("it has layers its settings can't use, or more than its bytes hold"));
        }
        let mut layers = Vec::with_capacity(count);
        let mut ws = Workspace::new();
        for i in 0..count {
            let (tx, ty, tlayer) = (r.i32()?, r.i32()?, r.i32()?);
            let (min, max) = (r.vec3()?, r.vec3()?);
            let data = r.blob()?.to_vec();
            let layer = tilecache::decompress_layer(&mut ws, &tilecache::RawCompressor, &data)
                .map_err(|e| bad(format!("layer {i} is not a valid layer: {e:?}")))?;
            let h = layer.header();
            if (h.tx, h.ty, h.tlayer) != (tx, ty, tlayer) || h.bmin != min || h.bmax != max {
                return Err(bad(format!("layer {i} doesn't match its entry")));
            }
            layers.push(CachedLayer {
                tx,
                ty,
                tlayer,
                min: Vec3::from_array(min),
                max: Vec3::from_array(max),
                data,
                place: 0,
                put: 0,
                baked: None,
            });
        }
        let origin = Vec3::from_array(r.vec3()?);
        if !origin.is_finite() {
            return Err(bad("its mesh's zero is not a finite point"));
        }
        if r.left() != 0 {
            return Err(bad("it has bytes past its end"));
        }
        let cache = settings.carving.then(|| LayerCache::new(&settings, layers, &mesh));
        Ok(NavState::assemble(mesh, settings, cache, input_hash, origin, grid))
    }
}

/// What the `navmesh` fuzz target does with the fuzzer's bytes: read them as
/// a file (which the checksum and the version refuse), and as the body of a
/// file that has the right magic, version and checksum (a fuzzer can't
/// compute a SHA-256, so without this it would never get past it). A mesh
/// that loads is queried, carved and walked on by agents with and without
/// crowd avoidance. `None`: refused. `Some(true)`: it loaded, and saving it
/// gives a file that loads again, which must hold for anything accepted.
/// Errors are fine; a crash, a hang or an allocation past the file's own size
/// is a finding.
#[cfg(any(test, fuzzing))]
#[doc(hidden)]
pub fn fuzz_navmesh(data: &[u8]) -> Option<bool> {
    use super::{NavAgent3D, NavObstacle3D, step_world};
    use crate::d3::Transform as Transform3D;
    use ponko_ecs::World;

    let _ = NavMesh3D::from_bytes(data);
    let mut file = Vec::with_capacity(data.len() + 12 + CHECKSUM);
    file.extend_from_slice(MAGIC);
    file.put_u32(VERSION);
    file.extend_from_slice(data);
    let checksum = content_hash(&file);
    file.extend_from_slice(&checksum);
    let mut nav = NavMesh3D::from_bytes(&file).ok()?;

    // Points on the mesh: the middle of a few of its polygons.
    let state = nav.state.as_ref()?;
    let step = (state.polygons.len() / 5).max(1);
    let points: Vec<Vec3> = state
        .polygons
        .iter()
        .step_by(step)
        .take(6)
        .map(|p| (p.min + p.max) * 0.5)
        .collect();
    let queries = |nav: &NavMesh3D| {
        for &a in &points {
            let _ = nav.sample_position(a, 4.0);
            for &b in &points {
                let _ = nav.find_path(a, b);
            }
        }
    };
    queries(&nav);
    let mut carving = NavObstacle3D::cuboid(points.first().copied().unwrap_or(Vec3::ZERO), Vec3::splat(2.0));
    carving.carve = true;
    let blocking = NavObstacle3D::cuboid(points.last().copied().unwrap_or(Vec3::ZERO), Vec3::splat(2.0));
    nav.set_obstacles(&[carving, blocking]);
    let _ = nav.update_carving(16);
    queries(&nav);

    let mut world = World::new();
    for (i, &at) in points.iter().enumerate() {
        let agent = NavAgent3D {
            destination: points.get(i + 1).copied(),
            avoidance: i % 2 == 0,
            ..NavAgent3D::default()
        };
        world.spawn((Transform3D::at(at), agent));
    }
    world.insert_resource(nav);
    for _ in 0..3 {
        step_world(&mut world, 1.0 / 30.0);
    }
    let saved = world.resource::<NavMesh3D>().to_bytes();
    Some(NavMesh3D::from_bytes(&saved).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d3::Transform as Transform3D;
    use crate::render::MeshData;

    fn floor(size: f32) -> NavSource {
        NavSource::from_mesh(&MeshData::plane(size), Transform3D::default())
    }
    fn wall() -> NavSource {
        NavSource::from_mesh(&MeshData::cube(2.0), Transform3D::at(Vec3::new(0.0, 1.0, 0.0)))
    }
    fn file(carving: bool) -> Vec<u8> {
        let settings = NavBakeSettings {
            carving,
            ..Default::default()
        };
        NavMesh3D::bake(&[floor(14.0), wall()], settings).unwrap().to_bytes()
    }
    /// A body (what follows the version) as a whole file with a good checksum.
    fn seal(body: &[u8]) -> Vec<u8> {
        let mut file = MAGIC.to_vec();
        file.put_u32(VERSION);
        file.extend_from_slice(body);
        let checksum = content_hash(&file);
        file.extend_from_slice(&checksum);
        file
    }
    fn body(file: &[u8]) -> &[u8] {
        &file[12..file.len() - CHECKSUM]
    }
    fn refused(bytes: &[u8]) -> String {
        NavMesh3D::from_bytes(bytes).err().expect("refused").to_string()
    }
    // Offsets in the body: hash 8, settings 32, layout 28 (origin, tile
    // width and height, max tiles, max polys), the grid 8, then the tile count.
    const MAX_TILES_AT: usize = 8 + 32 + 20;
    const TILE_COUNT_AT: usize = 8 + 32 + 28 + 8;

    #[test]
    fn the_file_starts_with_its_magic_and_version() {
        let file = file(false);
        assert_eq!(&file[..8], b"PONKONAV");
        assert_eq!(file[8..12], VERSION.to_le_bytes());
    }

    #[test]
    fn a_far_bake_saved_and_loaded_keeps_its_zero_and_answers_where_it_was_baked() {
        let at = Vec3::new(200_100.0, 0.0, -150_000.0);
        let source = NavSource::from_mesh(&MeshData::plane(20.0), Transform3D::at(at));
        let nav = NavMesh3D::bake(&[source], NavBakeSettings::default()).unwrap();
        let loaded = NavMesh3D::from_bytes(&nav.to_bytes()).unwrap();
        assert_eq!(
            loaded.state.as_ref().unwrap().origin,
            nav.state.as_ref().unwrap().origin
        );
        let (from, to) = (at + Vec3::new(-5.0, 0.0, 0.0), at + Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(loaded.find_path(from, to), nav.find_path(from, to));
        assert!(loaded.find_path(from, to).is_ok());
    }

    #[test]
    fn a_file_of_another_version_is_refused_by_name_whatever_follows() {
        let mut file = file(false);
        for (version, which) in [
            (VERSION - 1, "an older"),
            (VERSION + 1, "a newer"),
            (u32::MAX, "a newer"),
        ] {
            file[8..12].copy_from_slice(&version.to_le_bytes());
            let message = refused(&file);
            assert!(
                message.contains(&format!("format version {version}")) && message.contains(which),
                "{message}"
            );
            assert!(message.contains(&format!("reads version {VERSION}")), "{message}");
            // Not misread: the same version with garbage after it never gets
            // as far as its body.
            let message = refused(&file[..12]);
            assert!(message.contains("format version"), "{message}");
        }
    }

    #[test]
    fn what_is_not_a_navmesh_file_is_refused() {
        for bytes in [
            &b""[..],
            b"PONKONA",
            b"PONKOLIT\x02\0\0\0 and some more bytes",
            &[0; 100],
        ] {
            let message = refused(bytes);
            assert!(message.contains("not a navmesh file"), "{message}");
        }
        // Magic and version, then nothing: cut short.
        let mut start = MAGIC.to_vec();
        start.put_u32(VERSION);
        assert!(refused(&start).contains("cut short"));
    }

    #[test]
    fn every_cut_and_every_flipped_bit_is_caught_by_the_checksum() {
        let file = file(false);
        for cut in (12..file.len()).step_by(7) {
            assert!(NavMesh3D::from_bytes(&file[..cut]).is_err(), "cut at {cut}");
        }
        for at in (12..file.len()).step_by(11) {
            let mut damaged = file.clone();
            damaged[at] ^= 1 << (at % 8);
            assert!(refused(&damaged).contains("checksum"), "flip at {at}");
        }
    }

    #[test]
    fn every_truncated_body_is_refused_even_with_a_good_checksum() {
        for carving in [false, true] {
            let file = file(carving);
            let body = body(&file);
            let step = if carving { 13 } else { 5 };
            for cut in (0..body.len()).step_by(step).chain([body.len() - 1]) {
                assert!(
                    NavMesh3D::from_bytes(&seal(&body[..cut])).is_err(),
                    "carving {carving}, cut {cut}"
                );
            }
            assert!(NavMesh3D::from_bytes(&seal(body)).is_ok());
        }
    }

    #[test]
    fn bytes_past_the_end_are_refused() {
        let file = file(false);
        let mut long = body(&file).to_vec();
        long.push(0);
        assert!(refused(&seal(&long)).contains("past its end"));
    }

    #[test]
    fn a_count_larger_than_the_bytes_hold_allocates_nothing_and_is_refused() {
        for (carving, name) in [(false, "tiles"), (true, "tiles")] {
            let file = file(carving);
            let mut hostile = body(&file).to_vec();
            hostile[TILE_COUNT_AT..TILE_COUNT_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            let message = refused(&seal(&hostile));
            assert!(message.contains(name) && message.contains("more"), "{message}");
            // A count that fits the layout but not the bytes.
            hostile[TILE_COUNT_AT..TILE_COUNT_AT + 4].copy_from_slice(&60_000u32.to_le_bytes());
            assert!(refused(&seal(&hostile)).contains("more tiles"));
        }
    }

    #[test]
    fn a_layer_count_larger_than_the_bytes_hold_is_refused() {
        let file = file(true);
        let body = body(&file);
        // The layer count follows the tiles: find it by walking them.
        let mut r = Reader {
            bytes: body,
            at: TILE_COUNT_AT,
        };
        for _ in 0..r.u32().unwrap() {
            r.blob().unwrap();
        }
        let at = r.at;
        let mut hostile = body.to_vec();
        hostile[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(refused(&seal(&hostile)).contains("layers"));
        // Layers in a mesh baked without carving are refused too.
        let plain = self::file(false);
        let plain = body_of(&plain);
        let mut r = Reader {
            bytes: &plain,
            at: TILE_COUNT_AT,
        };
        for _ in 0..r.u32().unwrap() {
            r.blob().unwrap();
        }
        let mut hostile = plain.clone();
        hostile[r.at..r.at + 4].copy_from_slice(&1u32.to_le_bytes());
        assert!(refused(&seal(&hostile)).contains("layers"));
    }
    fn body_of(file: &[u8]) -> Vec<u8> {
        body(file).to_vec()
    }

    #[test]
    fn a_layout_out_of_range_is_refused_before_it_is_built() {
        let file = file(false);
        for max_tiles in [0u32, 1 << 16, 1 << 28, u32::MAX] {
            let mut hostile = body(&file).to_vec();
            hostile[MAX_TILES_AT..MAX_TILES_AT + 4].copy_from_slice(&max_tiles.to_le_bytes());
            assert!(refused(&seal(&hostile)).contains("layout"), "{max_tiles}");
        }
        let mut hostile = body(&file).to_vec();
        hostile[MAX_TILES_AT + 4..MAX_TILES_AT + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(refused(&seal(&hostile)).contains("layout"));
        // A carving bake has four times the slots: too many for a plain one.
        let mut hostile = body(&file).to_vec();
        hostile[MAX_TILES_AT..MAX_TILES_AT + 4].copy_from_slice(&(4 * super::super::MAX_TILES as u32).to_le_bytes());
        assert!(refused(&seal(&hostile)).contains("layout"));
    }

    #[test]
    fn settings_no_bake_accepts_are_refused() {
        let file = file(false);
        // The settings start after the hash: radius, height, step, slope (radians),
        // cell size, cell height, tile size, carving.
        for (at, value) in [
            (8, f32::NAN.to_le_bytes()),
            (8 + 4, 0.0f32.to_le_bytes()),
            (8 + 12, 90.0f32.to_le_bytes()),
            (8 + 16, 0.0f32.to_le_bytes()),
            (8 + 20, f32::INFINITY.to_le_bytes()),
            (8 + 16, 1.0e7f32.to_le_bytes()),
            (8 + 24, 3u32.to_le_bytes()),
            (8 + 24, 256u32.to_le_bytes()),
            (8 + 28, 2u32.to_le_bytes()),
        ] {
            let mut hostile = body(&file).to_vec();
            hostile[at..at + 4].copy_from_slice(&value);
            let message = refused(&seal(&hostile));
            assert!(
                ["settings", "Settings", "carving"].iter().any(|w| message.contains(w)),
                "{at}: {message}"
            );
        }
    }

    #[test]
    fn a_tile_the_backend_refuses_is_refused_with_its_number() {
        let file = file(false);
        let mut hostile = body(&file).to_vec();
        // The first tile's bytes start after the count and its length.
        let at = TILE_COUNT_AT + 8;
        hostile[at..at + 4].copy_from_slice(b"XXXX");
        let message = refused(&seal(&hostile));
        assert!(message.contains("tile 0"), "{message}");
        // Two tiles at one place.
        let mut r = Reader {
            bytes: body(&file),
            at: TILE_COUNT_AT,
        };
        let count = r.u32().unwrap();
        let first = r.blob().unwrap().to_vec();
        let mut twice = body(&file)[..TILE_COUNT_AT].to_vec();
        twice.put_u32(2);
        twice.put_blob(&first);
        twice.put_blob(&first);
        twice.put_u32(0);
        assert!(count >= 1);
        assert!(refused(&seal(&twice)).contains("tile 1"));
    }

    #[test]
    fn a_layer_that_is_not_its_entry_is_refused() {
        let file = file(true);
        let body = body(&file);
        let mut r = Reader {
            bytes: body,
            at: TILE_COUNT_AT,
        };
        for _ in 0..r.u32().unwrap() {
            r.blob().unwrap();
        }
        assert!(r.u32().unwrap() > 0);
        let entry = r.at;
        for offset in [0, 4, 8, 12, 24] {
            let mut hostile = body.to_vec();
            hostile[entry + offset..entry + offset + 4].copy_from_slice(&0x1234_5678u32.to_le_bytes());
            let message = refused(&seal(&hostile));
            assert!(message.contains("layer 0"), "{offset}: {message}");
        }
    }

    #[test]
    fn the_fuzz_entry_survives_bytes_that_are_almost_a_file() {
        for carving in [false, true] {
            let file = file(carving);
            let body = body(&file);
            assert_eq!(fuzz_navmesh(body), Some(true), "a real body loads and saves again");
            assert_eq!(fuzz_navmesh(&file), None, "the sealed form of a file is not a body");
            assert_eq!(fuzz_navmesh(&[]), None);
            // Every byte of the head and sparse bytes after it, changed.
            let positions = (0..80).chain((80..body.len()).step_by(if carving { 211 } else { 53 }));
            for at in positions {
                for value in [0u8, 0xff, body[at] ^ 0x40] {
                    let mut hostile = body.to_vec();
                    hostile[at] = value;
                    let _ = fuzz_navmesh(&hostile);
                }
            }
        }
    }

    /// Where layer `k`'s compressed data lies in a body.
    fn layer_data(body: &[u8], k: usize) -> std::ops::Range<usize> {
        let u32_at = |at: usize| u32::from_le_bytes(body[at..at + 4].try_into().unwrap()) as usize;
        let mut at = TILE_COUNT_AT;
        let tiles = u32_at(at);
        at += 4;
        for _ in 0..tiles {
            at += 4 + u32_at(at);
        }
        assert!(k < u32_at(at), "the file has layer {k}");
        at += 4;
        for _ in 0..k {
            at += LAYER_ENTRY;
            at += u32_at(at - 4);
        }
        at += LAYER_ENTRY;
        at..at + u32_at(at - 4)
    }

    #[test]
    fn a_carving_rebuild_that_fails_leaves_the_obstacles_settable() {
        use super::super::NavObstacle3D;
        // A loaded carving bake whose third layer has a damaged end (under a
        // good checksum, as a file a mod ships could be): it decodes, but a
        // carving rebuild of it fails, after the rebuild loop has started
        // swapping tiles.
        let file = file(true);
        let mut hostile = body(&file).to_vec();
        let damaged = layer_data(&hostile, 2);
        hostile[damaged.end - 16] = 0;
        let mut nav = NavMesh3D::from_bytes(&seal(&hostile)).expect("the damaged layer still decodes");
        let state = nav.state.as_ref().unwrap();
        let step = (state.polygons.len() / 5).max(1);
        let points: Vec<Vec3> = state
            .polygons
            .iter()
            .step_by(step)
            .take(6)
            .map(|p| (p.min + p.max) * 0.5)
            .collect();
        // From the first tile into its neighbour along x, the third.
        let mut carving = NavObstacle3D::cuboid(points[0], Vec3::new(10.0, 2.0, 1.0));
        carving.carve = true;
        let blocking = NavObstacle3D::cuboid(*points.last().unwrap(), Vec3::splat(2.0));
        nav.set_obstacles(&[carving, blocking]);
        assert!(
            nav.update_carving(16).is_err(),
            "the damage makes a rebuild fail (otherwise this test checks nothing)"
        );
        // Blocking obstacles flag the cached polygons: they must still be the
        // mesh's, not those of tiles the failed update swapped out.
        nav.set_obstacles(&[blocking]);
        nav.set_obstacles(&[]);
        assert!(nav.find_path(points[0], points[1]).is_ok() || nav.sample_position(points[0], 4.0).is_some());
    }
}
